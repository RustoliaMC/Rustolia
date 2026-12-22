//! ServerStatsCounter. Persistent keys use identifiers, while the wire uses
//! two independent registry indices. Only send dirty counters on request.
use super::*;
use crate::crypto::sha256;
use crate::player_data::PlayerStore;
use crate::registry::statistic_target as target;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;

pub(super) const CUSTOM: &str = "minecraft:custom";
pub(super) const MINED: &str = "minecraft:mined";
pub(super) const CRAFTED: &str = "minecraft:crafted";
pub(super) const USED: &str = "minecraft:used";
pub(super) const BROKEN: &str = "minecraft:broken";
pub(super) const PICKED_UP: &str = "minecraft:picked_up";
pub(super) const DROPPED: &str = "minecraft:dropped";
pub(super) const KILLED_BY: &str = "minecraft:killed_by";

#[derive(Default)]
struct Count {
    value: i32,
    dirty: bool,
}

#[derive(Default)]
pub(super) struct Statistics {
    book: Arc<Mutex<Book>>,
    settings: Arc<crate::config::StatSettings>,
    events: Option<crate::play::StatisticEvents>,
    // Preserve fields and plugin statistics unknown to these registries.
    original: Value,
    source: Cell<Option<[u8; 32]>>,
    saved: Cell<Option<u64>>,
    writable: bool,
}

// The connection, owner callbacks and save worker see the same counters.
// Never retain this lock across a plugin call, network write or disk I/O.
#[derive(Default)]
struct Book {
    values: BTreeMap<String, BTreeMap<String, Count>>,
    revision: u64,
    sealed: bool,
}

impl Book {
    fn get(&self, kind: &str, key: &str) -> i32 {
        self.values
            .get(kind)
            .and_then(|v| v.get(key))
            .map_or(0, |v| v.value)
    }

    fn put(&mut self, kind: &str, key: &str, value: i32) {
        let entries = if let Some(entries) = self.values.get_mut(kind) {
            entries
        } else {
            self.values.entry(kind.to_owned()).or_default()
        };
        let count = if let Some(count) = entries.get_mut(key) {
            count
        } else {
            entries.entry(key.to_owned()).or_default()
        };
        count.value = value;
        count.dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }
}

pub(in crate::play) struct LiveCounters {
    book: Arc<Mutex<Book>>,
    settings: Arc<crate::config::StatSettings>,
    clock: time::Time,
}

impl LiveCounters {
    pub(in crate::play) fn access(
        &self,
        name: &str,
        kind: &str,
        key: &str,
        set: Option<i32>,
    ) -> Option<i32> {
        let mut book = self.book.lock().ok()?;
        if book.sealed {
            return None;
        }
        if let Some(value) = set {
            // CraftStatistic calls setValue directly, then assigns every
            // matching objective even for a Spigot-forced custom stat.
            if accepts(&self.settings, kind, key) {
                book.put(kind, key, value);
            }
            let result = book.get(kind, key);
            drop(book);
            self.clock.set_statistic_score(name, kind, key, value);
            Some(result)
        } else {
            Some(book.get(kind, key))
        }
    }
}

fn accepts(settings: &crate::config::StatSettings, kind: &str, key: &str) -> bool {
    !settings.disable_saving && !(kind == CUSTOM && settings.forced.contains_key(key))
}

impl Statistics {
    pub(super) fn attach(&self, slot: &Slot, clock: &time::Time) {
        slot.attach_statistics(LiveCounters {
            book: self.book.clone(),
            settings: self.settings.clone(),
            clock: clock.clone(),
        });
    }

    pub(super) fn seal(&self) {
        self.book.lock().unwrap().sealed = true;
    }

    pub(super) fn load(
        store: &PlayerStore,
        profile: &Profile,
        settings: &PlaySettings,
        registry: &RegistrySnapshot,
    ) -> Self {
        let mut stats = Self {
            settings: settings.statistics.clone(),
            events: settings.statistic_events.clone(),
            ..Default::default()
        };
        if let Err(error) = stats.read(store, profile, registry) {
            eprintln!(
                "Preserving unreadable statistics for {}: {error}",
                profile.name
            );
        }
        for (key, &n) in &settings.statistics.forced {
            if registry.id("minecraft:custom_stat", key).is_some() {
                stats.book.lock().unwrap().put(CUSTOM, key, n);
            }
        }
        stats
    }

