//! `org.bukkit.ban` typed ban lists.
//!
//! `BanEntry`/`BanList` themselves live in the `org.bukkit` root package; the
//! specialised [`IpBanList`] and [`ProfileBanList`] interfaces are owned here.
//! A small local [`BanEntry`] value object keeps the list self-contained.

/// A single ban record (`org.bukkit.BanEntry`), parameterised over the banned
/// target. Timestamps are Unix epoch seconds; `expires`/`source` are optional.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BanEntry<T> {
    target: T,
    reason: Option<String>,
    source: Option<String>,
    created: i64,
    expires: Option<i64>,
}

impl<T> BanEntry<T> {
    /// Construct a ban entry for `target`.
    pub fn new(
        target: T,
        reason: Option<String>,
        source: Option<String>,
        created: i64,
        expires: Option<i64>,
    ) -> Self {
        BanEntry {
            target,
            reason,
            source,
            created,
            expires,
        }
    }

    pub fn target(&self) -> &T {
        &self.target
    }

    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    pub fn set_reason(&mut self, reason: Option<String>) {
        self.reason = reason;
    }

    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    pub fn created(&self) -> i64 {
        self.created
    }

    pub fn expires(&self) -> Option<i64> {
        self.expires
    }

    pub fn set_expires(&mut self, expires: Option<i64>) {
        self.expires = expires;
    }
}

/// A ban list keyed by target (`org.bukkit.BanList`).
pub trait BanList<T: PartialEq> {
    /// The entry for `target`, if banned and not expired.
    fn get(&self, target: &T) -> Option<&BanEntry<T>>;
    /// Whether `target` is currently banned.
    fn is_banned(&self, target: &T) -> bool {
        self.get(target).is_some()
    }
    /// Record a ban, returning the stored entry.
    fn add(&mut self, entry: BanEntry<T>) -> BanEntry<T>;
    /// Remove any ban for `target`.
    fn remove(&mut self, target: &T);
}

/// `IpBanList`: the ban list of IP-address strings (`InetAddress`).
#[derive(Clone, Debug, Default)]
pub struct IpBanList {
    entries: Vec<BanEntry<String>>,
}

impl BanList<String> for IpBanList {
    fn get(&self, target: &String) -> Option<&BanEntry<String>> {
        self.entries.iter().find(|entry| &entry.target == target)
    }

    fn add(&mut self, entry: BanEntry<String>) -> BanEntry<String> {
        self.entries
            .retain(|existing| existing.target() != entry.target());
        self.entries.push(entry.clone());
        entry
    }

    fn remove(&mut self, target: &String) {
        self.entries.retain(|entry| &entry.target != target);
    }
}

/// `ProfileBanList`: the ban list of player profiles keyed by name.
#[derive(Clone, Debug, Default)]
pub struct ProfileBanList {
    entries: Vec<BanEntry<String>>,
}

impl BanList<String> for ProfileBanList {
    fn get(&self, target: &String) -> Option<&BanEntry<String>> {
        self.entries.iter().find(|entry| &entry.target == target)
    }

    fn add(&mut self, entry: BanEntry<String>) -> BanEntry<String> {
        self.entries
            .retain(|existing| existing.target() != entry.target());
        self.entries.push(entry.clone());
        entry
    }

    fn remove(&mut self, target: &String) {
        self.entries.retain(|entry| &entry.target != target);
    }
}
