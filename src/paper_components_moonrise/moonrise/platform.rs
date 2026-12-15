use super::chunk_coordinate;
use std::{collections::HashMap, hash::Hash, marker::PhantomData, rc::Rc};

pub const fn max_view_distance(configured: i32) -> i32 {
    if configured < 32 { 32 } else { configured }
}

pub const fn numa_enabled(requested: bool, available: bool) -> bool {
    requested && available
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerSettings {
    pub worker_threads: i32,
    pub io_threads: i32,
    pub worker_hold_ns: u64,
    pub io_hold_ns: u64,
    pub aggressive: bool,
}

impl WorkerSettings {
    pub fn resolve(
        cores: i32,
        worker_override: Option<i32>,
        worker_threads: i32,
        io_threads: i32,
        aggressive: bool,
    ) -> Self {
        let default_workers = match cores / 2 {
            ..=3 => 1,
            4 => 2,
            half => half / 2,
        };
        Self {
            worker_threads: if worker_threads > 0 {
                worker_threads
            } else {
                worker_override.unwrap_or(default_workers)
            },
            io_threads: io_threads.max(1),
            worker_hold_ns: if aggressive { 1_000_000 } else { 20_000_000 },
            io_hold_ns: if aggressive { 1_000_000 } else { 25_000_000 },
            aggressive,
        }
    }
}

/// Implemented by the host's region index, using world-scoped region identity.
pub trait RegionOwnership {
    type World: Copy + Eq;
    type Region: Copy + Eq;

    fn section_chunk_shift(&self, world: Self::World) -> u32;
    fn region_at(&self, world: Self::World, x: i32, z: i32) -> Option<Self::Region>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickThread<W, R> {
    Other,
    Idle,
    Global,
    Region { world: W, region: R },
    Shutdown(Option<(W, R)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerConnection {
    Absent,
    Play { waiting_for_configuration: bool },
    Configuration { switching_to_play: bool },
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityOwnership<W> {
    pub world: W,
    pub chunk: [i32; 2],
    pub has_null_callback: bool,
    pub removed: bool,
    pub in_region_entities: bool,
    pub player: Option<PlayerConnection>,
    pub in_region_connections: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadViolation(pub String);

impl<W: Copy + Eq, R: Copy + Eq> TickThread<W, R> {
    pub fn is_tick_thread(self) -> bool {
        self != Self::Other
    }

    pub fn owns_chunk(
        self,
        index: &impl RegionOwnership<World = W, Region = R>,
        world: W,
        [x, z]: [i32; 2],
    ) -> bool {
        match self {
            Self::Shutdown(None) => true,
            Self::Region {
                world: owner,
                region,
            }
            | Self::Shutdown(Some((owner, region))) => {
                owner == world && index.region_at(world, x, z) == Some(region)
            }
            _ => false,
        }
    }

    pub fn owns_chunks(
        self,
        index: &impl RegionOwnership<World = W, Region = R>,
        world: W,
        min: [i32; 2],
        max: [i32; 2],
    ) -> bool {
        match self {
            Self::Shutdown(None) => true,
            Self::Region {
                world: owner,
                region,
            }
            | Self::Shutdown(Some((owner, region))) => {
                let shift = index.section_chunk_shift(world);
                if owner != world || shift > 31 {
                    return false;
                }
                let [min_x, min_z] = min.map(|value| value >> shift);
                let [max_x, max_z] = max.map(|value| value >> shift);
                (min_z..=max_z).all(|z| {
                    (min_x..=max_x)
                        .all(|x| index.region_at(world, x << shift, z << shift) == Some(region))
                })
            }
            _ => false,
        }
    }

    pub fn owns_motion(
        self,
        index: &impl RegionOwnership<World = W, Region = R>,
        world: W,
        position: [f64; 2],
        delta: [f64; 2],
        buffer: i32,
    ) -> bool {
        if buffer < 0 {
            return false;
        }
        let from = position.map(chunk_coordinate);
        let to = [
            chunk_coordinate(position[0] + delta[0]),
            chunk_coordinate(position[1] + delta[1]),
        ];
        self.owns_chunks(
            index,
            world,
            std::array::from_fn(|i| from[i].min(to[i]).saturating_sub(buffer)),
            std::array::from_fn(|i| from[i].max(to[i]).saturating_add(buffer)),
        )
    }

    pub fn owns_entity(
        self,
        index: &impl RegionOwnership<World = W, Region = R>,
        entity: Option<&EntityOwnership<W>>,
    ) -> bool {
        let Some(entity) = entity else {
            return true;
        };
        match self {
            Self::Shutdown(_) => true,
            Self::Global => match entity.player {
                Some(PlayerConnection::Absent | PlayerConnection::Other) => true,
                Some(PlayerConnection::Play {
                    waiting_for_configuration,
                }) => waiting_for_configuration,
                Some(PlayerConnection::Configuration { switching_to_play }) => !switching_to_play,
                None => false,
            },
            Self::Region { world, .. } => {
                world == entity.world
                    && (entity.in_region_entities
                        || match entity.player {
                            Some(PlayerConnection::Absent) => false,
                            Some(_) => entity.in_region_connections,
                            None => {
                                (entity.has_null_callback || entity.removed)
                                    && self.owns_chunk(index, world, entity.chunk)
                            }
                        })
            }
            _ => entity.player.is_none() && entity.has_null_callback && !entity.removed,
        }
    }

    pub fn ensure_for_chunk(
        self,
        index: &impl RegionOwnership<World = W, Region = R>,
        world: W,
        chunk: [i32; 2],
        reason: impl Into<String>,
    ) -> Result<(), ThreadViolation> {
        self.ensure(self.owns_chunk(index, world, chunk), reason)
    }

    pub fn ensure_for_entity(
        self,
        index: &impl RegionOwnership<World = W, Region = R>,
        entity: Option<&EntityOwnership<W>>,
        reason: impl Into<String>,
    ) -> Result<(), ThreadViolation> {
        self.ensure(self.owns_entity(index, entity), reason)
    }

    pub fn ensure(self, allowed: bool, reason: impl Into<String>) -> Result<(), ThreadViolation> {
        if allowed {
            Ok(())
        } else {
            Err(ThreadViolation(reason.into()))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkTransition {
    PreBorder,
    Border,
    NotBorder,
    PostNotBorder,
    Ticking,
    NotTicking,
    EntityTicking,
    NotEntityTicking,
}

pub struct ChunkRequest<W, S> {
    pub world: W,
    pub position: [i32; 2],
    pub status: S,
    pub generate: bool,
    pub add_ticket: bool,
    pub priority: i32,
}

pub trait ChunkSystemHooks {
    type World;
    type Chunk;
    type Holder;
    type Entity;
    type Player;
    type Status;
    type Ticket;

    fn schedule_chunk_task(
        &self,
        world: &Self::World,
        chunk: [i32; 2],
        priority: i32,
        task: Box<dyn FnOnce() + Send>,
    );
    fn schedule_chunk_load(
        &self,
        request: ChunkRequest<Self::World, Self::Status>,
        complete: impl FnOnce(Option<Self::Chunk>) + Send + 'static,
    );
    fn schedule_ticking_state(
        &self,
        request: ChunkRequest<Self::World, Self::Status>,
        complete: impl FnOnce(Option<Self::Chunk>) + Send + 'static,
    );
    fn visible_holders(&self, world: &Self::World) -> Vec<Self::Holder>;
    fn updating_holders(&self, world: &Self::World) -> Vec<Self::Holder>;
    fn screen_entity(
        &self,
        world: &Self::World,
        entity: &Self::Entity,
        from_disk: bool,
        event: bool,
    ) -> bool;
    fn holder_created(&self, world: &Self::World, holder: &Self::Holder);
    fn holder_deleted(&self, world: &Self::World, holder: &Self::Holder);
    fn chunk_transition(
        &self,
        chunk: &Self::Chunk,
        holder: &Self::Holder,
        transition: ChunkTransition,
    );
    fn unloading_holder(&self, world: &Self::World, chunk: [i32; 2]) -> Option<Self::Holder>;
    fn view_distances(&self, player: &Self::Player) -> [i32; 3];
    fn player_distance_map(
        &self,
        world: &Self::World,
        player: &Self::Player,
        update: DistanceMapUpdate,
    );
    fn counter_types(&self, ticket: &Self::Ticket) -> Vec<i64>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceMapUpdate {
    Add,
    Remove,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerRates {
    pub load: f64,
    pub generate: f64,
    pub send: f64,
    pub concurrent_loads: i32,
    pub concurrent_generates: i32,
    pub auto_send_distance: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SaveSettings {
    pub interval: i64,
    pub max_per_tick: i32,
    pub min_unloads: i32,
    pub min_unload_fraction: f64,
}

pub trait PlatformHooks: ChunkSystemHooks {
    type BlockState;
    type Nbt;
    type SerializedChunk;

    fn brand(&self) -> &str;
    fn is_mod_loaded(&self, _id: &str) -> bool {
        false
    }
    fn light_emission(&self, state: &Self::BlockState, world: &Self::World, pos: [i32; 3]) -> i32;
    fn maybe_emits_light(&self, state: &Self::BlockState) -> bool;
    fn has_currently_loading_chunk(&self) -> bool;
    fn currently_loading_chunk(&self, holder: &Self::Holder) -> Option<Self::Chunk>;
    fn set_currently_loading(&self, holder: &Self::Holder, chunk: Option<&Self::Chunk>);
    fn full_status_complete(&self, new_chunk: &Self::Chunk, original: &Self::Chunk);
    fn allow_async_ticket_updates(&self) -> bool;
    fn ticket_changed(&self, world: &Self::World, holder: &Self::Holder, old: i32, new: i32);
    fn unload_chunk(&self, chunk: &Self::Chunk);
    fn status_changed(&self, chunk: &Self::Chunk, from: Self::Status, to: Self::Status);
    fn sync_save(&self, world: &Self::World, chunk: &Self::Chunk, data: &mut Self::SerializedChunk);
    fn watch_chunk(&self, world: &Self::World, chunk: &Self::Chunk, player: &Self::Player);
    fn unwatch_chunk(&self, world: &Self::World, position: [i32; 2], player: &Self::Player);
    fn add_query_entities(
        &self,
        world: &Self::World,
        except: Option<&Self::Entity>,
        bounds: [f64; 6],
        include: impl Fn(&Self::Entity) -> bool,
        result: &mut Vec<Self::Entity>,
    );
    fn entity_move(&self, entity: &Self::Entity, old_section: i64, new_section: i64);
    fn fix_mc224294(&self) -> bool;
    fn fix_mc119599(&self, world: &Self::World) -> bool;
    fn player_rates(&self) -> PlayerRates;
    fn save_settings(&self, world: &Self::World) -> SaveSettings;
    fn force_no_save(&self, chunk: &Self::Chunk) -> bool;
    fn convert_nbt(
        &self,
        kind: &str,
        nbt: Self::Nbt,
        from_version: i32,
        to_version: i32,
    ) -> Self::Nbt;
    fn has_main_chunk_load_hook(&self) -> bool;
    fn main_chunk_load(&self, chunk: &Self::Chunk, data: &Self::SerializedChunk);
    fn modify_saved_entities(
        &self,
        world: &Self::World,
        chunk: [i32; 2],
        entities: Vec<Self::Entity>,
    ) -> Vec<Self::Entity>;
    fn unload_entity(&self, entity: &Self::Entity);
    fn post_load_proto_chunk(&self, world: &Self::World, chunk: &Self::Chunk);
    fn tracking_range(&self, entity: &Self::Entity, range: i32) -> i32;
    fn add_ticket_for_ender_pearls(&self, world: &Self::World) -> bool;
}

/// Lazy world- or region-local storage with caller-supplied merge and split rules.
pub struct RegionizedData<K, T, C> {
    values: HashMap<K, T>,
    create: C,
    marker: PhantomData<Rc<()>>,
}

impl<K: Eq + Hash, T, C: FnMut(&K) -> T> RegionizedData<K, T, C> {
    pub fn new(create: C) -> Self {
        Self {
            values: HashMap::new(),
            create,
            marker: PhantomData,
        }
    }
    pub fn get(&self, region: &K) -> Option<&T> {
        self.values.get(region)
    }
    pub fn get_or_create(&mut self, region: K) -> &mut T {
        match self.values.entry(region) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let value = (self.create)(entry.key());
                entry.insert(value)
            }
        }
    }
    pub fn merge(
        &mut self,
        from: &K,
        into: K,
        tick_offset: i64,
        merge: impl FnOnce(T, &mut T, i64),
    ) {
        if *from != into
            && let Some(source) = self.values.remove(from)
        {
            merge(source, self.get_or_create(into), tick_offset);
        }
    }
    pub fn split(
        &mut self,
        from: &K,
        children: impl IntoIterator<Item = K>,
        split: impl FnOnce(T, &mut [(K, T)]),
    ) {
        if let Some(source) = self.values.remove(from) {
            let mut destinations = children
                .into_iter()
                .map(|key| {
                    let value = self
                        .values
                        .remove(&key)
                        .unwrap_or_else(|| (self.create)(&key));
                    (key, value)
                })
                .collect::<Vec<_>>();
            split(source, &mut destinations);
            self.values.extend(destinations);
        }
    }
}

pub struct EntityDescription<'a> {
    pub kind: &'a str,
    pub id: i32,
    pub uuid: &'a str,
    pub position: [f64; 3],
    pub motion: [f64; 3],
    pub aabb: &'a str,
    pub removal: Option<&'a str>,
    pub has_vehicle: bool,
    pub passenger_count: usize,
}

impl std::fmt::Display for EntityDescription<'_> {
    fn fmt(&self, format: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn vector([x, y, z]: [f64; 3]) -> String {
            format!("({x:.3},{y:.3},{z:.3})")
        }
        write!(
            format,
            "{{type={},id={},uuid={},pos={},mot={},aabb={},removed={},has_vehicle={},passenger_count={}}}",
            self.kind,
            self.id,
            self.uuid,
            vector(self.position),
            vector(self.motion),
            self.aabb,
            self.removal.unwrap_or("null"),
            self.has_vehicle,
            self.passenger_count
        )
    }
}

/// The platform supplies its ordered chunk and I/O pools.
pub trait WorkerPool {
    fn adjust_thread_count(&mut self, count: i32);
    fn shutdown(&mut self);
    fn join(&mut self, timeout: std::time::Duration) -> bool;
    fn halt(&mut self);
}

pub struct MoonriseCommon<P> {
    pools: Option<(P, P)>,
}

impl<P: WorkerPool> Default for MoonriseCommon<P> {
    fn default() -> Self {
        Self { pools: None }
    }
}

impl<P: WorkerPool> MoonriseCommon<P> {
    /// Reconfiguration reuses the existing pools and therefore their ordered groups.
    pub fn adjust_workers(
        &mut self,
        settings: WorkerSettings,
        create: impl FnOnce(WorkerSettings) -> (P, P),
    ) {
        let (workers, io) = self.pools.get_or_insert_with(|| create(settings));
        workers.adjust_thread_count(settings.worker_threads);
        io.adjust_thread_count(settings.io_threads);
    }

    pub fn pools(&self) -> Option<(&P, &P)> {
        self.pools.as_ref().map(|(workers, io)| (workers, io))
    }

    pub fn halt_executors(&mut self) {
        if let Some((workers, io)) = self.pools.as_mut() {
            for pool in [workers, io] {
                pool.shutdown();
                if !pool.join(std::time::Duration::from_secs(60)) {
                    pool.halt();
                }
            }
        }
    }
}

impl std::fmt::Display for ThreadViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Thread failed main thread check: {}", self.0)
    }
}

impl std::error::Error for ThreadViolation {}
