//! Compiled material rules for the block replacement pass before carvers.

mod carve;
pub use carve::CarvingRange;
mod compile;
mod extensions;
mod rule;

use super::*;
use crate::climate::{BiomeZoom, ClimateSampler};
use crate::noise::Noise;
use crate::random::{LegacyPositionalRandomFactory, XoroshiroPositionalRandomFactory};
use crate::registry::RegistrySnapshot;
use crate::worldgen_density::blending::Blender;
use read::invalid;
use rule::{Anchor, Condition, Context, Rule};
use std::{io, sync::Arc};

const BIOMES: &str = "minecraft:worldgen/biome";

#[derive(Clone, Copy)]
enum Family {
    Legacy(LegacyPositionalRandomFactory),
    Modern(XoroshiroPositionalRandomFactory),
}

impl Family {
    fn derive(self, name: &str) -> Self {
        match self {
            Self::Legacy(factory) => Self::Legacy(factory.from_hash_of(name).fork_positional()),
            Self::Modern(factory) => Self::Modern(factory.from_hash_of(name).fork_positional()),
        }
    }
    fn draw(self, [x, y, z]: [i32; 3]) -> f32 {
        match self {
            Self::Legacy(factory) => factory.at(x, y, z).next_float(),
            Self::Modern(factory) => factory.at(x, y, z).next_float(),
        }
    }
    fn depth(self, x: i32, z: i32) -> f64 {
        match self {
            Self::Legacy(factory) => factory.at(x, 0, z).next_double(),
            Self::Modern(factory) => factory.at(x, 0, z).next_double(),
        }
    }
}

use super::weather::{Temperature, Weather};

/// Prepared for one world seed and vanilla preset. No references to the
/// registry are retained. A single sampler is shareable across workers.
pub struct SurfaceSampler {
    sampler: TerrainSampler,
    catalog: Option<carve::Catalog>,
    aquifer_surface: super::aquifer::SurfaceCache,
    world: Family,
    zoom: BiomeZoom,
    rule: Rule,
    flat_bedrock: std::sync::atomic::AtomicBool,
    blocks: [u32; 6],
    noises: Vec<NoiseStack>,
    surface: usize,
    secondary: usize,
    clay_offset: usize,
    bands: [u32; 192],
    pillars: [usize; 3],
    iceberg: [usize; 3],
    biomes: Vec<Weather>,
    oceans: [u32; 2],
    eroded: u32,
    ice: u32,
    snow: u32,
    temperature: Temperature,
    ore_random: XoroshiroPositionalRandomFactory,
}

/// Runtime block state IDs and post-processing flags, Y then X then Z.
#[derive(Clone)]
pub struct SurfaceChunk {
    pub states: Vec<u32>,
    pub updates: Vec<bool>,
}

