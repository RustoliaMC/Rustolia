//! Sample light from the immutable chunks currently owned by a
//! region. A missing horizontal neighbor supplies no light.
mod publication;
use crate::chunk::ChunkData;
use crate::chunk_wire::ChunkIds;
use crate::protocol::invalid;
use crate::region::ChunkPos;
use crate::registry::{BlockMetadata, RegistrySnapshot};
pub(super) use publication::PublishedLight;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Weak};

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;
type Point = [i32; 3];

/// Generated and edited chunks can lack both light arrays. Sample the same
/// loaded inputs as the light engine and cache the raw levels before applying
/// time or weather. Weak identities also detect unloads, edits and newly loaded edges.
#[derive(Default)]
pub(super) struct Light {
    holders: Option<super::Index>,
    no_sky: bool,
    inputs: HashMap<ChunkPos, Option<Weak<ChunkData>>>,
    columns: HashMap<[i32; 2], i32>,
    emissions: HashMap<Point, u8>,
    samples: HashMap<Point, (u8, u8)>,
}

impl Light {
    pub(super) fn for_level(holders: Option<super::Index>, skylight: bool) -> Self {
        Self {
            holders,
            no_sky: !skylight,
            ..Self::default()
        }
    }

    pub(super) fn sample(
        &mut self,
        terrain: &Terrain,
        registry: &RegistrySnapshot,
        point @ [x, _, z]: Point,
    ) -> io::Result<(u8, u8)> {
        let _trace = crate::scheduler::trace::span("light");
        if !terrain.contains_key(&ChunkPos::new(x >> 4, z >> 4)) {
            return Err(invalid("light sample outside loaded terrain"));
        }
        if let Some(levels) = self.published(terrain, point) {
            return Ok(levels);
        }
        if self
            .inputs
            .iter()
            .any(|(pos, old)| old.as_ref().map(Weak::as_ptr) != terrain.get(pos).map(Arc::as_ptr))
            || self.samples.len() >= 1024
            || self.columns.len() >= 4096
        {
            self.inputs.clear();
            self.columns.clear();
            self.emissions.clear();
            self.samples.clear();
        }
        if let Some(&levels) = self.samples.get(&point) {
            return Ok(levels);
        }
        let emission = self.peak_emission(terrain, registry, point, 14);
        let levels = if self.no_sky && emission == 0 {
            (0, 0)
        } else if emission == 0 && self.direct(terrain, registry, point) {
            (15, 0)
        } else {
            self.trace::<1>(terrain, registry, point, emission, !self.no_sky)?
        };
        self.samples.insert(point, levels);
        Ok(levels)
    }

    // Threshold-only callers do not need dimmer sources. Retain the
    // published halo check, including after local edits in a farming patch.
    pub(super) fn threshold<const FLOOR: u8>(
        &self,
        terrain: &Terrain,
        registry: &RegistrySnapshot,
        point: Point,
        sky: bool,
    ) -> io::Result<(u8, u8)> {
        if let Some(levels) = self.published(terrain, point) {
            return Ok(levels);
        }
        above_threshold::<FLOOR>(terrain, registry, point, sky && !self.no_sky)
    }

    fn peak_emission(
        &mut self,
        terrain: &Terrain,
        registry: &RegistrySnapshot,
        [x, y, z]: Point,
        radius: i32,
    ) -> u8 {
        let mut emission = 0;
        let sections = |n: i32| ((n - radius) >> 4)..=((n + radius) >> 4);
        for cx in sections(x) {
            for cz in sections(z) {
                let cell = ChunkPos::new(cx, cz);
                let chunk = terrain.get(&cell);
                self.inputs.insert(cell, chunk.map(Arc::downgrade));
                let Some(chunk) = chunk else { continue };
                for sy in sections(y) {
                    let max = self.emissions.entry([cx, sy, cz]).or_insert_with(|| {
                        chunk
                            .section(sy)
                            .and_then(|s| s.block_palette())
                            .unwrap_or_default()
                            .iter()
                            .map(|state| registry.chunk_metadata(state).map_or(15, |m| m.emission))
                            .max()
                            .unwrap_or(0)
                    });
                    emission = emission.max(*max);
                }
            }
        }
        emission
    }

