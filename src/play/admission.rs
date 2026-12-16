//! Dedicated-server UUID lists. Logins check expiry against one complete
//! snapshot without waiting for file I/O during a console reload.
use super::PlayerSnapshot;
use super::operators::parse_uuid;
use super::{LocalServer, roster::Roster};
use crate::civil_time::days_from_civil;
use crate::level::{check_directory, open_regular};
use crate::protocol::{Profile, invalid};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod bans;
mod ips;
pub(super) use bans::format_date;
mod whitelist;
use bans::Bans;
use whitelist::Whitelist;

type Uuid = [u8; 16];
const BANNED: &str = "You are banned from this server";
const UNLISTED: &str = "You are not whitelisted on this server!";

pub struct Admission {
    root: PathBuf,
    whitelist_enabled: AtomicBool,
    enforce_whitelist: bool,
    rules: RwLock<Rules>,
    writer: Mutex<()>,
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
        if access.enforce_whitelist && access.whitelist_enabled.load(Ordering::Acquire) {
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

    fn online_identity(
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

    fn offline_identity(&self, name: &str) -> io::Result<Uuid> {
        if self.verified {
            return Err(invalid("specify the UUID of a player who is not online"));
        }
        Ok(Profile::offline(name)?.id)
    }
}

impl Admission {
    pub fn load(root: &Path, whitelist: bool) -> io::Result<Self> {
        let root = std::path::absolute(root)?;
        Ok(Self {
            rules: RwLock::new(Rules::load(&root)?),
            root,
            whitelist_enabled: AtomicBool::new(whitelist),
            enforce_whitelist: false,
            writer: Mutex::new(()),
        })
    }

    pub(super) fn with_enforcement(mut self, enabled: bool) -> Self {
        self.enforce_whitelist = enabled;
        self
    }

    pub(super) fn login_denial(
        &self,
        uuid: Uuid,
        operator: bool,
        address: std::net::IpAddr,
    ) -> Option<String> {
        let rules = self.rules.read().unwrap();
        if let Some(reason) = rules.bans.denial(uuid) {
            return Some(reason);
        }
        if self.whitelist_enabled.load(Ordering::Acquire)
            && !operator
            && !rules.whitelist.members.contains_key(&uuid)
        {
            return Some(UNLISTED.into());
        }
        rules.ips.denial(address)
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

// BanListEntry writes yyyy-MM-dd HH:mm:ss Z. Missing or unparseable dates
// (including "forever") denote a permanent ban.
pub(super) fn expiry(text: &str) -> Option<SystemTime> {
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
    UNIX_EPOCH.checked_add(Duration::from_secs(seconds.max(0) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ban_dates_validate_the_calendar_and_preserve_offsets() {
        let local = expiry("2000-02-29 12:34:56 +1400").unwrap();
        let utc = local.duration_since(UNIX_EPOCH).unwrap();
        assert_eq!(format_date(utc.as_secs()), "2000-02-28 22:34:56 +0000");
        assert_eq!(expiry("1969-12-31 23:59:59 +0000"), Some(UNIX_EPOCH));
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
