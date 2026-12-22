//! Login forwarding for Velocity and BungeeCord.

use super::online::{AuthenticatedProfile, ProfileProperty};
use super::{Connection, Packet, invalid, put_string, put_varint, read_string, varint};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::Sha256;
use std::fs;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::Path;
use subtle::ConstantTimeEq;

pub const VELOCITY_CHANNEL: &str = "velocity:player_info";
pub const MODERN_LAZY_SESSION: u8 = 4;
const QUERY_ID: u32 = 0x04;
const ANSWER_ID: u32 = 0x02;
const MAX_ANSWER_PAYLOAD: usize = 1 << 20;
const MAX_FORWARDING_STRING: usize = i16::MAX as usize;
const VERIFY_DETAILS: &str = "Unable to verify player details";
const VELOCITY_REQUIRED: &str = "This server requires you to connect with Velocity.";
const BUNGEE_REQUIRED: &str =
    "If you wish to use IP forwarding, please enable it in your BungeeCord config as well!";
const VELOCITY_SECRET_ENV: &str = "PAPER_VELOCITY_SECRET";
const VELOCITY_SECRET_REQUIRED: &str = "Velocity forwarding is enabled but no secret is configured (proxies.velocity.secret or PAPER_VELOCITY_SECRET)";
const BUNGEEGUARD_TOKEN: &str = "bungeeguard-token";

fn missing_velocity_secret() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, VELOCITY_SECRET_REQUIRED)
}

