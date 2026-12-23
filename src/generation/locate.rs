//! A read-only biome search retains no world, chunk or player locks.
use super::{Arc, BiomePreset, Climate, Generator};
use crate::climate::TargetPoint;
use std::ops::Range;

pub(crate) struct BiomeSource {
    fixed: Option<u32>,
    climate: Arc<Climate>,
    preset: BiomePreset,
    seed: i64,
}

impl Generator {
    pub(crate) fn biome_source(&self) -> BiomeSource {
        BiomeSource {
            fixed: self.flat.as_ref().map(|flat| flat.biome),
            climate: self.climate.clone(),
            preset: self.preset,
            seed: self.seed,
        }
    }
}

impl BiomeSource {
    /// MapItem.renderBiomePreviewMap at the requested scale. Paper queries the
    /// unzoomed seed biome at sea level once per pixel in row-major order.
    pub(crate) fn explorer_preview(&self, map: &crate::maps::MapData, water: &[bool]) -> Vec<u8> {
        let mut sampler = self.climate.sampler(self.preset, self.seed);
        sampler.fixed = self.fixed;
        let mut resolver = sampler.resolver();
        let mut wet = vec![false; 128 * 128];
        let scale = 1i32 << map.scale;
        for (i, cell) in wet.iter_mut().enumerate() {
            let x = (map.x / scale - 64 + (i % 128) as i32) * scale;
            let z = (map.z / scale - 64 + (i / 128) as i32) * scale;
            let id = resolver.biome_quart([x >> 2, 63 >> 2, z >> 2]);
            *cell = water.get(id as usize) == Some(&true);
        }
        let mut colors = vec![0; 128 * 128];
        for z in 1..127 {
            let wave = (crate::physics::sin_cos_radians(z as f32).0 * 7.) as i32;
            for x in 1..127 {
                let i = z * 128 + x;
                let neighbors = [
                    i - 129,
                    i - 128,
                    i - 127,
                    i - 1,
                    i + 1,
                    i + 127,
                    i + 128,
                    i + 129,
                ]
                .into_iter()
                .filter(|&j| wet[j])
                .count();
                // Packed COLOR_ORANGE for water and COLOR_BROWN for shores.
                colors[i] = if wet[i] {
                    match neighbors {
                        8 if z % 2 != 0 => 0,
                        8 => {
                            15 * 4
                                + match ((x as i32 + wave) / 8) % 5 {
                                    1 | 3 => 1,
                                    2 => 2,
                                    _ => 0,
                                }
                        }
                        6..=7 => 15 * 4 + 1,
                        2..=5 => 15 * 4,
                        _ => 15 * 4 + 3,
                    }
                } else {
                    match neighbors {
                        0 => 0,
                        1..=3 => 26 * 4 + 3,
                        _ => 26 * 4 + 1,
                    }
                };
            }
        }
        colors
    }

    /// BiomeSource.findClosestBiome3d operates on noise biomes, with no
    /// block zoom, chunk loading or world border clipping.
    pub(crate) fn locate(
        &self,
        origin: [i32; 3],
        height: Range<i32>,
        targets: &[bool],
        active: impl Fn() -> bool,
    ) -> Option<(u32, [i32; 3])> {
        self.locate_with_steps(origin, height, targets, [6400, 32, 64], active)
    }

    pub(crate) fn locate_with_steps(
        &self,
        [mut x, y, mut z]: [i32; 3],
        height: Range<i32>,
        targets: &[bool],
        [radius, horizontal_step, vertical_step]: [i32; 3],
        active: impl Fn() -> bool,
    ) -> Option<(u32, [i32; 3])> {
        if radius < 0 || horizontal_step <= 0 || vertical_step <= 0 {
            return None;
        }
        let allowed = |id: u32| targets.get(id as usize) == Some(&true);
        if let Some(biome) = self.fixed {
            return allowed(biome).then(|| (biome, [x, y.clamp(height.start + 1, height.end), z]));
        }
        let sampler = self.climate.sampler(self.preset, self.seed);
        let possible = match self.preset {
            BiomePreset::End => sampler.end_ids()?.into_iter().any(allowed),
            BiomePreset::Nether => self
                .climate
                .nether
                .points()
                .iter()
                .any(|p| allowed(p.biome)),
            _ => self
                .climate
                .overworld
                .points()
                .iter()
                .any(|p| allowed(p.biome)),
        };
        if !possible {
            return None;
        }

        // Mth.outFromOrigin tries the higher sample before the lower one
        // at each distance. Nether and End biome sources ignore Y.
        let bounds = height.start + 1..=height.end;
        let y = y.clamp(*bounds.start(), *bounds.end());
        let mut ys = vec![y];
        let mut resolver = sampler.resolver();
        let mut search = sampler.searcher();
        let horizontal = matches!(self.preset, BiomePreset::End | BiomePreset::Nether);
        if !horizontal {
            for delta in (vertical_step..height.end - height.start).step_by(vertical_step as usize) {
                ys.extend(
                    [y + delta, y - delta]
                        .into_iter()
                        .filter(|v| bounds.contains(v)),
                );
            }
        }
        // BlockPos.spiralAround starts at the origin. Visit the current
        // position before stepping, including the entire last east leg.
        let steps = i64::from(radius / horizontal_step);
        for leg in 0..=4 * steps {
            if !active() {
                return None;
            }
            let (dx, dz) = [(horizontal_step, 0), (0, horizontal_step), (-horizontal_step, 0), (0, -horizontal_step)][(leg % 4) as usize];
            for _ in 0..=leg / 2 {
                if horizontal {
                    let id = resolver.biome_quart([x >> 2, y >> 2, z >> 2]);
                    if allowed(id) {
                        return Some((id, [x, y, z]));
                    }
                } else {
                    let column = sampler.column(x & !3, z & !3);
                    for &sample_y in &ys {
                        // Keep the search cursor across columns. Java's
                        // previous nearest climate point breaks ties.
                        let id = search.find(TargetPoint::new(column.sample_y(sample_y & !3)));
                        if allowed(id) {
                            return Some((id, [x, sample_y, z]));
                        }
                    }
                }
                x = x.saturating_add(dx);
                z = z.saturating_add(dz);
            }
        }
        None
    }
}
