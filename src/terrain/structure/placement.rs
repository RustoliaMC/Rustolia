//! Native structure writers can attach a transformer for one start's
//! placement into one decoration column.
use crate::nbt::Compound;
use crate::region::ChunkPos;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StructurePlacement {
    pub structure: &'static str,
    pub start: ChunkPos,
    pub chunk: ChunkPos,
    pub bounds: [i32; 6],
    pub command: bool,
}

impl StructurePlacement {
    pub(in crate::terrain) fn natural(
        structure: &'static str,
        start: ChunkPos,
        chunk: ChunkPos,
        min_y: i32,
        max_y: i32,
    ) -> Self {
        let (x, z) = (chunk.x << 4, chunk.z << 4);
        Self {
            structure,
            start,
            chunk,
            bounds: [x, min_y + 1, z, x + 15, max_y, z + 15],
            command: false,
        }
    }

    fn region_y(self) -> (i32, i32) {
        if self.command {
            (self.bounds[1], self.bounds[4] - 1)
        } else {
            (self.bounds[1] - 1, self.bounds[4])
        }
    }
}

/// The live block view for a single write, including LimitedRegion's
/// one-chunk buffer. Its borrow ends when the transformer returns.
#[derive(Clone, Copy)]
pub struct StructureRegion<'a> {
    placement: StructurePlacement,
    read: &'a dyn Fn([i32; 3]) -> u32,
    edits: &'a RefCell<Vec<StructureBlockEdit>>,
}

#[derive(Clone)]
pub struct StructureBlockEdit {
    pub pos: [i32; 3],
    pub state: u32,
    pub data: Option<Compound>,
}

impl StructureRegion<'_> {
    pub fn placement(&self) -> StructurePlacement {
        self.placement
    }

    pub fn block(&self, pos: [i32; 3]) -> Option<u32> {
        self.contains(pos).then(|| {
            self.edits.borrow().iter().rev().find(|edit| edit.pos == pos)
                .map_or_else(|| (self.read)(pos), |edit| edit.state)
        })
    }

    fn contains(&self, [x, y, z]: [i32; 3]) -> bool {
        let [lo_x, _, lo_z, hi_x, _, hi_z] = self.placement.bounds;
        let (lo_y, hi_y) = self.placement.region_y();
        (lo_x - 16..=hi_x + 16).contains(&x)
            && (lo_y..=hi_y).contains(&y)
            && (lo_z - 16..=hi_z + 16).contains(&z)
    }

    pub fn set_block(&self, edit: StructureBlockEdit) {
        if self.contains(edit.pos) {
            self.edits.borrow_mut().push(edit);
        }
    }
}

scoped_tls_hkt::scoped_thread_local!(static BRIDGED_REGION: for<'a> StructureRegion<'a>);

impl StructureRegion<'_> {
    /// Expose the live read view for a synchronous bridge exchange.
    pub fn with_bridge<T>(&self, run: impl FnOnce() -> T) -> T {
        BRIDGED_REGION.set(*self, run)
    }

    /// Read a block relative to the minimum corner of the buffered region.
    pub fn bridged_block([x, y, z]: [i32; 3]) -> Option<u32> {
        if !BRIDGED_REGION.is_set() {
            return None;
        }
        BRIDGED_REGION.with(|region| {
            let [lo_x, _, lo_z, ..] = region.placement.bounds;
            let (lo_y, _) = region.placement.region_y();
            region.block([lo_x - 16 + x, lo_y + y, lo_z - 16 + z])
        })
    }
}

