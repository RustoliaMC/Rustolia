use super::activation::Aabb;
use super::chunk::{ChunkStatus, ChunkSystemEntity, FullChunkStatus, ViewDistances};
use super::{BlockPos, ChunkPos, lock};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, ThreadId};

pub trait RecipeStack {
    type Item: Clone + Eq + Hash;
    type Components: Clone + Eq + Hash;
    fn item(&self) -> &Self::Item;
    fn components(&self) -> &Self::Components;
    fn is_empty(&self) -> bool;
    fn max_stack_size(&self) -> u32;
    fn item_max_stack_size(&self) -> u32;
}
#[derive(Debug, Clone)]
pub enum ItemOrExact<I, C> {
    Item {
        item: I,
        max_stack_size: u32,
    },
    Exact {
        item: I,
        components: C,
        max_stack_size: u32,
    },
}
impl<I: Eq, C: Eq> PartialEq for ItemOrExact<I, C> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Item { item: a, .. }, Self::Item { item: b, .. }) => a == b,
            (
                Self::Exact {
                    item: a,
                    components: a_data,
                    ..
                },
                Self::Exact {
                    item: b,
                    components: b_data,
                    ..
                },
            ) => a == b && a_data == b_data,
            _ => false,
        }
    }
}
impl<I: Eq, C: Eq> Eq for ItemOrExact<I, C> {}
impl<I: Hash, C: Hash> Hash for ItemOrExact<I, C> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Item { item, .. } => item.hash(state),
            Self::Exact {
                item, components, ..
            } => {
                item.hash(state);
                components.hash(state);
            }
        }
    }
}
impl<I: Clone + Eq, C: Clone + Eq> ItemOrExact<I, C> {
    pub fn item(stack: &impl RecipeStack<Item = I, Components = C>) -> Self {
        Self::Item {
            item: stack.item().clone(),
            max_stack_size: stack.item_max_stack_size(),
        }
    }
    pub fn exact(stack: &impl RecipeStack<Item = I, Components = C>) -> Self {
        Self::Exact {
            item: stack.item().clone(),
            components: stack.components().clone(),
            max_stack_size: stack.max_stack_size(),
        }
    }
    pub fn max_stack_size(&self) -> u32 {
        match self {
            Self::Item { max_stack_size, .. } | Self::Exact { max_stack_size, .. } => {
                *max_stack_size
            }
        }
    }
    pub fn matches(&self, stack: &impl RecipeStack<Item = I, Components = C>) -> bool {
        match self {
            Self::Item { item, .. } => item == stack.item(),
            Self::Exact {
                item, components, ..
            } => item == stack.item() && components == stack.components(),
        }
    }
}

pub type StackPredicate<S> = Box<dyn Fn(&S) -> bool + Send + Sync>;
type StackKey<S> = ItemOrExact<<S as RecipeStack>::Item, <S as RecipeStack>::Components>;

