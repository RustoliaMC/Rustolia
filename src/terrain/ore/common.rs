//! Disk and spring features, interleaved with ores by the vanilla step and
//! placement index. Tick requests and post-processing positions retain Java
//! call order. Running those updates belongs to later chunk stages.
mod compile;
pub(super) use compile::state;
#[cfg(test)]
mod tests;
use super::*;
pub const VANILLA_DECORATIONS: &str = "target/registry/decorations.bin";

/// A pending fluid tick at an absolute block position. The state is the
/// runtime water or lava block state ID for the tick, including requests
/// for neighboring fluid made while opening a geode crack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpringTick {
    pub pos: [i32; 3],
    pub state: u32,
    pub delay: i32,
}

impl SpringTick {
    pub(in crate::terrain) fn immediate(pos: [i32; 3], state: u32) -> Self {
        Self {
            pos,
            state,
            delay: 0,
        }
    }
    pub(in crate::terrain) fn water(pos: [i32; 3], state: u32) -> Self {
        Self {
            pos,
            state,
            delay: 5,
        }
    }
}

/// A pending block update in world-generation call order. The namespaced
/// block identifier, delay and priority correspond to the Java i, t, p fields.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct GeneratedBlockTick {
    pub pos: [i32; 3],
    pub id: String,
    pub delay: i32,
    pub priority: i32,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct DecorationReport {
    pub stats: DecorationStats,
    pub nests: Vec<GeneratedNest>,
    pub gateways: Vec<GeneratedGateway>,
    /// Surviving monster room chests and spawners, in placement order.
    pub room_entities: Vec<TemplateBlockEntity>,
    pub crystals: Vec<GeneratedCrystal>,
    pub fluid_ticks: Vec<SpringTick>,
    pub block_ticks: Vec<GeneratedBlockTick>,
    pub post_processing: Vec<[i32; 3]>,
}

/// Includes only this target's pending updates, even when another source
/// made the relevant write. Positions are absolute block coordinates.
pub struct DecoratedVolume {
    pub volume: CarvedVolume,
    pub gateways: Vec<GeneratedGateway>,
    /// Surviving monster room chests and spawners, in placement order.
    pub room_entities: Vec<TemplateBlockEntity>,
    pub crystals: Vec<GeneratedCrystal>,
    pub fluid_ticks: Vec<SpringTick>,
    pub block_ticks: Vec<GeneratedBlockTick>,
    pub post_processing: Vec<[i32; 3]>,
}

impl DecoratedVolume {
    pub(super) fn target(volume: CarvedVolume, report: DecorationReport, cx: i32, cz: i32) -> Self {
        let local = |[x, _, z]: [i32; 3]| x >> 4 == cx && z >> 4 == cz;
        Self {
            volume,
            room_entities: report
                .room_entities
                .into_iter()
                .filter(|entry| local(entry.pos))
                .collect(),
            gateways: report
                .gateways
                .into_iter()
                .filter(|g| local(g.pos))
                .collect(),
            crystals: report
                .crystals
                .into_iter()
                .filter(|c| local(c.pos))
                .collect(),
            block_ticks: report
                .block_ticks
                .into_iter()
                .filter(|t| local(t.pos))
                .collect(),
            fluid_ticks: report
                .fluid_ticks
                .into_iter()
                .filter(|t| local(t.pos))
                .collect(),
            post_processing: report
                .post_processing
                .into_iter()
                .filter(|&p| local(p))
                .collect(),
        }
    }
}

/// Placement for the combined feature set. Use instead of the isolated ore
/// stage when replaying springs and disks, to preserve interleaved writes.
pub struct TerrainDecorator(pub(super) OreDecorator);

impl TerrainDecorator {
    pub(crate) fn update_feature_biomes(&mut self, enabled: impl Fn(&str, usize, bool) -> bool) {
        for feature in &mut self.0.features {
            for (biome, present) in feature.biomes.iter_mut().enumerate() {
                *present = enabled(&feature.name, biome, *present);
            }
        }
    }

    pub(crate) fn has_feature(&self, name: &str) -> bool {
        self.0.features.iter().any(|feature| feature.name == name)
    }

    /// Preserve the historical cavern-and-room profiles and each retained
    /// placement's original global feature index.
    pub(crate) fn retain_caverns_and_rooms(&mut self) {
        self.0.features.retain(|f| {
            !matches!(
                f.kind,
                Feature::Aquatic(_) | Feature::Stalk(_) | Feature::Fossil(_)
            )
        });
    }

