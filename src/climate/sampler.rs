//! Vanilla six-channel climate routers. Existing-world blending is disabled,
//! as in SamplerContext.EMPTY_UNCACHED used by the Java comparison.

use super::{BiomeSearch, Climate, ParameterList, TargetPoint};
use crate::noise::{EndIslands, Noise, NoiseStack, NormalNoise};
use crate::random::{
    LegacyRandomSource, PositionalRandomFactory, RandomSource, XoroshiroRandomSource,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BiomePreset {
    Nether,
    Overworld,
    LargeBiomes,
    Amplified,
    End,
}

/// Seeded noises are immutable and can be shared between workers. Each
/// worker should retain its own BiomeSearch for consecutive lookups.
pub struct ClimateSampler<'a> {
    pub(crate) fixed: Option<u32>,
    pub(crate) custom: Option<&'a dyn QuartBiomeSource>,
    list: &'a ParameterList,
    noise: Arc<ClimateNoise>,
    end: Option<&'a super::end::EndBiomes>,
    offset: Option<&'a Spline>,
}

pub(crate) trait QuartBiomeSource: Sync {
    fn quart_biome(&self, quart: [i32; 3]) -> u32;
}

/// Seeded noise shared by samplers bound to the generator's climate tables.
pub(crate) struct OwnedClimateSampler {
    preset: BiomePreset,
    noise: Arc<ClimateNoise>,
}

enum ClimateNoise {
    End(Box<EndIslands>),
    Nether(NoiseStack, NoiseStack),
    Overworld(Box<Overworld>),
}

struct Overworld {
    temperature: NoiseStack,
    humidity: NoiseStack,
    shift: NoiseStack,
    continents: NoiseStack,
    erosion: NoiseStack,
    ridge: NoiseStack,
}

impl Climate {
    pub fn sampler(&self, preset: BiomePreset, seed: i64) -> ClimateSampler<'_> {
        OwnedClimateSampler::new(preset, seed).bind(self)
    }
}

impl OwnedClimateSampler {
    pub(crate) fn new(preset: BiomePreset, seed: i64) -> Self {
        let noise = match preset {
            BiomePreset::End => ClimateNoise::End(Box::new(EndIslands::new(seed))),
            BiomePreset::Nether => {
                let settings = NormalNoise::create_parity(-7, &[1., 1.]).unwrap();
                let nether = |seed| {
                    settings
                        .create_for_legacy_nether_biome(&mut LegacyRandomSource::new(seed))
                        .unwrap()
                };
                ClimateNoise::Nether(nether(seed), nether(seed.wrapping_add(1)))
            }
            _ => ClimateNoise::Overworld(Box::new(Self::overworld(preset, seed))),
        };
        Self {
            preset,
            noise: Arc::new(noise),
        }
    }

    fn overworld(preset: BiomePreset, seed: i64) -> Overworld {
        let factory = XoroshiroRandomSource::new(seed).fork_positional();
        let noise = |name: &str, first, mods: &[f64]| {
            let mut source = factory.from_hash_of(&format!("minecraft:{name}"));
            NormalNoise::create_parity(first, mods)
                .unwrap()
                .create(&mut source)
        };
        // Large biomes lower the first octave by two and use distinct keys.
        // Ridge and shift remain common to all three overworld variants.
        let climate = |key: &str, first, mods: &[f64]| {
            if preset == BiomePreset::LargeBiomes {
                noise(&format!("{key}_large"), first - 2, mods)
            } else {
                noise(key, first, mods)
            }
        };
        Overworld {
            temperature: climate("temperature", -10, &[1.5, 0., 1., 0., 0., 0.]),
            humidity: climate("vegetation", -8, &[1., 1., 0., 0., 0., 0.]),
            shift: noise("offset", -3, &[1., 1., 1., 0.]),
            continents: climate("continentalness", -9, &[1., 1., 2., 2., 2., 1., 1., 1., 1.]),
            erosion: climate("erosion", -9, &[1., 1., 0., 1., 1.]),
            ridge: noise("ridge", -7, &[1., 2., 1., 0., 0., 0.]),
        }
    }

