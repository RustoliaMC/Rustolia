use super::*;
use serde_json::json;
use std::net::IpAddr;

const FILE: &str = "banned-ips.json";

#[derive(serde::Deserialize)]
struct Entry {
    ip: Option<String>,
    source: Option<String>,
    reason: Option<String>,
    #[serde(default, deserialize_with = "bans::expires")]
    expires: Option<SystemTime>,
}

pub(super) struct IpBans {
    members: HashMap<String, Entry>,
    source: Option<Vec<u8>>,
}

impl IpBans {
    pub(super) fn load(root: &Path) -> io::Result<Self> {
        Self::parse(read(root, FILE)?)
    }
    fn parse(source: Option<Vec<u8>>) -> io::Result<Self> {
        let now = SystemTime::now();
        let mut members = HashMap::new();
        for mut row in entries::<Entry>(source.as_deref(), FILE)? {
            if let Some(ip) = row.ip.take()
                && row.expires.is_none_or(|t| t > now)
            {
                members.insert(ip, row);
            }
        }
        Ok(Self { members, source })
    }
    fn get(&self, ip: &str) -> Option<&Entry> {
        self.members
            .get(ip)
            .filter(|row| row.expires.is_none_or(|t| t > SystemTime::now()))
    }
    pub(super) fn denial(&self, address: IpAddr) -> Option<String> {
        let row = self.get(&address.to_string())?;
        Some(bans::denial(
            "Your IP address is banned from this server.",
            row.reason.as_deref(),
            row.expires,
        ))
    }
    pub(super) fn rows(&self) -> Vec<(String, String, String)> {
        let now = SystemTime::now();
        self.members
            .iter()
            .filter(|(_, e)| e.expires.is_none_or(|end| end > now))
            .map(|(ip, e)| {
                (
                    ip.clone(),
                    e.source.as_deref().unwrap_or("(Unknown)").into(),
                    e.reason.as_deref().unwrap_or(bans::DEFAULT_REASON).into(),
                )
            })
            .collect()
    }
}

impl Roster {
    pub(in crate::play) fn banned_addresses(&self) -> Vec<String> {
        self.admission
            .as_ref()
            .map(|access| {
                access
                    .rules
                    .read()
                    .unwrap()
                    .ips
                    .rows()
                    .into_iter()
                    .map(|(ip, _, _)| ip)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(in crate::play) fn edit_ip_ban(
        &self,
        source: &str,
        address: IpAddr,
        reason: Option<&str>,
    ) -> io::Result<Option<Vec<String>>> {
        let access = self
            .admission
            .as_ref()
            .ok_or_else(|| invalid("IP bans require a configured server"))?;
        let _writer = access.writer.lock().unwrap();
        let current = access.rules.read().unwrap().ips.clone();
        let ip = address.to_string();
        if current.get(&ip).is_some() == reason.is_some() {
            return Ok(None);
        }
        let mut rows = entries::<Value>(current.source.as_deref(), FILE)?;
        // Remove duplicate rows for this address, including stale expiries.
        rows.retain(|r| r["ip"].as_str() != Some(ip.as_str()));
        if let Some(reason) = reason {
            rows.push(json!({"ip":ip,"created":bans::created()?,"source":source,"expires":"forever","reason":reason}));
        }
        let next = replace(
            &access.root,
            FILE,
            current.source.as_deref(),
            &rows,
            IpBans::parse,
        )?;
        access.rules.write().unwrap().ips = Arc::new(next);
        let names = if reason.is_some() {
            let names = self.address_names(address);
            self.kick_matching_with_cause(
                "You have been IP banned from this server",
                "IP_BANNED",
                |p| p.address == Some(address),
            )?;
            names
        } else {
            vec![]
        };
        #[cfg(unix)]
        std::fs::File::open(&access.root)?.sync_all()?;
        Ok(Some(names))
    }
}