/// A native placement hook is consumed at the end of the writer's scope.
/// The block being written is still absent from the region when this runs.
pub trait StructureTransformer {
    fn block(&mut self, region: &StructureRegion<'_>, pos: [i32; 3], state: u32) -> u32;
    fn block_with_data(
        &mut self,
        region: &StructureRegion<'_>,
        pos: [i32; 3],
        state: u32,
        _: &mut Option<Compound>,
    ) -> u32 {
        self.block(region, pos, state)
    }
    fn entity(&mut self, region: &StructureRegion<'_>, entity: &mut Compound) -> bool;

    fn replay_final_blocks(&mut self) -> Vec<StructureBlockEdit> {
        Vec::new()
    }
}

/// Factory for hooks scoped to one structure start and decoration chunk.
pub type StructurePlacementEvents =
    Arc<dyn Fn(StructurePlacement) -> Option<Box<dyn StructureTransformer>> + Send + Sync>;

pub(in crate::terrain) struct PlacementScope {
    pub(super) placement: StructurePlacement,
    transformer: Box<dyn StructureTransformer>,
    edits: RefCell<Vec<StructureBlockEdit>>,
}

impl PlacementScope {
    pub(in crate::terrain) fn begin(
        events: Option<&StructurePlacementEvents>,
        placement: StructurePlacement,
    ) -> Option<Self> {
        Some(Self {
            placement,
            transformer: events?(placement)?,
            edits: RefCell::new(Vec::new()),
        })
    }

    pub(in crate::terrain) fn block(
        &mut self,
        read: impl Fn([i32; 3]) -> u32,
        pos: [i32; 3],
        state: u32,
    ) -> u32 {
        self.block_with_data(read, pos, state, &mut None)
    }

    pub(in crate::terrain) fn block_with_data(
        &mut self,
        read: impl Fn([i32; 3]) -> u32,
        pos: [i32; 3],
        state: u32,
        data: &mut Option<Compound>,
    ) -> u32 {
        let region = StructureRegion { placement: self.placement, read: &read, edits: &self.edits };
        self.transformer.block_with_data(&region, pos, state, data)
    }

    pub(in crate::terrain) fn entity(
        &mut self,
        read: impl Fn([i32; 3]) -> u32,
        entity: &mut Compound,
    ) -> bool {
        let region = StructureRegion { placement: self.placement, read: &read, edits: &self.edits };
        self.transformer.entity(&region, entity)
    }

    pub(in crate::terrain) fn take_block_edits(&mut self) -> Vec<StructureBlockEdit> {
        self.edits.take()
    }

    pub(in crate::terrain) fn replay_final_blocks(&mut self) -> Vec<StructureBlockEdit> {
        self.transformer.replay_final_blocks()
    }
}

pub(in crate::terrain) struct SurfacePlacement<'a> {
    pub scope: PlacementScope,
    pub neighbor: &'a dyn Fn([i32; 3]) -> u32,
    pub edits: &'a RefCell<Vec<StructureBlockEdit>>,
}

type BlockWrite = ([i32; 3], usize);
type PlacementResult = Arc<OnceLock<ReplayResult>>;

struct BlockDecision {
    state: u32,
    data: Option<Compound>,
    edits: Vec<StructureBlockEdit>,
}

#[derive(Default)]
struct ReplayResult {
    blocks: HashMap<BlockWrite, BlockDecision>,
    entities: Vec<(Compound, Option<Compound>, Vec<StructureBlockEdit>)>,
    final_blocks: std::collections::BTreeMap<[i32; 3], StructureBlockEdit>,
}

enum PlacementRun {
    First {
        result: PlacementResult,
        transformer: Option<Box<dyn StructureTransformer>>,
        writes: ReplayResult,
    },
    Replay(PlacementResult),
}

struct CanonicalPlacement {
    run: PlacementRun,
    occurrences: HashMap<[i32; 3], usize>,
    entities: Vec<Compound>,
}

impl Drop for CanonicalPlacement {
    fn drop(&mut self) {
        if let PlacementRun::First {
            result,
            transformer,
            writes,
        } = &mut self.run
        {
            drop(transformer.take());
            let _ = result.set(std::mem::take(writes));
        }
    }
}

impl StructureTransformer for CanonicalPlacement {
    fn block(&mut self, region: &StructureRegion<'_>, pos: [i32; 3], state: u32) -> u32 {
        self.block_with_data(region, pos, state, &mut None)
    }

    fn block_with_data(
        &mut self,
        region: &StructureRegion<'_>,
        pos: [i32; 3],
        state: u32,
        data: &mut Option<Compound>,
    ) -> u32 {
        let occurrence = self.occurrences.entry(pos).or_default();
        let index = (pos, *occurrence);
        *occurrence += 1;
        match &mut self.run {
            PlacementRun::First {
                transformer,
                writes,
                ..
            } => {
                let original = data.clone();
                let first_edit = region.edits.borrow().len();
                let transformed = transformer.as_mut().unwrap().block_with_data(region, pos, state, data);
                let edits = region.edits.borrow();
                for edit in &edits[first_edit..] {
                    writes.final_blocks.insert(edit.pos, edit.clone());
                }
                if transformed != state || *data != original || writes.final_blocks.contains_key(&pos) {
                    writes.final_blocks.insert(pos, StructureBlockEdit {
                        pos, state: transformed, data: data.clone(),
                    });
                }
                if transformed != state || *data != original || edits.len() != first_edit {
                    writes.blocks.insert(index, BlockDecision {
                        state: transformed,
                        data: data.clone(),
                        edits: edits[first_edit..].to_vec(),
                    });
                }
                transformed
            }
            PlacementRun::Replay(result) => match result.wait().blocks.get(&index) {
                Some(decision) => {
                    data.clone_from(&decision.data);
                    region.edits.borrow_mut().extend_from_slice(&decision.edits);
                    decision.state
                }
                None => state,
            },
        }
    }