    fn read(
        &mut self,
        store: &PlayerStore,
        profile: &Profile,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let source = store.load_stats(profile.id, &profile.name)?;
        self.source.set(source.as_deref().map(sha256));
        let root: Value = match source {
            None => json!({"stats":{}}),
            Some(bytes) => serde_json::from_slice(&bytes)?,
        };
        let (root, upgraded) =
            crate::level::upgrade_json_in_memory(root, crate::dataconverter_core::DataKind::Stats)?;
        let categories = root
            .get("stats")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("missing statistics categories"))?;
        let mut book = self.book.lock().unwrap();
        for (kind, counts) in categories {
            let Some(table) = target(kind) else { continue };
            let entries = counts
                .as_object()
                .ok_or_else(|| invalid("invalid statistics category"))?;
            for (key, value) in entries {
                if registry.id(table, key).is_some() {
                    let n = value
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or_else(|| invalid("invalid statistic value"))?;
                    book.put(kind, key, n);
                }
            }
        }
        self.original = root;
        self.writable = true;
        self.saved.set(if upgraded {
            None
        } else {
            self.source.get().map(|_| book.revision)
        });
        Ok(())
    }

    pub(super) fn save(&self, store: &PlayerStore, uuid: [u8; 16]) {
        let book = self.book.lock().unwrap();
        let revision = book.revision;
        if !self.writable || self.settings.disable_saving || self.saved.get() == Some(revision) {
            return;
        }
        let mut root = self.original.clone();
        root["DataVersion"] = crate::chunk::DATA_VERSION.into();
        for (kind, entries) in &book.values {
            for (key, count) in entries {
                root["stats"][kind][key] = count.value.into();
            }
        }
        drop(book);
        // Like ServerStatsCounter.save, a stats I/O failure does not prevent
        // playerdata from being saved. Keep the dirty state for a later retry.
        let write = || -> io::Result<()> {
            let bytes = serde_json::to_vec(&root)?;
            let mut source = self.source.get();
            let result = store.save_stats(uuid, &mut source, &bytes);
            self.source.set(source);
            result?;
            self.saved.set(Some(revision));
            Ok(())
        };
        if let Err(e) = write() {
            eprintln!("Could not save player statistics: {e}");
        }
    }

    fn change(&mut self, session: &Session<'_>, kind: &str, key: &str, delta: Option<i32>) {
        if key.is_empty() || delta == Some(0) {
            return;
        }
        let current = self.book.lock().unwrap().get(kind, key);
        let next = delta.map_or(0, |n| current.saturating_add(n));
        let approved = if delta.is_some()
            && crate::play::statistic_event_needed(kind, key)
            && let Some(events) = self.events.clone()
        {
            let id = session.slot.id;
            let (kind, key) = (kind.to_owned(), key.to_owned());
            session
                .slot
                .on_owner(&session.world.live, move || {
                    events(id, &kind, &key, current, next)
                })
                .unwrap_or(false)
        } else {
            true
        };
        if approved && accepts(&self.settings, kind, key) {
            self.book.lock().unwrap().put(kind, key, next);
        }
        // ServerPlayer updates every matching objective even if the
        // StatsCounter refused the change or a plugin cancelled it.
        session
            .time
            .score_statistic(&session.slot.name, kind, key, delta);
    }

    pub(super) fn increment(&mut self, session: &Session<'_>, kind: &str, key: &str, n: i32) {
        self.change(session, kind, key, Some(n));
    }

    pub(super) fn custom(&mut self, session: &Session<'_>, key: &str, n: i32) {
        self.increment(session, CUSTOM, key, n);
    }

    pub(super) fn reset(&mut self, session: &Session<'_>, key: &str) {
        self.change(session, CUSTOM, key, None);
    }

    pub(super) fn drain(&mut self, session: &Session<'_>) {
        for ((kind, key), n) in session.slot.take_stat_awards() {
            self.increment(session, kind, key, n);
        }
    }

    pub(super) fn reply(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let mut entries = Vec::new();
        for (kind, counts) in &mut self.book.lock().unwrap().values {
            let Some(ty) = session.registry.id("minecraft:stat_type", kind) else {
                continue;
            };
            let Some(table) = target(kind) else { continue };
            for (key, count) in counts {
                if std::mem::take(&mut count.dirty)
                    && let Some(id) = session.registry.id(table, key)
                {
                    entries.push((ty, id, count.value));
                }
            }
        }
        let mut payload = Vec::with_capacity(5 + entries.len() * 5);
        put_varint(&mut payload, entries.len());
        for (ty, id, value) in entries {
            put_varint(&mut payload, ty as usize);
            put_varint(&mut payload, id as usize);
            put_varint(&mut payload, value as u32 as usize);
        }
        session.conn.send(3, &payload)
    }
}

