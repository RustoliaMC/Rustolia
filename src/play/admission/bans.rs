use super::*;
use crate::play::operators::format_uuid;
use serde_json::json;

const FILE: &str = "banned-players.json";
pub(super) const DEFAULT_REASON: &str = "Banned by an operator.";

#[derive(serde::Deserialize)]
struct Ban {
    #[serde(deserialize_with = "uuid")]
    uuid: Uuid,
    name: Option<String>,
    source: Option<String>,
    reason: Option<String>,
    #[serde(default, deserialize_with = "expires")]
    expires: Option<SystemTime>,
}

pub(super) fn expires<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<SystemTime>, D::Error> {
    let text: Option<String> = serde::Deserialize::deserialize(d)?;
    Ok(text.as_deref().and_then(expiry))
}

impl Ban {
    fn active(&self, now: SystemTime) -> bool {
        self.expires.is_none_or(|end| end > now)
    }
}

pub(super) struct Bans {
    members: HashMap<Uuid, Ban>,
    source: Option<Vec<u8>>,
}

impl Bans {
    pub(super) fn load(root: &Path) -> io::Result<Self> {
        Self::parse(read(root, FILE)?)
    }

    fn parse(source: Option<Vec<u8>>) -> io::Result<Self> {
        // CraftBukkit skips expired rows before resolving duplicate UUIDs.
        let now = SystemTime::now();
        let members = entries::<Ban>(source.as_deref(), FILE)?
            .into_iter()
            .filter(|ban| ban.active(now))
            .map(|ban| (ban.uuid, ban))
            .collect();
        Ok(Self { members, source })
    }

    pub(super) fn contains(&self, id: Uuid) -> bool {
        self.members
            .get(&id)
            .is_some_and(|ban| ban.active(SystemTime::now()))
    }

    fn named(&self, name: &str) -> io::Result<Uuid> {
        let now = SystemTime::now();
        let mut matches = self.members.values().filter(|ban| {
            ban.active(now)
                && ban
                    .name
                    .as_ref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
        });
        let ban = matches
            .next()
            .ok_or_else(|| invalid("player is not banned"))?;
        if matches.next().is_some() {
            return Err(invalid("ambiguous ban name, specify a UUID"));
        }
        Ok(ban.uuid)
    }

    pub(super) fn denial(&self, id: Uuid) -> Option<String> {
        let ban = self
            .members
            .get(&id)
            .filter(|b| b.active(SystemTime::now()))?;
        Some(denial(
            "You are banned from this server.",
            ban.reason.as_deref(),
            ban.expires,
        ))
    }
    fn rows(&self) -> Vec<(String, String, String)> {
        let now = SystemTime::now();
        self.members
            .values()
            .filter(|ban| ban.active(now))
            .map(|ban| {
                (
                    ban.name.clone().unwrap_or_else(|| format_uuid(ban.uuid)),
                    ban.source.as_deref().unwrap_or("(Unknown)").into(),
                    ban.reason.as_deref().unwrap_or(DEFAULT_REASON).into(),
                )
            })
            .collect()
    }
}

pub(super) fn denial(base: &str, reason: Option<&str>, expires: Option<SystemTime>) -> String {
    let mut result = format!("{}\nReason: {}", base, reason.unwrap_or(DEFAULT_REASON));
    if let Some(expiry) = expires.and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
        let date = format_date(expiry.as_secs());
        result.push_str(&format!(
            "\nYour ban will be removed on {} at {} UTC",
            &date[..10],
            &date[11..19]
        ));
    }
    result
}

impl Roster {
    pub(in crate::play) fn ban_list(
        &self,
        kind: &str,
    ) -> io::Result<Vec<(String, String, String)>> {
        let admission = self
            .admission
            .as_ref()
            .ok_or_else(|| invalid("Bans require a configured server"))?;
        let rules = admission.rules.read().unwrap();
        let mut rows = if kind == "ips" {
            vec![]
        } else {
            rules.bans.rows()
        };
        if kind != "players" {
            rows.extend(rules.ips.rows())
        }
        rows.sort_unstable();
        Ok(rows)
    }
}

impl LocalServer {
    pub fn ban_command(&self, args: &[&str]) -> io::Result<String> {
        self.roster.edit_bans("Server", args)
    }
}

impl Roster {
    pub(in crate::play) fn banned_names(&self) -> Vec<String> {
        let Some(access) = &self.admission else {
            return vec![];
        };
        let rules = access.rules.read().unwrap();
        let now = SystemTime::now();
        rules
            .bans
            .members
            .values()
            .filter(|ban| ban.active(now))
            .filter_map(|ban| ban.name.clone())
            .collect()
    }

