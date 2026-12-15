//! Standalone server-side adapters for legacy network, loot, commands and plugin utilities.

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, RwLock},
};

use super::{Location, Uuid, names::NamespacedKey};

pub trait NetworkClient {
    type TransportAddress;
    type VirtualHost;
    fn socket_address(&self) -> &Self::TransportAddress;
    fn address(&self) -> SocketAddr;
    fn protocol_version(&self) -> i32;
    fn virtual_host(&self) -> Option<&Self::VirtualHost>;
}

pub trait StatusClient: NetworkClient {
    fn is_legacy(&self) -> bool {
        false
    }
}

pub trait LootableInventory {
    fn loot_table(&self) -> Option<&NamespacedKey>;
    fn set_loot_table(&mut self, table: Option<NamespacedKey>);
    fn seed(&self) -> i64;
    fn set_seed(&mut self, seed: i64);
    fn is_refill_enabled(&self) -> bool;
    fn can_player_loot(&self, player: Uuid) -> bool;
    fn last_looted(&self, player: Uuid) -> Option<i64>;
    /// Returns the player's previous looted status.
    fn set_has_player_looted(&mut self, player: Uuid, looted: bool) -> bool;
    fn has_pending_refill(&self) -> bool;
    fn last_filled(&self) -> i64;
    fn next_refill(&self) -> i64;
    fn set_next_refill(&mut self, refill_at: i64) -> i64;

    fn has_been_filled(&self) -> bool {
        self.last_filled() != -1
    }
    fn has_player_looted(&self, player: Uuid) -> bool {
        self.last_looted(player).is_some()
    }
}

/// Timestamp state backing the Paper refill API. Times are Unix milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LootRefillState {
    last_fill: i64,
    next_refill: i64,
    looted: BTreeMap<Uuid, i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelootPolicy {
    Unrestricted,
    Once,
    AfterMillis(u64),
}

impl Default for LootRefillState {
    fn default() -> Self {
        Self {
            last_fill: -1,
            next_refill: -1,
            looted: BTreeMap::new(),
        }
    }
}

impl LootRefillState {
    pub fn last_filled(&self) -> i64 {
        self.last_fill
    }
    pub fn next_refill(&self) -> i64 {
        self.next_refill
    }
    pub fn set_last_filled(&mut self, time: i64) {
        self.last_fill = time;
    }
    pub fn set_next_refill(&mut self, time: i64) -> i64 {
        std::mem::replace(&mut self.next_refill, time.max(-1))
    }
    pub fn has_pending_refill(&self) -> bool {
        self.next_refill != -1 && self.next_refill > self.last_fill
    }
    pub fn last_looted(&self, player: Uuid) -> Option<i64> {
        self.looted.get(&player).copied()
    }
    pub fn set_has_player_looted(&mut self, player: Uuid, value: bool, now: i64) -> bool {
        if value {
            use std::collections::btree_map::Entry;
            match self.looted.entry(player) {
                Entry::Occupied(_) => true,
                Entry::Vacant(slot) => {
                    slot.insert(now);
                    false
                }
            }
        } else {
            self.looted.remove(&player).is_some()
        }
    }
    pub fn can_player_loot(&self, player: Uuid, policy: RelootPolicy, now: i64) -> bool {
        let Some(last) = self.last_looted(player) else {
            return true;
        };
        match policy {
            RelootPolicy::Unrestricted => true,
            RelootPolicy::Once => false,
            RelootPolicy::AfterMillis(wait) => {
                i128::from(last) + i128::from(wait) < i128::from(now)
            }
        }
    }
}

pub trait LootableBlockInventory: LootableInventory {
    type Block;
    fn block(&self) -> &Self::Block;
}

pub trait LootableEntityInventory: LootableInventory {
    type Entity;
    fn entity(&self) -> &Self::Entity;
}

pub struct LootableInventoryReplenishEvent<I, P> {
    pub player: P,
    pub inventory: I,
    cancelled: bool,
}

impl<I, P> LootableInventoryReplenishEvent<I, P> {
    pub fn new(player: P, inventory: I) -> Self {
        Self {
            player,
            inventory,
            cancelled: false,
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }
    pub fn set_cancelled(&mut self, value: bool) {
        self.cancelled = value;
    }
}

pub trait BukkitBrigadierCommandSource {
    type Entity;
    type World;
    type Sender;

    fn bukkit_entity(&self) -> Option<&Self::Entity>;
    fn bukkit_world(&self) -> Option<&Self::World>;
    fn bukkit_location(&self) -> Option<&Location<Self::World>>;
    fn bukkit_sender(&self) -> &Self::Sender;
}

pub trait BukkitBrigadierCommand<S: BukkitBrigadierCommandSource> {
    type Context;
    type Suggestions;
    type Error;