#[test]
fn older_statistics_are_rewritten_on_the_next_save() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.copy"), crate::level::COPY_MARKER)?;
    let store = PlayerStore::open_disposable(dir.path())?;
    let registry = RegistrySnapshot::test_custom_stat_registry("minecraft:play_time");
    let settings = PlaySettings::default();
    for (uuid, old, count) in [
        (
            [1; 16],
            json!({"DataVersion": 4903, "stats": {
                "minecraft:custom": {"minecraft:play_time": 24}
            }}),
            24,
        ),
        ([2; 16], json!({"stat.playOneMinute": 31}), 31),
    ] {
        let profile = Profile {
            name: "PlayerStats".into(),
            id: uuid,
            properties: Vec::new(),
        };
        let bytes = serde_json::to_vec(&old)?;
        store.save_stats(profile.id, &mut None, &bytes)?;

        let stats = Statistics::load(&store, &profile, &settings, &registry);
        assert!(stats.writable);
        assert_eq!(stats.saved.get(), None);
        assert_eq!(stats.source.get(), Some(sha256(&bytes)));
        assert_eq!(
            stats
                .book
                .lock()
                .unwrap()
                .get(CUSTOM, "minecraft:play_time"),
            count
        );
        assert_eq!(stats.original["DataVersion"], crate::chunk::DATA_VERSION);
        assert_eq!(store.load_stats(profile.id, &profile.name)?.unwrap(), bytes);

        stats.save(&store, profile.id);
        let saved: Value =
            serde_json::from_slice(&store.load_stats(profile.id, &profile.name)?.unwrap())?;
        assert_eq!(
            saved,
            json!({"DataVersion": crate::chunk::DATA_VERSION, "stats": {
                "minecraft:custom": {"minecraft:play_time": count}
            }})
        );
        assert!(stats.saved.get().is_some());
    }
    Ok(())
}

#[test]
fn future_statistics_are_preserved_on_save() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.copy"), crate::level::COPY_MARKER)?;
    let store = PlayerStore::open_disposable(dir.path())?;
    let profile = Profile {
        name: "FutureStats".into(),
        id: [1; 16],
        properties: Vec::new(),
    };
    let registry = RegistrySnapshot::test_custom_stat_registry("minecraft:play_time");
    let bytes = serde_json::to_vec(&json!({
        "DataVersion": crate::chunk::DATA_VERSION + 1,
        "stats": {"minecraft:custom": {"minecraft:play_time": 24}}
    }))?;
    store.save_stats(profile.id, &mut None, &bytes)?;

    let stats = Statistics::load(&store, &profile, &PlaySettings::default(), &registry);
    assert!(!stats.writable);
    stats
        .book
        .lock()
        .unwrap()
        .put(CUSTOM, "minecraft:play_time", 25);
    stats.save(&store, profile.id);
    assert_eq!(store.load_stats(profile.id, &profile.name)?.unwrap(), bytes);
    Ok(())
}