    fn entity(&mut self, region: &StructureRegion<'_>, entity: &mut Compound) -> bool {
        match &mut self.run {
            PlacementRun::First {
                transformer,
                writes,
                ..
            } => {
                let original = entity.clone();
                let first_edit = region.edits.borrow().len();
                let allowed = transformer.as_mut().unwrap().entity(region, entity);
                let edits = region.edits.borrow()[first_edit..].to_vec();
                for edit in &edits {
                    writes.final_blocks.insert(edit.pos, edit.clone());
                }
                writes
                    .entities
                    .push((original, allowed.then(|| entity.clone()), edits));
                allowed
            }
            PlacementRun::Replay(result) => {
                let occurrence = self
                    .entities
                    .iter()
                    .filter(|original| *original == entity)
                    .count();
                self.entities.push(entity.clone());
                let edit = result
                    .wait()
                    .entities
                    .iter()
                    .filter(|(original, _, _)| original == entity)
                    .nth(occurrence)
                    .map(|(_, edit, writes)| {
                        region.edits.borrow_mut().extend_from_slice(writes);
                        edit
                    });
                match edit {
                    Some(Some(edit)) => {
                        entity.clone_from(edit);
                        true
                    }
                    Some(None) => false,
                    None => true,
                }
            }
        }
    }