    /// Read immutable carved inputs from the caller's cache in northwest
    /// order and replay the nine central sources. Profiles with no End
    /// placements load only the requested End chunk.
    pub fn decorate_target(
        &self,
        cx: i32,
        cz: i32,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
    ) -> io::Result<DecoratedVolume> {
        self.0.run_target(cx, cz, load)
    }

    /// As in `decorate_target`, additionally returning the target's bee
    /// nest block entities. Use this with `load_woodlands` for persistence.
    pub fn decorate_woodland_target(
        &self,
        cx: i32,
        cz: i32,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
    ) -> io::Result<(DecoratedVolume, Vec<GeneratedNest>)> {
        self.0.run_woodland_target(cx, cz, load, None)
    }

    pub(crate) fn decorate_biome_target(
        &self,
        target: ChunkPos,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        registry: &crate::registry::RegistrySnapshot,
        terrain: &crate::terrain::TerrainSampler,
    ) -> io::Result<(DecoratedVolume, Vec<GeneratedNest>)> {
        self.0.run_woodland_target(
            target.x,
            target.z,
            load,
            Some(DecorationContext {
                registry,
                terrain,
                structures: None,
            }),
        )
    }

    /// Apply one source to a mutable 3×3 window, ordered from northwest.
    pub fn decorate(
        &self,
        cx: i32,
        cz: i32,
        chunks: &mut [DecorationChunk<'_>; 9],
    ) -> io::Result<DecorationReport> {
        self.decorate_grid(cx.saturating_sub(1), cz.saturating_sub(1), 3, chunks)
    }

    /// The supplied northwest coordinates include the one-chunk border.
    pub fn decorate_grid(
        &self,
        nw_x: i32,
        nw_z: i32,
        width: usize,
        chunks: &mut [DecorationChunk<'_>],
    ) -> io::Result<DecorationReport> {
        self.0.run_grid(nw_x, nw_z, width, chunks, None)
    }
}

pub(super) struct Spring {
    below: bool,
    rock_count: usize,
    hole_count: usize,
    valid: Vec<u32>,
    state: u32,
}

impl Spring {
    pub(super) fn place(&self, grid: &mut Grid, origin: [i32; 3]) -> bool {
        let [x, y, z] = origin;
        let valid = |p| self.valid.contains(&grid.state(p).block);
        let below = [x, y - 1, z];
        if !valid([x, y + 1, z])
            || (self.below && !valid(below))
            || (!grid.air(origin) && !valid(origin))
        {
            return false;
        }
        let neighbors = [
            [x - 1, y, z],
            [x + 1, y, z],
            [x, y, z - 1],
            [x, y, z + 1],
            below,
        ];
        if neighbors.iter().filter(|&&p| valid(p)).count() != self.rock_count
            || neighbors.iter().filter(|&&p| grid.air(p)).count() != self.hole_count
        {
            return false;
        }
        grid.set(origin, self.state);
        grid.fluid_ticks
            .push(SpringTick::immediate(origin, self.state));
        true
    }
}

pub(super) enum Predicate {
    WellBase(u32),
    Block(i32, Vec<u32>),
    Water(i32),
    Solid(i32),
    Not(Box<Predicate>),
    Any(Vec<Predicate>),
}

impl Predicate {
    pub(super) fn matches(&self, grid: &Grid, pos: [i32; 3]) -> bool {
        let [x, y, z] = pos;
        match self {
            Self::WellBase(sand) => {
                grid.state(pos).block == *sand
                    && (-2..=2).all(|dx| {
                        (-2..=2).all(|dz| {
                            (-2..=-1).all(|dy| !grid.state([x + dx, y + dy, z + dz]).plant.air_tag)
                        })
                    })
            }
            Self::Block(dy, ids) => ids.contains(&grid.state([x, y + dy, z]).block),
            Self::Water(dy) => grid.state([x, y + dy, z]).water,
            Self::Solid(dy) => grid.state([x, y + dy, z]).legacy_solid,
            Self::Not(p) => !p.matches(grid, pos),
            Self::Any(children) => children.iter().any(|p| p.matches(grid, pos)),
        }
    }
}

pub(super) struct Disk {
    min_radius: i32,
    max_radius: i32,
    half_height: i32,
    target: Predicate,
    rules: Vec<(Predicate, u32)>,
    fallback: u32,
}

impl Disk {
    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: [i32; 3]) -> bool {
        let radius = self.min_radius + random.next_bounded(self.max_radius - self.min_radius + 1);
        let mut success = false;
        // BlockPos.betweenClosed changes X first, then Z at fixed Y.
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let mut above = false;
                for yy in (y - self.half_height..=y + self.half_height).rev() {
                    let pos = [x + dx, yy, z + dz];
                    if !self.target.matches(grid, pos) {
                        above = false;
                        continue;
                    }
                    let state = self
                        .rules
                        .iter()
                        .find(|(rule, _)| rule.matches(grid, pos))
                        .map_or(self.fallback, |&(_, id)| id);
                    grid.set(pos, state);
                    if !above {
                        for up in 1..=2 {
                            let p = [x + dx, yy + up, z + dz];
                            if grid.air(p) {
                                break;
                            }
                            grid.post_processing.push(p);
                        }
                    }
                    success = true;
                    above = true;
                }
            }
        }
        success
    }
}

