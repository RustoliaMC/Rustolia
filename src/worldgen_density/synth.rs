//! Legacy octave stacks and smeared Perlin noise.
use super::{DensityBuffer, DensityVolume, lerp};
use crate::noise::{Noise, NoiseError, NormalNoise, Normalization, PerlinNoise};
use crate::phys::BlockPos;
use crate::random::RandomSource;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NoiseHolder {
    Reference(#[serde(deserialize_with = "super::deserialize_identifier")] String),
    Inline(NoiseParameters),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseNormalization {
    #[default]
    Enabled,
    Disabled,
    Legacy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseParameters {
    pub base_octave: i32,
    #[serde(default = "default_amplitude")]
    pub base_amplitude: f64,
    #[serde(default = "default_octaves")]
    pub octave_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amplitude_modifiers: Vec<f64>,
    #[serde(default)]
    pub normalize: NoiseNormalization,
}

fn default_amplitude() -> f64 {
    1.
}
fn default_octaves() -> usize {
    1
}
impl NoiseParameters {
    pub fn build(&self) -> Result<NormalNoise, NoiseError> {
        if !(1..=32).contains(&self.octave_count) {
            return Err(NoiseError::InvalidOctave);
        }
        let defaults;
        let modifiers = if self.amplitude_modifiers.is_empty() {
            defaults = vec![1.; self.octave_count];
            &defaults
        } else if self.amplitude_modifiers.len() == self.octave_count {
            &self.amplitude_modifiers
        } else {
            return Err(NoiseError::InvalidOctave);
        };
        let mode = match self.normalize {
            NoiseNormalization::Enabled => Normalization::Enabled,
            NoiseNormalization::Disabled => Normalization::Disabled,
            NoiseNormalization::Legacy => Normalization::Legacy,
        };
        NormalNoise::new(self.base_octave, self.base_amplitude, modifiers, mode)
    }
}

pub struct LegacyFbmInitializer;

impl LegacyFbmInitializer {
    pub fn create_for_legacy_nether_biome(
        random: &mut impl RandomSource,
        first: i32,
        amplitudes: &[f64],
    ) -> Result<LegacyFbm, NoiseError> {
        if first > 0 || i64::from(first) + amplitudes.len() as i64 > 1 {
            return Err(NoiseError::PositiveLegacyOctave);
        }
        if !(-32..=0).contains(&first) || amplitudes.is_empty() {
            return Err(NoiseError::InvalidOctave);
        }
        let count = amplitudes.len();
        let zero = (-first) as usize;
        let mut octaves = vec![None; count];
        let octave_zero = PerlinNoise::new(random);
        if zero < count && amplitudes[zero] != 0. {
            octaves[zero] = Some(octave_zero);
        }
        for index in (0..zero).rev() {
            if index < count && amplitudes[index] != 0. {
                octaves[index] = Some(PerlinNoise::new(random));
            } else {
                random.consume_count(262);
            }
        }
        let factor = 2_f64.powi(count as i32 - 1) / (2_f64.powi(count as i32) - 1.);
        Ok(LegacyFbm(
            octaves
                .into_iter()
                .zip(amplitudes)
                .enumerate()
                .filter_map(|(i, (noise, amp))| {
                    noise.map(|noise| {
                        (
                            noise,
                            2_f64.powi(first + i as i32),
                            (factor * 2_f64.powi(-(i as i32)) * amp) as f32,
                        )
                    })
                })
                .collect(),
        ))
    }
}

pub struct LegacyFbm(Vec<(PerlinNoise, f64, f32)>);

impl Noise for LegacyFbm {
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.0.iter().fold(0., |sum, (noise, scale, amp)| {
            sum + amp * noise.get(x * scale, y * scale, z * scale)
        })
    }
    fn get_2d(&self, x: f64, z: f64) -> f32 {
        self.get(x, 0., z)
    }
    fn add_to_volume(
        &self,
        out: &mut [f32],
        volume: crate::noise::DensityVolume,
        xz: f64,
        y: f64,
        amplitude: f32,
    ) -> Result<(), NoiseError> {
        for (noise, scale, amp) in &self.0 {
            noise.add_to_volume(out, volume, xz * scale, y * scale, amplitude * amp)?;
        }
        Ok(())
    }
}

pub struct NoiseUtils;

impl NoiseUtils {
    pub fn bias_towards_extreme(noise: f64, factor: f64) -> f64 {
        use std::f64::consts::PI;
        noise + (PI * noise).sin() * factor / PI
    }

    pub fn parity_noise_octave_config_string<T: std::fmt::Display>(
        [x, y, z]: [f64; 3],
        permutation: &[T; 256],
    ) -> String {
        format!(
            "xo={:.3}, yo={:.3}, zo={:.3}, p0={}, p255={}",
            x as f32, y as f32, z as f32, permutation[0], permutation[255]
        )
    }
}

#[derive(Clone)]
pub struct SmearedPerlinNoise {
    offset: [f64; 3],
    permutation: [u8; 256],
    fudge_y_scale: f64,
    fused: bool,
}

fn platform_fma() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("fma")
    }
    #[cfg(target_arch = "aarch64")]
    {
        true
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        false
    }
}