    pub(crate) fn bind<'a>(&self, climate: &'a Climate) -> ClimateSampler<'a> {
        let (list, end, offset) = match self.preset {
            BiomePreset::End => (&climate.end.outer, Some(&climate.end), None),
            BiomePreset::Nether => (&climate.nether, None, None),
            _ => (
                &climate.overworld,
                None,
                Some(&climate.offsets[usize::from(self.preset == BiomePreset::Amplified)]),
            ),
        };
        ClimateSampler {
            fixed: None,
            custom: None,
            list,
            noise: Arc::clone(&self.noise),
            end,
            offset,
        }
    }
}

/// Reusable X/Z sample for an entire vertical biome column.
#[derive(Clone, Copy, Debug)]
pub struct ClimateColumn {
    raw: [f32; 6],
    has_depth: bool,
}

impl ClimateColumn {
    pub fn sample_y(&self, block_y: i32) -> [f32; 6] {
        let mut values = self.raw;
        if self.has_depth {
            let y = (block_y.clamp(-64, 320) + 64) as f32;
            values[4] += 1.5 + y * (-3. / 384.);
        }
        values
    }
}

impl<'a> ClimateSampler<'a> {
    /// Search quantized climate points. In the End this covers the outer
    /// islands only. Use resolver() for coordinate-aware biome lookup.
    pub fn searcher(&self) -> BiomeSearch<'a> {
        self.list.searcher()
    }

    pub fn column(&self, block_x: i32, block_z: i32) -> ClimateColumn {
        let x = f64::from(block_x) * 0.25;
        let z = f64::from(block_z) * 0.25;
        let over = match self.noise.as_ref() {
            ClimateNoise::End(islands) => {
                return ClimateColumn {
                    raw: [0., 0., 0., islands.erosion(block_x, block_z), 0., 0.],
                    has_depth: false,
                };
            }
            ClimateNoise::Nether(temperature, humidity) => {
                return ClimateColumn {
                    raw: [
                        temperature.get(x, 0., z),
                        humidity.get(x, 0., z),
                        0.,
                        0.,
                        0.,
                        0.,
                    ],
                    has_depth: false,
                };
            }
            ClimateNoise::Overworld(over) => over,
        };
        let shifted_x = x + f64::from(over.shift.get(x, 0., z) * 4.);
        let shifted_z = z + f64::from(over.shift.get(z, x, 0.) * 4.);
        let value = |noise: &NoiseStack| noise.get(shifted_x, 0., shifted_z);
        let continents = value(&over.continents);
        let erosion = value(&over.erosion);
        let weirdness = value(&over.ridge);
        let folded = ((weirdness.abs() - 0.6666667).abs() - 0.33333334) * -3.;
        let offset = -0.50375 + self.offset.unwrap().sample([continents, erosion, folded]);
        ClimateColumn {
            raw: [
                value(&over.temperature),
                value(&over.humidity),
                continents,
                erosion,
                offset,
                weirdness,
            ],
            has_depth: true,
        }
    }

    pub fn sample_block(&self, [x, y, z]: [i32; 3]) -> [f32; 6] {
        self.column(x, z).sample_y(y)
    }

    pub fn sample_quart(&self, quart: [i32; 3]) -> TargetPoint {
        TargetPoint::new(self.sample_block(quart.map(|v| v << 2)))
    }
}

pub(crate) enum Spline {
    Constant(f32),
    Curve { axis: usize, knots: Vec<Knot> },
}

pub(crate) struct Knot {
    pub location: f32,
    pub derivative: f32,
    pub value: Spline,
}

impl Spline {
    // CubicSpline.Multipoint.sample. Keep the original operation order,
    // including linear extension beyond a curve's first and last knots.
    fn sample(&self, axes: [f32; 3]) -> f32 {
        self.sample_with(&mut |axis| axes[axis])
    }

