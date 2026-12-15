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
                let online = self.online_identity(player, explicit)?;
                let (id, name) = match online {
                    Some(player) => (player.uuid, player.name),
                    None => (
                        match explicit {
                            Some(id) => id,
                            None => self.offline_identity(player)?,
                        },
                        (*player).to_owned(),
                    ),
                };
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
                    match (self.online_identity(player, explicit)?, explicit) {
                        (Some(online), _) => online.uuid,
                        (None, Some(id)) => {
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
                        (None, None) => current.named(player)?,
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
    let mut days = seconds / 86_400;
    let mut year = 1970;
    let february = loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let length = if leap { 366 } else { 365 };
        if days < length {
            break if leap { 29 } else { 28 };
        }
        days -= length;
        year += 1;
    };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!(
        "{year:04}-{month:02}-{:02} {:02}:{:02}:{:02} +0000",
        days + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}