impl SurfaceSampler {
    pub(crate) fn set_flat_bedrock(&self, enabled: bool) {
        self.flat_bedrock
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn set_flat_column(&mut self, column: Vec<super::BaseCell>) {
        self.sampler.flat_column = Some(column);
    }

    pub fn settings(&self) -> TerrainSettings {
        self.sampler.settings()
    }

    pub fn inner(&self) -> &TerrainSampler {
        &self.sampler
    }

    fn id(&self, block: BaseBlock) -> u32 {
        self.blocks[block as usize]
    }

    /// Apply the material pass with the supplied biome sections. Resolve
    /// neighboring biome sections in their usual generation order so the
    /// previous nearest point also breaks equal-distance ties consistently.
    pub fn chunk(
        &self,
        cx: i32,
        cz: i32,
        climate: &ClimateSampler<'_>,
        biomes: &[[u32; 64]],
    ) -> io::Result<SurfaceChunk> {
        self.shaped_chunk(
            cx,
            cz,
            climate,
            biomes,
            &super::structure::Beardifier::default(),
        )
    }

    fn shaped_chunk(
        &self,
        cx: i32,
        cz: i32,
        climate: &ClimateSampler<'_>,
        biomes: &[[u32; 64]],
        beard: &super::structure::Beardifier,
    ) -> io::Result<SurfaceChunk> {
        self.shaped_chunk_with_blending([cx, cz], climate, biomes, beard, None)
    }

    pub(crate) fn shaped_chunk_with_blending(
        &self,
        [cx, cz]: [i32; 2],
        climate: &ClimateSampler<'_>,
        biomes: &[[u32; 64]],
        beard: &super::structure::Beardifier,
        blending: Option<(&Blender, &RegistrySnapshot)>,
    ) -> io::Result<SurfaceChunk> {
        self.shaped_chunk_with_biomes(
            [cx, cz],
            biomes,
            beard,
            blending.map(|(blender, _)| blender),
            |x, z| {
                let min_section = self.settings().min_y >> 4;
                let mut nearby = vec![[0; 64]; biomes.len()];
                climate
                    .resolver()
                    .fill_chunk(x, z, min_section, &mut nearby);
                if let Some((blender, registry)) = blending {
                    blender.blend_quart_biomes([x, z], min_section, &mut nearby, registry);
                }
                Arc::new(nearby)
            },
            climate.end_ids().is_some(),
        )
    }

    pub(crate) fn shaped_chunk_with_biomes(
        &self,
        [cx, cz]: [i32; 2],
        biomes: &[[u32; 64]],
        beard: &super::structure::Beardifier,
        blending: Option<&Blender>,
        mut nearby: impl FnMut(i32, i32) -> Arc<Vec<[u32; 64]>>,
        vanilla_end: bool,
    ) -> io::Result<SurfaceChunk> {
        let settings = self.settings();
        let section_count = biomes.len();
        if !(settings.height / 16..=24).contains(&section_count) {
            return Err(invalid("invalid terrain biome section count"));
        }
        if biomes
            .iter()
            .flatten()
            .any(|&id| id as usize >= self.biomes.len())
        {
            return Err(invalid("invalid terrain biome id"));
        }
        if blending.is_none()
            && self.sampler.islands.is_some()
            && vanilla_end
            && matches!(self.rule,Rule::Block(id) if id==self.id(BaseBlock::EndStone))
            && biomes
                .iter()
                .flatten()
                .all(|&id| id != self.eroded && !self.oceans.contains(&id))
        {
            if cx.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                || cz.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
            {
                return Err(invalid("surface chunk outside world bounds"));
            }
            let cells = self.sampler.base_chunk_with_beardifier(cx, cz, beard);
            return Ok(SurfaceChunk {
                states: cells.iter().map(|cell| self.id(cell.block)).collect(),
                updates: vec![false; cells.len()],
            });
        }
        let mut neighbors: [Option<Arc<Vec<[u32; 64]>>>; 9] = Default::default();
        let min_y = settings.min_y >> 2;
        self.shaped_with_quarts(cx, cz, beard, blending, false, |[qx, qy, qz]| {
            let (x, z) = (qx >> 2, qz >> 2);
            let sections = if x == cx && z == cz {
                biomes
            } else {
                let index = ((x - cx + 1) + (z - cz + 1) * 3) as usize;
                neighbors[index]
                    .get_or_insert_with(|| nearby(x, z))
                    .as_slice()
            };
            let y = (qy - min_y).clamp(0, section_count as i32 * 4 - 1) as usize;
            sections[y >> 2][(y & 3) * 16 + (qz & 3) as usize * 4 + (qx & 3) as usize]
        })
    }

    fn height(&self, column: &[u32]) -> i32 {
        let min_y = self.settings().min_y;
        min_y
            + column
                .iter()
                .rposition(|&id| id != self.id(BaseBlock::Air))
                .map_or(0, |i| i as i32 + 1)
    }

    fn fluid(&self, id: u32) -> bool {
        id == self.id(BaseBlock::Water) || id == self.id(BaseBlock::Lava)
    }

    /// Accept an external quart-biome source, including neighbor queries
    /// along the chunk edges. The returned IDs must use this registry.
    pub fn chunk_with_quarts(
        &self,
        cx: i32,
        cz: i32,
        quart: impl FnMut([i32; 3]) -> u32,
    ) -> io::Result<SurfaceChunk> {
        self.chunk_with_quarts_and_blending(cx, cz, quart, None)
    }

    pub(crate) fn chunk_with_quarts_and_blending(
        &self,
        cx: i32,
        cz: i32,
        quart: impl FnMut([i32; 3]) -> u32,
        blender: Option<&Blender>,
    ) -> io::Result<SurfaceChunk> {
        self.shaped_with_quarts(
            cx,
            cz,
            &super::structure::Beardifier::default(),
            blender,
            true,
            quart,
        )
    }

    fn shaped_with_quarts(
        &self,
        cx: i32,
        cz: i32,
        beard: &super::structure::Beardifier,
        blender: Option<&Blender>,
        eager_biomes: bool,
        mut quart: impl FnMut([i32; 3]) -> u32,
    ) -> io::Result<SurfaceChunk> {
        if cx.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
            || cz.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
        {
            return Err(invalid("surface chunk outside world bounds"));
        }
        let biome = |quart: &mut dyn FnMut([i32; 3]) -> u32, pos| {
            let id = quart(self.zoom.quart(pos));
            if (id as usize) < self.biomes.len() {
                Ok(id)
            } else {
                Err(invalid("invalid surface biome"))
            }
        };
        let TerrainSettings { min_y, height, .. } = self.settings();
        let base = self.sampler.base_chunk_with_surface_cache(
            cx,
            cz,
            beard,
            blender,
            &self.aquifer_surface,
        );
        let mut states = base
            .iter()
            .map(|cell| self.id(cell.block))
            .collect::<Vec<_>>();
        let mut updates = base
            .iter()
            .map(|cell| cell.schedule_fluid_update)
            .collect::<Vec<_>>();
        let mut heights: [i32; 256] =
            std::array::from_fn(|i| self.height(&states[i * height..(i + 1) * height]));
        let preliminary = self.sampler.surface_plane(cx << 4, cz << 4);
        let mut ore = self.sampler.grids(cx << 4, cz << 4, 16, true);
        let mut flat = vec![0.; self.noises.len()];
        let air = self.id(BaseBlock::Air);
        for dx in 0..16 {
            let x = (cx << 4) + dx as i32;
            for dz in 0..16 {
                let z = (cz << 4) + dz as i32;
                let index = dx + dz * 16;
                let start = heights[index];
                let region = index * height..(index + 1) * height;
                let column = &mut states[region.clone()];
                let flags = &mut updates[region];
                let top_biome = biome(&mut quart, [x, start, z])?;
                if top_biome == self.eroded {
                    self.erode(column, x, z, start);
                    heights[index] = self.height(column);
                }
                let gradient_x =
                    heights[(dx + 1).min(15) + dz * 16] - heights[dx.saturating_sub(1) + dz * 16];
                let gradient_z =
                    heights[dx + (dz + 1).min(15) * 16] - heights[dx + dz.saturating_sub(1) * 16];
                for (slot, noise) in flat.iter_mut().zip(&self.noises) {
                    *slot = f64::from(noise.get(f64::from(x), 0., f64::from(z)));
                }
                let surface =
                    (flat[self.surface] * 2.75 + 3. + self.world.depth(x, z) * 0.25) as i32;
                let min_surface = preliminary[index].saturating_add(surface).saturating_sub(8);
                let mut above = 0;
                let mut water = None;
                let mut bottom = height;
                ore.column(dx, dz);
                // Changes to higher positions do not affect the downward
                // lookahead. Neighboring columns do see the new heightmaps.
                for i in (0..(heights[index] - min_y) as usize).rev() {
                    let old = column[i];
                    let y = min_y + i as i32;
                    if old == air {
                        above = 0;
                        water = None;
                    } else if self.fluid(old) {
                        water.get_or_insert(y + 1);
                    } else {
                        if bottom >= i {
                            bottom = column[..i]
                                .iter()
                                .rposition(|&id| id == air || self.fluid(id))
                                .map_or(0, |b| b + 1);
                        }
                        above += 1;
                        let pos = [x, y, z];
                        let context = Context {
                            pos,
                            surface,
                            min_surface,
                            steep: gradient_x <= -4 || gradient_z >= 4,
                            flat: &flat,
                            depth_above: above,
                            depth_below: (i - bottom + 1) as i32,
                            water,
                        };
                        // Most underground blocks never reach a biome test.
                        // External quart providers retain their eager checks.
                        let mut cached = eager_biomes.then(|| quart(self.zoom.quart(pos)));
                        let replacement =
                            self.rule.apply(&context, self, &mut ore.eval, &mut || {
                                *cached.get_or_insert_with(|| quart(self.zoom.quart(pos)))
                            });
                        if cached.is_some_and(|id| id as usize >= self.biomes.len()) {
                            return Err(invalid("invalid surface biome"));
                        }
                        if let Some(id) = replacement {
                            column[i] = id;
                            flags[i] |= self.fluid(id);
                        }
                    }
                }
                if self.oceans.contains(&top_biome) {
                    self.freeze(column, [x, start, z], min_surface, top_biome);
                }
                heights[index] = self.height(column);
            }
        }
        Ok(SurfaceChunk { states, updates })
    }
}
