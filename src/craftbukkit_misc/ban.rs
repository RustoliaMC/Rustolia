use super::Uuid;
use std::collections::BTreeMap;
use std::net::IpAddr;

pub type Timestamp = i64;
pub const FOREVER_SENTINEL: Timestamp = -2_209_060_800_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileTarget {
    pub id: Uuid,
    pub name: String,
}

pub trait BanTarget {
    type Id: Ord;
    fn id(&self) -> Self::Id;
}

impl BanTarget for ProfileTarget {
    type Id = Uuid;
    fn id(&self) -> Uuid {
        self.id
    }
}

impl BanTarget for String {
    type Id = String;
    fn id(&self) -> String {
        self.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BanEntry<T> {
    target: T,
    pub created: Timestamp,
    pub source: String,
    expiration: Option<Timestamp>,
    pub reason: Option<String>,
}

pub type CraftIpBanEntry = BanEntry<String>;
pub type CraftProfileBanEntry = BanEntry<ProfileTarget>;
pub type CraftIpBanList = BanList<String>;
pub type CraftProfileBanList = BanList<ProfileTarget>;

impl<T> BanEntry<T> {
    pub fn target(&self) -> &T {
        &self.target
    }
    pub fn expiration(&self) -> Option<Timestamp> {
        self.expiration
    }
    pub fn set_expiration(&mut self, expires: Option<Timestamp>) {
        self.expiration = expires.filter(|time| *time != FOREVER_SENTINEL);
    }
    pub fn expired(&self, now: Timestamp) -> bool {
        self.expiration.is_some_and(|expires| expires < now)
    }
}

impl CraftIpBanEntry {
    pub fn address(&self) -> Result<IpAddr, std::net::AddrParseError> {
        self.target.parse::<IpAddr>().map(|ip| match ip {
            IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4),
            other => other,
        })
    }
}

pub struct BanList<T: BanTarget>(BTreeMap<T::Id, BanEntry<T>>);

impl<T: BanTarget> Default for BanList<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: BanTarget + Clone> BanList<T> {
    pub fn add(
        &mut self,
        target: T,
        reason: Option<&str>,
        expires: Option<Timestamp>,
        source: Option<&str>,
        now: Timestamp,
    ) -> BanEntry<T> {
        let entry = BanEntry {
            target,
            created: now,
            source: source
                .filter(|s| !is_java_blank(s))
                .unwrap_or("(Unknown)")
                .into(),
            expiration: expires,
            reason: reason.filter(|s| !is_java_blank(s)).map(str::to_owned),
        };
        self.save(entry.clone(), now);
        entry
    }
    pub fn save(&mut self, entry: BanEntry<T>, now: Timestamp) {
        self.0.insert(entry.target.id(), entry);
        self.0.retain(|_, entry| !entry.expired(now));
    }
    pub fn get(&mut self, id: &T::Id, now: Timestamp) -> Option<BanEntry<T>> {
        if self.0.get(id).is_some_and(|entry| entry.expired(now)) {
            self.0.remove(id);
        }
        self.0.get(id).cloned()
    }
    pub fn is_banned(&mut self, id: &T::Id, now: Timestamp) -> bool {
        self.0.retain(|_, entry| !entry.expired(now));
        self.0.contains_key(id)
    }
    pub fn entries(&self) -> impl Iterator<Item = &BanEntry<T>> {
        self.0.values()
    }
    pub fn pardon(&mut self, id: &T::Id) -> Option<BanEntry<T>> {
        self.0.remove(id)
    }
}

fn is_java_blank(value: &str) -> bool {
    value.chars().all(|ch| {
        matches!(ch, '\u{9}'..='\u{d}' | '\u{1c}'..='\u{20}'
        | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}'
        | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
    })
}

pub fn ip_key(address: IpAddr) -> String {
    match address {
        IpAddr::V6(address) if address.to_ipv4_mapped().is_some() => {
            let segments = address.segments();
            format!("::ffff:{:x}:{:x}", segments[6], segments[7])
        }
        _ => address.to_string(),
    }
}

impl CraftIpBanList {
    pub fn get_address(&mut self, address: IpAddr, now: Timestamp) -> Option<CraftIpBanEntry> {
        self.get(&ip_key(address), now)
    }
    pub fn is_address_banned(&mut self, address: IpAddr, now: Timestamp) -> bool {
        self.is_banned(&ip_key(address), now)
    }
    pub fn pardon_address(&mut self, address: IpAddr) -> Option<CraftIpBanEntry> {
        self.pardon(&ip_key(address))
    }
    pub fn add_address(
        &mut self,
        target: IpAddr,
        reason: Option<&str>,
        expires: Option<Timestamp>,
        source: Option<&str>,
        now: Timestamp,
    ) -> CraftIpBanEntry {
        self.add(ip_key(target), reason, expires, source, now)
    }
}

pub trait ProfileLookup {
    fn by_name(&self, name: &str) -> Option<ProfileTarget>;
    fn by_uuid(&self, id: Uuid) -> Option<ProfileTarget>;
}

impl CraftProfileBanList {
    pub fn add_by_name(
        &mut self,
        lookup: &impl ProfileLookup,
        name: &str,
        reason: Option<&str>,
        expires: Option<Timestamp>,
        source: Option<&str>,
        now: Timestamp,
    ) -> Option<CraftProfileBanEntry> {
        Some(self.add(lookup.by_name(name)?, reason, expires, source, now))
    }

    pub fn resolve_target(lookup: &impl ProfileLookup, target: &str) -> Option<ProfileTarget> {
        match super::profile::parse_uuid(target) {
            Some(id) => lookup.by_uuid(id),
            None => lookup.by_name(target),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_strictly_after_timestamp_and_edit_requires_save() {
        let mut list = CraftIpBanList::default();
        let ip = "2001:db8::1".parse().unwrap();
        let mut entry = list.add_address(ip, Some(" "), Some(20), None, 10);
        assert_eq!(entry.address(), Ok(ip));
        assert_eq!(entry.reason, None);
        assert!(list.is_banned(entry.target(), 20));
        entry.set_expiration(Some(FOREVER_SENTINEL));
        assert!(!list.is_banned(entry.target(), 21));
        list.save(entry.clone(), 21);
        assert!(list.is_banned(entry.target(), 100));
    }

    #[test]
    fn profile_bans_use_uuid_and_expire() {
        let mut list = CraftProfileBanList::default();
        list.add(
            ProfileTarget {
                id: 10,
                name: "PriorName".into(),
            },
            None,
            Some(20),
            None,
            10,
        );
        assert_eq!(list.get(&10, 20).unwrap().target().name, "PriorName");
        assert!(list.get(&10, 21).is_none());
        assert_eq!(list.entries().count(), 0);
    }
}
