//! Native structure writers can attach a transformer for one start's
//! placement into one decoration column.
use crate::nbt::Compound;
use crate::region::ChunkPos;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// The live block view for a single write. The one-column buffer follows
/// LimitedRegion's bounds. Its borrow ends when the transformer returns.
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

/// A native placement hook is consumed at the end of the writer's scope.
/// The block being written is still absent from the region when this runs.
pub trait StructureTransformer {
    fn block(&mut self, region: &StructureRegion<'_>, pos: [i32; 3], state: u32) -> u32;
    fn entity(&mut self, region: &StructureRegion<'_>, entity: &mut Compound) -> bool;
}

/// Factory for native placement hooks. Scratch replays have their own
/// placements, so callers must make replayed transformations deterministic.
pub type StructurePlacementEvents =
    Arc<dyn Fn(StructurePlacement) -> Option<Box<dyn StructureTransformer>> + Send + Sync>;

pub(in crate::terrain) struct PlacementScope {
    placement: StructurePlacement,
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
