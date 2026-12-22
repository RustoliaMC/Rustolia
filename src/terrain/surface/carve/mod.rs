//! Terrain carving after material replacement. The same volume and fluid
//! picker are used when re-evaluating the aquifer at zero density.
mod mask;
mod params;
mod tunnel;

use super::*;
use crate::climate::BiomeResolver;
use crate::terrain::aquifer::Aquifer;
pub use mask::CarvingRange;
pub(super) use params::Catalog;

impl SurfaceSampler {
    pub(crate) fn set_biome_carvers(&mut self, biome: u32, names: &[String]) -> io::Result<()> {
        let Some(catalog) = &mut self.catalog else {
            return Err(invalid("missing carver catalog"));
        };
        let definitions = self.sampler.source["carvers"]
            .as_object()
            .ok_or_else(|| invalid("missing carver registry"))?;
        let order = names
            .iter()
            .map(|name| {
                definitions
                    .keys()
                    .position(|key| key == name)
                    .ok_or_else(|| invalid("missing configured biome carver"))
            })
            .collect::<io::Result<_>>()?;
        catalog.ordered[biome as usize] = order;
        Ok(())
    }

    /// Generate surface blocks, then apply the cave and canyon masks.
    pub fn carved_chunk(
        &self,
        cx: i32,
        cz: i32,
        climate: &ClimateSampler<'_>,
        biomes: &[[u32; 64]],
    ) -> io::Result<SurfaceChunk> {
        self.carved_chunk_with_beardifier(
            cx,
            cz,
            climate,
            biomes,
            &crate::terrain::structure::Beardifier::default(),
        )
    }

    /// Apply the structure contribution before material replacement and
    /// carving. Start selection itself must still use the original column.
    pub fn carved_chunk_with_beardifier(
        &self,
        cx: i32,
        cz: i32,
        climate: &ClimateSampler<'_>,
        biomes: &[[u32; 64]],
        beard: &crate::terrain::structure::Beardifier,
    ) -> io::Result<SurfaceChunk> {
        let mut chunk = self.shaped_chunk(cx, cz, climate, biomes, beard)?;
        self.carve(cx, cz, climate, &mut chunk)?;
        Ok(chunk)
    }

    /// Apply new-chunk carving to an existing material pass. Returned mask
    /// intervals include protected and aquifer-blocked positions.
    pub fn carve(
        &self,
        cx: i32,
        cz: i32,
        climate: &ClimateSampler<'_>,
        chunk: &mut SurfaceChunk,
    ) -> io::Result<Vec<CarvingRange>> {
        self.carve_with_context(cx, cz, climate, chunk, None, None)
    }

    /// The same carver sequence can be used directly when every possible
    /// biome of this generator has that sequence.
    pub(crate) fn common_carvers(&self, ids: impl IntoIterator<Item = u32>) -> Option<u32> {
        let catalog = self.catalog.as_ref()?;
        let mut ids = ids.into_iter();
        let first = ids.next()?;
        let order = catalog.ordered.get(first as usize)?;
        ids.all(|id| catalog.ordered.get(id as usize) == Some(order))
            .then_some(first)
    }

