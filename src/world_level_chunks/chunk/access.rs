use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use crate::nbt::{Compound, Tag};

use super::super::{
    ChunkPos,
    entity::SectionPos,
    storage::{TagValueInput, ValueInput},
};
use super::{CarvingMask, DataLayer, PalettedContainer, Strategy, status::ChunkStatus};

pub type BlockPos = [i32; 3];

pub trait BlockColumn {
    type State;
    fn get_block(&self, y: i32) -> Self::State;
    fn set_block(&mut self, y: i32, state: Self::State);
}

pub trait StructureAccess {
    fn start_for_structure(&self, structure: &str) -> Option<&Compound>;
    fn set_start_for_structure(&mut self, structure: String, start: Compound);
    fn all_starts(&self) -> &BTreeMap<String, Compound>;
    fn set_all_starts(&mut self, starts: BTreeMap<String, Compound>);
    fn references_for_structure(&self, structure: &str) -> Option<&BTreeSet<i64>>;
    fn add_reference_for_structure(&mut self, structure: String, reference: i64);
    fn all_references(&self) -> &BTreeMap<String, BTreeSet<i64>>;
    fn set_all_references(&mut self, references: BTreeMap<String, BTreeSet<i64>>);
}

pub trait ChunkAccess {
    type State;
    fn pos(&self) -> ChunkPos;
    fn persisted_status(&self) -> ChunkStatus;
    fn block_state(&self, pos: BlockPos) -> &Self::State;
    fn set_block_state(&mut self, pos: BlockPos, state: Self::State) -> Option<Self::State>;
    fn block_entity_nbt(&self, _pos: BlockPos) -> Option<&Compound> {
        None
    }
    fn set_block_entity_nbt(&mut self, _pos: BlockPos, _tag: Compound) {}
    fn remove_block_entity(&mut self, _pos: BlockPos) {}
    fn mark_unsaved(&mut self) {}
    fn is_unsaved(&self) -> bool {
        false
    }
    fn try_mark_saved(&mut self) -> bool {
        false
    }
    fn can_be_serialized(&self) -> bool {
        true
    }
}

