//! Disk and spring features, interleaved with ores by the vanilla step and
//! placement index. Tick requests and post-processing positions retain Java
//! call order. Running those updates belongs to later chunk stages.
mod compile;
pub(super) use compile::state;
#[cfg(test)]
mod terrain_updates;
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
    /// Apply once to the final Overworld target, before chunk conversion.
    /// Supply that target's terrain events from before decoration. Updates
    /// cleared by later writes and repeated offsets are still events. The
    /// existing post list must contain only later structure and feature calls.
    pub(crate) fn prepend_terrain_updates(
        &mut self,
        pos: ChunkPos,
        min_section_y: i32,
        marks: &[Vec<u16>; 24],
    ) -> io::Result<()> {
        // Match the bounds of ChunkData::fluid_post_positions.
        const LIMIT: usize = 24 * 4096;
        if min_section_y != -4
            || self.volume.biomes.len() != marks.len()
            || self.volume.cells.states.len() != LIMIT
            || self.volume.cells.updates.len() != LIMIT
        {
            return Err(invalid("terrain updates require a normal Overworld volume"));
        }
        let [Some(x0), Some(z0)] = [pos.x.checked_mul(16), pos.z.checked_mul(16)] else {
            return Err(invalid(
                "terrain update chunk outside block coordinate range",
            ));
        };
        let count = marks
            .iter()
            .try_fold(self.post_processing.len(), |count, row| {
                count.checked_add(row.len()).filter(|&n| n <= LIMIT)
            })
            .ok_or_else(|| invalid("too many combined post-processing entries"))?;
        if self
            .post_processing
            .iter()
            .any(|&[x, y, z]| x >> 4 != pos.x || z >> 4 != pos.z || !(-64..320).contains(&y))
        {
            return Err(invalid("decoration update outside target volume"));
        }
        let mut ordered = Vec::with_capacity(count);
        for (section, row) in marks.iter().enumerate() {
            let y0 = (min_section_y + section as i32) * 16;
            for &packed in row {
                if packed > 4095 {
                    return Err(invalid("invalid packed terrain update"));
                }
                let offset = i32::from(packed);
                ordered.push([
                    x0 + (offset & 15),
                    y0 + ((offset >> 4) & 15),
                    z0 + (offset >> 8),
                ]);
            }
        }
        ordered.append(&mut self.post_processing);
        self.post_processing = ordered;
        // Overworld decoration only clears terrain flags. Its own marks go
        // into post_processing. Suppress from_noise's lossy flag traversal.
        self.volume.cells.updates.fill(false);
        Ok(())
    }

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
            .map_or(0, |(chunk, cell)| self.chunks[chunk].cells.states[cell])
    }

    pub(super) fn state(&self, pos: [i32; 3]) -> &State {
        &self.decorator.states[self.state_id(pos) as usize]
    }

    pub(super) fn set(&mut self, pos: [i32; 3], id: u32) {
        let Some((chunk, cell)) = self.index(pos) else {
            return;
        };
        let old = std::mem::replace(&mut self.chunks[chunk].cells.states[cell], id);
        if let Some(writes) = &mut self.village_writes {
            self.chunks[chunk].cells.updates[cell] = false;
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
        if self.decorator.states[old as usize].motion != self.decorator.states[id as usize].motion {
            let slot = self.slot(chunk);
            self.floor[slot][cell / self.decorator.height] = i16::MIN;
        }
        self.stats.blocks += 1;
        self.stats.neighbor_blocks += usize::from(chunk != self.center);
    }

    pub(super) fn motion_blocking(&self, x: i32, z: i32) -> i32 {
        let (chunk, column) = self.column(x, z);
        let d = self.decorator;
        let start = column * d.height;
        let states = &self.chunks[chunk].cells.states[start..start + d.height];
        d.min_y
            + states
                .iter()
                .rposition(|&id| d.states[id as usize].motion_blocking)
                .map_or(0, |y| y as i32 + 1)
    }
}
