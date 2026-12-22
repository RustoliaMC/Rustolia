use super::*;
use crate::climate::BiomeResolver;
use crate::random::WorldgenRandom;
use params::Catalog;

/// A maximal carved Y interval in a local X/Z column, inclusive at both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarvingRange {
    pub x: usize,
    pub z: usize,
    pub bottom: i32,
    pub top: i32,
}

pub(super) struct Mask {
    pub origin: [i32; 2],
    pub settings: TerrainSettings,
    bits: Vec<u64>,
}

impl Mask {
    pub fn create(
        owner: &SurfaceSampler,
        catalog: &Catalog,
        cx: i32,
        cz: i32,
        biomes: &mut BiomeResolver<'_>,
        common: Option<&[usize]>,
        blender: Option<&Blender>,
    ) -> io::Result<Vec<CarvingRange>> {
        let settings = owner.settings();
        let mut mask = Self {
            origin: [cx << 4, cz << 4],
            settings,
            bits: vec![0; settings.height * 4],
        };
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        for x in cx - 8..=cx + 8 {
            for z in cz - 8..=cz + 8 {
                let order = if let Some(order) = common {
                    order
                } else {
                    let biome = biomes.biome_quart([x << 2, 0, z << 2]);
                    catalog
                        .ordered
                        .get(biome as usize)
                        .ok_or_else(|| invalid("invalid source biome"))?
                };
                for (index, &id) in order.iter().enumerate() {
                    rng.set_large_feature_seed(
                        owner.sampler.seed().wrapping_add(index as i64),
                        x,
                        z,
                    );
                    let carver = &catalog.carvers[id];
                    if rng.next_float() <= carver.chance {
                        carver.carve(&mut mask, &mut rng, [x << 4, z << 4]);
                    }
                }
            }
        }
        Ok(mask.segments(blender))
    }

    /// CarvingMask uses Z then X above Y, opposite the density buffer.
    fn segments(self, blender: Option<&Blender>) -> Vec<CarvingRange> {
        let TerrainSettings { height, min_y, .. } = self.settings;
        let mut ranges = Vec::new();
        for column in 0..256 {
            let mut start = None;
            for y in 0..height {
                let bit = column * height + y;
                if self.bits[bit >> 6] & (1u64 << (bit & 63)) != 0
                    && blender.is_none_or(|blender| {
                        !blender.blocks_carving([
                            self.origin[0] + (column >> 4) as i32,
                            min_y + y as i32,
                            self.origin[1] + (column & 15) as i32,
                        ])
                    })
                {
                    start.get_or_insert(y);
                } else if let Some(first) = start.take() {
                    ranges.push(CarvingRange {
                        x: column >> 4,
                        z: column & 15,
                        bottom: min_y + first as i32,
                        top: min_y + y as i32 - 1,
                    });
                }
            }
        }
        ranges
    }

    fn relative(&self, [x, _, z]: [f64; 3]) -> [f64; 2] {
        [
            x - f64::from(self.origin[0] + 8),
            z - f64::from(self.origin[1] + 8),
        ]
    }

    pub fn reachable(&self, point: [f64; 3], remaining: i32, thickness: f32) -> bool {
        let [dx, dz] = self.relative(point);
        let steps = f64::from(remaining);
        let radius = f64::from(thickness + 2. + 16.);
        dx * dx + dz * dz - steps * steps <= radius * radius
    }

    pub fn ellipsoid(
        &mut self,
        point: [f64; 3],
        horizontal: f64,
        vertical: f64,
        keep: impl Fn(f64, f64, f64, usize) -> bool,
    ) {
        let limit = 16. + horizontal * 2.;
        if horizontal <= 0.
            || vertical <= 0.
            || self.relative(point).iter().any(|d| d.abs() > limit)
        {
            return;
        }
        let [ox, oz] = self.origin;
        let [x, y, z] = point;
        let TerrainSettings { height, min_y, .. } = self.settings;
        let x0 = ((x - horizontal).floor() as i32 - ox - 1).max(0);
        let x1 = ((x + horizontal).floor() as i32 - ox).min(15);
        let z0 = ((z - horizontal).floor() as i32 - oz - 1).max(0);
        let z1 = ((z + horizontal).floor() as i32 - oz).min(15);
        // Java excludes minY and protects seven top blocks on a fresh chunk.
        let y0 = ((y - vertical).floor() as i32 - 1).max(min_y + 1);
        let y1 = ((y + vertical).floor() as i32 + 1).min(min_y + height as i32 - 8);
        for lx in x0..=x1 {
            let dx = (f64::from(ox + lx) + 0.5 - x) / horizontal;
            for lz in z0..=z1 {
                let dz = (f64::from(oz + lz) + 0.5 - z) / horizontal;
                if dx * dx + dz * dz >= 1. {
                    continue;
                }
                for by in y0 + 1..=y1 {
                    let dy = (f64::from(by) - 0.5 - y) / vertical;
                    let index = (by - min_y) as usize;
                    if keep(dx, dy, dz, index) {
                        let bit = (lx * 16 + lz) as usize * height + index;
                        self.bits[bit >> 6] |= 1u64 << (bit & 63);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mask() -> Mask {
        Mask {
            origin: [-16, -32],
            settings: TerrainSettings {
                min_y: -64,
                height: 384,
                sea_level: 63,
            },
            bits: vec![0; 384 * 4],
        }
    }

    #[test]
    fn ellipsoids_clip_to_unprotected_layers_and_visit_x_then_z() {
        let mut mask = mask();
        mask.ellipsoid([-8., 100., -24.], 30., 500., |_, _, _, _| true);
        let runs = mask.segments(None);
        assert_eq!(runs.len(), 256);
        for (i, run) in runs.iter().enumerate() {
            assert_eq!([run.x, run.z], [i >> 4, i & 15]);
            assert_eq!([run.bottom, run.top], [-62, 312]);
        }
    }

    #[test]
    fn disjoint_segments_do_not_link_neighboring_columns() {
        let mut mask = mask();
        for y in [-10., 5., 5.] {
            mask.ellipsoid([-14.5, y, -29.5], 0.5, 2., |_, _, _, _| true);
        }
        mask.ellipsoid([50., 0., 50.], 0.5, 5., |_, _, _, _| true);
        assert_eq!(
            mask.segments(None),
            vec![
                CarvingRange {
                    x: 1,
                    z: 2,
                    bottom: -12,
                    top: -7
                },
                CarvingRange {
                    x: 1,
                    z: 2,
                    bottom: 3,
                    top: 8
                },
            ]
        );
    }
}
