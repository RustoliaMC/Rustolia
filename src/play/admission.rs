//! Dedicated-server UUID lists. Logins check expiry against one complete
//! snapshot without waiting for file I/O during a console reload.
use super::PlayerSnapshot;
use super::operators::parse_uuid;
use super::{LocalServer, roster::Roster};
use crate::civil_time::days_from_civil;
use crate::level::{check_directory, open_regular};
use crate::protocol::online::{AuthenticatedProfile, HandshakeDecision};
use crate::protocol::{Profile, invalid};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod bans;
mod ips {
    include!("admission/ips.rs");

    impl IpBans {
        pub(super) fn plugin_entries(&self) -> io::Result<Vec<BanRecord>> {
            let mut records = HashMap::new();
            let now = SystemTime::now();
            for row in entries::<Value>(self.source.as_deref(), FILE)? {
                if let Some(ip) = row["ip"].as_str()
                    && self.plugin_has(ip)
                    && let Some(record) = BanRecord::from_row(&row, ip.to_owned(), None, now)
                {
                    records.insert(ip.to_owned(), record);
                }
            }
            Ok(records.into_values().collect())
        }

        pub(super) fn plugin_has(&self, target: &str) -> bool {
            self.get(target).is_some()
        }

        pub(super) fn plugin_update(
            &self,
            root: &Path,
            target: &str,
            row: Option<Value>,
        ) -> io::Result<Self> {
            bans::update_rows(
                root,
                FILE,
                self.source.as_deref(),
                row,
                Self::parse,
                |entry| entry["ip"].as_str() == Some(target),
            )
        }
    }
}
pub(super) use bans::format_date;
mod whitelist;
use bans::Bans;
pub use bans::{BanRecord, BanTarget};
use whitelist::Whitelist;