impl Grid<'_, '_> {
    pub(in crate::terrain) fn state_id(&self, pos: [i32; 3]) -> u32 {
        self.index(pos)
            .map_or(0, |(chunk, cell)| self.chunks[chunk].state(cell))
    }

    pub(super) fn state(&self, pos: [i32; 3]) -> &State {
        &self.decorator.states[self.state_id(pos) as usize]
    }

    pub(super) fn set(&mut self, pos: [i32; 3], id: u32) {
        self.write_block(pos, id);
    }

    pub(super) fn write_block(&mut self, pos: [i32; 3], id: u32) -> u32 {
        self.write_structure_block(pos, id, &mut None)
    }

    pub(super) fn write_structure_block(
        &mut self,
        pos: [i32; 3],
        id: u32,
        data: &mut Option<crate::nbt::Compound>,
    ) -> u32 {
        if self.index(pos).is_none() {
            return id;
        }
        let id = if let Some(mut scope) = self.structure_placement.take() {
            let transformed = scope.block_with_data(|pos| self.state_id(pos), pos, id, data);
            self.apply_structure_edits(scope.take_block_edits());
            self.structure_placement = Some(scope);
            if (transformed as usize) < self.decorator.states.len() { transformed } else { id }
        } else {
            id
        };
        self.write_state(pos, id)
    }

    pub(super) fn apply_structure_edits(
        &mut self,
        edits: Vec<crate::terrain::structure::StructureBlockEdit>,
    ) {
        for mut edit in edits {
            let Some((chunk, cell)) = self.index(edit.pos) else { continue };
            if self.decorator.states.get(edit.state as usize).is_none() {
                continue;
            }
            self.write_state(edit.pos, edit.state);
            self.chunks[chunk].clear_update(cell);
            self.room_entities.retain(|entry| entry.pos != edit.pos);
            if let Some(mut data) = edit.data.take()
                && let Some(block) = self.registry.and_then(|registry| registry.block_state(edit.state))
            {
                for (key, value) in ["x", "y", "z"].into_iter().zip(edit.pos) {
                    data.insert(key, crate::nbt::Tag::Int(value));
                }
                self.room_entities.push(crate::terrain::structure::TemplateBlockEntity {
                    pos: edit.pos, block: block.name.clone(), data,
                });
            }
        }
    }

    fn write_state(&mut self, pos: [i32; 3], id: u32) -> u32 {
        let Some((chunk, cell)) = self.index(pos) else { return id };
        let old = self.chunks[chunk].write_state(cell, id);
        if let Some(writes) = &mut self.village_writes {
            self.chunks[chunk].clear_update(cell);
            if chunk == self.center {
                writes.push((pos, id));
            }
        }
        if old != id && !self.gateways.is_empty() {
            self.gateways.retain(|gateway| gateway.pos != pos);
        }
        if !self.room_entities.is_empty()
            && self.decorator.states[old as usize].block != self.decorator.states[id as usize].block
        {
            self.room_entities.retain(|entry| entry.pos != pos);
        }
        self.invalidate_plant_tops(chunk, cell, old, id);
        if self.decorator.states[old as usize].motion != self.decorator.states[id as usize].motion {
            self.floor[chunk][cell / self.decorator.height] = i16::MIN;
        }
        self.stats.blocks += 1;
        self.stats.neighbor_blocks += usize::from(chunk != self.center);
        id
    }

    pub(super) fn invalidate_plant_tops(&self, chunk: usize, cell: usize, old: u32, new: u32) {
        let old = &self.decorator.states[old as usize];
        let new = &self.decorator.states[new as usize];
        if old.air != new.air
            || old.motion_blocking != new.motion_blocking
            || old.plant.no_leaves != new.plant.no_leaves
        {
            self.plant_tops[chunk][cell / self.decorator.height].set([-1; 3]);
        }
    }

    pub(super) fn motion_blocking(&self, x: i32, z: i32) -> i32 {
        PlantMap::Motion
            .top(self, x, z)
            .map_or(self.decorator.min_y, |p| p[1])
    }
}
