//! Incremental light graphs, light section snapshots and sky source heights.

use crate::phys::BlockPos;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

type LayerCacheEntry = (SectionPos, Arc<DataLayer>);

pub type SectionPos = [i32; 3];
pub type ChunkColumn = [i32; 2];

pub trait LightEventListener {
    fn check_block(&mut self, pos: BlockPos);
    fn has_light_work(&self) -> bool;
    fn run_light_updates(&mut self) -> usize;
    fn update_section_status(&mut self, section: SectionPos, empty: bool);
    fn set_light_enabled(&mut self, column: ChunkColumn, enabled: bool);
    fn propagate_light_sources(&mut self, column: ChunkColumn);

    fn update_block_section_status(&mut self, pos: BlockPos, empty: bool) {
        self.update_section_status(pos.map(|coordinate| coordinate.div_euclid(16)), empty);
    }
}

pub trait LayerLightEventListener: LightEventListener {
    fn data_layer(&self, section: SectionPos) -> Option<&DataLayer>;
    fn light_value(&self, pos: BlockPos) -> u8;
}

pub struct DummyLightLayerEventListener;

impl LightEventListener for DummyLightLayerEventListener {
    fn check_block(&mut self, _: BlockPos) {}
    fn has_light_work(&self) -> bool {
        false
    }
    fn run_light_updates(&mut self) -> usize {
        0
    }
    fn update_section_status(&mut self, _: SectionPos, _: bool) {}
    fn set_light_enabled(&mut self, _: ChunkColumn, _: bool) {}
    fn propagate_light_sources(&mut self, _: ChunkColumn) {}
}

impl LayerLightEventListener for DummyLightLayerEventListener {
    fn data_layer(&self, _: SectionPos) -> Option<&DataLayer> {
        None
    }
    fn light_value(&self, _: BlockPos) -> u8 {
        0
    }
}

/// Nibbles indexed in X, Z, Y order, with a compact homogeneous representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataLayer {
    Uniform(u8),
    Packed(Box<[u8; 2048]>),
}

impl Default for DataLayer {
    fn default() -> Self {
        Self::Uniform(0)
    }
}

impl DataLayer {
    fn index([x, y, z]: BlockPos) -> usize {
        ((y & 15) * 256 + (z & 15) * 16 + (x & 15)) as usize
    }

    pub fn get(&self, pos: BlockPos) -> u8 {
        let index = Self::index(pos);
        match self {
            Self::Uniform(value) => value & 15,
            Self::Packed(bytes) => (bytes[index / 2] >> (4 * (index % 2))) & 15,
        }
    }

    pub fn set(&mut self, pos: BlockPos, value: u8) {
        let value = value & 15;
        if let Self::Uniform(old) = self {
            let old = *old & 15;
            if value == old {
                return;
            }
            *self = Self::Packed(Box::new([old | old << 4; 2048]));
        }
        if let Self::Packed(bytes) = self {
            let index = Self::index(pos);
            let shift = 4 * (index % 2);
            bytes[index / 2] = (bytes[index / 2] & !(15 << shift)) | (value << shift);
        }
    }