type Uuid = [u8; 16];
const BANNED: &str = "You are banned from this server";
const UNLISTED: &str = "You are not whitelisted on this server!";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginDenialKind {
    Ban,
    Whitelist,
    Ip,
    Full,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginMessage {
    Text(String),
    Component(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginDenial {
    pub kind: LoginDenialKind,
    pub message: LoginMessage,
}

impl LoginDenial {
    pub(super) fn text(kind: LoginDenialKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: LoginMessage::Text(message.into()),
        }
    }
}

/// A missing denial means ALLOWED. The player handle is present only on the
/// region-owner dispatch, after the UUID and roster slot have been reserved.
pub struct LoginEvent {
    pub profile: crate::protocol::online::AuthenticatedProfile,
    pub connection: super::ConnectionInfo,
    /// Transport peer before forwarding, exposed separately from the client.
    pub raw_remote: std::net::SocketAddr,
    /// Server hostname for the login events. The virtual host is prepared earlier.
    pub hostname: String,
    pub player: Option<(i32, crate::region::ChunkPos)>,
    pub denial: Option<LoginDenial>,
}

pub struct LoginDecision {
    pub denial: Option<LoginDenial>,
    /// An authenticated identity replacement supplied by the pre-login listener.
    pub profile: Option<crate::protocol::online::AuthenticatedProfile>,
}

pub type LoginEvents = Arc<dyn Fn(LoginEvent) -> io::Result<Option<LoginDenial>> + Send + Sync>;
pub type LoginProfileEvents = Arc<dyn Fn(LoginEvent) -> io::Result<LoginDecision> + Send + Sync>;

type Handshake =
    dyn Fn(&str, std::net::IpAddr, bool) -> io::Result<HandshakeDecision> + Send + Sync;
type Verify = dyn Fn(&AuthenticatedProfile, bool, bool, bool, &str) -> io::Result<Option<LoginMessage>>
    + Send
    + Sync;
type Update = dyn Fn(Uuid, &str, bool) -> io::Result<bool> + Send + Sync;
type SignCommand = dyn Fn(i32, [i32; 3], bool, &str) -> io::Result<Option<String>> + Send + Sync;

pub(super) struct Listeners {
    pub(super) handshake: Arc<Handshake>,
    verify: Arc<Verify>,
    update: Arc<Update>,
    pub(super) sign_command: Arc<SignCommand>,
}

pub(super) type ExtraEvents = Arc<OnceLock<Listeners>>;

/// Reuse one decision for the reservation recheck while its inputs match.
#[derive(Default)]
pub(super) struct WhitelistCheck {
    previous: Option<((bool, bool, bool), Option<LoginMessage>)>,
}

pub struct Admission {
    root: PathBuf,
    whitelist_enabled: AtomicBool,
    whitelist_message: String,
    enforce_whitelist: AtomicBool,
    rules: RwLock<Rules>,
    writer: Mutex<()>,
}

/// The configured roster and its admission lists, resolved by the live host's
/// primary scheduler. The binding belongs to LocalServer and never keeps it alive.
pub struct AdmissionAccess {
    roster: Roster,
    admission: Arc<Admission>,
}

type Scheduler = crate::scheduler::TickWorld;
static MOUNTS: LazyLock<Mutex<HashMap<usize, Weak<AdmissionState>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) struct AdmissionState {
    access: Option<Arc<AdmissionAccess>>,
    pub(super) extra_events: ExtraEvents,
    pub(super) login_events: OnceLock<LoginProfileEvents>,
}

pub(super) struct AdmissionMount {
    key: usize,
    pub(super) state: Arc<AdmissionState>,
    _scheduler: Weak<Scheduler>,
}

impl AdmissionMount {
    pub(super) fn new(scheduler: &Arc<Scheduler>, roster: &Roster) -> Self {
        let state = Arc::new(AdmissionState {
            access: roster.admission.clone().map(|admission| {
                Arc::new(AdmissionAccess {
                    admission,
                    roster: roster.clone(),
                })
            }),
            login_events: OnceLock::new(),
            extra_events: roster.extra_events.clone(),
        });
        let key = Arc::as_ptr(scheduler) as usize;
        MOUNTS.lock().unwrap().insert(key, Arc::downgrade(&state));
        Self {
            key,
            state,
            _scheduler: Arc::downgrade(scheduler),
        }
    }

    fn lookup(scheduler: &Arc<Scheduler>) -> Option<Arc<AdmissionState>> {
        MOUNTS
            .lock()
            .unwrap()
            .get(&(Arc::as_ptr(scheduler) as usize))?
            .upgrade()
    }
}

impl Drop for AdmissionMount {
    fn drop(&mut self) {
        MOUNTS.lock().unwrap().remove(&self.key);
    }
}

/// Attach the host dispatch to the active server before publishing its port.
pub fn install_login_events(scheduler: &Arc<Scheduler>, events: LoginEvents) -> bool {
    install_login_profile_events(
        scheduler,
        Arc::new(move |event| {
            let denial = events(event)?;
            Ok(LoginDecision {
                denial,
                profile: None,
            })
        }),
    )
}

/// Attach a host that can also replace the profile before admission completes.
pub fn install_login_profile_events(scheduler: &Arc<Scheduler>, events: LoginProfileEvents) -> bool {
    AdmissionMount::lookup(scheduler).is_some_and(|state| {
        if state.login_events.set(events).is_err() {
            return false;
        }
        // The host installs this dispatch before acquiring its startup lock.
        scheduler.pause_watchdog_for_plugin_startup();
        true
    })
}

impl AdmissionAccess {
    /// Bind callbacks to this server's roster, including secondary worlds.
    pub fn install_extra_events(
        scheduler: &Arc<Scheduler>,
        handshake: Arc<Handshake>,
        verify: Arc<Verify>,
        update: Arc<Update>,
        sign_command: Arc<SignCommand>,
    ) -> bool {
        AdmissionMount::lookup(scheduler).is_some_and(|state| {
            state
                .extra_events
                .set(Listeners {
                    handshake,
                    verify,
                    update,
                    sign_command,
                })
                .is_ok()
        })
    }

    pub fn for_scheduler(scheduler: &Arc<Scheduler>) -> Option<Arc<Self>> {
        AdmissionMount::lookup(scheduler)?.access.clone()
    }
}

impl LocalServer {
    pub fn reload_admission(&self) -> io::Result<()> {
        self.roster.reload_admission()
    }

    pub(super) fn kick_unlisted_players(&self) -> io::Result<()> {
        self.roster.kick_unlisted_players()
    }
}

impl Roster {
    /// Replace all admission lists and apply whitelist enforcement to current players.
    pub fn reload_admission(&self) -> io::Result<()> {
        let admission = self
            .admission
            .as_ref()
            .ok_or_else(|| invalid("admission reload requires a configured server"))?;
        let _writer = admission.writer.lock().unwrap();
        let next = Rules::load(&admission.root)?;
        *admission.rules.write().unwrap() = next;
        self.kick_unlisted_players()
    }

    // MinecraftServer.kickUnlistedPlayers checks whitelist membership and
    // operator status only. Existing bans do not affect this sweep.
    pub(super) fn kick_unlisted_players(&self) -> io::Result<()> {
        let Some(access) = &self.admission else {
            return Ok(());
        };
        if access.enforce_whitelist.load(Ordering::Acquire)
            && access.whitelist_enabled.load(Ordering::Acquire)
        {
            let rules = access.rules.read().unwrap();
            self.kick_matching_with_cause(UNLISTED, "WHITELIST", |peer| {
                let id = peer.profile.id;
                peer.pose.is_some()
                    && !rules.whitelist.members.contains_key(&id)
                    && self
                        .operators
                        .as_ref()
                        .and_then(|ops| ops.level(id))
                        .is_none()
            })?;
        }
        Ok(())
    }

    pub(super) fn online_identity(
        &self,
        name: &str,
        explicit: Option<Uuid>,
    ) -> io::Result<Option<PlayerSnapshot>> {
        if !(1..=16).contains(&name.len())
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
        {
            return Err(invalid("invalid player name"));
        }
        let online = self
            .snapshots()
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name) || Some(p.uuid) == explicit);
        if let (Some(player), Some(id)) = (&online, explicit)
            && (player.uuid != id || !player.name.eq_ignore_ascii_case(name))
        {
            return Err(invalid("UUID and name differ from the connected player"));
        }
        Ok(online)
    }

    fn verified_cached_identity(&self, name: &str) -> Option<Profile> {
        if !self.verified {
            return None;
        }
        let profile = self.command_profiles.get()?.cached_verified_profile(name)?;
        Some(Profile {
            id: profile.id,
            name: profile.name,
        })
    }

    pub(super) fn administrative_profile(
        &self,
        name: &str,
        explicit: Option<Uuid>,
    ) -> io::Result<Profile> {
        if let Some(player) = self.online_identity(name, explicit)? {
            return Ok(Profile {
                id: player.uuid,
                name: player.name,
            });
        }
        if let Some(id) = explicit {
            return Ok(Profile {
                id,
                name: name.to_owned(),
            });
        }
        if !self.verified {
            return Profile::offline(name);
        }
        self.verified_cached_identity(name)
            .ok_or_else(|| invalid("No verified profile was found for that name"))
    }
}