    fn replay_final_blocks(&mut self) -> Vec<StructureBlockEdit> {
        match &self.run {
            PlacementRun::First { .. } => Vec::new(),
            PlacementRun::Replay(result) => result.wait().final_blocks.values().cloned().collect(),
        }
    }
}

/// The first run of a placement owns the callbacks until the writer exits.
/// Overlapping decoration windows replay only its recorded edits.
pub(crate) fn canonical_placement_events(
    events: StructurePlacementEvents,
) -> StructurePlacementEvents {
    let placements = Mutex::new(HashMap::<_, PlacementResult>::new());
    Arc::new(move |placement| {
        if placement.command {
            return events(placement);
        }
        use std::collections::hash_map::Entry;
        let (result, first) = match placements.lock().unwrap().entry(placement) {
            Entry::Occupied(entry) => (entry.get().clone(), false),
            Entry::Vacant(entry) => (entry.insert(Arc::new(OnceLock::new())).clone(), true),
        };
        let run = if first {
            PlacementRun::First {
                result,
                transformer: None,
                writes: ReplayResult::default(),
            }
        } else {
            let writes = result.wait();
            if writes.blocks.is_empty() && writes.entities.is_empty() {
                return None;
            }
            PlacementRun::Replay(result)
        };
        let mut canonical = CanonicalPlacement {
            run,
            occurrences: HashMap::new(),
            entities: Vec::new(),
        };
        if let PlacementRun::First { transformer, .. } = &mut canonical.run {
            *transformer = Some(events(placement)?);
        }
        Some(Box::new(canonical))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::Tag;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Transformer {
        writes: Arc<AtomicUsize>,
    }

    impl StructureTransformer for Transformer {
        fn block(&mut self, region: &StructureRegion<'_>, pos: [i32; 3], state: u32) -> u32 {
            self.writes.fetch_add(1, Ordering::Relaxed);
            assert_eq!(region.block(pos), Some(10));
            region.with_bridge(|| {
                assert_eq!(StructureRegion::bridged_block([16, 64, 16]), Some(10));
                assert_eq!(StructureRegion::bridged_block([48, 64, 16]), None);
            });
            state + self.writes.load(Ordering::Relaxed) as u32
        }

        fn entity(&mut self, _: &StructureRegion<'_>, entity: &mut Compound) -> bool {
            if entity.get("blocked").is_some() {
                return false;
            }
            entity.insert("edited", Tag::Byte(1));
            true
        }
    }

    #[test]
    fn overlapping_structure_placement_reuses_ordered_block_and_entity_edits() {
        let events = Arc::new(AtomicUsize::new(0));
        let writes = Arc::new(AtomicUsize::new(0));
        let factory = canonical_placement_events(Arc::new({
            let (events, writes) = (events.clone(), writes.clone());
            move |_| {
                events.fetch_add(1, Ordering::Relaxed);
                Some(Box::new(Transformer {
                    writes: writes.clone(),
                }))
            }
        }));
        let chunk = ChunkPos::new(0, 0);
        let placement = StructurePlacement::natural("minecraft:mineshaft", chunk, chunk, -64, 319);
        let run = |mut scope: PlacementScope, old| {
            let proposed = if old == 10 { 4 } else { 99 };
            assert_eq!(scope.block(|_| old, [0; 3], proposed), 5);
            assert_eq!(scope.block(|_| old, [0; 3], proposed), 6);
            let mut entity = Compound::new();
            assert!(scope.entity(|_| old, &mut entity));
            assert_eq!(entity.get("edited"), Some(&Tag::Byte(1)));
            let mut entity = Compound::new();
            entity.insert("blocked", Tag::Byte(1));
            assert!(!scope.entity(|_| old, &mut entity));
        };
        let canonical = PlacementScope::begin(Some(&factory), placement).unwrap();
        std::thread::scope(|threads| {
            threads.spawn(|| {
                run(
                    PlacementScope::begin(Some(&factory), placement).unwrap(),
                    99,
                )
            });
            run(canonical, 10);
        });
        assert_eq!(events.load(Ordering::Relaxed), 1);
        assert_eq!(writes.load(Ordering::Relaxed), 2);
        assert_eq!(StructureRegion::bridged_block([16, 64, 16]), None);
    }

    #[test]
    fn placement_replays_block_entity_data_and_buffer_edits_for_a_different_input() {
        struct Edit;
        impl StructureTransformer for Edit {
            fn block(&mut self, _: &StructureRegion<'_>, _: [i32; 3], state: u32) -> u32 {
                state
            }

            fn block_with_data(
                &mut self,
                region: &StructureRegion<'_>,
                _: [i32; 3],
                state: u32,
                data: &mut Option<Compound>,
            ) -> u32 {
                let name = data.as_mut().unwrap().remove("CustomName");
                assert_eq!(name, Some(Tag::String("Original".into())));
                data.as_mut().unwrap().insert("CustomName", Tag::String("Edited".into()));
                region.set_block(StructureBlockEdit { pos: [16, 50, 0], state: 3, data: None });
                assert_eq!(region.block([16, 50, 0]), Some(3));
                region.set_block(StructureBlockEdit { pos: [32, 50, 0], state: 3, data: None });
                assert_eq!(region.block([32, 50, 0]), None);
                state
            }

            fn entity(&mut self, _: &StructureRegion<'_>, _: &mut Compound) -> bool {
                true
            }
        }

        let events = canonical_placement_events(Arc::new(|_| Some(Box::new(Edit))));
        let chunk = ChunkPos::new(0, 0);
        let placement = StructurePlacement::natural("minecraft:shipwreck", chunk, chunk, -64, 319);
        for (input, name) in [(5, "Original"), (9, "Replay")] {
            let mut scope = PlacementScope::begin(Some(&events), placement).unwrap();
            let mut proposed = Compound::new();
            proposed.insert("CustomName", Tag::String(name.into()));
            let mut data = Some(proposed);
            assert_eq!(scope.block_with_data(|_| 0, [0, 50, 0], input, &mut data), 5);
            assert_eq!(data.unwrap().get("CustomName"), Some(&Tag::String("Edited".into())));
            let edits = scope.take_block_edits();
            assert_eq!(edits.len(), 1);
            assert_eq!((edits[0].pos, edits[0].state), ([16, 50, 0], 3));
        }
        let mut skipped = PlacementScope::begin(Some(&events), placement).unwrap();
        let edits = skipped.replay_final_blocks();
        assert_eq!(edits.len(), 2);
        assert_eq!((edits[0].pos, edits[0].state), ([0, 50, 0], 5));
        assert_eq!((edits[1].pos, edits[1].state), ([16, 50, 0], 3));
    }
}