    pub(in crate::play) fn edit_bans(&self, source: &str, args: &[&str]) -> io::Result<String> {
        let access = self
            .admission
            .as_ref()
            .ok_or_else(|| invalid("player bans require a configured server"))?;
        let _writer = access.writer.lock().unwrap();
        let current = access.rules.read().unwrap().bans.clone();
        let (id, name, reason) = match args {
            ["banlist"] | ["banlist", "players" | "ips"] => {
                let rows = self.ban_list(args.get(1).copied().unwrap_or(""))?;
                if rows.is_empty() {
                    return Ok("There are no bans".to_owned());
                }
                let mut out = format!("There are {} ban(s):", rows.len());
                for (label, source, reason) in rows {
                    out.push_str(&format!("\n{label} was banned by {source}: {reason}"));
                }
                return Ok(out);
            }
            ["ban", player, rest @ ..] => {
                let (explicit, reason) = match rest {
                    [id, tail @ ..] if id.len() == 36 && id.contains('-') => (
                        Some(parse_uuid(id).map_err(|_| invalid("invalid ban UUID"))?),
                        tail,
                    ),
                    _ => (None, rest),
                };
                let profile = self.administrative_profile(player, explicit)?;
                let (id, name) = (profile.id, profile.name);
                let reason = if reason.is_empty() {
                    DEFAULT_REASON.into()
                } else {
                    reason.join(" ")
                };
                (id, name, Some(reason))
            }
            ["pardon", player, rest @ ..] if rest.len() <= 1 => {
                let id = if rest.is_empty() && player.len() == 36 {
                    parse_uuid(player).map_err(|_| invalid("invalid ban UUID"))?
                } else {
                    let explicit = rest
                        .first()
                        .map(|s| parse_uuid(s))
                        .transpose()
                        .map_err(|_| invalid("invalid ban UUID"))?;
                    if let Some(online) = self.online_identity(player, explicit)? {
                        online.uuid
                    } else if let Some(profile) = self
                        .verified_cached_identity(player)
                        .filter(|profile| explicit.is_none_or(|id| id == profile.id))
                    {
                        profile.id
                    } else {
                        match explicit {
                            Some(id) => {
                                if current
                                    .members
                                    .get(&id)
                                    .and_then(|b| b.name.as_ref())
                                    .is_some_and(|n| !n.eq_ignore_ascii_case(player))
                                {
                                    return Err(invalid("UUID and name differ from the ban entry"));
                                }
                                id
                            }
                            None => current.named(player)?,
                        }
                    }
                };
                let name = current
                    .members
                    .get(&id)
                    .and_then(|b| b.name.clone())
                    .unwrap_or_else(|| format_uuid(id));
                (id, name, None)
            }
            _ => {
                return Err(invalid(
                    "ban <player> [uuid] [reason] | pardon <player> [uuid] | banlist [players]",
                ));
            }
        };
        if current.contains(id) == reason.is_some() {
            return Err(invalid(if reason.is_some() {
                "player is already banned"
            } else {
                "player is not banned"
            }));
        }
        let mut rows = entries::<Value>(current.source.as_deref(), FILE)?;
        let uuid = format_uuid(id);
        if let Some(reason) = &reason {
            rows.push(json!({
                "uuid": uuid, "name": name, "created": created()?, "source": source,
                "expires": "forever", "reason": reason
            }));
        } else {
            // Remove every matching entry so no earlier duplicate can resurface.
            rows.retain(|row| {
                !row["uuid"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&uuid))
            });
        }
        let next = replace(
            &access.root,
            FILE,
            current.source.as_deref(),
            &rows,
            Bans::parse,
        )?;
        access.rules.write().unwrap().bans = Arc::new(next);
        if reason.is_some() {
            self.kick_uuid(id, BANNED)?;
        }
        #[cfg(unix)]
        std::fs::File::open(&access.root)?.sync_all()?;
        Ok(match reason {
            Some(reason) => format!("Banned {name}: {reason}"),
            None => format!("Unbanned {name}"),
        })
    }
}

// Java's BanListEntry.DATE_FORMAT accepts an explicit UTC offset.
pub(super) fn created() -> io::Result<String> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    Ok(format_date(seconds))
}

pub(in crate::play) fn format_date(seconds: u64) -> String {
    format_signed_date(seconds as i64)
}

fn format_signed_date(seconds: i64) -> String {
    let (year, month, day) = crate::civil_time::civil_from_days(seconds.div_euclid(86_400));
    let seconds = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} +0000",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[derive(Clone, Copy)]
pub enum BanTarget<'a> {
    Player(Uuid),
    Ip(&'a str),
}

pub struct BanRecord {
    pub uuid: Option<Uuid>,
    pub target: String,
    pub created_ms: i64,
    pub expires_ms: Option<i64>,
    pub reason: Option<String>,
    pub source: String,
}