impl Admission {
    pub fn load(root: &Path, whitelist: bool) -> io::Result<Self> {
        let root = std::path::absolute(root)?;
        Ok(Self {
            rules: RwLock::new(Rules::load(&root)?),
            whitelist_message: whitelist::configured_message(&root)?,
            root,
            whitelist_enabled: AtomicBool::new(whitelist),
            enforce_whitelist: AtomicBool::new(false),
            writer: Mutex::new(()),
        })
    }

    pub(super) fn with_enforcement(self, enabled: bool) -> Self {
        self.enforce_whitelist.store(enabled, Ordering::Release);
        self
    }

    pub(super) fn login_denial(
        access: Option<&Self>,
        profile: &AuthenticatedProfile,
        operator: bool,
        address: std::net::IpAddr,
        events: Option<&Listeners>,
        check: &mut WhitelistCheck,
        waived: &[LoginDenial],
    ) -> io::Result<Option<LoginDenial>> {
        // Disposable worlds have no persisted lists. Their disabled whitelist
        // still participates in the same verification event.
        let (enabled, member, configured, ips) = if let Some(access) = access {
            let rules = access.rules.read().unwrap();
            if let Some(reason) = rules.bans.denial(profile.id) {
                let denial = LoginDenial::text(LoginDenialKind::Ban, reason);
                if !waived.contains(&denial) {
                    return Ok(Some(denial));
                }
            }
            (
                access.whitelist_enabled.load(Ordering::Acquire),
                rules.whitelist.members.contains_key(&profile.id),
                access.whitelist_message.as_str(),
                Some(rules.ips.clone()),
            )
        } else {
            (false, false, UNLISTED, None)
        };
        let inputs = (enabled, member, operator);
        if check
            .previous
            .as_ref()
            .is_none_or(|(last, _)| *last != inputs)
        {
            let allowed = !enabled || operator || member;
            let denial = match events {
                Some(events) => (events.verify)(profile, enabled, allowed, operator, configured)?,
                None => (!allowed).then(|| LoginMessage::Text(configured.to_owned())),
            };
            check.previous = Some((inputs, denial));
        }
        if let Some((_, Some(message))) = &check.previous {
            let denial = LoginDenial {
                kind: LoginDenialKind::Whitelist,
                message: message.clone(),
            };
            if !waived.contains(&denial) {
                return Ok(Some(denial));
            }
        }
        Ok(super::unwaived(
            ips.and_then(|ips| ips.denial(address))
                .map(|reason| LoginDenial::text(LoginDenialKind::Ip, reason)),
            waived,
        ))
    }

