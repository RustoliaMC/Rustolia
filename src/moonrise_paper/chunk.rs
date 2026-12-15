use super::ChunkPos;
use super::activation::Aabb;
use super::chunk_tasks::ChunkTaskScheduler;
use super::nearby::{NearbyPlayers, PlayerArea, TrackedChunk};
use super::region::Priority;
use std::collections::{HashMap, HashSet};
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChunkStatus {
    Empty,
    StructureStarts,
    StructureReferences,
    Biomes,
    Terrain,
    Features,
    InitializeLight,
    Light,
    Spawn,
    Full,
}
impl ChunkStatus {
    pub const ALL: [Self; 10] = [
        Self::Empty,
        Self::StructureStarts,
        Self::StructureReferences,
        Self::Biomes,
        Self::Terrain,
        Self::Features,
        Self::InitializeLight,
        Self::Light,
        Self::Spawn,
        Self::Full,
    ];
    pub fn next(self) -> Option<Self> {
        Self::ALL.get(self as usize + 1).copied()
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FullChunkStatus {
    #[default]
    Inaccessible,
    Full,
    BlockTicking,
    EntityTicking,
}

pub trait ChunkSystemChunkStep {
    fn required_status_at_radius(&self, radius: usize) -> Option<ChunkStatus>;
}
impl ChunkSystemChunkStep for [ChunkStatus] {
    fn required_status_at_radius(&self, radius: usize) -> Option<ChunkStatus> {
        self.get(radius).copied()
    }
}

pub trait ChunkSystemLevel {
    type EntityLookup;
    type Chunk;
    type Data;
    fn entity_lookup(&self) -> &Self::EntityLookup;
    fn set_entity_lookup(&mut self, lookup: Self::EntityLookup);
    fn full_chunk_if_loaded(&self, pos: ChunkPos) -> Option<&Self::Chunk>;
    fn any_chunk_if_loaded(&self, pos: ChunkPos) -> Option<&Self::Chunk>;
    fn specific_chunk_if_loaded(
        &self,
        pos: ChunkPos,
        least_status: ChunkStatus,
    ) -> Option<&Self::Chunk>;
    fn mid_tick_tasks(&mut self);
    fn chunk_data(&self, pos: ChunkPos) -> Option<&Self::Data>;
    fn request_chunk_data(&mut self, pos: ChunkPos) -> &mut Self::Data;
    fn release_chunk_data(&mut self, pos: ChunkPos);
    fn are_chunks_loaded(&self, from: ChunkPos, to: ChunkPos) -> bool {
        (from.x..=to.x).all(|x| {
            (from.z..=to.z).all(|z| self.full_chunk_if_loaded(ChunkPos::new(x, z)).is_some())
        })
    }
}
pub trait ChunkSystemLevelReader {
    type Chunk;
    type Error;
    fn sync_load_non_full(
        &mut self,
        pos: ChunkPos,
        status: ChunkStatus,
    ) -> Result<Self::Chunk, Self::Error>;
}
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewDistances {
    pub tick: Option<i32>,
    pub load: Option<i32>,
    pub send: Option<i32>,
}
pub type LoadCallback<C> = Box<dyn FnOnce(Vec<C>) + Send>;
pub type EachLoadCallback<C> = Box<dyn FnMut(&C) + Send>;
pub trait ChunkSystemServerLevel: ChunkSystemLevel {
    type SchedulerBackend: super::chunk_tasks::ChunkBackend<Chunk = Self::Chunk>;
    type Controller;
    type Loader;
    fn scheduler(&mut self) -> &mut ChunkTaskScheduler<Self::SchedulerBackend>;
    fn chunk_data_controller(&self) -> &Self::Controller;
    fn poi_data_controller(&self) -> &Self::Controller;
    fn entity_data_controller(&self) -> &Self::Controller;
    fn region_chunk_shift(&self) -> u32;
    fn player_chunk_loader(&self) -> &Self::Loader;
    fn load_chunks_async(
        &mut self,
        min: ChunkPos,
        max: ChunkPos,
        status: ChunkStatus,
        priority: Priority,
        complete: LoadCallback<Self::Chunk>,
        each: Option<EachLoadCallback<Self::Chunk>>,
    );
    fn view_distances(&self) -> &ViewDistances;
    fn last_mid_tick_failure(&self) -> i64;
    fn set_last_mid_tick_failure(&mut self, time: i64);
    fn nearby_players(&self) -> &NearbyPlayers;
    fn loaded_chunks(&self) -> &[Self::Chunk];
    fn ticking_chunks(&self) -> &[Self::Chunk];
    fn entity_ticking_chunks(&self) -> &[Self::Chunk];
    fn issue_emergency_save(&mut self);
}
pub trait ChunkSystemLevelChunk {
    type Holder;
    fn post_processing_done(&self) -> bool;
    fn chunk_holder(&self) -> Option<&Self::Holder>;
    fn set_chunk_holder(&mut self, holder: Option<Self::Holder>);
}
pub trait ChunkSystemSimpleRegionStorage {
    type Storage;
    fn region_storage(&self) -> &Self::Storage;
}
pub trait ChunkSystemSectionStorage: ChunkSystemSimpleRegionStorage {
    fn close(&mut self) -> io::Result<()>;
}
pub trait ChunkSystemPoiManager: ChunkSystemSectionStorage {
    type World;
    type PoiChunk;
    type Chunk;
    fn world(&self) -> &Self::World;
    fn on_unload(&mut self, pos: ChunkPos);
    fn load_poi_chunk(&mut self, chunk: Self::PoiChunk);
    fn check_consistency(&mut self, chunk: &Self::Chunk);
}
pub trait ChunkSystemServerPlayer {
    type Loader;
    fn is_real_player(&self) -> bool;
    fn set_real_player(&mut self, real: bool);
    fn chunk_loader(&self) -> Option<&Self::Loader>;
    fn set_chunk_loader(&mut self, loader: Option<Self::Loader>);
    fn view_distances(&self) -> &ViewDistances;
}
pub trait ChunkSystemMinecraftServer {
    type Error;
    fn set_chunk_system_crash(&mut self, error: Self::Error);
    fn execute_mid_tick_tasks(&mut self);
    fn issue_emergency_save(&mut self);
}
pub trait ChunkSystemServerChunkCache {
    type Chunk;
    type Holder;
    fn set_full_chunk(&mut self, pos: ChunkPos, chunk: Option<Self::Chunk>);
    fn full_chunk_if_loaded(&self, pos: ChunkPos) -> Option<&Self::Chunk>;
    fn chunk_holder_unload(&mut self, holder: &Self::Holder);
}
pub trait ChunkSystemSortedArraySet<T>: Clone {
    fn copy(&self) -> Self;
    fn copy_backing_array(&self) -> Vec<Option<T>>;
    fn replace(&mut self, item: T) -> T;
    fn remove_and_get(&mut self, item: &T) -> Option<T>;
}
#[derive(Debug, Clone)]
pub struct SortedArraySet<T> {
    values: Vec<T>,
    backing_len: usize,
}
impl<T> Default for SortedArraySet<T> {
    fn default() -> Self {
        Self::with_capacity(10)
    }
}
impl<T> SortedArraySet<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            values: Vec::new(),
            backing_len: capacity,
        }
    }
    pub fn values(&self) -> &[T] {
        &self.values
    }
}
impl<T: Ord + Clone> ChunkSystemSortedArraySet<T> for SortedArraySet<T> {
    fn copy(&self) -> Self {
        Self {
            values: self.values.clone(),
            backing_len: self.values.len(),
        }
    }
    fn copy_backing_array(&self) -> Vec<Option<T>> {
        self.values
            .iter()
            .cloned()
            .map(Some)
            .chain(std::iter::repeat_n(
                None,
                self.backing_len - self.values.len(),
            ))
            .collect()
    }
    fn replace(&mut self, item: T) -> T {
        match self.values.binary_search(&item) {
            Ok(index) => std::mem::replace(&mut self.values[index], item),
            Err(index) => {
                if self.values.len() == self.backing_len {
                    self.backing_len = self
                        .backing_len
                        .saturating_add(self.backing_len / 2)
                        .max(self.values.len() + 1);
                }
                self.values.insert(index, item.clone());
                item
            }
        }
    }
    fn remove_and_get(&mut self, item: &T) -> Option<T> {
        self.values
            .binary_search(item)
            .ok()
            .map(|index| self.values.remove(index))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversionKind {
    Poi,
    EntityChunk,
}
pub struct ChunkSystemConverters;
impl ChunkSystemConverters {
    pub fn convert<T, E>(
        data: T,
        kind: ConversionKind,
        version: Option<i32>,
        current: i32,
        fixer: impl FnOnce(ConversionKind, T, i32, i32) -> Result<T, E>,
    ) -> Result<T, E> {
        let default = match kind {
            ConversionKind::Poi => 1945,
            ConversionKind::EntityChunk => -1,
        };
        fixer(kind, data, version.unwrap_or(default), current)
    }
}

pub trait RegionStorage {
    type Data;
    type Read;
    type Write;
    fn read_data(&mut self, pos: ChunkPos) -> io::Result<Self::Read>;
    fn finish_read(&mut self, pos: ChunkPos, read: Self::Read) -> io::Result<Option<Self::Data>>;
    fn start_write(&mut self, pos: ChunkPos, data: Option<&Self::Data>) -> io::Result<Self::Write>;
    fn finish_write(&mut self, pos: ChunkPos, write: Self::Write) -> io::Result<()>;
}
pub trait PositionedEntityData {
    fn stored_position(&self) -> Option<ChunkPos>;
}
pub struct ChunkDataController<S>(pub S);
impl<S: RegionStorage> RegionStorage for ChunkDataController<S> {
    type Data = S::Data;
    type Read = S::Read;
    type Write = S::Write;
    fn read_data(&mut self, pos: ChunkPos) -> io::Result<Self::Read> {
        self.0.read_data(pos)
    }
    fn finish_read(&mut self, pos: ChunkPos, read: Self::Read) -> io::Result<Option<Self::Data>> {
        self.0.finish_read(pos, read)
    }
    fn start_write(&mut self, pos: ChunkPos, data: Option<&Self::Data>) -> io::Result<Self::Write> {
        self.0.start_write(pos, data)
    }
    fn finish_write(&mut self, pos: ChunkPos, write: Self::Write) -> io::Result<()> {
        self.0.finish_write(pos, write)
    }
}
pub struct EntityDataController<S>(pub S);
impl<S: RegionStorage<Data: PositionedEntityData>> RegionStorage for EntityDataController<S> {
    type Data = S::Data;
    type Read = S::Read;
    type Write = S::Write;
    fn read_data(&mut self, pos: ChunkPos) -> io::Result<Self::Read> {
        self.0.read_data(pos)
    }
    fn finish_read(&mut self, pos: ChunkPos, read: Self::Read) -> io::Result<Option<Self::Data>> {
        self.0.finish_read(pos, read)
    }
    fn start_write(&mut self, pos: ChunkPos, data: Option<&Self::Data>) -> io::Result<Self::Write> {
        if data
            .and_then(PositionedEntityData::stored_position)
            .is_some_and(|stored| stored != pos)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "entity data has a different chunk position",
            ));
        }
        self.0.start_write(pos, data)
    }
    fn finish_write(&mut self, pos: ChunkPos, write: Self::Write) -> io::Result<()> {
        self.0.finish_write(pos, write)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl SectionPos {
    pub fn chunk(self) -> ChunkPos {
        ChunkPos::new(self.x, self.z)
    }
}
pub trait ChunkSystemEntity {
    type Data;
    fn id(&self) -> i32;
    fn uuid(&self) -> u128;
    fn bounds(&self) -> Aabb;
    fn hard_colliding(&self) -> bool;
    fn chunk_status(&self) -> FullChunkStatus;
    fn set_chunk_status(&mut self, status: FullChunkStatus);
    fn chunk_data(&self) -> Option<&Self::Data>;
    fn set_chunk_data(&mut self, data: Option<Self::Data>);
    fn section(&self) -> SectionPos;
    fn set_section(&mut self, section: SectionPos);
    fn updating_section_status(&self) -> bool;
    fn set_updating_section_status(&mut self, updating: bool);
    fn has_player_passengers(&self) -> bool;
    fn always_ticking(&self) -> bool {
        false
    }
    fn removed(&self) -> bool {
        false
    }
    fn player_area(&self) -> Option<PlayerArea> {
        None
    }
    fn is_ender_pearl(&self) -> bool {
        false
    }
}
pub trait EntityTrackerEntity {
    type Tracker;
    fn tracked_entity(&self) -> Option<&Self::Tracker>;
    fn set_tracked_entity(&mut self, tracker: Option<Self::Tracker>);
}
pub trait EntityTrackerTrackedEntity {
    fn tick(&mut self, chunk: Option<&TrackedChunk>);
    fn remove_non_tick_thread_players(&mut self);
    fn clear_players(&mut self);
    fn has_players(&self) -> bool;
}
pub trait ChunkSystemEntityGetter<E> {
    fn hard_colliding_entities(
        &self,
        except: Option<i32>,
        bounds: Aabb,
        predicate: impl FnMut(&E) -> bool,
    ) -> Vec<&E>;
}

pub trait EntityLookupHooks<E> {
    fn owns_chunk(&self, _pos: ChunkPos) -> bool {
        true
    }
    fn screen(&mut self, _entity: &E, _from_disk: bool, _event: bool) -> bool {
        true
    }
    fn added(&mut self, _entity: &E) {}
    fn removed(&mut self, _entity: &E) {}
    fn moved(&mut self, _entity: &E, _old: SectionPos, _new: SectionPos) {}
    fn tracking(&mut self, _entity: &E, _start: bool) {}
    fn ticking(&mut self, _entity: &E, _start: bool) {}
    fn register_scheduler(&mut self, _entity: &E, _registered: bool) {}
    fn pearl_ticket(&mut self, _pos: ChunkPos, _entity: i32, _add: bool) {}
}
pub struct NoEntityHooks;
impl<E> EntityLookupHooks<E> for NoEntityHooks {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LookupMode {
    Default,
    Client,
    Server,
}
pub struct EntityLookup<E, H> {
    mode: LookupMode,
    hooks: H,
    entities: HashMap<i32, E>,
    uuids: HashMap<u128, i32>,
    slices: HashMap<ChunkPos, HashSet<i32>>,
    statuses: HashMap<ChunkPos, FullChunkStatus>,
    client_ticking: HashSet<ChunkPos>,
    nearby: Option<NearbyPlayers>,
    pearls: bool,
}
pub struct DefaultEntityLookup<E>(pub EntityLookup<E, NoEntityHooks>);
pub struct ClientEntityLookup<E, H>(pub EntityLookup<E, H>);
pub struct ServerEntityLookup<E, H>(pub EntityLookup<E, H>);

impl<E: ChunkSystemEntity> Default for DefaultEntityLookup<E> {
    fn default() -> Self {
        Self(EntityLookup::new(LookupMode::Default, NoEntityHooks, false))
    }
}
impl<E: ChunkSystemEntity, H: EntityLookupHooks<E>> ClientEntityLookup<E, H> {
    pub fn new(hooks: H) -> Self {
        Self(EntityLookup::new(LookupMode::Client, hooks, false))
    }
    pub fn mark_ticking(&mut self, pos: ChunkPos, ticking: bool) {
        if ticking {
            self.0.client_ticking.insert(pos);
        } else {
            self.0.client_ticking.remove(&pos);
        }
        if self.0.slices.contains_key(&pos) {
            self.0.set_chunk_status(
                pos,
                if ticking {
                    FullChunkStatus::EntityTicking
                } else {
                    FullChunkStatus::Full
                },
            );
        }
    }
}
impl<E: ChunkSystemEntity, H: EntityLookupHooks<E>> ServerEntityLookup<E, H> {
    pub fn new(hooks: H, keep_pearl_tickets: bool) -> Self {
        Self(EntityLookup::new(
            LookupMode::Server,
            hooks,
            keep_pearl_tickets,
        ))
    }
}

fn transition<E: ChunkSystemEntity>(
    hooks: &mut impl EntityLookupHooks<E>,
    entity: &mut E,
    next: FullChunkStatus,
) {
    let old = entity.chunk_status();
    if old == next {
        return;
    }
    entity.set_updating_section_status(true);
    entity.set_chunk_status(next);
    if !entity.always_ticking() {
        if old == FullChunkStatus::EntityTicking && next < old {
            hooks.ticking(entity, false);
        }
        if old >= FullChunkStatus::Full && next == FullChunkStatus::Inaccessible {
            hooks.tracking(entity, false);
        }
        if old == FullChunkStatus::Inaccessible && next >= FullChunkStatus::Full {
            hooks.tracking(entity, true);
        }
        if old < FullChunkStatus::EntityTicking && next == FullChunkStatus::EntityTicking {
            hooks.ticking(entity, true);
        }
    }
    entity.set_updating_section_status(false);
}

impl<E: ChunkSystemEntity, H: EntityLookupHooks<E>> EntityLookup<E, H> {
    fn new(mode: LookupMode, hooks: H, pearls: bool) -> Self {
        Self {
            mode,
            hooks,
            entities: HashMap::new(),
            uuids: HashMap::new(),
            slices: HashMap::new(),
            statuses: HashMap::new(),
            client_ticking: HashSet::new(),
            nearby: (mode == LookupMode::Server).then(NearbyPlayers::default),
            pearls,
        }
    }
    fn status(&self, pos: ChunkPos) -> FullChunkStatus {
        self.statuses.get(&pos).copied().unwrap_or(match self.mode {
            LookupMode::Server => FullChunkStatus::Inaccessible,
            LookupMode::Client if self.client_ticking.contains(&pos) => {
                FullChunkStatus::EntityTicking
            }
            _ => FullChunkStatus::Full,
        })
    }
    pub fn set_chunk_status(&mut self, pos: ChunkPos, status: FullChunkStatus) {
        if !self.hooks.owns_chunk(pos) {
            return;
        }
        self.statuses.insert(pos, status);
        if let Some(slice) = self.slices.get(&pos) {
            for id in slice {
                if let Some(entity) = self.entities.get_mut(id) {
                    transition(&mut self.hooks, entity, status);
                }
            }
        }
    }
    pub fn nearby_players(&self) -> Option<&NearbyPlayers> {
        self.nearby.as_ref()
    }
    pub fn all(&self) -> impl Iterator<Item = &E> {
        self.entities.values()
    }
    pub fn get(&self, id: i32) -> Option<&E> {
        self.entities
            .get(&id)
            .filter(|e| e.always_ticking() || e.chunk_status() >= FullChunkStatus::Full)
    }
    pub fn by_uuid(&self, uuid: u128) -> Option<&E> {
        self.get(*self.uuids.get(&uuid)?)
    }
    pub fn in_chunk(&self, pos: ChunkPos) -> impl Iterator<Item = &E> {
        self.slices
            .get(&pos)
            .into_iter()
            .flatten()
            .filter_map(|id| self.entities.get(id))
    }
    pub fn add(&mut self, mut entity: E, from_disk: bool, event: bool) -> bool {
        let id = entity.id();
        let uuid = entity.uuid();
        let pos = entity.section().chunk();
        if !self.hooks.owns_chunk(pos)
            || entity.removed()
            || entity.updating_section_status()
            || self.entities.contains_key(&id)
            || self.uuids.contains_key(&uuid)
            || !self.hooks.screen(&entity, from_disk, event)
        {
            return false;
        }
        if let (Some(nearby), Some(mut area)) = (&mut self.nearby, entity.player_area()) {
            area.center = pos;
            if nearby.add_player(id as u64, area).is_err() {
                return false;
            }
        }
        if self.pearls && entity.is_ender_pearl() {
            self.hooks.pearl_ticket(pos, id, true);
        }
        if self.mode == LookupMode::Server {
            self.hooks.register_scheduler(&entity, true);
        }
        self.hooks.added(&entity);
        let status = self.status(pos);
        transition(&mut self.hooks, &mut entity, status);
        if entity.always_ticking() {
            self.hooks.tracking(&entity, true);
            self.hooks.ticking(&entity, true);
        }
        self.slices.entry(pos).or_default().insert(id);
        self.uuids.insert(uuid, id);
        self.entities.insert(id, entity);
        true
    }
    fn detach(&mut self, id: i32, pos: ChunkPos) {
        if let Some(slice) = self.slices.get_mut(&pos) {
            slice.remove(&id);
            if slice.is_empty() && self.mode != LookupMode::Server {
                self.slices.remove(&pos);
                self.statuses.remove(&pos);
            }
        }
    }
    pub fn move_entity(&mut self, id: i32, new: SectionPos) -> bool {
        let Some(entity) = self.entities.get(&id) else {
            return false;
        };
        if entity.updating_section_status() {
            return false;
        }
        let (old, area, pearl) = (
            entity.section(),
            entity.player_area(),
            entity.is_ender_pearl(),
        );
        if !self.hooks.owns_chunk(old.chunk()) || !self.hooks.owns_chunk(new.chunk()) {
            return false;
        }
        if old == new {
            return true;
        }
        if old.chunk() != new.chunk() {
            if let (Some(nearby), Some(mut area)) = (&mut self.nearby, area) {
                area.center = new.chunk();
                if nearby.tick_player(id as u64, area).is_err() {
                    return false;
                }
            }
            if self.pearls && pearl {
                self.hooks.pearl_ticket(old.chunk(), id, false);
                self.hooks.pearl_ticket(new.chunk(), id, true);
            }
            self.detach(id, old.chunk());
            self.slices.entry(new.chunk()).or_default().insert(id);
        }
        let status = self.status(new.chunk());
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.set_section(new);
            self.hooks.moved(entity, old, new);
            transition(&mut self.hooks, entity, status);
        }
        true
    }
    pub fn remove(&mut self, id: i32) -> Option<E> {
        let entity = self.entities.get(&id)?;
        if entity.updating_section_status() {
            return None;
        }
        let pos = entity.section().chunk();
        if !self.hooks.owns_chunk(pos) {
            return None;
        }
        let mut entity = self.entities.remove(&id)?;
        self.uuids.remove(&entity.uuid());
        self.detach(id, pos);
        if let Some(nearby) = &mut self.nearby {
            nearby.remove_player(id as u64);
        }
        if self.pearls && entity.is_ender_pearl() {
            self.hooks.pearl_ticket(pos, id, false);
        }
        if self.mode == LookupMode::Server {
            self.hooks.register_scheduler(&entity, false);
        }
        transition(&mut self.hooks, &mut entity, FullChunkStatus::Inaccessible);
        if entity.always_ticking() {
            self.hooks.ticking(&entity, false);
            self.hooks.tracking(&entity, false);
        }
        self.hooks.removed(&entity);
        Some(entity)
    }
}
impl<E: ChunkSystemEntity, H: EntityLookupHooks<E>> ChunkSystemEntityGetter<E>
    for EntityLookup<E, H>
{
    fn hard_colliding_entities(
        &self,
        except: Option<i32>,
        bounds: Aabb,
        mut predicate: impl FnMut(&E) -> bool,
    ) -> Vec<&E> {
        self.entities
            .values()
            .filter(|e| {
                Some(e.id()) != except
                    && (e.always_ticking() || e.chunk_status() >= FullChunkStatus::Full)
                    && e.hard_colliding()
                    && bounds.intersects(e.bounds())
                    && predicate(e)
            })
            .collect()
    }
}

pub trait TrackingHooks {
    fn can_track(&mut self, player: u64) -> bool;
    fn owns_player(&self, player: u64) -> bool;
    fn start_tracking(&mut self, player: u64);
    fn stop_tracking(&mut self, player: u64);
}

pub struct TrackedEntity<H> {
    pub hooks: H,
    seen_by: HashSet<u64>,
    last_chunk: Option<(u64, u64)>,
}

impl<H: TrackingHooks> TrackedEntity<H> {
    pub fn new(hooks: H) -> Self {
        Self {
            hooks,
            seen_by: HashSet::new(),
            last_chunk: None,
        }
    }
    pub fn seen_by(&self) -> &HashSet<u64> {
        &self.seen_by
    }
    fn remove(&mut self, player: u64) {
        if self.seen_by.remove(&player) {
            self.hooks.stop_tracking(player);
        }
    }
}

impl<H: TrackingHooks> EntityTrackerTrackedEntity for TrackedEntity<H> {
    fn tick(&mut self, chunk: Option<&TrackedChunk>) {
        use super::nearby::NearbyMapType;
        let Some((chunk, players)) = chunk.and_then(|chunk| {
            chunk
                .players(NearbyMapType::ViewDistance)
                .map(|players| (chunk, players))
        }) else {
            self.clear_players();
            return;
        };
        let marker = (chunk.identity(), chunk.update_count);
        for &player in players {
            if self.hooks.can_track(player) {
                if self.seen_by.insert(player) {
                    self.hooks.start_tracking(player);
                }
            } else {
                self.remove(player);
            }
        }
        if self.last_chunk != Some(marker) {
            self.last_chunk = Some(marker);
            let leaving: Vec<_> = self
                .seen_by
                .iter()
                .copied()
                .filter(|player| !players.contains(player))
                .collect();
            for player in leaving {
                self.remove(player);
            }
        }
    }
    fn remove_non_tick_thread_players(&mut self) {
        let unowned: Vec<_> = self
            .seen_by
            .iter()
            .copied()
            .filter(|&player| !self.hooks.owns_player(player))
            .collect();
        for player in unowned {
            self.remove(player);
        }
    }
    fn clear_players(&mut self) {
        self.last_chunk = None;
        for player in self.seen_by.drain() {
            self.hooks.stop_tracking(player);
        }
    }
    fn has_players(&self) -> bool {
        !self.seen_by.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Entity {
        id: i32,
        x: i32,
        status: FullChunkStatus,
        updating: bool,
        pearl: bool,
        player: bool,
    }
    impl ChunkSystemEntity for Entity {
        type Data = ();
        fn id(&self) -> i32 {
            self.id
        }
        fn uuid(&self) -> u128 {
            self.id as u128
        }
        fn bounds(&self) -> Aabb {
            Aabb::new([0.0; 3], [1.0; 3]).unwrap()
        }
        fn hard_colliding(&self) -> bool {
            true
        }
        fn chunk_status(&self) -> FullChunkStatus {
            self.status
        }
        fn set_chunk_status(&mut self, status: FullChunkStatus) {
            self.status = status;
        }
        fn chunk_data(&self) -> Option<&()> {
            None
        }
        fn set_chunk_data(&mut self, _: Option<()>) {}
        fn section(&self) -> SectionPos {
            SectionPos {
                x: self.x,
                y: 0,
                z: 0,
            }
        }
        fn set_section(&mut self, section: SectionPos) {
            self.x = section.x;
        }
        fn updating_section_status(&self) -> bool {
            self.updating
        }
        fn set_updating_section_status(&mut self, updating: bool) {
            self.updating = updating;
        }
        fn has_player_passengers(&self) -> bool {
            false
        }
        fn always_ticking(&self) -> bool {
            self.player
        }
        fn player_area(&self) -> Option<PlayerArea> {
            self.player.then_some(PlayerArea {
                center: self.section().chunk(),
                tick_view_distance: 4,
                view_distance: 4,
            })
        }
        fn is_ender_pearl(&self) -> bool {
            self.pearl
        }
    }
    #[derive(Default)]
    struct Hooks {
        tickets: Vec<(ChunkPos, i32, bool)>,
        ticking: Vec<(i32, bool)>,
    }
    impl EntityLookupHooks<Entity> for Hooks {
        fn pearl_ticket(&mut self, pos: ChunkPos, id: i32, add: bool) {
            self.tickets.push((pos, id, add));
        }
        fn ticking(&mut self, entity: &Entity, start: bool) {
            self.ticking.push((entity.id, start));
        }
    }
    #[test]
    fn client_ticking_marks_survive_entity_slice_removal() {
        let mut lookup = ClientEntityLookup::new(Hooks::default());
        let pos = ChunkPos::default();
        lookup.mark_ticking(pos, true);
        assert!(lookup.0.add(
            Entity {
                id: 1,
                ..Entity::default()
            },
            false,
            true
        ));
        assert_eq!(
            lookup.0.get(1).unwrap().status,
            FullChunkStatus::EntityTicking
        );
        lookup.0.remove(1).unwrap();
        assert!(lookup.0.add(
            Entity {
                id: 2,
                ..Entity::default()
            },
            false,
            true
        ));
        lookup.mark_ticking(pos, false);
        assert_eq!(lookup.0.get(2).unwrap().status, FullChunkStatus::Full);
        assert_eq!(
            lookup.0.hooks.ticking,
            [(1, true), (1, false), (2, true), (2, false)]
        );
    }
    #[test]
    fn server_lookup_tracks_players_and_moves_nonexpiring_pearl_ticket() {
        let mut lookup = ServerEntityLookup::new(Hooks::default(), true).0;
        let pos = ChunkPos::default();
        assert!(lookup.add(
            Entity {
                id: 1,
                player: true,
                ..Entity::default()
            },
            false,
            true
        ));
        assert!(lookup.add(
            Entity {
                id: 2,
                pearl: true,
                ..Entity::default()
            },
            false,
            true
        ));
        assert!(lookup.get(1).is_some());
        assert!(lookup.get(2).is_none());
        let new = SectionPos { x: 1, y: 0, z: 0 };
        assert!(lookup.move_entity(2, new));
        assert!(lookup.move_entity(1, new));
        assert!(lookup.remove(2).is_some());
        assert_eq!(
            lookup.hooks.tickets,
            [
                (pos, 2, true),
                (pos, 2, false),
                (new.chunk(), 2, true),
                (new.chunk(), 2, false)
            ]
        );
        assert_eq!(
            lookup.nearby_players().unwrap().players(
                new.chunk(),
                super::super::nearby::NearbyMapType::ViewDistance
            ),
            Some(&[1][..])
        );
    }
}