impl SmearedPerlinNoise {
    pub fn new(random: &mut impl RandomSource, fudge_y_scale: f64) -> Self {
        Self::with_fma(random, fudge_y_scale, platform_fma())
    }

    pub fn with_fma(random: &mut impl RandomSource, fudge_y_scale: f64, fused: bool) -> Self {
        let offset = std::array::from_fn(|_| random.next_double() * 256.);
        let mut permutation = std::array::from_fn(|index| index as u8);
        for i in 0..256 {
            permutation.swap(i, i + random.next_bounded((256 - i) as i32) as usize);
        }
        Self {
            offset,
            permutation,
            fudge_y_scale,
            fused,
        }
    }

    pub fn range_for(fudge_y_scale: f64) -> [f32; 2] {
        let bound = (fudge_y_scale.abs() + 2.) as f32;
        [-bound, bound]
    }

    pub fn range(&self) -> [f32; 2] {
        Self::range_for(self.fudge_y_scale)
    }

    pub fn add_to_density_volume(
        &self,
        out: &mut DensityBuffer,
        volume: DensityVolume,
        xz: f64,
        y: f64,
        amplitude: f32,
    ) {
        self.add_to_volume(out.values_mut(), volume.noise_volume(), xz, y, amplitude)
            .expect("matching volume");
    }

    fn sample(&self, point: [f64; 3], volume: bool) -> f32 {
        const GRADIENTS: [[f32; 3]; 16] = [
            [1., 1., 0.],
            [-1., 1., 0.],
            [1., -1., 0.],
            [-1., -1., 0.],
            [1., 0., 1.],
            [-1., 0., 1.],
            [1., 0., -1.],
            [-1., 0., -1.],
            [0., 1., 1.],
            [0., -1., 1.],
            [0., 1., -1.],
            [0., -1., -1.],
            [1., 1., 0.],
            [0., -1., 1.],
            [-1., 1., 0.],
            [0., -1., -1.],
        ];
        let pos: [f64; 3] = std::array::from_fn(|i| wrap(point[i]) + self.offset[i]);
        let floor = pos.map(f64::floor);
        let [x, y, z] = floor.map(|n| n as i32);
        let relative: [f64; 3] = std::array::from_fn(|i| pos[i] - floor[i]);
        let [rx, ry, rz] = relative.map(|v| v as f32);
        let limit = if point[1] >= 0. && point[1] < relative[1] {
            point[1]
        } else {
            relative[1]
        };
        let fudge = ((limit / self.fudge_y_scale + f64::from(1.0e-7_f32)).floor() as i32) as f64
            * self.fudge_y_scale;
        let sample_y = (relative[1] - fudge) as f32;
        let p = |index: i32| i32::from(self.permutation[(index & 255) as usize]);
        let dot = |dx: i32, dy: i32, dz: i32| {
            let [gx, gy, gz] = GRADIENTS[(p(p(p(x + dx) + y + dy) + z + dz) & 15) as usize];
            let [x, y, z] = [rx - dx as f32, sample_y - dy as f32, rz - dz as f32];
            match (volume, self.fused) {
                (true, true) => gy.mul_add(y, gz.mul_add(z, gx * x)),
                (true, false) => gx * x + gz * z + gy * y,
                (false, true) => gz.mul_add(z, gy.mul_add(y, gx * x)),
                (false, false) => gx * x + gy * y + gz * z,
            }
        };
        let [tx, ty, tz] = [rx, ry, rz].map(|t| t * t * t * (t * (t * 6. - 15.) + 10.));
        let layer = |z| {
            lerp(
                ty,
                lerp(tx, dot(0, 0, z), dot(1, 0, z)),
                lerp(tx, dot(0, 1, z), dot(1, 1, z)),
            )
        };
        lerp(tz, layer(0), layer(1))
    }
}