pub enum RecipeIngredient<S> {
    Regular,
    Exact(Vec<S>),
    Predicate(StackPredicate<S>),
}
pub struct StackedContentsExtrasMap<S: RecipeStack> {
    pub amounts: HashMap<StackKey<S>, i32>,
    pub regular_removed: HashMap<StackKey<S>, i32>,
    exact_ingredients: HashSet<StackKey<S>>,
    predicate_ingredients: Vec<StackPredicate<S>>,
}
impl<S: RecipeStack> Default for StackedContentsExtrasMap<S> {
    fn default() -> Self {
        Self {
            amounts: HashMap::new(),
            regular_removed: HashMap::new(),
            exact_ingredients: HashSet::new(),
            predicate_ingredients: Vec::new(),
        }
    }
}
impl<S: RecipeStack> StackedContentsExtrasMap<S> {
    pub fn initialize(&mut self, ingredients: impl IntoIterator<Item = RecipeIngredient<S>>) {
        self.exact_ingredients.clear();
        self.predicate_ingredients.clear();
        for ingredient in ingredients {
            match ingredient {
                RecipeIngredient::Regular => {}
                RecipeIngredient::Exact(stacks) => self
                    .exact_ingredients
                    .extend(stacks.iter().map(ItemOrExact::exact)),
                RecipeIngredient::Predicate(predicate) => {
                    self.predicate_ingredients.push(predicate)
                }
            }
        }
    }
    pub fn account_stack(&mut self, stack: &S, count: i32) -> bool {
        let key = ItemOrExact::exact(stack);
        if self.predicate_ingredients.iter().any(|test| test(stack))
            || self.exact_ingredients.contains(&key)
        {
            let amount = self.amounts.entry(key).or_default();
            *amount = amount.wrapping_add(count);
            true
        } else {
            false
        }
    }
    pub fn account_input<'a>(&mut self, stacks: impl IntoIterator<Item = &'a S>)
    where
        S: 'a,
    {
        for stack in stacks.into_iter().filter(|stack| !stack.is_empty()) {
            if self.account_stack(stack, 1) {
                let key = ItemOrExact::item(stack);
                if let Some(amount) = self.amounts.remove(&key) {
                    self.regular_removed.insert(key, amount);
                }
            }
        }
    }
    pub fn reset_extras(&mut self) {
        for key in self.exact_ingredients.drain() {
            self.amounts.remove(&key);
        }
        for (key, count) in self.regular_removed.drain() {
            let amount = self.amounts.entry(key).or_default();
            *amount = amount.wrapping_add(count);
        }
        self.predicate_ingredients.clear();
    }
}

pub struct PaperInventoryMoveItemEvent<I, S> {
    pub source: I,
    pub destination: I,
    pub source_initiated: bool,
    pub cancelled: bool,
    pub called_get_item: bool,
    pub called_set_item: bool,
    item: S,
}
impl<I, S> PaperInventoryMoveItemEvent<I, S> {
    pub fn new(source: I, item: S, destination: I, source_initiated: bool) -> Self {
        Self {
            source,
            destination,
            item,
            source_initiated,
            cancelled: false,
            called_get_item: false,
            called_set_item: false,
        }
    }
    pub fn get_item(&mut self) -> &mut S {
        self.called_get_item = true;
        &mut self.item
    }
    pub fn set_item(&mut self, item: S) {
        self.item = item;
        self.called_set_item = true;
    }
    pub fn into_item(self) -> S {
        self.item
    }
}