    pub(crate) fn carve_with_context(
        &self,
        cx: i32,
        cz: i32,
        climate: &ClimateSampler<'_>,
        chunk: &mut SurfaceChunk,
        common_biome: Option<u32>,
        blender: Option<&Blender>,
    ) -> io::Result<Vec<CarvingRange>> {
        let catalog = self
            .catalog
            .as_ref()
            .ok_or_else(|| invalid("missing carvers, rerun rustoliaTerrainDump"))?;
        let TerrainSettings {
            min_y,
            height,
            sea_level,
        } = self.settings();
        if cx.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
            || cz.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
            || chunk.states.len() != height * 256
            || chunk.updates.len() != height * 256
            || chunk
                .states
                .iter()
                .any(|&v| v as usize >= catalog.protected.len())
        {
            return Err(invalid("invalid terrain chunk for carving"));
        }
        if let Some(ids) = climate.end_ids()
            && ids
                .iter()
                .all(|&id| catalog.ordered.get(id as usize).is_some_and(Vec::is_empty))
        {
            return Ok(Vec::new());
        }
        let mut biomes = climate.resolver();
        let common = common_biome.map(|id| catalog.ordered[id as usize].as_slice());
        let mut restore_biome_search = common.is_some();
        let mask = mask::Mask::create(self, catalog, cx, cz, &mut biomes, common, blender)?;
        if mask.is_empty() {
            return Ok(mask);
        }
        let mut aquifer = self.sampler.program.aquifer.map(|config| {
            Aquifer::new(
                &self.sampler,
                config,
                cx << 4,
                cz << 4,
                16,
                Some(&self.aquifer_surface),
            )
        });
        for &CarvingRange { x, z, bottom, top } in &mask {
            let mut grass = false;
            let bx = (cx << 4) + x as i32;
            let bz = (cz << 4) + z as i32;
            for y in (bottom..=top).rev() {
                let index = (z * 16 + x) * height + (y - min_y) as usize;
                let old = chunk.states[index];
                if catalog.protected[old as usize] {
                    continue;
                }
                grass |= catalog.grass.contains(&old);
                let (block, marked) = if let Some(aquifer) = &mut aquifer {
                    let cell = aquifer.substance([bx, y, bz], 0.);
                    if cell.block == BaseBlock::Stone {
                        continue;
                    }
                    (cell.block, cell.schedule_fluid_update)
                } else {
                    (
                        if y < sea_level {
                            BaseBlock::Lava
                        } else {
                            BaseBlock::Air
                        },
                        false,
                    )
                };
                let id = self.id(block);
                chunk.states[index] = id;
                chunk.updates[index] |= marked;
                if grass && chunk.states[index - 1] == catalog.dirt {
                    if std::mem::take(&mut restore_biome_search) {
                        // Preserve the previous climate result used to break
                        // ties in the first top-material lookup.
                        for x in cx - 8..=cx + 8 {
                            for z in cz - 8..=cz + 8 {
                                biomes.biome_quart([x << 2, 0, z << 2]);
                            }
                        }
                    }
                    if let Some(top) =
                        self.top_material(chunk, [bx, y - 1, bz], self.fluid(id), &mut biomes)
                    {
                        chunk.states[index - 1] = top;
                        chunk.updates[index - 1] |= self.fluid(top);
                    }
                }
            }
        }
        Ok(mask)
    }

    fn top_material(
        &self,
        chunk: &SurfaceChunk,
        pos: [i32; 3],
        wet: bool,
        biomes: &mut BiomeResolver<'_>,
    ) -> Option<u32> {
        let [x, y, z] = pos;
        let dx = (x & 15) as usize;
        let dz = (z & 15) as usize;
        let height = self.settings().height;
        let top = |x: usize, z: usize| {
            let i = (z * 16 + x) * height;
            self.height(&chunk.states[i..i + height])
        };
        let gradient_x = top((dx + 1).min(15), dz) - top(dx.saturating_sub(1), dz);
        let gradient_z = top(dx, (dz + 1).min(15)) - top(dx, dz.saturating_sub(1));
        let flat = self
            .noises
            .iter()
            .map(|noise| f64::from(noise.get(f64::from(x), 0., f64::from(z))))
            .collect::<Vec<_>>();
        let surface = (flat[self.surface] * 2.75 + 3. + self.world.depth(x, z) * 0.25) as i32;
        let min_surface = (self.sampler.chunk_surface_level(x, z).floor() as i32)
            .saturating_add(surface)
            .saturating_sub(8);
        let context = Context {
            pos,
            surface,
            min_surface,
            steep: gradient_x <= -4 || gradient_z >= 4,
            flat: &flat,
            depth_above: 1,
            depth_below: 1,
            water: wet.then_some(y + 1),
        };
        // The carver's resolver shares its previous climate result across
        // top-material lookups, including lookups without a biome rule.
        let biome = biomes.biome_quart(self.zoom.quart(pos));
        self.rule.apply(
            &context,
            self,
            &mut Evaluator::new(&self.sampler),
            &mut || biome,
        )
    }
}