    fn direct(&mut self, terrain: &Terrain, registry: &RegistrySnapshot, [x, y, z]: Point) -> bool {
        let height = *self.columns.entry([x, z]).or_insert_with(|| {
            direct_sky(
                &terrain[&ChunkPos::new(x >> 4, z >> 4)],
                registry,
                x,
                -64,
                z,
            )
            .sky
        });
        // An unblocked column also lights the empty section below the world.
        y >= height || height == -64
    }

    // Reverse lighting::propagate from the candidate. Every ordinary edge
    // costs at least one, so a source more than 14 blocks away contributes
    // nothing. Direct sky is the only exception and uses a column query.
    fn trace<const FLOOR: u8>(
        &mut self,
        terrain: &Terrain,
        registry: &RegistrySnapshot,
        point: Point,
        emission: u8,
        include_sky: bool,
    ) -> io::Result<(u8, u8)> {
        let _trace = crate::scheduler::trace::span("bfs");
        let radius = i32::from(15 - FLOOR);
        let size = 2 * radius + 1;
        let index = |[x, y, z]: Point| {
            let [a, b, c] = point;
            (((y - b + radius) * size + z - c + radius) * size + x - a + radius) as usize
        };
        let mut seen = vec![0u8; size.pow(3) as usize];
        let mut queue: [Vec<_>; 16] = Default::default();
        let id = |[x, y, z]: Point| {
            let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
            match chunk.block(x, y, z) {
                None => Some(0),
                Some(s) if *s.name() == "minecraft:air" => Some(0),
                Some(s) => registry.block_id(s),
            }
        };
        let start = id(point).ok_or_else(|| invalid("missing light sample position"))?;
        queue[15].push((point, start));
        seen[index(point)] = 15;
        let (mut sky, mut block) = (0, 0);
        for level in (FLOOR..=15).rev() {
            if (!include_sky || sky >= level) && block >= emission.saturating_sub(15 - level) {
                break;
            }
            for (pos @ [x, y, z], here) in std::mem::take(&mut queue[usize::from(level)]) {
                if seen[index(pos)] > level {
                    continue;
                }
                let meta = registry
                    .block_metadata(here)
                    .ok_or_else(|| invalid("invalid light cell"))?;
                if include_sky && sky < level && self.direct(terrain, registry, pos) {
                    sky = level;
                }
                block = block.max(meta.emission.saturating_sub(15 - level));
                let next = level.saturating_sub(meta.opacity.max(1));
                if next < FLOOR
                    || (!include_sky || next <= sky) && block >= emission.saturating_sub(15 - next)
                {
                    continue;
                }
                // Face order is the direction of light travelling from the
                // neighboring source into the current cell.
                let sources = [
                    [x, y + 1, z],
                    [x, y - 1, z],
                    [x, y, z + 1],
                    [x, y, z - 1],
                    [x + 1, y, z],
                    [x - 1, y, z],
                ];
                for (face, source) in sources.into_iter().enumerate() {
                    let best = &mut seen[index(source)];
                    if *best >= next {
                        continue;
                    }
                    let Some(from) = id(source) else { continue };
                    let sided =
                        |m: &BlockMetadata| m.can_occlude && m.uses_shape_for_light_occlusion;
                    if (sided(meta) || registry.block_metadata(from).is_some_and(sided))
                        && registry.light_blocked(from, here, face as u8) != Some(false)
                    {
                        continue;
                    }
                    *best = next;
                    queue[usize::from(next)].push((source, from));
                }
            }
        }
        Ok((sky, block))
    }
}