pub trait MapData {
    fn set_id(&self, id: i32);
    fn set_dirty(&self);
    fn dirty(&self) -> bool;
    fn carried(&self) -> bool;
    fn renderers_allow_unload(&self) -> bool;
}
pub trait MapStorage<T> {
    type Error;
    fn load(&self, id: i32) -> Result<Option<Arc<T>>, Self::Error>;
    fn set(&self, id: i32, data: Arc<T>);
    fn restore_cached(&self, id: i32, data: Arc<T>);
    fn evict_cached(&self, id: i32, data: Option<&Arc<T>>);
    fn has_pending_writes(&self) -> bool;
    fn initialize(&self, data: &Arc<T>);
}
struct LoadedMap<T> {
    data: Option<Arc<T>>,
    initializing: Option<ThreadId>,
    used: bool,
}
struct Maps<T> {
    loaded: HashMap<i32, LoadedMap<T>>,
    unloaded: HashMap<i32, Weak<T>>,
}
pub struct MapDataCache<T, S> {
    storage: S,
    maps: Mutex<Maps<T>>,
    ready: Condvar,
}
struct Initialization<'a, T, S> {
    cache: &'a MapDataCache<T, S>,
    id: i32,
    data: Arc<T>,
}
impl<T, S> Drop for Initialization<'_, T, S> {
    fn drop(&mut self) {
        let mut maps = lock(&self.cache.maps);
        if let Some(map) = maps.loaded.get_mut(&self.id).filter(|map| {
            map.data
                .as_ref()
                .is_some_and(|data| Arc::ptr_eq(data, &self.data))
        }) {
            map.initializing = None;
        }
        self.cache.ready.notify_all();
    }
}
impl<T: MapData, S: MapStorage<T>> MapDataCache<T, S> {
    pub fn new(storage: S) -> Self {
        Self {
            storage,
            maps: Mutex::new(Maps {
                loaded: HashMap::new(),
                unloaded: HashMap::new(),
            }),
            ready: Condvar::new(),
        }
    }
    fn initialize(&self, id: i32, data: Arc<T>) {
        let _finish = Initialization {
            cache: self,
            id,
            data: Arc::clone(&data),
        };
        self.storage.initialize(&data);
    }
    pub fn get(&self, id: i32) -> Result<Option<Arc<T>>, S::Error> {
        let current = thread::current().id();
        let mut maps = lock(&self.maps);
        while let Some(map) = maps.loaded.get_mut(&id) {
            if map.initializing.is_none_or(|owner| owner == current) {
                map.used = true;
                return Ok(map.data.clone());
            }
            maps = self
                .ready
                .wait(maps)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if let Some(data) = maps.unloaded.remove(&id).and_then(|map| map.upgrade()) {
            self.storage.restore_cached(id, Arc::clone(&data));
            maps.loaded.insert(
                id,
                LoadedMap {
                    data: Some(Arc::clone(&data)),
                    initializing: None,
                    used: true,
                },
            );
            return Ok(Some(data));
        }
        let data = self.storage.load(id)?;
        if let Some(data) = &data {
            data.set_id(id);
        }
        maps.loaded.insert(
            id,
            LoadedMap {
                initializing: data.as_ref().map(|_| current),
                data: data.clone(),
                used: true,
            },
        );
        drop(maps);
        if let Some(data) = &data {
            self.initialize(id, Arc::clone(data));
        }
        Ok(data)
    }
    pub fn set(&self, id: i32, data: Arc<T>) {
        data.set_id(id);
        {
            let mut maps = lock(&self.maps);
            maps.unloaded.remove(&id);
            self.storage.set(id, Arc::clone(&data));
            maps.loaded.insert(
                id,
                LoadedMap {
                    data: Some(Arc::clone(&data)),
                    initializing: Some(thread::current().id()),
                    used: true,
                },
            );
            self.ready.notify_all();
        }
        self.initialize(id, data);
    }
    pub fn mark_used(&self, id: i32) -> Result<(), S::Error> {
        self.get(id).map(|_| ())
    }
    pub fn mark_dirty(&self, id: Option<i32>, data: &T) -> Result<(), S::Error> {
        data.set_dirty();
        if let Some(id) = id {
            self.mark_used(id)?;
        }
        Ok(())
    }
    pub fn unload_unused(&self) -> Vec<i32> {
        let mut maps = lock(&self.maps);
        maps.unloaded.retain(|_, data| data.strong_count() > 0);
        if self.storage.has_pending_writes() {
            return Vec::new();
        }
        let unused: Vec<_> = maps
            .loaded
            .iter_mut()
            .filter_map(|(&id, map)| {
                let used = std::mem::take(&mut map.used);
                (!used
                    && map.initializing.is_none()
                    && map.data.as_ref().is_none_or(|data| {
                        !data.dirty() && !data.carried() && data.renderers_allow_unload()
                    }))
                .then_some(id)
            })
            .collect();
        for id in &unused {
            if let Some(map) = maps.loaded.remove(id) {
                if let Some(data) = &map.data {
                    maps.unloaded.insert(*id, Arc::downgrade(data));
                }
                self.storage.evict_cached(*id, map.data.as_ref());
            }
        }
        unused
    }
}

#[derive(Debug, Clone)]
pub struct PaperHooks {
    pub fix_missing_tree_snow: bool,
    pub auto_config_send_distance: bool,
    pub player_max_load_rate: f64,
    pub player_max_gen_rate: f64,
    pub player_max_send_rate: f64,
    pub player_max_concurrent_loads: i32,
    pub player_max_concurrent_gens: i32,
    pub auto_save_interval: i64,
    pub max_auto_save_per_tick: i32,
    pub min_chunk_unload_count: i32,
    pub min_chunk_unload_fraction: f64,
    pub legacy_ender_pearl_behavior: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketCounter {
    Forced,
    KeepDimensionActive,
}
impl PaperHooks {
    pub const BRAND: &str = "Paper";
    pub const ALLOW_ASYNC_TICKET_UPDATES: bool = true;
    pub const FIX_MC_224294: bool = true;
    pub const HAS_MAIN_CHUNK_LOAD_HOOK: bool = false;
    pub const HAS_CURRENTLY_LOADING_CHUNK: bool = false;
    pub fn add_ticket_for_ender_pearls(&self) -> bool {
        !self.legacy_ender_pearl_behavior
    }
    pub fn counter_types(forced: bool, keeps_dimension_active: bool) -> Vec<TicketCounter> {
        [
            forced.then_some(TicketCounter::Forced),
            keeps_dimension_active.then_some(TicketCounter::KeepDimensionActive),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
    pub fn force_no_save(is_level_chunk: bool, must_not_save: bool) -> bool {
        is_level_chunk && must_not_save
    }
    pub fn screen_entity() -> bool {
        true
    }
    pub fn append_dragon_parts<'a, E: ChunkSystemEntity + 'a, P>(
        parts: impl IntoIterator<Item = &'a E>,
        bounds: Aabb,
        except: Option<i32>,
        into: &mut Vec<P>,
        max_count: usize,
        mut owns: impl FnMut(&E) -> bool,
        mut matches: impl FnMut(&'a E) -> Option<P>,
    ) {
        for part in parts {
            if into.len() >= max_count {
                break;
            }
            if Some(part.id()) != except
                && bounds.intersects(part.bounds())
                && owns(part)
                && let Some(value) = matches(part)
            {
                into.push(value);
            }
        }
    }
    pub fn light_emission(emission: u8) -> u8 {
        emission
    }
    pub fn maybe_has_light_emission(emission: u8) -> bool {
        emission != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkGenerationState {
    NotGenerated,
    Partial,
    Generated,
    Outdated,
}
#[derive(Debug, Clone, Copy)]
pub struct StoredChunkState {
    pub version: Option<i32>,
    pub position: ChunkPos,
    pub status: ChunkStatus,
    pub retrogen_target: Option<ChunkStatus>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewerChunkVersion {
    pub position: ChunkPos,
    pub saved: i32,
    pub current: i32,
}
pub struct FeatureHooks;
impl FeatureHooks {
    pub const COMMANDS: &[&[&str]] = &[&["debug", "chunkinfo", "holderinfo"], &["fixlight"]];
    pub fn chunk_generation_state(
        pos: ChunkPos,
        current: i32,
        loaded: Option<ChunkStatus>,
        stored: Option<StoredChunkState>,
    ) -> Result<ChunkGenerationState, NewerChunkVersion> {
        use ChunkGenerationState::*;
        if let Some(status) = loaded {
            return Ok(if status >= ChunkStatus::Full {
                Generated
            } else {
                Partial
            });
        }
        let Some(stored) = stored else {
            return Ok(NotGenerated);
        };
        let saved = stored.version.unwrap_or(-1);
        if saved > current {
            return Err(NewerChunkVersion {
                position: pos,
                saved,
                current,
            });
        }
        if saved < current || stored.position != pos {
            return Ok(Outdated);
        }
        let full = stored.status >= ChunkStatus::Full;
        Ok(if let Some(target) = stored.retrogen_target {
            if full || target >= ChunkStatus::Spawn {
                Outdated
            } else {
                Partial
            }
        } else if full {
            Generated
        } else {
            Partial
        })
    }
    pub fn is_chunk_sent(keys: &HashSet<ChunkPos>, pos: ChunkPos) -> bool {
        keys.contains(&pos)
    }
    pub fn sent_chunks<T>(
        keys: &HashSet<ChunkPos>,
        mut full_if_loaded: impl FnMut(ChunkPos) -> Option<T>,
    ) -> Vec<T> {
        keys.iter().filter_map(|&pos| full_if_loaded(pos)).collect()
    }
    pub fn refresh_chunk<P>(
        players: impl IntoIterator<Item = P>,
        mut tracks: impl FnMut(&P) -> bool,
        mut send: impl FnMut(P),
    ) {
        for player in players {
            if tracks(&player) {
                send(player);
            }
        }
    }
    pub fn distances(defaults: [i32; 3], world: ViewDistances, player: ViewDistances) -> [i32; 3] {
        Self::distances_with_client(defaults, world, player, None, false)
    }
    /// Returns the simulation, load and send distances. Load includes the halo chunk.
    pub fn distances_with_client(
        defaults: [i32; 3],
        world: ViewDistances,
        player: ViewDistances,
        client: Option<i32>,
        auto_client_distance: bool,
    ) -> [i32; 3] {
        let defined = |distance: Option<i32>| distance.filter(|distance| *distance >= 0);
        let load = defined(player.load)
            .or(defined(world.load))
            .unwrap_or(defaults[1]);
        let tick = defined(player.tick)
            .or(defined(world.tick))
            .unwrap_or(defaults[0])
            .min(load.saturating_sub(1));
        let world_send = defined(world.send)
            .or(defined(Some(defaults[2])))
            .unwrap_or(load.saturating_sub(1));
        let auto_send = defined(client)
            .filter(|_| auto_client_distance)
            .map(|distance| distance.saturating_add(1));
        let send = defined(player.send)
            .or(auto_send)
            .unwrap_or(world_send)
            .min(load.saturating_sub(1));
        [tick, load, send]
    }
    pub fn set_world_view_distance(distances: &mut ViewDistances, distance: i32) -> bool {
        if !(2..=32).contains(&distance) {
            return false;
        }
        distances.load = Some(distance + 1);
        true
    }
    pub fn set_world_simulation_distance(distances: &mut ViewDistances, distance: i32) -> bool {
        if !(2..=32).contains(&distance) {
            return false;
        }
        distances.tick = Some(distance);
        true
    }
    pub fn set_player_view_distance(distances: &mut ViewDistances, distance: i32) {
        distances.load = (distance != -1).then(|| distance.saturating_add(1));
    }
    pub fn plugin_chunk_tickets<P: Eq + Hash>(
        tickets: impl IntoIterator<Item = (ChunkPos, P)>,
    ) -> HashMap<P, Vec<ChunkPos>> {
        let mut by_plugin = HashMap::<_, Vec<_>>::new();
        for (pos, plugin) in tickets {
            by_plugin.entry(plugin).or_default().push(pos);
        }
        by_plugin
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolderChunk {
    Missing,
    ReadOnly,
    Proto,
    Full(FullChunkStatus),
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ChunkDebugCounts {
    pub holders: usize,
    pub unloadable: usize,
    pub missing: usize,
    pub read_only: usize,
    pub proto: usize,
    pub full: [usize; 4],
}
pub struct ChunkDebugCommand;
impl ChunkDebugCommand {
    pub fn inspect(holders: impl IntoIterator<Item = (HolderChunk, bool)>) -> ChunkDebugCounts {
        let mut result = ChunkDebugCounts::default();
        for (holder, unloadable) in holders {
            result.holders += 1;
            result.unloadable += usize::from(unloadable);
            match holder {
                HolderChunk::Missing => result.missing += 1,
                HolderChunk::ReadOnly => result.read_only += 1,
                HolderChunk::Proto => result.proto += 1,
                HolderChunk::Full(status) => result.full[status as usize] += 1,
            }
        }
        result
    }
    pub fn worlds<'a, W>(args: &[&str], worlds: &'a [(String, W)]) -> Result<Vec<&'a W>, String> {
        if args.first().is_none_or(|first| *first == "*") {
            return Ok(worlds.iter().map(|(_, world)| world).collect());
        }
        args.iter()
            .map(|name| {
                worlds
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, world)| world)
                    .ok_or_else(|| (*name).to_owned())
            })
            .collect()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixLightError {
    PlayerOnly,
    InvalidRadius,
    NegativeRadius,
}
pub struct FixLightCommand;
impl FixLightCommand {
    pub fn radius(player: bool, arg: Option<&str>) -> Result<(i32, bool), FixLightError> {
        if !player {
            return Err(FixLightError::PlayerOnly);
        }
        let radius = arg
            .map(str::parse::<i32>)
            .transpose()
            .map_err(|_| FixLightError::InvalidRadius)?
            .unwrap_or(2);
        if radius < 0 {
            return Err(FixLightError::NegativeRadius);
        }
        Ok((radius.min(32), radius > 32))
    }
    pub fn chunks(
        origin: BlockPos,
        radius: i32,
        mut lighting_state: impl FnMut(ChunkPos) -> Option<(bool, ChunkStatus)>,
    ) -> Vec<ChunkPos> {
        let mut chunks = vec![origin.chunk()];
        for r in 1..=radius.clamp(0, 32) {
            let (mut x, mut z) = (-r, r);
            while z > -r {
                chunks.push(origin.offset(x << 4, 0, z << 4).chunk());
                chunks.push(origin.offset((-x) << 4, 0, (-z) << 4).chunk());
                if x < r {
                    x += 1;
                } else {
                    z -= 1;
                }
            }
        }
        let mut seen = HashSet::new();
        chunks.retain(|&pos| {
            seen.insert(pos)
                && lighting_state(pos)
                    .is_some_and(|(correct, status)| correct && status >= ChunkStatus::Light)
        });
        chunks
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelightProgress {
    pub position: ChunkPos,
    pub completed: usize,
    pub pending: usize,
    pub percent: f64,
}
impl FixLightCommand {
    pub fn relight<E>(
        chunks: &[ChunkPos],
        mut relight: impl FnMut(ChunkPos) -> Result<bool, E>,
        mut progress: impl FnMut(RelightProgress),
    ) -> Result<usize, E> {
        let mut completed = 0;
        for &position in chunks {
            if relight(position)? {
                completed += 1;
                progress(RelightProgress {
                    position,
                    completed,
                    pending: chunks.len(),
                    percent: 100.0 * completed as f64 / chunks.len() as f64,
                });
            }
        }
        Ok(completed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relight_uses_paper_spiral_and_keeps_only_lit_chunks() {
        assert_eq!(FixLightCommand::radius(true, Some("99")), Ok((32, true)));
        let chunks = FixLightCommand::chunks(BlockPos::default(), 1, |pos| {
            Some((pos.x != -1, ChunkStatus::Light))
        });
        assert_eq!(
            chunks,
            [(0, 0), (1, -1), (0, 1), (0, -1), (1, 1), (1, 0)].map(|(x, z)| ChunkPos::new(x, z))
        );
    }
    #[test]
    fn loaded_status_beats_disk_and_retrogen_classifies_as_outdated() {
        let pos = ChunkPos::default();
        let stored = StoredChunkState {
            version: Some(5),
            position: pos,
            status: ChunkStatus::Empty,
            retrogen_target: Some(ChunkStatus::Spawn),
        };
        assert_eq!(
            FeatureHooks::chunk_generation_state(pos, 5, None, Some(stored)),
            Ok(ChunkGenerationState::Outdated)
        );
        assert_eq!(
            FeatureHooks::chunk_generation_state(pos, 4, Some(ChunkStatus::Full), Some(stored)),
            Ok(ChunkGenerationState::Generated)
        );
        assert_eq!(
            FeatureHooks::chunk_generation_state(pos, 4, None, Some(stored)),
            Err(NewerChunkVersion {
                position: pos,
                saved: 5,
                current: 4
            })
        );
    }
}

#[cfg(test)]
mod cache_and_recipe_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};

    #[derive(Default)]
    struct Map {
        id: AtomicI32,
        dirty: AtomicBool,
        carried: AtomicBool,
    }
    impl MapData for Map {
        fn set_id(&self, id: i32) {
            self.id.store(id, Ordering::Relaxed);
        }
        fn set_dirty(&self) {
            self.dirty.store(true, Ordering::Relaxed);
        }
        fn dirty(&self) -> bool {
            self.dirty.load(Ordering::Relaxed)
        }
        fn carried(&self) -> bool {
            self.carried.load(Ordering::Relaxed)
        }
        fn renderers_allow_unload(&self) -> bool {
            true
        }
    }
    #[derive(Default)]
    struct Storage {
        loads: AtomicUsize,
        init: AtomicUsize,
        pending: AtomicBool,
    }
    impl MapStorage<Map> for Storage {
        type Error = ();
        fn load(&self, id: i32) -> Result<Option<Arc<Map>>, ()> {
            self.loads.fetch_add(1, Ordering::Relaxed);
            Ok((id > 0).then(|| Arc::new(Map::default())))
        }
        fn set(&self, _: i32, _: Arc<Map>) {}
        fn restore_cached(&self, _: i32, _: Arc<Map>) {}
        fn evict_cached(&self, _: i32, _: Option<&Arc<Map>>) {}
        fn has_pending_writes(&self) -> bool {
            self.pending.load(Ordering::Relaxed)
        }
        fn initialize(&self, _: &Arc<Map>) {
            self.init.fetch_add(1, Ordering::Relaxed);
        }
    }
    #[test]
    fn cache_preserves_negative_entries_and_resurrects_weak_references() {
        let cache = MapDataCache::new(Storage::default());
        let map = cache.get(17).unwrap().unwrap();
        assert_eq!(map.id.load(Ordering::Relaxed), 17);
        assert!(cache.get(-1).unwrap().is_none());
        assert!(cache.get(-1).unwrap().is_none());
        assert_eq!(cache.storage.loads.load(Ordering::Relaxed), 2);
        assert!(cache.unload_unused().is_empty());
        cache.storage.pending.store(true, Ordering::Relaxed);
        assert!(cache.unload_unused().is_empty());
        cache.storage.pending.store(false, Ordering::Relaxed);
        let mut unloaded = cache.unload_unused();
        unloaded.sort_unstable();
        assert_eq!(unloaded, [-1, 17]);
        assert!(Arc::ptr_eq(&cache.get(17).unwrap().unwrap(), &map));
        assert_eq!(cache.storage.init.load(Ordering::Relaxed), 1);
        cache.mark_dirty(Some(17), &map).unwrap();
        assert!(cache.unload_unused().is_empty());
        assert!(cache.unload_unused().is_empty());
    }

    struct Stack {
        item: u8,
        components: u8,
    }
    impl RecipeStack for Stack {
        type Item = u8;
        type Components = u8;
        fn item(&self) -> &u8 {
            &self.item
        }
        fn components(&self) -> &u8 {
            &self.components
        }
        fn is_empty(&self) -> bool {
            self.item == 0
        }
        fn max_stack_size(&self) -> u32 {
            16
        }
        fn item_max_stack_size(&self) -> u32 {
            64
        }
    }
    #[test]
    fn exact_ingredient_replaces_regular_count_for_crafting_and_restores_it() {
        let stack = Stack {
            item: 1,
            components: 3,
        };
        let plain = Stack {
            item: 1,
            components: 0,
        };
        let key = ItemOrExact::item(&stack);
        let exact = ItemOrExact::exact(&stack);
        assert_eq!(key.max_stack_size(), 64);
        assert!(key.matches(&plain));
        assert_eq!(exact.max_stack_size(), 16);
        assert!(!exact.matches(&plain));
        let mut extras = StackedContentsExtrasMap::default();
        extras.amounts.insert(key.clone(), 2);
        extras.initialize([RecipeIngredient::Exact(vec![Stack {
            item: 1,
            components: 3,
        }])]);
        extras.account_input([&stack, &plain]);
        assert_eq!(extras.amounts.get(&exact), Some(&1));
        assert!(!extras.amounts.contains_key(&key));
        extras.reset_extras();
        assert_eq!(extras.amounts.get(&key), Some(&2));
        assert!(!extras.amounts.contains_key(&exact));

        let mut event = PaperInventoryMoveItemEvent::new(1, stack, 2, true);
        assert!(!event.called_get_item);
        assert_eq!(event.get_item().components, 3);
        assert!(event.called_get_item);
        event.set_item(plain);
        assert!(event.called_set_item);
        assert_eq!(event.into_item().components, 0);
    }
}