    pub fn denied(&self, uuid: Uuid, operator: bool) -> Option<&'static str> {
        let rules = self.rules.read().unwrap();
        if rules.bans.contains(uuid) {
            return Some(BANNED);
        }
        if self.whitelist_enabled.load(Ordering::Acquire)
            && !operator
            && !rules.whitelist.members.contains_key(&uuid)
        {
            return Some(UNLISTED);
        }
        None
    }
}

struct Rules {
    whitelist: Arc<Whitelist>,
    bans: Arc<Bans>,
    ips: Arc<ips::IpBans>,
}

impl Rules {
    fn load(root: &Path) -> io::Result<Self> {
        Ok(Self {
            whitelist: Arc::new(Whitelist::load(root)?),
            bans: Arc::new(Bans::load(root)?),
            ips: Arc::new(ips::IpBans::load(root)?),
        })
    }
}

fn uuid<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Uuid, D::Error> {
    let text: String = serde::Deserialize::deserialize(d)?;
    parse_uuid(&text).map_err(|_| serde::de::Error::custom("invalid UUID"))
}

fn read(root: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    check_directory(root)?;
    let mut file = match open_regular(&root.join(name), false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

fn entries<T: serde::de::DeserializeOwned>(bytes: Option<&[u8]>, name: &str) -> io::Result<Vec<T>> {
    serde_json::from_slice(bytes.unwrap_or(b"[]"))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid {name}: {e}")))
}

// Hold the admission writer mutex, but never the login snapshot lock, during I/O.
fn replace<T>(
    root: &Path,
    file: &str,
    source: Option<&[u8]>,
    rows: &[Value],
    parse: fn(Option<Vec<u8>>) -> io::Result<T>,
) -> io::Result<T> {
    let bytes = serde_json::to_vec_pretty(rows)?;
    check_directory(root)?;
    let mut stage = tempfile::NamedTempFile::new_in(root)?;
    stage.write_all(&bytes)?;
    stage.as_file().sync_all()?;
    let next = parse(Some(bytes))?;
    if read(root, file)?.as_deref() != source {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{file} changed outside the server, reload admission lists before editing"),
        ));
    }
    let path = root.join(file);
    if source.is_some() {
        stage.persist(path)?;
    } else {
        stage.persist_noclobber(path)?;
    }
    Ok(next)
}

fn sync_directory(root: &Path) -> io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(root)?.sync_all()?;
    Ok(())
}