/// Overworld magic brightness first reaches 0.5 at raw level 12. Only
/// sources within three ordinary edges can affect this threshold. Sample
/// the immutable owner view without filling the full light cache.
pub(super) fn bright_levels(
    terrain: &Terrain,
    registry: &RegistrySnapshot,
    point: Point,
    include_sky: bool,
) -> io::Result<(u8, u8)> {
    above_threshold::<12>(terrain, registry, point, include_sky)
}

/// Only sources at most 15 - FLOOR edges away can reach this level.
pub(super) fn above_threshold<const FLOOR: u8>(
    terrain: &Terrain,
    registry: &RegistrySnapshot,
    point: Point,
    include_sky: bool,
) -> io::Result<(u8, u8)> {
    let mut light = Light::default();
    let peak = light.peak_emission(terrain, registry, point, i32::from(15 - FLOOR));
    if !include_sky && peak < FLOOR {
        return Ok((0, 0));
    }
    light.trace::<FLOOR>(terrain, registry, point, peak, include_sky)
}

pub(super) struct Column {
    pub(super) sky: i32,
    pub(super) rain: i32,
}

/// New chunks and edits can lack stored light and heightmaps. Lateral
/// light cannot reach 15, so the vertical pass from lighting::propagate
/// suffices for canSeeSky. Glass transmits sun but still blocks rain.
pub(super) fn direct_sky(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    x: i32,
    bottom: i32,
    z: i32,
) -> Column {
    let mut column = Column {
        sky: -64,
        rain: -64,
    };
    let mut above = 0; // Vanilla air.
    let mut sided = false;
    for layer in (bottom.max(-64) >> 4..20).rev() {
        let section = chunk.section(layer);
        if !sided
            && section
                .and_then(|s| s.block_palette())
                .is_none_or(|palette| matches!(palette, [only] if *only.name() == "minecraft:air"))
        {
            above = 0;
            continue;
        }
        let base = layer << 4;
        for y in (bottom.max(base)..base + 16).rev() {
            let state = section.and_then(|s| s.block(x, y, z));
            let id = match state {
                None => 0,
                Some(s) if *s.name() == "minecraft:air" => 0,
                Some(s) => registry.block_id(s).unwrap_or(u32::MAX),
            };
            let Some(meta) = registry.block_metadata(id) else {
                return Column {
                    sky: y + 1,
                    rain: column.rain.max(y + 1),
                };
            };
            if meta.motion_blocking {
                column.rain = column.rain.max(y + 1);
            }
            let current = meta.can_occlude && meta.uses_shape_for_light_occlusion;
            if meta.opacity != 0
                || (sided || current) && registry.light_blocked(above, id, 0) != Some(false)
            {
                column.sky = y + 1;
                column.rain = column.rain.max(column.sky);
                return column;
            }
            above = id;
            sided = current;
        }
    }
    column
}

#[test]
fn threshold_matches_full_sky_across_a_roof_edge() -> io::Result<()> {
    use crate::chunk::BlockState;

    let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
    let key = ChunkPos::new(0, 0);
    let mut chunk = ChunkData::new_flat(
        key,
        0,
        1,
        &[(16, BlockState::new("minecraft:air"))],
        "minecraft:plains",
    )
    .unwrap();
    for x in 0..12 {
        for z in 0..16 {
            chunk
                .set_block(x, 10, z, BlockState::new("minecraft:stone"))
                .unwrap();
        }
    }
    let terrain = HashMap::from([(key, Arc::new(chunk))]);
    let mut light = Light::default();
    for x in 3..=12 {
        let point = [x, 9, 8];
        let full = light.sample(&terrain, &registry, point)?;
        let bounded = light.threshold::<9>(&terrain, &registry, point, true)?;
        assert_eq!(full.0, (x + 3) as u8);
        for dark in 0..=11 {
            assert_eq!(
                full.0.saturating_sub(dark) >= 9,
                bounded.0.saturating_sub(dark) >= 9
            );
        }
        assert_eq!(
            light.threshold::<12>(&terrain, &registry, point, false)?.1,
            0
        );
    }
    Ok(())
}