pub trait LightChunk: ChunkAccess {
    fn find_block_light_sources(&self, visit: impl FnMut(BlockPos, &Self::State));
    fn sky_light_sources(&self) -> &[i32; 256];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightLayer {
    Sky,
    Block,
}

pub trait LightChunkGetter {
    type Chunk: LightChunk;
    type Level;
    fn chunk_for_lighting(&mut self, pos: ChunkPos) -> Option<&Self::Chunk>;
    fn on_light_update(&mut self, _layer: LightLayer, _pos: SectionPos) {}
    fn level(&self) -> &Self::Level;
}

pub trait ChunkSource: LightChunkGetter {
    type LightEngine;
    fn chunk(
        &mut self,
        pos: ChunkPos,
        status: ChunkStatus,
        load_or_generate: bool,
    ) -> Option<&Self::Chunk>;
    fn chunk_now(&mut self, pos: ChunkPos) -> Option<&Self::Chunk> {
        self.chunk(pos, ChunkStatus::Full, false)
    }
    fn has_chunk(&mut self, pos: ChunkPos) -> bool {
        self.chunk_now(pos).is_some()
    }
    fn tick(&mut self, have_time: impl FnMut() -> bool, tick_chunks: bool);
    fn loaded_chunks_count(&self) -> usize;
    fn gather_stats(&self) -> String;
    fn light_engine(&self) -> &Self::LightEngine;
    fn on_section_emptiness_changed(&mut self, _pos: SectionPos, _empty: bool) {}
    fn set_spawn_settings(&mut self, _spawn_enemies: bool) {}
    fn update_chunk_forced(&mut self, _pos: ChunkPos, _forced: bool) -> bool {
        false
    }
    fn force_loaded_chunks(&self) -> BTreeSet<ChunkPos> {
        BTreeSet::new()
    }
    fn close(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct ChunkGenerators;

impl ChunkGenerators {
    pub fn bootstrap<C>(registry: &mut BTreeMap<String, C>, noise: C, flat: C, debug: C) -> &C {
        registry.insert("minecraft:noise".into(), noise);
        registry.insert("minecraft:flat".into(), flat);
        registry
            .entry("minecraft:debug".into())
            .insert_entry(debug)
            .into_mut()
    }
}

pub trait BlockSection {
    type State;
    fn block_state(&self, x: usize, y: usize, z: usize) -> Option<&Self::State>;
}

impl<T: Clone + Eq + std::hash::Hash> BlockSection for PalettedContainer<T> {
    type State = T;
    fn block_state(&self, x: usize, y: usize, z: usize) -> Option<&T> {
        if x >= 16 || y >= 16 || z >= 16 {
            return None;
        }
        self.get((y << 8) | (z << 4) | x)
    }
}

pub struct BulkSectionAccess<S: BlockSection, F> {
    acquire: F,
    sections: BTreeMap<i64, S>,
    last: Option<i64>,
    section_range: std::ops::Range<i32>,
    air: S::State,
}

impl<S: BlockSection, F: FnMut(SectionPos) -> Option<S>> BulkSectionAccess<S, F> {
    /// Each acquired section is dropped when this access is closed. A caller
    /// may supply a guard as the section type to release a lock or ticket.
    pub fn new(section_range: std::ops::Range<i32>, air: S::State, acquire: F) -> Self {
        Self {
            acquire,
            sections: BTreeMap::new(),
            last: None,
            section_range,
            air,
        }
    }

    pub fn section(&mut self, pos: BlockPos) -> Option<&S> {
        let pos = SectionPos::from_block(pos);
        if !self.section_range.contains(&pos.0[1]) {
            return None;
        }
        let key = pos.packed();
        if self.last != Some(key) {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.sections.entry(key) {
                entry.insert((self.acquire)(pos)?);
            }
            self.last = Some(key);
        }
        self.sections.get(&key)
    }

    pub fn block_state(&mut self, pos: BlockPos) -> &S::State {
        let [x, y, z] = pos.map(|coord| (coord & 15) as usize);
        self.section(pos);
        self.sections
            .get(&SectionPos::from_block(pos).packed())
            .and_then(|section| section.block_state(x, y, z))
            .unwrap_or(&self.air)
    }

    pub fn close(self) {}
}

#[derive(Clone, Debug)]
pub struct EmptyLevelChunk<B, M> {
    pos: ChunkPos,
    void_air: B,
    pub biome: M,
    sky_light_sources: [i32; 256],
}

impl<B, M> EmptyLevelChunk<B, M> {
    pub fn new(pos: ChunkPos, void_air: B, biome: M) -> Self {
        Self {
            pos,
            void_air,
            biome,
            sky_light_sources: [i32::MIN; 256],
        }
    }
    pub fn is_empty(&self) -> bool {
        true
    }
    pub fn is_y_space_empty(&self, _start: i32, _end: i32) -> bool {
        true
    }
    pub fn full_status(&self) -> super::super::entity::FullChunkStatus {
        super::super::entity::FullChunkStatus::Inaccessible
    }
}

impl<B, M> ChunkAccess for EmptyLevelChunk<B, M> {
    type State = B;
    fn pos(&self) -> ChunkPos {
        self.pos
    }
    fn persisted_status(&self) -> ChunkStatus {
        ChunkStatus::Full
    }
    fn block_state(&self, _pos: BlockPos) -> &B {
        &self.void_air
    }
    fn set_block_state(&mut self, _pos: BlockPos, _state: B) -> Option<B> {
        None
    }
}

impl<B, M> LightChunk for EmptyLevelChunk<B, M> {
    fn find_block_light_sources(&self, _visit: impl FnMut(BlockPos, &B)) {}
    fn sky_light_sources(&self) -> &[i32; 256] {
        &self.sky_light_sources
    }
}

pub struct ProtoChunk<B: Clone + Eq + std::hash::Hash> {
    pos: ChunkPos,
    status: ChunkStatus,
    min_y: i32,
    max_y: i32,
    air: B,
    void_air: B,
    strategy: Strategy<B>,
    sections: BTreeMap<i32, PalettedContainer<B>>,
    block_entities: BTreeMap<BlockPos, Compound>,
    starts: BTreeMap<String, Compound>,
    references: BTreeMap<String, BTreeSet<i64>>,
    post_processing: BTreeMap<i32, Vec<u16>>,
    sky_sources: [i32; 256],
    pub serialized_entities: Vec<Compound>,
    pub block_ticks: Vec<Compound>,
    pub fluid_ticks: Vec<Compound>,
    pub heightmaps: BTreeMap<String, Vec<u64>>,
    pub carving_mask: Option<CarvingMask>,
    pub below_zero_retrogen: Option<Compound>,
    pub blending_data: Option<Compound>,
    pub block_light: BTreeMap<i32, DataLayer>,
    pub sky_light: BTreeMap<i32, DataLayer>,
    pub light_correct: bool,
    pub upgrade_data: UpgradeData,
    pub inhabited_time: i64,
    unsaved: bool,
    emission: fn(&B) -> u8,
}

impl<B: Clone + Eq + std::hash::Hash> ProtoChunk<B> {
    pub fn new(
        pos: ChunkPos,
        height: std::ops::RangeInclusive<i32>,
        air: B,
        void_air: B,
        strategy: Strategy<B>,
        emission: fn(&B) -> u8,
    ) -> Self {
        Self {
            pos,
            min_y: *height.start(),
            max_y: *height.end(),
            status: ChunkStatus::Empty,
            air,
            void_air,
            strategy,
            sections: BTreeMap::new(),
            block_entities: BTreeMap::new(),
            starts: BTreeMap::new(),
            references: BTreeMap::new(),
            post_processing: BTreeMap::new(),
            sky_sources: [i32::MIN; 256],
            serialized_entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            heightmaps: BTreeMap::new(),
            carving_mask: None,
            below_zero_retrogen: None,
            blending_data: None,
            block_light: BTreeMap::new(),
            sky_light: BTreeMap::new(),
            light_correct: false,
            upgrade_data: UpgradeData::default(),
            inhabited_time: 0,
            unsaved: false,
            emission,
        }
    }

    pub fn set_persisted_status(&mut self, status: ChunkStatus) {
        self.status = status;
        self.mark_unsaved();
    }
    pub fn section(&self, section_y: i32) -> Option<&PalettedContainer<B>> {
        self.sections.get(&section_y)
    }
    pub fn set_section(&mut self, section_y: i32, section: PalettedContainer<B>) -> bool {
        if !(self.min_y >> 4..=self.max_y >> 4).contains(&section_y) {
            return false;
        }
        self.sections.insert(section_y, section);
        self.mark_unsaved();
        true
    }

    pub fn post_processing(&self) -> &BTreeMap<i32, Vec<u16>> {
        &self.post_processing
    }
    pub fn pack_offset_coordinates([x, y, z]: BlockPos) -> u16 {
        ((x & 15) | (y & 15) << 4 | (z & 15) << 8) as u16
    }
    pub fn unpack_offset_coordinates(packed: u16, section_y: i32, pos: ChunkPos) -> BlockPos {
        let packed = i32::from(packed);
        [
            (pos.x << 4) | (packed & 15),
            (section_y << 4) | ((packed >> 4) & 15),
            (pos.z << 4) | ((packed >> 8) & 15),
        ]
    }
    pub fn mark_pos_for_post_processing(&mut self, pos: BlockPos) {
        if (self.min_y..=self.max_y).contains(&pos[1]) {
            self.post_processing
                .entry(pos[1] >> 4)
                .or_default()
                .push(Self::pack_offset_coordinates(pos));
        }
    }

    pub fn add_entity(&mut self, tag: Compound) {
        self.serialized_entities.push(tag);
    }

    pub fn initialize_light_sources(&mut self, mut blocks_skylight: impl FnMut(&B) -> bool) {
        for z in 0..16 {
            for x in 0..16 {
                self.sky_sources[(z << 4 | x) as usize] = (self.min_y..=self.max_y)
                    .rev()
                    .find(|&y| blocks_skylight(self.block_state([x, y, z])))
                    .map_or(i32::MIN, |y| y.saturating_add(1));
            }
        }
    }
}

impl<B: Clone + Eq + std::hash::Hash> ChunkAccess for ProtoChunk<B> {
    type State = B;
    fn pos(&self) -> ChunkPos {
        self.pos
    }
    fn persisted_status(&self) -> ChunkStatus {
        self.status
    }
    fn block_state(&self, [x, y, z]: BlockPos) -> &B {
        if !(self.min_y..=self.max_y).contains(&y) {
            return &self.void_air;
        }
        self.section(y >> 4)
            .and_then(|section| {
                section.block_state((x & 15) as usize, (y & 15) as usize, (z & 15) as usize)
            })
            .unwrap_or(&self.air)
    }
    fn set_block_state(&mut self, [x, y, z]: BlockPos, state: B) -> Option<B> {
        if !(self.min_y..=self.max_y).contains(&y) {
            return Some(self.void_air.clone());
        }
        let section = match self.sections.entry(y >> 4) {
            std::collections::btree_map::Entry::Occupied(section) => section.into_mut(),
            std::collections::btree_map::Entry::Vacant(_) if state == self.air => {
                return Some(state);
            }
            std::collections::btree_map::Entry::Vacant(section) => section.insert(
                PalettedContainer::new(self.strategy.clone(), self.air.clone()),
            ),
        };
        let index = (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
        let previous = section.set(index, state).ok()?;
        self.mark_unsaved();
        Some(previous)
    }
    fn block_entity_nbt(&self, pos: BlockPos) -> Option<&Compound> {
        self.block_entities.get(&pos)
    }
    fn set_block_entity_nbt(&mut self, pos: BlockPos, tag: Compound) {
        self.block_entities.insert(pos, tag);
        self.mark_unsaved();
    }
    fn remove_block_entity(&mut self, pos: BlockPos) {
        self.block_entities.remove(&pos);
        self.mark_unsaved();
    }
    fn mark_unsaved(&mut self) {
        self.unsaved = true;
    }
    fn is_unsaved(&self) -> bool {
        self.unsaved
    }
    fn try_mark_saved(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
    }
}

impl<B: Clone + Eq + std::hash::Hash> LightChunk for ProtoChunk<B> {
    fn find_block_light_sources(&self, mut visit: impl FnMut(BlockPos, &B)) {
        for (&section_y, section) in &self.sections {
            for index in 0..4096 {
                if let Some(state) = section.get(index)
                    && (self.emission)(state) != 0
                {
                    let x = index & 15;
                    let y = (index >> 8) & 15;
                    let z = (index >> 4) & 15;
                    visit(
                        [
                            (self.pos.x << 4) | x as i32,
                            (section_y << 4) | y as i32,
                            (self.pos.z << 4) | z as i32,
                        ],
                        state,
                    );
                }
            }
        }
    }
    fn sky_light_sources(&self) -> &[i32; 256] {
        &self.sky_sources
    }
}

impl<B: Clone + Eq + std::hash::Hash> StructureAccess for ProtoChunk<B> {
    fn start_for_structure(&self, structure: &str) -> Option<&Compound> {
        self.starts.get(structure)
    }
    fn set_start_for_structure(&mut self, structure: String, start: Compound) {
        self.starts.insert(structure, start);
        self.mark_unsaved();
    }
    fn all_starts(&self) -> &BTreeMap<String, Compound> {
        &self.starts
    }
    fn set_all_starts(&mut self, starts: BTreeMap<String, Compound>) {
        self.starts = starts;
        self.mark_unsaved();
    }
    fn references_for_structure(&self, structure: &str) -> Option<&BTreeSet<i64>> {
        self.references.get(structure)
    }
    fn add_reference_for_structure(&mut self, structure: String, reference: i64) {
        self.references
            .entry(structure)
            .or_default()
            .insert(reference);
        self.mark_unsaved();
    }
    fn all_references(&self) -> &BTreeMap<String, BTreeSet<i64>> {
        &self.references
    }
    fn set_all_references(&mut self, references: BTreeMap<String, BTreeSet<i64>>) {
        self.references = references;
        self.mark_unsaved();
    }
}

pub struct ImposterProtoChunk<C> {
    wrapped: C,
    allow_writes: bool,
}

impl<C> ImposterProtoChunk<C> {
    pub fn new(wrapped: C, allow_writes: bool) -> Self {
        Self {
            wrapped,
            allow_writes,
        }
    }
    pub fn wrapped(&self) -> &C {
        &self.wrapped
    }
    pub fn into_wrapped(self) -> C {
        self.wrapped
    }
}

impl<C: ChunkAccess> ChunkAccess for ImposterProtoChunk<C> {
    type State = C::State;
    fn pos(&self) -> ChunkPos {
        self.wrapped.pos()
    }
    fn persisted_status(&self) -> ChunkStatus {
        self.wrapped.persisted_status()
    }
    fn block_state(&self, pos: BlockPos) -> &Self::State {
        self.wrapped.block_state(pos)
    }
    fn set_block_state(&mut self, pos: BlockPos, state: Self::State) -> Option<Self::State> {
        self.allow_writes
            .then(|| self.wrapped.set_block_state(pos, state))
            .flatten()
    }
    fn block_entity_nbt(&self, pos: BlockPos) -> Option<&Compound> {
        self.wrapped.block_entity_nbt(pos)
    }
    fn mark_unsaved(&mut self) {
        self.wrapped.mark_unsaved();
    }
    fn is_unsaved(&self) -> bool {
        false
    }
    fn try_mark_saved(&mut self) -> bool {
        false
    }
    fn can_be_serialized(&self) -> bool {
        false
    }
}

impl<C: LightChunk> LightChunk for ImposterProtoChunk<C> {
    fn find_block_light_sources(&self, visit: impl FnMut(BlockPos, &Self::State)) {
        self.wrapped.find_block_light_sources(visit);
    }
    fn sky_light_sources(&self) -> &[i32; 256] {
        self.wrapped.sky_light_sources()
    }
}

impl<C: StructureAccess> StructureAccess for ImposterProtoChunk<C> {
    fn start_for_structure(&self, structure: &str) -> Option<&Compound> {
        self.wrapped.start_for_structure(structure)
    }
    fn set_start_for_structure(&mut self, _structure: String, _start: Compound) {}
    fn all_starts(&self) -> &BTreeMap<String, Compound> {
        self.wrapped.all_starts()
    }
    fn set_all_starts(&mut self, _starts: BTreeMap<String, Compound>) {}
    fn references_for_structure(&self, structure: &str) -> Option<&BTreeSet<i64>> {
        self.wrapped.references_for_structure(structure)
    }
    fn add_reference_for_structure(&mut self, structure: String, reference: i64) {
        if self.allow_writes {
            self.wrapped
                .add_reference_for_structure(structure, reference);
        }
    }
    fn all_references(&self) -> &BTreeMap<String, BTreeSet<i64>> {
        self.wrapped.all_references()
    }
    fn set_all_references(&mut self, _references: BTreeMap<String, BTreeSet<i64>>) {}
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UpgradeData {
    pub indices: BTreeMap<usize, Vec<i32>>,
    pub sides: u8,
    pub neighbor_block_ticks: Vec<Compound>,
    pub neighbor_fluid_ticks: Vec<Compound>,
}

pub trait BlockFixer {
    fn fix_inside(&mut self, section: usize, index: u16);
    fn fix_side(&mut self, side: u8);
    fn finish(&mut self) {}
    fn schedule_block_tick(&mut self, _tick: Compound) {}
    fn schedule_fluid_tick(&mut self, _tick: Compound) {}
}

impl UpgradeData {
    pub fn read(tag: &Compound, section_count: usize) -> Self {
        let input = TagValueInput::without_context(tag);
        let mut data = Self {
            sides: input.get_int_or("Sides", 0) as u8,
            ..Self::default()
        };
        if let Some(Tag::Compound(indices)) = tag.get("Indices") {
            for (key, value) in indices.iter() {
                if let Ok(section) = key.to_string_lossy().parse::<usize>()
                    && section < section_count
                    && let Tag::IntArray(values) = value
                {
                    data.indices.insert(section, values.clone());
                }
            }
        }
        for input in input.children_list_or_empty("neighbor_block_ticks") {
            data.neighbor_block_ticks
                .push(input.input.cloned().unwrap_or_default());
        }
        for input in input.children_list_or_empty("neighbor_fluid_ticks") {
            data.neighbor_fluid_ticks
                .push(input.input.cloned().unwrap_or_default());
        }
        data
    }
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty() && self.sides == 0
    }

    pub fn write(&self) -> Compound {
        let mut root = Compound::new();
        let mut indices = Compound::new();
        for (section, values) in &self.indices {
            if !values.is_empty() {
                indices.insert(section.to_string(), Tag::IntArray(values.clone()));
            }
        }
        if !indices.is_empty() {
            root.insert("Indices", Tag::Compound(indices));
        }
        root.insert("Sides", Tag::Byte(self.sides as i8));
        for (key, list) in [
            ("neighbor_block_ticks", &self.neighbor_block_ticks),
            ("neighbor_fluid_ticks", &self.neighbor_fluid_ticks),
        ] {
            if !list.is_empty() {
                root.insert(
                    key,
                    Tag::List(list.iter().cloned().map(Tag::Compound).collect()),
                );
            }
        }
        root
    }

    pub fn upgrade(&mut self, chunk: ChunkPos, fixer: &mut impl BlockFixer) {
        for (section, indices) in std::mem::take(&mut self.indices) {
            for index in indices {
                if (0..4096).contains(&index) {
                    fixer.fix_inside(section, index as u16);
                }
            }
        }
        for side in 0..8 {
            if self.sides & (1 << side) != 0 {
                fixer.fix_side(side);
            }
        }
        self.sides = 0;
        let is_neighbor = |tick: &Compound| {
            let input = TagValueInput::without_context(tick);
            let x = i64::from(input.get_int_or("x", 0) >> 4) - i64::from(chunk.x);
            let z = i64::from(input.get_int_or("z", 0) >> 4) - i64::from(chunk.z);
            x.abs().max(z.abs()) == 1
        };
        for tick in std::mem::take(&mut self.neighbor_block_ticks)
            .into_iter()
            .filter(is_neighbor)
        {
            fixer.schedule_block_tick(tick);
        }
        for tick in std::mem::take(&mut self.neighbor_fluid_ticks)
            .into_iter()
            .filter(is_neighbor)
        {
            fixer.schedule_fluid_tick(tick);
        }
        fixer.finish();
    }
}