// BanListEntry writes yyyy-MM-dd HH:mm:ss Z. Missing or unparseable dates
// (including "forever") denote a permanent ban.
pub(super) fn expiry(text: &str) -> Option<SystemTime> {
    // Canvas's date parser reads the timestamp prefix at second precision.
    // Keep subsecond values in a suffix that its parser can ignore.
    let (text, millis) = if text.len() > 25 {
        let (prefix, suffix) = text.split_at_checked(25)?;
        let digits = suffix.strip_prefix('.')?;
        if digits.len() != 3 || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        (prefix, digits.parse::<u64>().ok()?)
    } else {
        (text, 0)
    };
    if text.len() != 25
        || !text.bytes().enumerate().all(|(i, c)| match i {
            4 | 7 => c == b'-',
            10 | 19 => c == b' ',
            13 | 16 => c == b':',
            20 => matches!(c, b'+' | b'-'),
            _ => c.is_ascii_digit(),
        })
    {
        return None;
    }
    let year = text[..4].parse::<i64>().ok()?;
    let month = text[5..7].parse::<i64>().ok()?;
    let day = text[8..10].parse::<i64>().ok()?;
    let hour = text[11..13].parse::<i64>().ok()?;
    let minute = text[14..16].parse::<i64>().ok()?;
    let second = text[17..19].parse::<i64>().ok()?;
    if !(1..=12).contains(&month) || day == 0 || hour >= 24 || minute >= 60 || second >= 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let next_month = days_from_civil(year + i64::from(month == 12), month % 12 + 1, 1);
    if days >= next_month {
        return None;
    }
    let sign = if text.as_bytes()[20] == b'-' { -1 } else { 1 };
    let hours = text[21..23].parse::<i64>().ok()?;
    let minutes = text[23..].parse::<i64>().ok()?;
    if hours >= 24 || minutes >= 60 {
        return None;
    }
    let offset = sign * (hours * 3600 + minutes * 60);
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset;
    let millis = seconds * 1_000 + millis as i64;
    let elapsed = Duration::from_millis(millis.unsigned_abs());
    if millis < 0 {
        UNIX_EPOCH.checked_sub(elapsed)
    } else {
        UNIX_EPOCH.checked_add(elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listeners() -> Listeners {
        Listeners {
            handshake: Arc::new(|_, _, _| Ok(HandshakeDecision::Default)),
            verify: Arc::new(|_, _, allowed, _, message| {
                Ok((!allowed).then(|| LoginMessage::Text(message.into())))
            }),
            update: Arc::new(|_, _, _| Ok(true)),
            sign_command: Arc::new(|_, _, _, command| Ok(Some(command.into()))),
        }
    }

    fn sockets() -> io::Result<(
        crate::protocol::Connection<std::net::TcpStream>,
        std::net::TcpStream,
        crate::status::Handshake,
    )> {
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = TcpStream::connect(listener.local_addr()?)?;
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        let (server, remote) = listener.accept()?;
        let handshake = crate::status::Handshake {
            host: "join.test".into(),
            raw_host: "join.test.\0metadata".into(),
            protocol: crate::protocol::VERSION as i32,
            transferred: false,
            port: 25565,
            remote,
        };
        Ok((crate::protocol::Connection::new(client), server, handshake))
    }

    #[test]
    fn handshake_rejection_precedes_login_hello() -> io::Result<()> {
        let (mut client, server, request) = sockets()?;
        let route = super::super::LoginRoute::new(&Default::default())?;
        let events = Listeners {
            handshake: Arc::new(|raw, remote, cancelled| {
                assert!(cancelled);
                assert_eq!(raw, "join.test.\0metadata");
                assert!(remote.is_loopback());
                Ok(HandshakeDecision::Reject(
                    r#"{"text":"blocked","color":"red"}"#.into(),
                ))
            }),
            ..listeners()
        };
        assert!(route.accept(server, request, Some(&events))?.is_none());
        let packet = client.receive()?;
        assert_eq!(packet.id, 0);
        assert_eq!(
            crate::protocol::read_string(&mut &packet.payload[..], 1024)?,
            r#"{"text":"blocked","color":"red"}"#
        );
        Ok(())
    }

    #[test]
    fn handled_handshake_requires_consuming_legacy_proxy_data() -> io::Result<()> {
        let (mut client, server, mut request) = sockets()?;
        request.raw_host = "join.test\x00203.0.113.12\0uuid\0".into();
        let route = super::super::LoginRoute::new(&super::super::PlaySettings {
            proxy_forwarding: crate::protocol::proxy::ProxyForwarding::BungeeCord,
            ..Default::default()
        })?;
        let events = Listeners {
            handshake: Arc::new(|_, _, _| Ok(HandshakeDecision::Handled(Default::default()))),
            ..listeners()
        };
        assert!(route.accept(server, request, Some(&events))?.is_none());
        let packet = client.receive()?;
        assert_eq!(packet.id, 0);
        assert!(
            crate::protocol::read_string(&mut &packet.payload[..], 1024)?.contains("Unknown data")
        );
        Ok(())
    }

    #[test]
    fn handshake_override_replaces_legacy_forwarding_before_success() -> io::Result<()> {
        use crate::protocol::{
            online::{HandshakeOverride, ProfileProperty},
            proxy::ProxyForwarding,
            put_string,
        };
        let (mut client, server, request) = sockets()?;
        let port = request.remote.port();
        let route = super::super::LoginRoute::new(&super::super::PlaySettings {
            threshold: -1,
            proxy_forwarding: ProxyForwarding::BungeeCord,
            ..Default::default()
        })?;
        let mut hello = Vec::new();
        put_string(&mut hello, "Guest");
        hello.extend([99; 16]);
        client.send(0, &hello)?;
        let events = Listeners {
            handshake: Arc::new(|_, _, cancelled| {
                assert!(!cancelled);
                let property = |name: &str| ProfileProperty {
                    name: name.into(),
                    value: "value".into(),
                    signature: Some("sig".into()),
                };
                Ok(HandshakeDecision::Handled(HandshakeOverride {
                    hostname: Some("play.test.".into()),
                    address: Some("203.0.113.18".parse().unwrap()),
                    uuid: Some([7; 16]),
                    properties: Some(vec![property("textures"), property("invalid-name")]),
                }))
            }),
            ..listeners()
        };
        let login = route.accept(server, request, Some(&events))?.unwrap();
        let profile = login.profile;
        let handshake = login.handshake;
        assert_eq!(login.hostname, "play.test.");
        assert_eq!(handshake.remote.port(), port);
        assert_eq!(handshake.remote.ip().to_string(), "203.0.113.18");
        assert_eq!(handshake.host, "join.test");
        assert_eq!(profile.id, [7; 16]);
        assert_eq!(profile.properties.len(), 1);
        assert_eq!(profile.properties[0].signature.as_deref(), Some("sig"));
        let mut conn = login.conn;
        let finish = std::thread::spawn(move || conn.resume_login());
        let packet = client.receive()?;
        assert_eq!(packet.id, 2);
        assert_eq!(&packet.payload[..16], &[7; 16]);
        assert!(packet.payload[16..].starts_with(b"\x05Guest\x01\x08textures\x05value\x01\x03sig"));
        client.send(3, &[])?;
        finish.join().unwrap()?;
        Ok(())
    }

    #[test]
    fn whitelist_verify_overrides_both_directions_and_keeps_ip_bans() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        std::fs::write(
            root.path().join("spigot.yml"),
            "messages:\n  whitelist: 'Invite\\nrequired'\n",
        )?;
        std::fs::write(
            root.path().join("banned-ips.json"),
            br#"[{"ip":"127.0.0.1"}]"#,
        )?;
        let admission = Arc::new(Admission::load(root.path(), true)?);
        let profile = AuthenticatedProfile {
            id: [1; 16],
            name: "Guest".into(),
            properties: vec![],
        };
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let events = Listeners {
            verify: Arc::new({
                let admission = admission.clone();
                let calls = calls.clone();
                move |p, enabled, allowed, op, configured| {
                    assert!(admission.rules.try_write().is_ok());
                    assert_eq!((p.id, p.name.as_str()), ([1; 16], "Guest"));
                    assert_eq!(configured, "Invite\nrequired");
                    assert_eq!(allowed, !enabled || op);
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(allowed.then(|| LoginMessage::Component(vec![8, 0, 1, b'X'])))
                }
            }),
            ..listeners()
        };
        let mut check = WhitelistCheck::default();
        let mut verify = |op, address| {
            Admission::login_denial(
                Some(&admission),
                &profile,
                op,
                address,
                Some(&events),
                &mut check,
                &[],
            )
        };
        let ip = std::net::Ipv6Addr::LOCALHOST.into();
        assert_eq!(verify(false, ip)?, None);
        assert_eq!(
            verify(false, std::net::Ipv4Addr::LOCALHOST.into())?
                .unwrap()
                .kind,
            LoginDenialKind::Ip
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let denial = verify(true, ip)?.unwrap();
        assert_eq!(denial.kind, LoginDenialKind::Whitelist);
        assert_eq!(denial.message, LoginMessage::Component(vec![8, 0, 1, b'X']));
        admission.whitelist_enabled.store(false, Ordering::Release);
        assert_eq!(verify(false, ip)?, Some(denial));
        Ok(())
    }

    #[test]
    fn whitelist_verify_can_deny_without_persisted_lists() -> io::Result<()> {
        let events = Listeners {
            verify: Arc::new(|_, enabled, allowed, op, configured| {
                assert_eq!(
                    (enabled, allowed, op, configured),
                    (false, true, false, UNLISTED)
                );
                Ok(Some(LoginMessage::Text("Closed".into())))
            }),
            ..listeners()
        };
        let profile = AuthenticatedProfile {
            id: [1; 16],
            name: "Guest".into(),
            properties: vec![],
        };
        let denial = Admission::login_denial(
            None,
            &profile,
            false,
            std::net::Ipv4Addr::LOCALHOST.into(),
            Some(&events),
            &mut WhitelistCheck::default(),
            &[],
        )?;
        assert_eq!(
            denial,
            Some(LoginDenial::text(LoginDenialKind::Whitelist, "Closed"))
        );
        Ok(())
    }

    #[test]
    fn whitelist_update_veto_precedes_command_and_plugin_persistence() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let admission = Arc::new(Admission::load(root.path(), true)?);
        let mut roster = Roster::default();
        roster.admission = Some(admission.clone());
        let access = Arc::new(AdmissionAccess {
            roster: roster.clone(),
            admission: admission.clone(),
        });
        let path = root.path().join("whitelist.json");
        let id = Profile::offline("Guest")?.id;
        let allow = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let events = Listeners {
            update: Arc::new({
                let allow = allow.clone();
                let calls = calls.clone();
                let access = Arc::downgrade(&access);
                move |uuid, name, add| {
                    assert!(admission.writer.try_lock().is_ok());
                    assert!(admission.rules.try_write().is_ok());
                    assert_eq!(access.upgrade().unwrap().is_whitelisted(uuid), !add);
                    assert_eq!((uuid, name), (id, "Guest"));
                    calls.lock().unwrap().push(add);
                    Ok(allow.load(Ordering::Relaxed))
                }
            }),
            ..listeners()
        };
        assert!(roster.extra_events.set(events).is_ok());
        assert_eq!(
            roster.edit_whitelist(&["add", "Guest"])?,
            "Added Guest to the whitelist"
        );
        access.set_whitelisted(id, "Guest", true)?;
        assert!(!access.is_whitelisted(id) && !path.exists());
        allow.store(true, Ordering::Relaxed);
        roster.edit_whitelist(&["add", "Guest"])?;
        let original = std::fs::read(&path)?;
        allow.store(false, Ordering::Relaxed);
        access.set_whitelisted(id, "", false)?;
        assert_eq!(
            roster.edit_whitelist(&["remove", "guest"])?,
            "Removed guest from the whitelist"
        );
        assert!(access.is_whitelisted(id));
        assert_eq!(std::fs::read(&path)?, original);
        allow.store(true, Ordering::Relaxed);
        access.set_whitelisted(id, "Guest", false)?;
        assert!(!access.is_whitelisted(id));
        assert!(Whitelist::load(root.path())?.members.is_empty());
        assert_eq!(
            *calls.lock().unwrap(),
            [true, true, true, false, false, false]
        );
        Ok(())
    }

    #[test]
    fn whitelist_update_merges_reentrant_edits_before_saving() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let admission = Arc::new(Admission::load(root.path(), true)?);
        let mut roster = Roster::default();
        roster.admission = Some(admission.clone());
        let access = Arc::new(AdmissionAccess {
            roster: roster.clone(),
            admission,
        });
        let nested = Arc::downgrade(&access);
        let events = Listeners {
            update: Arc::new(move |_, name, _| {
                if name == "Guest" {
                    nested
                        .upgrade()
                        .unwrap()
                        .set_whitelisted([2; 16], "Other", true)?;
                }
                Ok(true)
            }),
            ..listeners()
        };
        assert!(roster.extra_events.set(events).is_ok());
        roster.edit_whitelist(&["add", "Guest"])?;
        assert_eq!(access.whitelisted_entries().len(), 2);
        assert_eq!(Whitelist::load(root.path())?.members.len(), 2);
        Ok(())
    }

    #[test]
    fn login_denials_preserve_rule_priority_and_kind() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let profile = Profile::offline("AdmissionProbe")?;
        let uuid = super::super::operators::format_uuid(profile.id);
        std::fs::write(
            root.path().join("banned-players.json"),
            serde_json::to_vec(&serde_json::json!([{
                "uuid": uuid, "name": profile.name, "reason": "profile reason"
            }]))?,
        )?;
        std::fs::write(
            root.path().join("banned-ips.json"),
            br#"[{"ip":"127.0.0.1","reason":"IP reason"}]"#,
        )?;
        let admission = Admission::load(root.path(), true)?;
        let address = std::net::Ipv4Addr::LOCALHOST.into();
        let check = |id, operator, ip, waived: &[LoginDenial]| {
            let profile = AuthenticatedProfile {
                id,
                name: profile.name.clone(),
                properties: vec![],
            };
            Admission::login_denial(
                Some(&admission),
                &profile,
                operator,
                ip,
                None,
                &mut WhitelistCheck::default(),
                waived,
            )
            .unwrap()
        };
        let classify = |uuid, operator, kind, text: &str| {
            let denial = check(uuid, operator, address, &[]).unwrap();
            assert_eq!(denial.kind, kind);
            let LoginMessage::Text(message) = denial.message else {
                panic!("native denial should contain text");
            };
            assert!(message.contains(text), "{message}");
        };
        classify(profile.id, false, LoginDenialKind::Ban, "profile reason");
        classify([0; 16], false, LoginDenialKind::Whitelist, UNLISTED);
        classify([0; 16], true, LoginDenialKind::Ip, "IP reason");
        let ban = check(profile.id, false, address, &[]).unwrap();
        let whitelist = check(profile.id, false, address, &[ban.clone()]).unwrap();
        assert_eq!(whitelist.kind, LoginDenialKind::Whitelist);
        let ip = check(profile.id, false, address, &[ban, whitelist]).unwrap();
        assert_eq!(ip.kind, LoginDenialKind::Ip);
        assert_eq!(
            check([0; 16], true, std::net::Ipv6Addr::LOCALHOST.into(), &[]),
            None
        );
        Ok(())
    }

    #[test]
    fn ban_dates_validate_the_calendar_and_preserve_offsets() {
        let local = expiry("2000-02-29 12:34:56 +1400").unwrap();
        let utc = local.duration_since(UNIX_EPOCH).unwrap();
        assert_eq!(format_date(utc.as_secs()), "2000-02-28 22:34:56 +0000");
        assert_eq!(
            expiry("1969-12-31 23:59:59 +0000"),
            UNIX_EPOCH.checked_sub(Duration::from_secs(1))
        );
        for invalid in [
            "1900-02-29 12:00:00 +0000",
            "2000-04-31 12:00:00 +0000",
            "2000-02-29 12:00:60 +0000",
            "2000-02-29 12:00:00 +2400",
        ] {
            assert_eq!(expiry(invalid), None, "{invalid}");
        }
    }
}