fn wrap(x: f64) -> f64 {
    const HALF: f64 = 16_777_216_f64.next_down();
    const PERIOD: f64 = 33_554_432.;
    if (-HALF..HALF).contains(&x) {
        x
    } else {
        x - (x / PERIOD + 0.5).floor() * PERIOD
    }
}

impl Noise for SmearedPerlinNoise {
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.sample([x, y, z], false)
    }
    fn get_2d(&self, x: f64, z: f64) -> f32 {
        self.get(wrap(x), 0., wrap(z))
    }
    fn add_to_volume(
        &self,
        out: &mut [f32],
        volume: crate::noise::DensityVolume,
        xz: f64,
        y: f64,
        amplitude: f32,
    ) -> Result<(), NoiseError> {
        // Use the existing volume traversal with the Java bulk gradient arithmetic.
        struct Bulk<'a>(&'a SmearedPerlinNoise);
        impl Noise for Bulk<'_> {
            fn get(&self, x: f64, y: f64, z: f64) -> f32 {
                self.0.sample([x, y, z], true)
            }
            fn get_2d(&self, x: f64, z: f64) -> f32 {
                self.get(x, 0., z)
            }
        }
        Bulk(self).add_to_volume(out, volume, xz, y, amplitude)
    }
}

struct SmearedStack {
    octaves: Vec<(SmearedPerlinNoise, f64, f32)>,
    xz: f64,
    y: f64,
}

impl SmearedStack {
    fn new(
        random: &mut impl RandomSource,
        count: i32,
        xz: f64,
        y: f64,
        smear: f64,
        factor: f64,
    ) -> Self {
        let amplitude = factor / (2_f64.powi(count) - 1.);
        let octaves = (0..count)
            .map(|i| {
                let frequency = 2_f64.powi(-i);
                (
                    SmearedPerlinNoise::new(random, smear * frequency),
                    frequency,
                    (amplitude / frequency) as f32,
                )
            })
            .collect();
        Self { octaves, xz, y }
    }

    fn get(&self, [x, y, z]: BlockPos) -> f32 {
        let (x, y, z) = (
            f64::from(x) * self.xz,
            f64::from(y) * self.y,
            f64::from(z) * self.xz,
        );
        self.octaves.iter().fold(0., |sum, (octave, scale, amp)| {
            sum + amp * octave.get(x * scale, y * scale, z * scale)
        })
    }

    fn fill(&self, out: &mut DensityBuffer, volume: DensityVolume) {
        out.fill(0.);
        for (octave, scale, amp) in &self.octaves {
            octave.add_to_density_volume(out, volume, self.xz * scale, self.y * scale, *amp);
        }
    }
}

pub(crate) struct BlendedNoise {
    low: SmearedStack,
    high: SmearedStack,
    selector: SmearedStack,
}

impl BlendedNoise {
    pub(crate) fn new(
        random: &mut impl RandomSource,
        [xz, y, xz_factor, y_factor, smear]: [f64; 5],
    ) -> Self {
        let (xz, y) = (684.412 * xz, 684.412 * y);
        let (smear, factor) = (smear * y, f64::from(0.99998474_f32));
        Self {
            low: SmearedStack::new(random, 16, xz, y, smear, factor),
            high: SmearedStack::new(random, 16, xz, y, smear, factor),
            selector: SmearedStack::new(
                random,
                8,
                xz / xz_factor,
                y / y_factor,
                smear / y_factor,
                12.75,
            ),
        }
    }
}

impl super::DensitySampler for BlendedNoise {
    fn sample_value(&self, _: &mut super::SamplerContext, pos: BlockPos) -> f32 {
        let alpha = super::clamp(self.selector.get(pos) + 0.5, 0., 1.);
        if alpha == 0. {
            self.low.get(pos)
        } else if alpha == 1. {
            self.high.get(pos)
        } else {
            lerp(alpha, self.low.get(pos), self.high.get(pos))
        }
    }

    fn sample_volume(
        &self,
        context: &mut super::SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.selector.fill(out, volume);
        let mut low = context.acquire_buffer(volume);
        let mut high = context.acquire_buffer(volume);
        self.low.fill(&mut low, volume);
        self.high.fill(&mut high, volume);
        for ((alpha, &a), &b) in out
            .values_mut()
            .iter_mut()
            .zip(low.values())
            .zip(high.values())
        {
            let t = super::clamp(*alpha + 0.5, 0., 1.);
            *alpha = if t == 0. {
                a
            } else if t == 1. {
                b
            } else {
                lerp(t, a, b)
            };
        }
    }
}
