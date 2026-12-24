//! Shared Structure.onTopOfChunkCenter checks and single-chunk piece helpers.
use super::super::{BaseBlock, SurfaceChunk, TerrainSampler, read::invalid};
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use std::io;

impl StructurePlan<'_> {
    pub(super) fn center_entry(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
        key: &str,
        name: &str,
        opaque: fn(BaseBlock) -> bool,
    ) -> io::Result<Option<&StructureEntry>> {
        let Some(set) = self.center_set(terrain, chunk, key)? else {
            return Ok(None);
        };
        let [entry] = set.entries.as_slice() else {
            return Err(invalid("unsupported structure selection"));
        };
        if entry.name != name {
            return Err(invalid("unsupported surface structure"));
        }
        Ok(self
            .center_valid(terrain, chunk, entry, opaque)
            .then_some(entry))
    }

    pub(super) fn center_set(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
        key: &str,
    ) -> io::Result<Option<&StructureSet>> {
        if !self.uses(terrain)
            || chunk.x.unsigned_abs() > super::super::MAX_CARVED_CHUNK
            || chunk.z.unsigned_abs() > super::super::MAX_CARVED_CHUNK
        {
            return Err(invalid("incompatible terrain sampler or source chunk"));
        }
        let Some(set) = self.set(key) else {
            return Ok(None);
        };
        let shape = terrain.settings();
        if shape.min_y != -64 || shape.height != 384 {
            return Err(invalid("unsupported surface structure settings"));
        }
        Ok(self.matches(set, chunk).then_some(set))
    }

    pub(super) fn center_valid(
        &self,
        terrain: &TerrainSampler,
        chunk: ChunkPos,
        entry: &StructureEntry,
        opaque: fn(BaseBlock) -> bool,
    ) -> bool {
        let (qx, qz) = ((chunk.x << 2) + 2, (chunk.z << 2) + 2);
        let mut biomes = self.sampler.resolver();
        let mut valid = |qy| entry.accepts_biome(biomes.biome_quart([qx, qy, qz]));
        if !(-17..=79).any(&mut valid) {
            return false;
        }
        let height = terrain.base_height(qx << 2, qz << 2, opaque) - 1;
        valid(height >> 2)
    }
}

pub(super) struct Level<'a> {
    pub(super) registry: &'a RegistrySnapshot,
    cells: &'a mut SurfaceChunk,
    air: u32,
    pub(super) placement: Option<SurfacePlacement<'a>>,
}

impl Drop for Level<'_> {
    fn drop(&mut self) {
        if let Some(mut placement) = self.placement.take() {
            let edits = placement.scope.replay_final_blocks();
            self.apply_edits(&placement, edits);
        }
    }
}

impl<'a> Level<'a> {
    pub(super) fn new(
        cells: &'a mut SurfaceChunk,
        registry: &'a RegistrySnapshot,
    ) -> io::Result<Self> {
        if cells.states.len() != 256 * 384
            || cells.updates.len() != cells.states.len()
            || cells
                .states
                .iter()
                .any(|&id| id as usize >= registry.block_states().len())
        {
            return Err(invalid("invalid overworld structure volume"));
        }
        Ok(Self {
            registry,
            cells,
            placement: None,
            air: registry
                .default_block_state("minecraft:air")
                .ok_or_else(|| invalid("missing air"))?,
        })
    }

    fn index([x, y, z]: [i32; 3]) -> Option<usize> {
        (-64..320)
            .contains(&y)
            .then(|| ((x & 15) + (z & 15) * 16) as usize * 384 + (y + 64) as usize)
    }

    pub(super) fn get(&self, pos: [i32; 3]) -> u32 {
        Self::index(pos).map_or(self.air, |i| self.cells.states[i])
    }

    pub(super) fn set(&mut self, pos: [i32; 3], state: u32) {
        self.set_record(pos, state, None);
    }