#[derive(Clone, PartialEq, Eq)]
pub enum ProxyForwarding {
    None,
    Velocity {
        secret: String,
        online_mode: bool,
    },
    /// Legacy forwarding trusts the peer. Restrict this listener to the proxy.
    BungeeCord,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardedLogin {
    pub address: IpAddr,
    pub profile: AuthenticatedProfile,
    pub hostname: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PaperGlobal {
    proxies: PaperProxies,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PaperProxies {
    #[serde(rename = "bungee-cord")]
    bungee_cord: PaperBungeeCord,
    velocity: PaperVelocity,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct PaperBungeeCord {
    online_mode: bool,
}

impl Default for PaperBungeeCord {
    fn default() -> Self {
        Self { online_mode: true }
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct PaperVelocity {
    enabled: bool,
    online_mode: bool,
    secret: String,
}

impl Default for PaperVelocity {
    fn default() -> Self {
        Self {
            enabled: false,
            online_mode: true,
            secret: String::new(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SpigotConfig {
    settings: SpigotSettings,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SpigotSettings {
    bungeecord: bool,
}

fn read_yaml<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read_to_string(path) {
        Ok(contents) => serde_saphyr::from_str::<Option<T>>(&contents)
            .map(Option::unwrap_or_default)
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Invalid forwarding configuration in {}: {error}",
                        path.display()
                    ),
                )
            }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

impl ProxyForwarding {
    /// Load proxy settings without rewriting either configuration file.
    /// Enabled Velocity forwarding takes precedence over legacy forwarding.
    pub fn load(server_root: &Path) -> io::Result<Self> {
        let environment_secret = std::env::var(VELOCITY_SECRET_ENV).ok();
        Self::load_with_secret(server_root, environment_secret)
    }

    fn load_with_secret(
        server_root: &Path,
        environment_secret: Option<String>,
    ) -> io::Result<Self> {
        let paper: PaperGlobal = read_yaml(&server_root.join("config/paper-global.yml"))?;
        let velocity = paper.proxies.velocity;
        if velocity.enabled {
            let secret = environment_secret
                .filter(|secret| !secret.is_empty())
                .unwrap_or(velocity.secret);
            if secret.is_empty() {
                return Err(missing_velocity_secret());
            }
            return Ok(Self::Velocity {
                secret,
                online_mode: velocity.online_mode,
            });
        }

        let spigot: SpigotConfig = read_yaml(&server_root.join("spigot.yml"))?;
        Ok(if spigot.settings.bungeecord {
            Self::BungeeCord
        } else {
            Self::None
        })
    }

    pub(crate) fn online_mode(&self, server_root: &Path) -> io::Result<bool> {
        if matches!(
            self,
            Self::Velocity {
                online_mode: true,
                ..
            }
        ) {
            return Ok(true);
        }
        let legacy_enabled = matches!(self, Self::BungeeCord)
            || read_yaml::<SpigotConfig>(&server_root.join("spigot.yml"))?
                .settings
                .bungeecord;
        Ok(legacy_enabled
            && read_yaml::<PaperGlobal>(&server_root.join("config/paper-global.yml"))?
                .proxies
                .bungee_cord
                .online_mode)
    }

    /// Resolve forwarding after Login Hello and before compression or Login Success.
    /// Pass the original handshake hostname and the name from Login Hello.
    /// The caller must close the connection on error.
    pub fn forward_login(
        &self,
        connection: &mut Connection<impl Read + Write>,
        server_address: &str,
        login_name: &str,
    ) -> io::Result<Option<ForwardedLogin>> {
        let result = match self {
            Self::None => return Ok(None),
            Self::Velocity { secret, .. } if secret.is_empty() => Err(missing_velocity_secret()),
            Self::Velocity { secret, .. } => {
                let mut id = [0; 4];
                getrandom::fill(&mut id).map_err(io::Error::other)?;
                let query =
                    VelocityQuery::new(u32::from_be_bytes(id) & 0x7fff_ffff, MODERN_LAZY_SESSION)?;
                let packet = query.packet();
                connection.send(packet.id, &packet.payload)?;
                connection
                    .receive()
                    .map_err(|error| match error.kind() {
                        io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock => invalid(VELOCITY_REQUIRED),
                        _ => invalid(VERIFY_DETAILS),
                    })
                    .and_then(|answer| query.read_answer(&answer, secret, server_address))
            }
            Self::BungeeCord => parse_bungeecord(server_address, login_name),
        };
        if let Err(error) = &result {
            let message = error.to_string();
            let mut body = Vec::new();
            put_string(
                &mut body,
                &serde_json::json!({ "text": message }).to_string(),
            );
            connection.send(0, &body)?;
        }
        result.map(Some)
    }
}

/// A login query correlated with the transaction ID returned by the proxy.
pub struct VelocityQuery {
    transaction_id: u32,
    max_version: u8,
}

impl VelocityQuery {
    pub fn new(transaction_id: u32, max_version: u8) -> io::Result<Self> {
        if !(1..=MODERN_LAZY_SESSION).contains(&max_version) {
            return Err(invalid("invalid Velocity forwarding query version"));
        }
        Ok(Self {
            transaction_id,
            max_version,
        })
    }

    pub fn packet(&self) -> Packet {
        let mut payload = Vec::new();
        put_varint(&mut payload, self.transaction_id as usize);
        put_string(&mut payload, VELOCITY_CHANNEL);
        payload.push(self.max_version);
        Packet {
            id: QUERY_ID,
            payload,
        }
    }

    /// The hostname comes from the handshake. Velocity forwards the address and profile.
    pub fn read_answer(
        &self,
        packet: &Packet,
        secret: &str,
        hostname: &str,
    ) -> io::Result<ForwardedLogin> {
        let mut payload = packet.payload.as_slice();
        if packet.id != ANSWER_ID
            || varint(&mut payload, 5).map_err(|_| invalid(VERIFY_DETAILS))? != self.transaction_id
        {
            return Err(invalid(VERIFY_DETAILS));
        }
        if !read_bool(&mut payload).map_err(|_| invalid(VERIFY_DETAILS))? {
            return Err(invalid(VELOCITY_REQUIRED));
        }
        if secret.is_empty() || payload.len() > MAX_ANSWER_PAYLOAD {
            return Err(invalid(VERIFY_DETAILS));
        }
        let (signature, mut data) = payload
            .split_at_checked(32)
            .ok_or_else(|| invalid(VERIFY_DETAILS))?;
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
            .map_err(|_| invalid(VERIFY_DETAILS))?;
        mac.update(data);
        let expected: [u8; 32] = mac.finalize().into_bytes().into();
        if !bool::from(signature.ct_eq(&expected)) {
            return Err(invalid(VERIFY_DETAILS));
        }

        let version = varint(&mut data, 5).map_err(|_| invalid(VERIFY_DETAILS))? as i32;
        if !(1..=i32::from(self.max_version)).contains(&version) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unsupported forwarding version {version}, wanted upto {}",
                    self.max_version
                ),
            ));
        }

        // Paper consumes the common profile fields and leaves the HMAC-covered
        // suffix (legacy profile keys or lazy-session data) unused.
        read_velocity_profile(data, hostname).map_err(|_| invalid(VERIFY_DETAILS))
    }
}

fn read_velocity_profile(mut data: &[u8], hostname: &str) -> io::Result<ForwardedLogin> {
    let address = parse_ip(read_string(&mut data, MAX_FORWARDING_STRING)?)
        .ok_or_else(|| invalid(VERIFY_DETAILS))?;
    let mut id = [0; 16];
    data.read_exact(&mut id)?;
    let name = read_string(&mut data, 16)?;
    if name.is_empty() {
        return Err(invalid(VERIFY_DETAILS));
    }
    let count = varint(&mut data, 5)? as usize;
    // Two string lengths and one signature flag are required for every property.
    if count > data.len() / 3 {
        return Err(invalid(VERIFY_DETAILS));
    }
    let mut properties = Vec::new();
    for _ in 0..count {
        let name = read_string(&mut data, MAX_FORWARDING_STRING)?.to_owned();
        let value = read_string(&mut data, MAX_FORWARDING_STRING)?.to_owned();
        let signature = if read_bool(&mut data)? {
            Some(read_string(&mut data, MAX_FORWARDING_STRING)?.to_owned())
        } else {
            None
        };
        properties.push(ProfileProperty {
            name,
            value,
            signature,
        });
    }
    Ok(ForwardedLogin {
        address,
        profile: AuthenticatedProfile {
            name: name.to_owned(),
            id,
            properties,
        },
        hostname: hostname.to_owned(),
    })
}

fn read_bool(data: &mut &[u8]) -> io::Result<bool> {
    let mut byte = [0];
    data.read_exact(&mut byte)?;
    Ok(byte[0] != 0)
}

fn parse_ip(value: &str) -> Option<IpAddr> {
    if let Some((address, scope)) = value.split_once('%') {
        if scope.is_empty() || scope.contains('%') {
            return None;
        }
        return address.parse().ok().map(IpAddr::V6);
    }
    value.parse().ok()
}

/// The legacy handshake has no signature. Use this only for a trusted proxy.
/// BungeeCord supplies the name separately in Login Hello.
pub fn parse_bungeecord(server_address: &str, login_name: &str) -> io::Result<ForwardedLogin> {
    let mut parts = server_address.split('\0');
    let (Some(hostname), Some(address), Some(uuid)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid(BUNGEE_REQUIRED));
    };
    let properties = parts.next();
    if parts.next().is_some()
        || hostname.is_empty()
        || !(1..=16).contains(&login_name.encode_utf16().count())
    {
        return Err(invalid(BUNGEE_REQUIRED));
    }
    let address = parse_ip(address).ok_or_else(|| invalid(BUNGEE_REQUIRED))?;
    let id = parse_undashed_uuid(uuid).ok_or_else(|| invalid(BUNGEE_REQUIRED))?;
    let mut properties: Vec<ProfileProperty> = match properties {
        Some(json) => serde_json::from_str(json).map_err(|_| invalid(BUNGEE_REQUIRED))?,
        None => Vec::new(),
    };
    // Guard tokens belong to the forwarding handshake, never the player profile.
    properties.retain(|property| property.name != BUNGEEGUARD_TOKEN);
    Ok(ForwardedLogin {
        address,
        profile: AuthenticatedProfile {
            name: login_name.to_owned(),
            id,
            properties,
        },
        hostname: hostname.to_owned(),
    })
}

fn parse_undashed_uuid(uuid: &str) -> Option<[u8; 16]> {
    if uuid.len() != 32 || !uuid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(uuid, 16).ok().map(u128::to_be_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::process::Command;

    const HOST: &str = "play.example.com";
    const NAME: &str = "ProxyPlayer";
    const UUID: &str = "00112233445566778899AABBCCDDEEFF";
    const ID: [u8; 16] = 0x00112233445566778899aabbccddeeff_u128.to_be_bytes();
    const SECRET: &str = "test forwarding secret";
    const TRANSACTION_ID: u32 = 300;

    fn query() -> VelocityQuery {
        VelocityQuery::new(TRANSACTION_ID, MODERN_LAZY_SESSION).unwrap()
    }

    fn textures() -> ProfileProperty {
        ProfileProperty {
            name: "textures".into(),
            value: "dGV4dHVyZQ==".into(),
            signature: Some("c2lnbmF0dXJl".into()),
        }
    }

    fn velocity_data(version: u8, address: &str, name: &str) -> Vec<u8> {
        let mut data = vec![version];
        put_string(&mut data, address);
        data.extend_from_slice(&ID);
        put_string(&mut data, name);
        data.push(1); // one property
        let property = textures();
        put_string(&mut data, &property.name);
        put_string(&mut data, &property.value);
        data.push(1);
        put_string(&mut data, &property.signature.unwrap());
        data
    }

    fn answer(understood: bool, body: &[u8]) -> Packet {
        let mut payload = Vec::new();
        put_varint(&mut payload, TRANSACTION_ID as usize);
        payload.push(u8::from(understood));
        payload.extend_from_slice(body);
        Packet {
            id: ANSWER_ID,
            payload,
        }
    }

    fn signed_answer(data: &[u8]) -> Packet {
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(data);
        let mut body = mac.finalize().into_bytes().to_vec();
        body.extend_from_slice(data);
        answer(true, &body)
    }

    fn check_velocity_error(packet: &Packet, reason: &str) {
        assert_eq!(
            query()
                .read_answer(packet, SECRET, HOST)
                .unwrap_err()
                .to_string(),
            reason
        );
    }

    #[test]
    fn velocity_query_wire_format() {
        let packet = query().packet();
        assert_eq!(packet.id, 0x04);
        assert_eq!(&packet.payload[..3], &[0xac, 0x02, 20]);
        assert_eq!(&packet.payload[3..23], b"velocity:player_info");
        assert_eq!(&packet.payload[23..], &[4]);
        assert!(VelocityQuery::new(0, 0).is_err());
        assert!(VelocityQuery::new(0, 5).is_err());

        for version in 1..=4 {
            let packet = VelocityQuery::new(u32::MAX, version).unwrap().packet();
            assert_eq!(&packet.payload[..5], &[0xff, 0xff, 0xff, 0xff, 0x0f]);
            assert_eq!(packet.payload.last(), Some(&version));
        }
    }

    #[test]
    fn velocity_v1_and_v4_signed_profiles() {
        for (version, forwarded_ip, ip) in [
            (1, "192.0.2.10", "192.0.2.10"),
            (4, "2001:db8::10%eth0", "2001:db8::10"),
        ] {
            let packet = signed_answer(&velocity_data(version, forwarded_ip, NAME));
            let login = query().read_answer(&packet, SECRET, HOST).unwrap();
            assert_eq!(login.address, ip.parse::<IpAddr>().unwrap());
            assert_eq!(login.hostname, HOST);
            assert_eq!(
                login.profile,
                AuthenticatedProfile {
                    name: NAME.into(),
                    id: ID,
                    properties: vec![textures()],
                }
            );
        }
    }

    #[test]
    fn velocity_authenticates_ignored_version_suffixes() {
        for version in 2..=4 {
            let mut data = velocity_data(version, "192.0.2.10", NAME);
            let mut suffix = 123_i64.to_be_bytes().to_vec();
            suffix.extend_from_slice(&[2, 0x30, 0, 1, 0xa0]); // key and signature arrays
            if version == 3 {
                suffix.push(1);
                suffix.extend_from_slice(&ID);
            }
            data.extend_from_slice(&suffix);
            let mut packet = signed_answer(&data);
            let login = query().read_answer(&packet, SECRET, HOST).unwrap();
            assert_eq!(login.profile.properties, vec![textures()]);
            *packet.payload.last_mut().unwrap() ^= 1;
            check_velocity_error(&packet, VERIFY_DETAILS);
        }
    }

    #[test]
    fn velocity_rejects_tampering_and_wrong_secrets() {
        let mut packet = signed_answer(&velocity_data(1, "192.0.2.10", NAME));
        assert!(query().read_answer(&packet, "wrong secret", HOST).is_err());
        assert!(query().read_answer(&packet, "", HOST).is_err());
        packet.payload[3] ^= 1; // first signature byte
        check_velocity_error(&packet, VERIFY_DETAILS);
    }

    #[test]
    fn velocity_rejects_truncated_payloads() {
        check_velocity_error(&answer(true, &[0; 31]), VERIFY_DETAILS);
        let data = velocity_data(4, "192.0.2.10", NAME);
        for end in 0..data.len() {
            check_velocity_error(&signed_answer(&data[..end]), VERIFY_DETAILS);
        }
    }

    #[test]
    fn velocity_rejects_unsupported_versions_and_transaction_mismatches() {
        for version in [0, 5] {
            let packet = signed_answer(&velocity_data(version, "192.0.2.10", NAME));
            check_velocity_error(
                &packet,
                &format!("Unsupported forwarding version {version}, wanted upto 4"),
            );
        }
        let mut packet = signed_answer(&velocity_data(4, "192.0.2.10", NAME));
        let v1_query = VelocityQuery::new(TRANSACTION_ID, 1).unwrap();
        assert!(v1_query.read_answer(&packet, SECRET, HOST).is_err());
        packet.payload[0] ^= 1;
        check_velocity_error(&packet, VERIFY_DETAILS);
        packet.id = QUERY_ID;
        check_velocity_error(&packet, VERIFY_DETAILS);
    }

    #[test]
    fn velocity_rejects_declined_query_and_invalid_profile_fields() {
        check_velocity_error(&answer(false, &[]), VELOCITY_REQUIRED);
        for (address, name) in [
            ("proxy.example.com", NAME),
            ("192.0.2.10%eth0", NAME),
            ("192.0.2.10", ""),
            ("192.0.2.10", "seventeenlettersx"),
        ] {
            let packet = signed_answer(&velocity_data(1, address, name));
            check_velocity_error(&packet, VERIFY_DETAILS);
        }
    }

    #[test]
    fn bungeecord_accepts_three_and_four_parts() {
        let three = format!("{HOST}\x00192.0.2.10\x00{UUID}");
        let login = parse_bungeecord(&three, NAME).unwrap();
        assert_eq!(login.hostname, HOST);
        assert_eq!(login.address, "192.0.2.10".parse::<IpAddr>().unwrap());
        assert_eq!(login.profile.name, NAME);
        assert_eq!(login.profile.id, ID);
        assert!(login.profile.properties.is_empty());

        let json = r#"[{"name":"textures","value":"dGV4dHVyZQ==","signature":"c2lnbmF0dXJl"},
                       {"name":"extra","value":"unsigned"}]"#;
        let four = format!("{HOST}\x002001:db8::10\x00{UUID}\x00{json}");
        let login = parse_bungeecord(&four, NAME).unwrap();
        assert_eq!(login.address, "2001:db8::10".parse::<IpAddr>().unwrap());
        assert_eq!(
            login.profile.properties,
            vec![
                textures(),
                ProfileProperty {
                    name: "extra".into(),
                    value: "unsigned".into(),
                    signature: None,
                },
            ]
        );
    }

    #[test]
    fn bungeecord_strips_all_guard_tokens_from_forwarded_profiles() {
        let json = r#"[{"name":"bungeeguard-token","value":"first"},
                       {"name":"textures","value":"dGV4dHVyZQ==","signature":"c2lnbmF0dXJl"},
                       {"name":"bungeeguard-token","value":"second","signature":"signed"}]"#;
        let address = format!("{HOST}\x00192.0.2.10\x00{UUID}\x00{json}");
        let mut connection = Connection::new(Cursor::new(Vec::new()));
        let forwarded = ProxyForwarding::BungeeCord
            .forward_login(&mut connection, &address, NAME)
            .unwrap()
            .unwrap();
        assert_eq!(forwarded.profile.properties, vec![textures()]);
    }

    #[test]
    fn bungeecord_rejects_malformed_handshakes() {
        for address in [
            HOST.to_owned(),
            format!("{HOST}\x00192.0.2.10"),
            format!("{HOST}\x00192.0.2.10\x00invalid-uuid"),
            format!("{HOST}\x00192.0.2.10\x00+0112233445566778899AABBCCDDEEFF"),
            format!("{HOST}\x00invalid-ip\x00{UUID}"),
            format!("{HOST}\x00192.0.2.10\x00{UUID}\x00{{}}"),
            format!("{HOST}\x00192.0.2.10\x00{UUID}\x00[]\x00extra"),
        ] {
            assert_eq!(
                parse_bungeecord(&address, NAME).unwrap_err().to_string(),
                BUNGEE_REQUIRED
            );
        }
    }

    #[test]
    fn bungeecord_rejection_sends_login_disconnect() {
        let mut connection = Connection::new(Cursor::new(Vec::new()));
        assert!(
            ProxyForwarding::BungeeCord
                .forward_login(&mut connection, HOST, NAME)
                .is_err()
        );
        let mut stream = connection.into_inner();
        stream.set_position(0);
        let packet = Connection::new(stream).receive().unwrap();
        assert_eq!(packet.id, 0);
        let reason = read_string(&mut packet.payload.as_slice(), 32767).unwrap();
        let message: serde_json::Value = serde_json::from_str(reason).unwrap();
        assert_eq!(message, serde_json::json!({ "text": BUNGEE_REQUIRED }));
    }

    fn write_paper_config(root: &Path, yaml: &str) {
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(root.join("config/paper-global.yml"), yaml).unwrap();
    }

    #[test]
    fn loads_paper_and_spigot_forwarding_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(ProxyForwarding::load_with_secret(root, None).unwrap() == ProxyForwarding::None);
        write_paper_config(root, "proxies: { velocity: { enabled: false } }\n");
        fs::write(root.join("spigot.yml"), "settings: { bungeecord: true }\n").unwrap();
        assert!(
            ProxyForwarding::load_with_secret(root, Some("ignored".into())).unwrap()
                == ProxyForwarding::BungeeCord
        );

        write_paper_config(
            root,
            "proxies:\n  velocity:\n    enabled: true\n    online-mode: false\n    secret: 'file # secret'\n",
        );
        assert!(
            ProxyForwarding::load_with_secret(root, Some(String::new())).unwrap()
                == ProxyForwarding::Velocity {
                    secret: "file # secret".into(),
                    online_mode: false,
                }
        );
    }

    #[test]
    fn enabled_velocity_requires_a_secret_even_with_legacy_forwarding_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_paper_config(
            root,
            "proxies: { velocity: { enabled: true, secret: '' } }\n",
        );
        let spigot = root.join("spigot.yml");
        fs::write(&spigot, "settings: { bungeecord: true }\n").unwrap();
        for legacy in [true, false] {
            if !legacy {
                fs::remove_file(&spigot).unwrap();
            }
            for environment_secret in [None, Some(String::new())] {
                let error = ProxyForwarding::load_with_secret(root, environment_secret)
                    .err()
                    .unwrap();
                assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
                assert_eq!(error.to_string(), VELOCITY_SECRET_REQUIRED);
            }
        }
        let mut connection = Connection::new(Cursor::new(Vec::new()));
        let error = ProxyForwarding::Velocity {
            secret: String::new(),
            online_mode: true,
        }
        .forward_login(&mut connection, HOST, NAME)
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        let mut stream = connection.into_inner();
        stream.set_position(0);
        assert_eq!(Connection::new(stream).receive().unwrap().id, 0);
    }

    #[test]
    fn loads_paper_velocity_secret_from_environment() {
        // Set the variable only in a child process to avoid mutating the test runner's environment.
        const CHILD: &str = "RUSTOLIA_VELOCITY_SECRET_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let dir = tempfile::tempdir().unwrap();
            write_paper_config(
                dir.path(),
                "proxies: { velocity: { enabled: true, secret: file-secret } }\n",
            );
            assert!(
                ProxyForwarding::load(dir.path()).unwrap()
                    == ProxyForwarding::Velocity {
                        secret: SECRET.into(),
                        online_mode: true,
                    }
            );
            return;
        }

        let (_, module) = module_path!().split_once("::").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!(
                "{module}::loads_paper_velocity_secret_from_environment"
            ))
            .env(CHILD, "1")
            .env(VELOCITY_SECRET_ENV, SECRET)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn effective_proxy_online_mode_uses_enabled_velocity_or_bungee_setting() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let properties = crate::properties::ServerProperties::from_bytes(b"online-mode=false\n")?;
        let config = crate::config::CanvasConfig::default();
        for (legacy_enabled, bungee_online, velocity_enabled, velocity_online, expected) in [
            (false, true, false, true, false),
            (true, true, false, false, true),
            (true, false, false, false, false),
            (false, false, true, true, true),
            (true, false, true, false, false),
            (true, true, true, false, true),
        ] {
            std::fs::write(
                root.join("spigot.yml"),
                format!("settings: {{ bungeecord: {legacy_enabled} }}\n"),
            )?;
            write_paper_config(
                root,
                &format!(
                    "proxies:\n  bungee-cord: {{ online-mode: {bungee_online} }}\n  velocity: {{ enabled: {velocity_enabled}, online-mode: {velocity_online}, secret: fixture }}\n"
                ),
            );
            let settings = crate::play::PlaySettings::from_config_at(&properties, &config, root)?;
            assert_eq!(settings.effective_online_mode, expected);
            assert!(settings.verifier.is_none());
            assert!(settings.profile_key_verifier.is_some());
        }
        Ok(())
    }

    #[test]
    fn loads_full_paper_global_yaml_and_populates_play_settings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_paper_config(
            root,
            r#"_version: 31
chunk-loading-advanced:
  auto-config-send-distance: true
messages:
  kick:
    connection-throttle: Connection throttled! Please wait before reconnecting.
proxies:
  bungee-cord:
    online-mode: true
  proxy-protocol: false
  velocity:
    enabled: true
    online-mode: true
    secret: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
spam-limiter:
  incoming-packet-threshold: 300
"#,
        );
        let properties =
            crate::properties::ServerProperties::from_bytes(b"online-mode=false\n").unwrap();
        let settings = crate::play::PlaySettings::from_config_at(
            &properties,
            &crate::config::CanvasConfig::default(),
            root,
        )
        .unwrap();
        assert!(
            settings.proxy_forwarding
                == ProxyForwarding::Velocity {
                    secret: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                        .into(),
                    online_mode: true,
                }
        );
    }

    #[test]
    fn forward_login_sends_non_negative_java_transaction_id() {
        struct Capture {
            written: Vec<u8>,
        }
        impl Read for Capture {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Ok(0)
            }
        }
        impl Write for Capture {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.written.extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let forwarding = ProxyForwarding::Velocity {
            secret: SECRET.into(),
            online_mode: true,
        };
        for _ in 0..32 {
            let mut conn = Connection::new(Capture {
                written: Vec::new(),
            });
            assert!(forwarding.forward_login(&mut conn, HOST, NAME).is_err());
            let written = conn.into_inner().written;
            let mut reader = Connection::new(Cursor::new(written));
            let query = reader.receive().unwrap();
            assert_eq!(query.id, QUERY_ID);
            let mut body = query.payload.as_slice();
            let tx_id = varint(&mut body, 5).unwrap();
            assert!(
                tx_id <= i32::MAX as u32,
                "transaction id {tx_id} must fit positive Java int"
            );
            assert_eq!(read_string(&mut body, 256).unwrap(), VELOCITY_CHANNEL);
            assert_eq!(body, &[MODERN_LAZY_SESSION]);
        }
    }
}
