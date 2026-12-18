use std::collections::{BTreeMap, BTreeSet};

use super::{BlockPos, ChunkPos};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StructureBounds {
    pub min: BlockPos,
    pub max: BlockPos,
}

impl StructureBounds {
    pub fn contains(self, pos: BlockPos) -> bool {
        (0..3).all(|axis| (self.min[axis]..=self.max[axis]).contains(&pos[axis]))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructureStart {
    pub bounds: StructureBounds,
    pub pieces: Vec<StructureBounds>,
    pub references: u32,
}

impl StructureStart {
    pub fn is_valid(&self) -> bool {
        !self.pieces.is_empty()
    }
    pub fn has_piece_at(&self, pos: BlockPos) -> bool {
        self.pieces.iter().any(|piece| piece.contains(pos))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructureCheckResult {
    StartPresent,
    StartNotPresent,
    ChunkLoadNeeded,
}

pub type StructureReferences = BTreeMap<String, BTreeSet<ChunkPos>>;

#[derive(Clone, Debug, Default)]
pub struct StructureManager {
    generate: bool,
    starts: BTreeMap<ChunkPos, BTreeMap<String, StructureStart>>,
    references: BTreeMap<ChunkPos, StructureReferences>,
}

impl StructureManager {
    pub const fn new(generate: bool) -> Self {
        Self {
            generate,
            starts: BTreeMap::new(),
            references: BTreeMap::new(),
        }
    }

    pub const fn should_generate_structures(&self) -> bool {
        self.generate
    }

    pub fn mark_starts_loaded(&mut self, chunk: ChunkPos) {
        self.starts.entry(chunk).or_default();
    }

    pub fn start(&self, chunk: ChunkPos, key: &str) -> Option<&StructureStart> {
        self.starts.get(&chunk)?.get(key)
    }

    pub fn set_start_for_structure(
        &mut self,
        chunk: ChunkPos,
        key: impl Into<String>,
        start: StructureStart,
    ) {
        self.starts
            .entry(chunk)
            .or_default()
            .insert(key.into(), start);
    }

    pub fn add_reference_for_structure(
        &mut self,
        chunk: ChunkPos,
        key: impl Into<String>,
        start: ChunkPos,
    ) -> bool {
        self.references
            .entry(chunk)
            .or_default()
            .entry(key.into())
            .or_default()
            .insert(start)
    }

    pub fn add_reference(&mut self, origin: ChunkPos, key: &str) -> bool {
        let Some(start) = self
            .starts
            .get_mut(&origin)
            .and_then(|starts| starts.get_mut(key))
        else {
            return false;
        };
        start.references = start.references.saturating_add(1);
        true
    }

    pub fn all_structures_at(&self, pos: BlockPos) -> Option<&StructureReferences> {
        self.references.get(&ChunkPos::containing(pos))
    }

    pub fn fill_starts_for_structure<'a>(
        &'a self,
        key: &str,
        references: impl IntoIterator<Item = ChunkPos>,
        mut accept: impl FnMut(&'a StructureStart),
    ) {
        for origin in references {
            if let Some(start) = self.start(origin, key).filter(|start| start.is_valid()) {
                accept(start);
            }
        }
    }

    pub fn starts_for_structure(&self, chunk: ChunkPos, key: &str) -> Vec<&StructureStart> {
        let mut starts = Vec::new();
        if let Some(references) = self.references.get(&chunk).and_then(|map| map.get(key)) {
            self.fill_starts_for_structure(key, references.iter().copied(), |start| {
                starts.push(start)
            });
        }
        starts
    }

    pub fn starts_matching(
        &self,
        chunk: ChunkPos,
        matcher: impl Fn(&str) -> bool,
    ) -> Vec<&StructureStart> {
        let mut starts = Vec::new();
        if let Some(all) = self.references.get(&chunk) {
            for (key, references) in all.iter().filter(|(key, _)| matcher(key)) {
                self.fill_starts_for_structure(key, references.iter().copied(), |start| {
                    starts.push(start)
                });
            }
        }
        starts
    }

    pub fn structure_at(
        &self,
        pos: BlockPos,
        matcher: impl Fn(&str) -> bool,
    ) -> Option<&StructureStart> {
        self.starts_matching(ChunkPos::containing(pos), matcher)
            .into_iter()
            .find(|start| start.bounds.contains(pos))
    }

    pub fn structure_with_piece_at(
        &self,
        pos: BlockPos,
        matcher: impl Fn(&str) -> bool,
    ) -> Option<&StructureStart> {
        self.starts_matching(ChunkPos::containing(pos), matcher)
            .into_iter()
            .find(|start| start.has_piece_at(pos))
    }

    /// Placement checks are supplied by the caller's generator.
    pub fn check_structure_presence(
        &self,
        chunk: ChunkPos,
        key: &str,
        create_reference: bool,
        can_place: impl FnOnce() -> bool,
    ) -> StructureCheckResult {
        if let Some(starts) = self.starts.get(&chunk) {
            return if starts.get(key).is_some_and(|start| {
                start.is_valid() && (!create_reference || start.references == 0)
            }) {
                StructureCheckResult::StartPresent
            } else {
                StructureCheckResult::StartNotPresent
            };
        }
        if can_place() {
            StructureCheckResult::ChunkLoadNeeded
        } else {
            StructureCheckResult::StartNotPresent
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyStructureManager;

impl EmptyStructureManager {
    pub const INSTANCE: Self = Self;
    pub const fn should_generate_structures(&self) -> bool {
        false
    }
    pub fn starts_for_structure(&self, _chunk: ChunkPos, _key: &str) -> Vec<&StructureStart> {
        vec![]
    }
    pub fn starts_matching(
        &self,
        _chunk: ChunkPos,
        _matcher: impl Fn(&str) -> bool,
    ) -> Vec<&StructureStart> {
        vec![]
    }
    pub const fn check_structure_presence(
        &self,
        _chunk: ChunkPos,
        _key: &str,
        _create_reference: bool,
    ) -> StructureCheckResult {
        StructureCheckResult::StartNotPresent
    }
}