    fn run(&self, source: &S, context: &Self::Context) -> Result<i32, Self::Error>;
    fn test(&self, source: &S) -> bool;
    fn suggestions(
        &self,
        source: &S,
        context: &Self::Context,
    ) -> Result<Self::Suggestions, Self::Error>;
}

/// Propagates the original error type across a legacy throwing callback boundary.
pub fn sneaky_throw<T, E>(exception: E) -> Result<T, E> {
    Err(exception)
}

pub trait VersionFetcher {
    type Message;
    fn cache_time_millis(&self) -> i64;
    fn version_message(&self) -> Self::Message;
    fn full_output_message(&self) -> Option<Self::Message> {
        None
    }
    fn version_message_for(&self, _server_version: &str) -> Self::Message {
        self.version_message()
    }
}

pub struct DummyVersionFetcher;

impl VersionFetcher for DummyVersionFetcher {
    type Message = &'static str;
    fn cache_time_millis(&self) -> i64 {
        -1
    }
    fn version_message(&self) -> Self::Message {
        "Unable to check for updates. No version provider set."
    }
}

#[derive(Debug)]
pub struct PaperPluginLogger {
    name: String,
    parent: std::sync::OnceLock<String>,
}

impl PaperPluginLogger {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn parent(&self) -> Option<&str> {
        self.parent.get().map(String::as_str)
    }
    pub fn set_parent(&self, parent: String) -> Result<(), String> {
        self.parent.set(parent)
    }
}

#[derive(Default)]
pub struct PluginLoggers(BTreeMap<String, Arc<PaperPluginLogger>>);

impl PluginLoggers {
    pub fn get_logger(&mut self, plugin: &str, prefix: Option<&str>) -> Arc<PaperPluginLogger> {
        let name = prefix.unwrap_or(plugin);
        Arc::clone(self.0.entry(name.to_owned()).or_insert_with(|| {
            Arc::new(PaperPluginLogger {
                name: name.to_owned(),
                parent: std::sync::OnceLock::new(),
            })
        }))
    }
}

/// An immutable generation of the queue's visible entries, iterated in insertion order.
#[derive(Debug)]
pub struct QueuedMapSnapshot<V> {
    entries: BTreeMap<i64, (u64, Arc<V>)>,
    order: BTreeMap<u64, i64>,
}

impl<V> Default for QueuedMapSnapshot<V> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            order: BTreeMap::new(),
        }
    }
}

impl<V> Clone for QueuedMapSnapshot<V> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            order: self.order.clone(),
        }
    }
}

impl<V> QueuedMapSnapshot<V> {
    pub fn get(&self, key: i64) -> Option<&V> {
        self.entries.get(&key).map(|(_, value)| value.as_ref())
    }
    pub fn contains_key(&self, key: i64) -> bool {
        self.entries.contains_key(&key)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.order.values().map(|key| self.entries[key].1.as_ref())
    }

    fn insert(&mut self, key: i64, value: Arc<V>) -> Option<Arc<V>> {
        if let Some((_, current)) = self.entries.get_mut(&key) {
            return Some(std::mem::replace(current, value));
        }
        let sequence = self
            .order
            .last_key_value()
            .map_or(0, |(&sequence, _)| sequence + 1);
        self.entries.insert(key, (sequence, value));
        self.order.insert(sequence, key);
        None
    }
    fn remove(&mut self, key: i64) -> Option<Arc<V>> {
        let (sequence, value) = self.entries.remove(&key)?;
        self.order.remove(&sequence);
        Some(value)
    }
}

#[derive(Clone, Debug)]
pub struct QueuedMapReader<V>(Arc<RwLock<Arc<QueuedMapSnapshot<V>>>>);

impl<V> QueuedMapReader<V> {
    pub fn snapshot(&self) -> Arc<QueuedMapSnapshot<V>> {
        Arc::clone(
            &self
                .0
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

/// The writer sees queued changes immediately. Readers see complete published
/// batches and can keep an older generation while the writer publishes again.
#[derive(Debug)]
pub struct QueuedChangesMapLong2Object<V> {
    updating: QueuedMapSnapshot<V>,
    visible: QueuedMapReader<V>,
    queued: BTreeMap<i64, Option<Arc<V>>>,
    queue_order: Vec<i64>,
}

impl<V> Default for QueuedChangesMapLong2Object<V> {
    fn default() -> Self {
        Self {
            updating: QueuedMapSnapshot::default(),
            visible: QueuedMapReader(Arc::new(RwLock::new(
                Arc::new(QueuedMapSnapshot::default()),
            ))),
            queued: BTreeMap::new(),
            queue_order: Vec::new(),
        }
    }
}

impl<V> QueuedChangesMapLong2Object<V> {
    pub fn queue_update(&mut self, key: i64, value: V) -> Option<Arc<V>> {
        let value = Arc::new(value);
        self.queue(key, Some(Arc::clone(&value)));
        self.updating.insert(key, value)
    }
    pub fn queue_remove(&mut self, key: i64) -> Option<Arc<V>> {
        self.queue(key, None);
        self.updating.remove(key)
    }
    pub fn updating(&self) -> &QueuedMapSnapshot<V> {
        &self.updating
    }
    pub fn visible(&self) -> Arc<QueuedMapSnapshot<V>> {
        self.visible.snapshot()
    }
    pub fn reader(&self) -> QueuedMapReader<V> {
        QueuedMapReader(Arc::clone(&self.visible.0))
    }
    fn queue(&mut self, key: i64, value: Option<Arc<V>>) {
        if self.queued.insert(key, value).is_none() {
            self.queue_order.push(key);
        }
    }

    pub fn perform_updates(&mut self) -> bool {
        if self.queued.is_empty() {
            return false;
        }
        let previous = self.visible.snapshot();
        let mut visible = (*previous).clone();
        for key in self.queue_order.drain(..) {
            match self.queued.remove(&key).flatten() {
                Some(value) => {
                    visible.insert(key, value);
                }
                None => {
                    visible.remove(key);
                }
            }
        }
        let mut guard = self
            .visible
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Arc::new(visible);
        drop(guard);
        drop(previous);
        true
    }
}