    fn repeat_bottom(&self) -> Self {
        match self {
            Self::Uniform(_) => self.clone(),
            Self::Packed(input) => {
                let mut bytes = Box::new([0; 2048]);
                for plane in bytes.as_chunks_mut::<128>().0 {
                    plane.copy_from_slice(&input[..128]);
                }
                Self::Packed(bytes)
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct DataLayerStorageMap {
    layers: HashMap<SectionPos, Arc<DataLayer>>,
    // The updating map has a local two-entry read cache. Published copies need no cache.
    cache: Option<[Option<LayerCacheEntry>; 2]>,
}

impl DataLayerStorageMap {
    pub fn new() -> Self {
        Self {
            cache: Some([None, None]),
            ..Self::default()
        }
    }
    pub fn get(&self, section: SectionPos) -> Option<&DataLayer> {
        self.layers.get(&section).map(Arc::as_ref)
    }
    pub fn has_layer(&self, section: SectionPos) -> bool {
        self.layers.contains_key(&section)
    }

    pub fn get_cached(&mut self, section: SectionPos) -> Option<&DataLayer> {
        if let Some(cache) = &mut self.cache {
            let index = cache
                .iter()
                .position(|slot| slot.as_ref().is_some_and(|(pos, _)| *pos == section))
                .unwrap_or_else(|| {
                    if let Some(layer) = self.layers.get(&section) {
                        cache[1] = cache[0].take();
                        cache[0] = Some((section, Arc::clone(layer)));
                    }
                    0
                });
            return cache[index]
                .as_ref()
                .filter(|(pos, _)| *pos == section)
                .map(|(_, layer)| layer.as_ref());
        }
        self.layers.get(&section).map(Arc::as_ref)
    }

    pub fn clear_cache(&mut self) {
        if let Some(cache) = &mut self.cache {
            *cache = [None, None];
        }
    }

    pub fn disable_cache(&mut self) {
        self.cache = None;
    }

    pub fn set_layer(&mut self, section: SectionPos, layer: Arc<DataLayer>) {
        self.clear_cache();
        self.layers.insert(section, layer);
    }

    pub fn remove_layer(&mut self, section: SectionPos) -> Option<Arc<DataLayer>> {
        self.clear_cache();
        self.layers.remove(&section)
    }

    pub fn copy_data_layer(&mut self, section: SectionPos) -> Option<&mut DataLayer> {
        self.clear_cache();
        self.layers.get_mut(&section).map(Arc::make_mut)
    }
}

#[derive(Default)]
struct OrderedKeys {
    ids: HashMap<i64, u64>,
    order: BTreeMap<u64, i64>,
    next: u64,
}

impl OrderedKeys {
    fn insert(&mut self, key: i64) {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.ids.entry(key) {
            self.order.insert(self.next, key);
            entry.insert(self.next);
            self.next += 1;
        }
    }

    fn remove(&mut self, key: i64) {
        if let Some(id) = self.ids.remove(&key) {
            self.order.remove(&id);
        }
    }

    fn first(&self) -> Option<i64> {
        self.order.first_key_value().map(|(_, &key)| key)
    }
}

pub struct LeveledPriorityQueue {
    levels: Vec<OrderedKeys>,
    nonempty: std::collections::BTreeSet<u8>,
}

impl LeveledPriorityQueue {
    pub fn new(level_count: u8) -> Self {
        Self {
            levels: (0..level_count).map(|_| OrderedKeys::default()).collect(),
            nonempty: Default::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nonempty.is_empty()
    }

    pub fn enqueue(&mut self, node: i64, level: u8) {
        self.levels[usize::from(level)].insert(node);
        self.nonempty.insert(level);
    }

    pub fn dequeue(&mut self, node: i64, level: u8) {
        let queue = &mut self.levels[usize::from(level)];
        queue.remove(node);
        if queue.order.is_empty() {
            self.nonempty.remove(&level);
        }
    }

    pub fn pop_first(&mut self) -> Option<i64> {
        let level = *self.nonempty.first()?;
        let node = self.levels[usize::from(level)].first().unwrap();
        self.dequeue(node, level);
        Some(node)
    }
}

/// Groups packed block positions into 4×4×4 cubes, with FIFO cube order.
#[derive(Default)]
pub struct SpatialLongSet {
    order: OrderedKeys,
    cubes: HashMap<i64, u64>,
}

impl SpatialLongSet {
    const MASK: i64 = (3 << 38) | (3 << 12) | 3;

    fn key(pos: i64) -> (i64, u32) {
        (
            pos & !Self::MASK,
            (((pos >> 38 & 3) << 4) | ((pos >> 12 & 3) << 2) | (pos & 3)) as u32,
        )
    }

    pub fn is_empty(&self) -> bool {
        self.cubes.is_empty()
    }

    /// Returns whether the position was already present, as in Canvas.
    pub fn add(&mut self, pos: i64) -> bool {
        let (cube, index) = Self::key(pos);
        self.order.insert(cube);
        let bits = self.cubes.entry(cube).or_default();
        let mask = 1 << index;
        let existed = *bits & mask != 0;
        *bits |= mask;
        existed
    }

    pub fn remove(&mut self, pos: i64) -> bool {
        let (cube, index) = Self::key(pos);
        let Some(bits) = self.cubes.get_mut(&cube) else {
            return false;
        };
        let mask = 1 << index;
        let existed = *bits & mask != 0;
        *bits &= !mask;
        if *bits == 0 {
            self.cubes.remove(&cube);
            self.order.remove(cube);
        }
        existed
    }

    pub fn pop_first(&mut self) -> Option<i64> {
        let cube = self.order.first()?;
        let index = i64::from(self.cubes[&cube].trailing_zeros());
        let key = cube | ((index >> 4) << 38) | ((index >> 2 & 3) << 12) | (index & 3);
        self.remove(key);
        Some(key)
    }
}

pub trait LightGraph {
    fn level(&self, node: i64) -> i32;
    fn set_level(&mut self, node: i64, level: u8);
    fn computed_level(&self, node: i64, known_parent: i64, known_level_from_parent: u8) -> i32;
    fn level_from_neighbor(&self, from: i64, to: i64, from_level: u8) -> i32;
    fn check_neighbors_after_update(
        &mut self,
        queue: &mut DynamicGraphMinFixedPoint,
        node: i64,
        level: u8,
        only_decrease: bool,
    );
    fn is_source(&self, node: i64) -> bool {
        node == DynamicGraphMinFixedPoint::SOURCE
    }
}

pub struct DynamicGraphMinFixedPoint {
    maximum: u8,
    queue: LeveledPriorityQueue,
    computed: HashMap<i64, u8>,
}

impl DynamicGraphMinFixedPoint {
    pub const SOURCE: i64 = i64::MAX;

    pub fn new(level_count: u8) -> Self {
        assert!((1..254).contains(&level_count));
        Self {
            maximum: level_count - 1,
            queue: LeveledPriorityQueue::new(level_count),
            computed: HashMap::new(),
        }
    }

    fn clamp(&self, level: i32) -> u8 {
        level.clamp(0, i32::from(self.maximum)) as u8
    }
    pub fn has_work(&self) -> bool {
        !self.queue.is_empty()
    }
    pub fn queue_size(&self) -> usize {
        self.computed.len()
    }

    pub fn remove_if(&mut self, graph: &impl LightGraph, mut predicate: impl FnMut(i64) -> bool) {
        self.computed.retain(|&node, target| {
            if !predicate(node) {
                return true;
            }
            let actual = graph.level(node).clamp(0, i32::from(self.maximum)) as u8;
            self.queue.dequeue(node, actual.min(*target));
            false
        });
    }

    pub fn check_node(&mut self, graph: &impl LightGraph, node: i64) {
        self.check_edge(graph, node, node, i32::from(self.maximum), false);
    }

    pub fn check_edge(
        &mut self,
        graph: &impl LightGraph,
        from: i64,
        to: i64,
        level_from: i32,
        only_decreased: bool,
    ) {
        if graph.is_source(to) {
            return;
        }
        let level = self.clamp(graph.level(to));
        let queued = self.computed.get(&to).copied();
        let old = queued.unwrap_or(level);
        let from_level = self.clamp(level_from);
        let new = if only_decreased {
            old.min(from_level)
        } else {
            self.clamp(graph.computed_level(to, from, from_level))
        };
        if let Some(old) = queued
            && (new == level || level.min(old) != level.min(new))
        {
            self.queue.dequeue(to, level.min(old));
        }
        if new == level {
            self.computed.remove(&to);
        } else {
            self.queue.enqueue(to, level.min(new));
            self.computed.insert(to, new);
        }
    }

    pub fn check_neighbor(
        &mut self,
        graph: &impl LightGraph,
        from: i64,
        to: i64,
        level: u8,
        only_decreased: bool,
    ) {
        let from_level = self.clamp(graph.level_from_neighbor(from, to, level));
        if only_decreased {
            self.check_edge(graph, from, to, i32::from(from_level), true);
        } else if from_level
            == self
                .computed
                .get(&to)
                .copied()
                .unwrap_or_else(|| self.clamp(graph.level(to)))
        {
            self.check_edge(graph, from, to, i32::from(self.maximum), false);
        }
    }

    pub fn run_updates(&mut self, graph: &mut impl LightGraph, mut budget: usize) -> usize {
        while budget > 0 {
            let Some(node) = self.queue.pop_first() else {
                break;
            };
            budget -= 1;
            let current = self.clamp(graph.level(node));
            let target = self.computed.remove(&node).unwrap();
            if target < current {
                graph.set_level(node, target);
                graph.check_neighbors_after_update(self, node, target, true);
            } else if target > current {
                graph.set_level(node, self.maximum);
                if target != self.maximum {
                    self.queue.enqueue(node, target);
                    self.computed.insert(node, target);
                }
                graph.check_neighbors_after_update(self, node, current, false);
            }
        }
        budget
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectionType {
    Empty,
    LightOnly,
    LightAndData,
}

impl SectionType {
    pub fn display(self) -> &'static str {
        match self {
            Self::Empty => "2",
            Self::LightOnly => "1",
            Self::LightAndData => "0",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightLayer {
    Block,
    Sky,
}

pub struct LayerLightSectionStorage {
    pub layer: LightLayer,
    states: HashMap<SectionPos, u8>,
    enabled: HashSet<ChunkColumn>,
    updating: DataLayerStorageMap,
    visible: Arc<DataLayerStorageMap>,
    queued: HashMap<SectionPos, Arc<DataLayer>>,
    retain: HashSet<ChunkColumn>,
    to_remove: HashSet<SectionPos>,
    affected: HashSet<SectionPos>,
    changed: bool,
    inconsistent: bool,
    bottom: i32,
    tops: HashMap<ChunkColumn, i32>,
    visible_tops: HashMap<ChunkColumn, i32>,
}

fn column([x, _, z]: SectionPos) -> ChunkColumn {
    [x, z]
}

fn around([x, y, z]: SectionPos) -> impl Iterator<Item = SectionPos> {
    (-1..=1).flat_map(move |dx| {
        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| [x + dx, y + dy, z + dz]))
    })
}

impl LayerLightSectionStorage {
    pub fn new(layer: LightLayer) -> Self {
        Self {
            layer,
            states: HashMap::new(),
            enabled: HashSet::new(),
            updating: DataLayerStorageMap::new(),
            visible: Arc::default(),
            queued: HashMap::new(),
            retain: HashSet::new(),
            to_remove: HashSet::new(),
            affected: HashSet::new(),
            changed: false,
            inconsistent: false,
            bottom: i32::MAX,
            tops: HashMap::new(),
            visible_tops: HashMap::new(),
        }
    }

    pub fn section_type(&self, section: SectionPos) -> SectionType {
        match self.states.get(&section).copied().unwrap_or(0) {
            0 => SectionType::Empty,
            1..=26 => SectionType::LightOnly,
            _ => SectionType::LightAndData,
        }
    }

    pub fn snapshot(&self) -> Arc<DataLayerStorageMap> {
        Arc::clone(&self.visible)
    }
    pub fn storing_light(&self, section: SectionPos) -> bool {
        self.updating.has_layer(section)
    }
    pub fn has_inconsistencies(&self) -> bool {
        self.inconsistent
    }
    pub fn light_enabled(&self, col: ChunkColumn) -> bool {
        self.enabled.contains(&col)
    }
    pub fn set_light_enabled(&mut self, col: ChunkColumn, enable: bool) {
        if enable {
            self.enabled.insert(col);
        } else {
            self.enabled.remove(&col);
        }
    }
    pub fn retain_data(&mut self, col: ChunkColumn, retain: bool) {
        if retain {
            self.retain.insert(col);
        } else {
            self.retain.remove(&col);
        }
    }

    pub fn queue_section_data(&mut self, section: SectionPos, data: Option<Arc<DataLayer>>) {
        if let Some(data) = data {
            self.queued.insert(section, data);
            self.inconsistent = true;
        } else {
            self.queued.remove(&section);
        }
    }

    pub fn data_layer(&self, section: SectionPos) -> Option<&DataLayer> {
        self.queued
            .get(&section)
            .map(Arc::as_ref)
            .or_else(|| self.visible.get(section))
    }

    pub fn stored_level(&self, pos: BlockPos) -> Option<u8> {
        self.updating
            .get(pos.map(|v| v.div_euclid(16)))
            .map(|data| data.get(pos))
    }

    pub fn set_stored_level(&mut self, pos: BlockPos, level: u8) -> bool {
        let section = pos.map(|v| v.div_euclid(16));
        let Some(data) = self.updating.copy_data_layer(section) else {
            return false;
        };
        data.set(pos, level);
        self.changed = true;
        let axes = pos.map(|v| {
            [
                v.saturating_sub(1).div_euclid(16),
                v.saturating_add(1).div_euclid(16),
            ]
        });
        for x in axes[0][0]..=axes[0][1] {
            for y in axes[1][0]..=axes[1][1] {
                for z in axes[2][0]..=axes[2][1] {
                    self.affected.insert([x, y, z]);
                }
            }
        }
        true
    }

    pub fn update_section_status(&mut self, section: SectionPos, empty: bool) {
        let state = self.states.get(&section).copied().unwrap_or(0);
        let new = if empty { state & 31 } else { state | 32 };
        if state == new {
            return;
        }
        self.set_state(section, new);
        for neighbor in around(section).filter(|pos| *pos != section) {
            let old = self.states.get(&neighbor).copied().unwrap_or(0);
            self.set_state(neighbor, if empty { old - 1 } else { old + 1 });
        }
    }

    fn set_state(&mut self, section: SectionPos, new: u8) {
        if new == 0 {
            if self.states.remove(&section).is_some() {
                self.to_remove.insert(section);
                self.inconsistent = true;
            }
        } else if self.states.insert(section, new).is_none() && !self.to_remove.remove(&section) {
            let col = column(section);
            let [x, y, z] = section;
            let data = self.queued.get(&section).cloned().unwrap_or_else(|| {
                let initial = if self.layer == LightLayer::Sky {
                    let inherited = self.tops.get(&col).and_then(|&top| {
                        (y + 1..top).find_map(|above| self.updating.get([x, above, z]))
                    });
                    inherited.map_or_else(
                        || DataLayer::Uniform(if self.light_enabled(col) { 15 } else { 0 }),
                        DataLayer::repeat_bottom,
                    )
                } else {
                    DataLayer::default()
                };
                Arc::new(initial)
            });
            self.updating.set_layer(section, data);
            if self.layer == LightLayer::Sky {
                self.bottom = self.bottom.min(y);
                let top = self.tops.entry(col).or_insert(y + 1);
                *top = (*top).max(y + 1);
            }
            self.changed = true;
            self.inconsistent = true;
            self.affected.extend(around(section));
        }
    }

    pub fn reconcile(&mut self) {
        if !self.inconsistent {
            return;
        }
        self.inconsistent = false;
        let removed: Vec<_> = self.to_remove.drain().collect();
        for &section in &removed {
            let queued = self.queued.remove(&section);
            let stored = self.updating.remove_layer(section);
            if self.retain.contains(&column(section))
                && let Some(data) = queued.or(stored)
            {
                self.queued.insert(section, data);
            }
            self.changed = true;
        }
        if self.layer == LightLayer::Sky {
            for [x, y, z] in removed {
                let col = [x, z];
                if self.tops.get(&col) == Some(&(y + 1)) {
                    if let Some(top) = (self.bottom..y)
                        .rev()
                        .find(|&below| self.updating.has_layer([x, below, z]))
                    {
                        self.tops.insert(col, top + 1);
                    } else {
                        self.tops.remove(&col);
                    }
                }
            }
        }
        self.queued.retain(|&section, data| {
            if let Some(current) = self.updating.layers.get(&section) {
                if !Arc::ptr_eq(current, data) {
                    self.updating.set_layer(section, Arc::clone(data));
                    self.changed = true;
                }
                false
            } else {
                true
            }
        });
    }

    pub fn publish(&mut self, mut notify: impl FnMut(LightLayer, SectionPos)) {
        if self.changed {
            let mut snapshot = self.updating.clone();
            snapshot.disable_cache();
            self.visible = Arc::new(snapshot);
            self.visible_tops.clone_from(&self.tops);
            self.changed = false;
        }
        for section in self.affected.drain() {
            notify(self.layer, section);
        }
    }
}

#[derive(Clone)]
pub struct BlockLightSectionStorage;

impl BlockLightSectionStorage {
    pub fn storage() -> LayerLightSectionStorage {
        LayerLightSectionStorage::new(LightLayer::Block)
    }

    pub fn light_value(storage: &LayerLightSectionStorage, pos: BlockPos) -> u8 {
        storage
            .visible
            .get(pos.map(|v| v.div_euclid(16)))
            .map_or(0, |layer| layer.get(pos))
    }
}

pub struct SkyLightSectionStorage;

impl SkyLightSectionStorage {
    pub fn storage() -> LayerLightSectionStorage {
        LayerLightSectionStorage::new(LightLayer::Sky)
    }

    pub fn light_value(storage: &LayerLightSectionStorage, pos: BlockPos, updating: bool) -> u8 {
        let [x, y, z] = pos.map(|v| v.div_euclid(16));
        let col = [x, z];
        let (map, tops) = if updating {
            (&storage.updating, &storage.tops)
        } else {
            (storage.visible.as_ref(), &storage.visible_tops)
        };
        if let Some(&top) = tops.get(&col).filter(|&&top| y < top) {
            if let Some(layer) = map.get([x, y, z]) {
                return layer.get(pos);
            }
            (y + 1..top)
                .find_map(|above| map.get([x, above, z]))
                .map_or(15, |layer| layer.get([pos[0], 0, pos[2]]))
        } else if updating && !storage.light_enabled(col) {
            0
        } else {
            15
        }
    }

    pub fn top_section(storage: &LayerLightSectionStorage, col: ChunkColumn) -> i32 {
        storage.tops.get(&col).copied().unwrap_or(storage.bottom)
    }

    pub fn bottom_section(storage: &LayerLightSectionStorage) -> i32 {
        storage.bottom
    }
}

pub struct ChunkSkyLightSources {
    below_world: i32,
    heights: [i32; 256],
}

impl ChunkSkyLightSources {
    pub const NEGATIVE_INFINITY: i32 = i32::MIN;

    pub fn new(min_y: i32) -> Self {
        let below_world = min_y
            .checked_sub(1)
            .expect("sky light minimum must have a lower sentinel");
        Self {
            below_world,
            heights: [below_world; 256],
        }
    }

    fn index(x: i32, z: i32) -> usize {
        (x.rem_euclid(16) + 16 * z.rem_euclid(16)) as usize
    }

    /// The edge callback tests the lower block's dampening and the two opposing faces.
    pub fn fill_from(
        &mut self,
        origin: ChunkColumn,
        top_y: i32,
        mut occluded: impl FnMut(BlockPos, BlockPos) -> bool,
    ) {
        for z in 0..16 {
            for x in 0..16 {
                self.heights[Self::index(x, z)] = (self.below_world + 2..=top_y)
                    .rev()
                    .find(|&y| {
                        occluded(
                            [origin[0] + x, y, origin[1] + z],
                            [origin[0] + x, y - 1, origin[1] + z],
                        )
                    })
                    .unwrap_or(self.below_world);
            }
        }
    }

    pub fn update(
        &mut self,
        [x, y, z]: BlockPos,
        mut occluded: impl FnMut(BlockPos, BlockPos) -> bool,
    ) -> bool {
        let index = Self::index(x, z);
        let old = self.heights[index];
        if y + 1 < old {
            return false;
        }
        let mut edge = |y| occluded([x, y, z], [x, y - 1, z]);
        for upper in [y + 1, y] {
            if edge(upper) {
                if upper > old {
                    self.heights[index] = upper;
                    return true;
                }
            } else if upper == old {
                self.heights[index] = (self.below_world + 1..upper)
                    .rev()
                    .find(|&y| edge(y))
                    .unwrap_or(self.below_world);
                return true;
            }
        }
        false
    }

    fn extend(&self, height: i32) -> i32 {
        if height == self.below_world {
            Self::NEGATIVE_INFINITY
        } else {
            height
        }
    }
    pub fn lowest_source_y(&self, x: i32, z: i32) -> i32 {
        self.extend(self.heights[Self::index(x, z)])
    }
    pub fn highest_lowest_source_y(&self) -> i32 {
        self.extend(*self.heights.iter().max().unwrap())
    }
}