    pub(crate) fn sample_with(&self, axes: &mut impl FnMut(usize) -> f32) -> f32 {
        let (axis, knots) = match self {
            Self::Constant(value) => return *value,
            Self::Curve { axis, knots } => (*axis, knots),
        };
        let x = axes(axis);
        let upper = knots.partition_point(|k| k.location <= x);
        if upper == 0 || upper == knots.len() {
            let k = &knots[upper.saturating_sub(1)];
            let y = k.value.sample_with(axes);
            return if k.derivative == 0. {
                y
            } else {
                y + k.derivative * (x - k.location)
            };
        }
        let lo = &knots[upper - 1];
        let hi = &knots[upper];
        let width = hi.location - lo.location;
        let t = (x - lo.location) / width;
        let y1 = lo.value.sample_with(axes);
        let y2 = hi.value.sample_with(axes);
        let a = lo.derivative * width - (y2 - y1);
        let b = -hi.derivative * width + (y2 - y1);
        (y1 + t * (y2 - y1)) + t * (1. - t) * (a + t * (b - a))
    }
}

/// A worker-local search cursor attached to a particular seeded sampler.
pub struct BiomeResolver<'a> {
    sampler: &'a ClimateSampler<'a>,
    search: BiomeSearch<'a>,
}

impl ClimateSampler<'_> {
    pub(crate) fn possible_biomes(&self) -> Vec<u32> {
        if let Some(ids) = self.end_ids() {
            return ids.to_vec();
        }
        self.list.points().iter().map(|point| point.biome)
            .collect::<std::collections::BTreeSet<_>>().into_iter().collect()
    }

    pub(crate) fn end_ids(&self) -> Option<[u32; 5]> {
        if self.fixed.is_some() || self.custom.is_some() {
            return None;
        }
        self.end.map(|biomes| biomes.ids)
    }
    fn end_sampler(&self) -> Option<(&super::end::EndBiomes, &EndIslands)> {
        match self.noise.as_ref() {
            ClimateNoise::End(islands) => Some((self.end.unwrap(), islands)),
            _ => None,
        }
    }

    pub fn resolver(&self) -> BiomeResolver<'_> {
        BiomeResolver {
            sampler: self,
            search: self.searcher(),
        }
    }
}

impl BiomeResolver<'_> {
    pub fn biome_quart(&mut self, quart: [i32; 3]) -> u32 {
        if let Some(biome) = self.sampler.fixed {
            biome
        } else if let Some(source) = self.sampler.custom {
            source.quart_biome(quart)
        } else if let Some((biomes, islands)) = self.sampler.end_sampler() {
            biomes.resolve(islands, (quart[0] << 2) >> 4, (quart[2] << 2) >> 4)
        } else {
            self.search.find(self.sampler.sample_quart(quart))
        }
    }

    /// Generate consecutive sections bottom-up. Java samples X, Y, Z but
    /// stores the result at Y, Z, X. Preserve that order even on ties.
    pub fn fill_chunk(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        min_section_y: i32,
        sections: &mut [[u32; 64]],
    ) {
        if let Some(biome) = self.sampler.fixed {
            sections.fill([biome; 64]);
            return;
        }
        if let Some(source) = self.sampler.custom {
            for (index, section) in sections.iter_mut().enumerate() {
                for (i, biome) in section.iter_mut().enumerate() {
                    *biome = source.quart_biome([
                        chunk_x * 4 + (i & 3) as i32,
                        (min_section_y + index as i32) * 4 + (i >> 4) as i32,
                        chunk_z * 4 + ((i >> 2) & 3) as i32,
                    ]);
                }
            }
            return;
        }
        if let Some((biomes, islands)) = self.sampler.end_sampler() {
            sections.fill([biomes.resolve(islands, chunk_x, chunk_z); 64]);
            return;
        }
        let columns: [ClimateColumn; 16] = std::array::from_fn(|i| {
            let x = (chunk_x << 4).wrapping_add((i as i32 >> 2) * 4);
            let z = (chunk_z << 4).wrapping_add((i as i32 & 3) * 4);
            self.sampler.column(x, z)
        });
        for (index, section) in sections.iter_mut().enumerate() {
            let start_y = min_section_y.wrapping_add(index as i32) << 4;
            for x in 0..4 {
                for y in 0..4 {
                    let block_y = start_y.wrapping_add(y as i32 * 4);
                    for z in 0..4 {
                        let values = columns[x * 4 + z].sample_y(block_y);
                        section[y * 16 + z * 4 + x] = self.search.find(TargetPoint::new(values));
                    }
                }
            }
        }
    }
}
