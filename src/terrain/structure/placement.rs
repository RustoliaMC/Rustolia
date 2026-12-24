//! Native structure writers can attach a transformer for one start's
//! placement into one decoration column.
use crate::nbt::Compound;
use crate::region::ChunkPos;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StructurePlacement {
    pub structure: &'static str,
    pub start: ChunkPos,
    pub chunk: ChunkPos,
    pub bounds: [i32; 6],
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
        }
    }
}

/// The live block view for a single write, including LimitedRegion's
/// one-chunk buffer. Its borrow ends when the transformer returns.
#[derive(Clone, Copy)]
pub struct StructureRegion<'a> {
    placement: StructurePlacement,
    read: &'a dyn Fn([i32; 3]) -> u32,
}

impl StructureRegion<'_> {
    pub fn placement(&self) -> StructurePlacement {
        self.placement
    }

    pub fn block(&self, pos: [i32; 3]) -> Option<u32> {
        let [x, y, z] = pos;
        let [lo_x, lo_y, lo_z, hi_x, hi_y, hi_z] = self.placement.bounds;
        ((lo_x - 16..=hi_x + 16).contains(&x)
            && (lo_y - 1..=hi_y).contains(&y)
            && (lo_z - 16..=hi_z + 16).contains(&z))
        .then(|| (self.read)(pos))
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
            let [lo_x, lo_y, lo_z, ..] = region.placement.bounds;
            region.block([lo_x - 16 + x, lo_y - 1 + y, lo_z - 16 + z])
        })
    }
}

/// A native placement hook is consumed at the end of the writer's scope.
/// The block being written is still absent from the region when this runs.
pub trait StructureTransformer {
    fn block(&mut self, region: &StructureRegion<'_>, pos: [i32; 3], state: u32) -> u32;
    fn entity(&mut self, region: &StructureRegion<'_>, entity: &mut Compound) -> bool;
}

/// Factory for hooks scoped to one structure start and decoration chunk.
pub type StructurePlacementEvents =
    Arc<dyn Fn(StructurePlacement) -> Option<Box<dyn StructureTransformer>> + Send + Sync>;

pub(in crate::terrain) struct PlacementScope {
    pub(super) placement: StructurePlacement,
    transformer: Box<dyn StructureTransformer>,
}

impl PlacementScope {
    pub(in crate::terrain) fn begin(
        events: Option<&StructurePlacementEvents>,
        placement: StructurePlacement,
    ) -> Option<Self> {
        Some(Self {
            placement,
            transformer: events?(placement)?,
        })
    }

    pub(in crate::terrain) fn block(
        &mut self,
        read: impl Fn([i32; 3]) -> u32,
        pos: [i32; 3],
        state: u32,
    ) -> u32 {
        let region = StructureRegion { placement: self.placement, read: &read };
        self.transformer.block(&region, pos, state)
    }

    pub(in crate::terrain) fn entity(
        &mut self,
        read: impl Fn([i32; 3]) -> u32,
        entity: &mut Compound,
    ) -> bool {
        let region = StructureRegion { placement: self.placement, read: &read };
        self.transformer.entity(&region, entity)
    }
}

pub(in crate::terrain) struct SurfacePlacement<'a> {
    pub scope: PlacementScope,
    pub neighbor: &'a dyn Fn([i32; 3]) -> u32,
}

type BlockWrite = ([i32; 3], u32);
type PlacementResult = Arc<OnceLock<ReplayResult>>;

#[derive(Default)]
struct ReplayResult {
    blocks: HashMap<(BlockWrite, u16), u32>,
    entities: Vec<(Compound, Option<Compound>)>,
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
    occurrences: HashMap<BlockWrite, u16>,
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
        let key = (pos, state);
        let occurrence = self.occurrences.entry(key).or_default();
        let index = (key, *occurrence);
        *occurrence = occurrence.saturating_add(1);
        match &mut self.run {
            PlacementRun::First {
                transformer,
                writes,
                ..
            } => {
                let transformed = transformer.as_mut().unwrap().block(region, pos, state);
                if transformed != state {
                    writes.blocks.insert(index, transformed);
                }
                transformed
            }
            PlacementRun::Replay(result) => {
                result.wait().blocks.get(&index).copied().unwrap_or(state)
            }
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
                let allowed = transformer.as_mut().unwrap().entity(region, entity);
                writes
                    .entities
                    .push((original, allowed.then(|| entity.clone())));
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
                    .filter(|(original, _)| original == entity)
                    .nth(occurrence)
                    .map(|(_, edit)| edit);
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
}

/// The first run of a placement owns the callbacks until the writer exits.
/// Overlapping decoration windows replay only its recorded edits.
pub(crate) fn canonical_placement_events(
    events: StructurePlacementEvents,
) -> StructurePlacementEvents {
    let placements = Mutex::new(HashMap::<_, PlacementResult>::new());
    Arc::new(move |placement| {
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
            assert_eq!(scope.block(|_| old, [0; 3], 4), 5);
            assert_eq!(scope.block(|_| old, [0; 3], 4), 6);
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
}