impl BanRecord {
    pub(super) fn from_row(
        row: &Value,
        target: String,
        uuid: Option<Uuid>,
        now: SystemTime,
    ) -> Option<Self> {
        let expires = row["expires"].as_str().and_then(expiry);
        if expires.is_some_and(|end| end <= now) {
            return None;
        }
        Some(Self {
            uuid,
            target,
            created_ms: row["created"]
                .as_str()
                .and_then(expiry)
                .map_or(0, epoch_millis),
            expires_ms: expires.map(epoch_millis),
            reason: row["reason"].as_str().map(str::to_owned),
            source: row["source"].as_str().unwrap_or("(Unknown)").into(),
        })
    }

    fn row(&self) -> io::Result<Value> {
        let mut row = json!({
            "created": format_millis(self.created_ms)?,
            "expires": self.expires_ms.map(format_millis).transpose()?.unwrap_or_else(|| "forever".into()),
            "source": self.source,
        });
        if let Some(reason) = &self.reason {
            row["reason"] = json!(reason);
        }
        if let Some(id) = self.uuid {
            row["uuid"] = json!(format_uuid(id));
            row["name"] = json!(self.target);
        } else {
            row["ip"] = json!(self.target);
        }
        Ok(row)
    }
}

fn epoch_millis(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_millis() as i64,
        Err(error) => -(error.duration().as_millis() as i64),
    }
}

fn format_millis(millis: i64) -> io::Result<String> {
    let mut text = format_signed_date(millis.div_euclid(1_000));
    if text.len() != 25 || text.starts_with("0000") || text.starts_with('-') {
        return Err(invalid("ban date is outside the supported calendar"));
    }
    let fraction = millis.rem_euclid(1_000);
    if fraction != 0 {
        use std::fmt::Write as _;
        write!(text, ".{fraction:03}").expect("writing to a String");
    }
    Ok(text)
}

pub(super) fn update_rows<T>(
    root: &Path,
    file: &str,
    source: Option<&[u8]>,
    row: Option<Value>,
    parse: fn(Option<Vec<u8>>) -> io::Result<T>,
    matches: impl Fn(&Value) -> bool,
) -> io::Result<T> {
    let mut rows = entries::<Value>(source, file)?;
    rows.retain(|row| !matches(row));
    rows.extend(row);
    replace(root, file, source, &rows, parse)
}

impl Bans {
    fn plugin_entries(&self) -> io::Result<Vec<BanRecord>> {
        let now = SystemTime::now();
        let mut records = HashMap::new();
        for row in entries::<Value>(self.source.as_deref(), FILE)? {
            if let Some(id) = row["uuid"].as_str().and_then(|s| parse_uuid(s).ok())
                && self.contains(id)
                && let Some(record) = BanRecord::from_row(
                    &row,
                    row["name"].as_str().unwrap_or_default().to_owned(),
                    Some(id),
                    now,
                )
            {
                records.insert(id, record);
            }
        }
        Ok(records.into_values().collect())
    }

    fn plugin_update(&self, root: &Path, id: Uuid, row: Option<Value>) -> io::Result<Self> {
        let id = format_uuid(id);
        update_rows(
            root,
            FILE,
            self.source.as_deref(),
            row,
            Self::parse,
            |entry| {
                entry["uuid"]
                    .as_str()
                    .is_some_and(|uuid| uuid.eq_ignore_ascii_case(&id))
            },
        )
    }
}

impl AdmissionAccess {
    pub fn is_banned(&self, target: BanTarget<'_>) -> bool {
        let rules = self.admission.rules.read().unwrap();
        match target {
            BanTarget::Player(id) => rules.bans.contains(id),
            BanTarget::Ip(ip) => rules.ips.plugin_has(ip),
        }
    }

    pub fn ban_entries(&self, ip: bool) -> io::Result<Vec<BanRecord>> {
        let (players, ips) = {
            let rules = self.admission.rules.read().unwrap();
            (rules.bans.clone(), rules.ips.clone())
        };
        if ip {
            ips.plugin_entries()
        } else {
            players.plugin_entries()
        }
    }

    pub fn add_ban(&self, ban: BanRecord) -> io::Result<()> {
        let target = ban
            .uuid
            .map_or(BanTarget::Ip(&ban.target), BanTarget::Player);
        self.update_ban(target, Some(ban.row()?))
    }

    pub fn pardon(&self, target: BanTarget<'_>) -> io::Result<()> {
        self.update_ban(target, None)
    }

    fn update_ban(&self, target: BanTarget<'_>, row: Option<Value>) -> io::Result<()> {
        let access = &self.admission;
        let _writer = access.writer.lock().unwrap();
        match target {
            BanTarget::Player(id) => {
                let current = access.rules.read().unwrap().bans.clone();
                let next = current.plugin_update(&access.root, id, row)?;
                access.rules.write().unwrap().bans = Arc::new(next);
            }
            BanTarget::Ip(ip) => {
                let current = access.rules.read().unwrap().ips.clone();
                let next = current.plugin_update(&access.root, ip, row)?;
                access.rules.write().unwrap().ips = Arc::new(next);
            }
        }
        sync_directory(&access.root)
    }
}