    /// Reports whether the caller's original specialized record still applies.
    pub(super) fn set_record(&mut self, pos: [i32; 3], state: u32, original: Option<Compound>) -> bool {
        let mut intact = true;
        if let Some(i) = Self::index(pos) {
            let state = if let Some(mut placement) = self.placement.take() {
                let read = self.placement_reader(&placement);
                let mut data = original.clone();
                let transformed = placement.scope.block_with_data(read, pos, state, &mut data);
                self.apply_structure_edits(&mut placement);
                placement.edits.borrow_mut().retain(|edit| edit.pos != pos);
                let transformed = self.registry.block_state(transformed).map_or(state, |_| transformed);
                intact = original == data
                    && self.registry.block_state(state).unwrap().name
                        == self.registry.block_state(transformed).unwrap().name;
                if !intact && data.is_some()
                    && self.registry.block_metadata(transformed).is_some_and(|meta| meta.has_block_entity)
                {
                    placement.edits.borrow_mut().push(StructureBlockEdit { pos, state: transformed, data });
                }
                self.placement = Some(placement);
                transformed
            } else {
                state
            };
            self.cells.states[i] = state;
            self.cells.updates[i] = false;
        }
        intact
    }

    fn apply_structure_edits(&mut self, placement: &mut SurfacePlacement<'a>) {
        let edits = placement.scope.take_block_edits();
        self.apply_edits(placement, edits);
    }

    fn apply_edits(&mut self, placement: &SurfacePlacement<'a>, edits: Vec<StructureBlockEdit>) {
        let center = placement.scope.placement.chunk;
        for edit in edits {
            if self.registry.block_state(edit.state).is_none() {
                continue;
            }
            let [x, _, z] = edit.pos;
            if ChunkPos::new(x >> 4, z >> 4) == center
                && let Some(i) = Self::index(edit.pos)
            {
                self.cells.states[i] = edit.state;
                self.cells.updates[i] = false;
            }
            placement.edits.borrow_mut().push(edit);
        }
    }

    fn placement_reader(
        &self,
        placement: &SurfacePlacement<'a>,
    ) -> impl Fn([i32; 3]) -> u32 + use<'_, 'a> {
        let chunk = placement.scope.placement.chunk;
        let neighbor = placement.neighbor;
        let edits = placement.edits;
        move |pos @ [x, _, z]| {
            if ChunkPos::new(x >> 4, z >> 4) == chunk {
                self.get(pos)
            } else {
                edits.borrow().iter().rev().find(|edit| edit.pos == pos)
                    .map_or_else(|| neighbor(pos), |edit| edit.state)
            }
        }
    }

    pub(super) fn spawn(&mut self, entity: &mut Compound) -> bool {
        let Some(mut placement) = self.placement.take() else {
            return true;
        };
        let allowed = placement
            .scope
            .entity(self.placement_reader(&placement), entity);
        self.apply_structure_edits(&mut placement);
        self.placement = Some(placement);
        allowed
    }

    pub(super) fn replaceable(&self, pos: [i32; 3]) -> bool {
        let state = self.get(pos);
        self.registry.block_metadata(state).unwrap().is_air
            || matches!(
                self.name(state),
                "minecraft:water"
                    | "minecraft:lava"
                    | "minecraft:glow_lichen"
                    | "minecraft:seagrass"
                    | "minecraft:tall_seagrass"
            )
    }

    pub(super) fn name(&self, state: u32) -> &str {
        &self.registry.block_state(state).unwrap().name
    }
}

pub(super) fn start_nbt(source: ChunkPos, name: &str, piece: Compound) -> Compound {
    let mut start = Compound::new();
    start.insert("Children", Tag::List(vec![Tag::Compound(piece)]));
    start.insert("ChunkZ", Tag::Int(source.z));
    start.insert("id", Tag::String(name.into()));
    start.insert("ChunkX", Tag::Int(source.x));
    start.insert("references", Tag::Int(0));
    start
}
