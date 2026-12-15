use super::*;
use crate::random::PositionalRandomFactory;

const SECOND_SCALE: f64 = 1.0181268882175227;
const TARGET_DEVIATION: f64 = 1. / 3.;
const PERLIN_DEVIATION: f64 = 0.2702247831245211;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Normalization {
    Disabled,
    Enabled,
    Legacy,
}

#[derive(Clone, Debug)]
struct Octave {
    index: i32,
    frequency: f64,
    amplitude: f64,
}

/// Validated frequency and amplitude parameters, independent of the seed.
#[derive(Clone, Debug)]
pub struct NormalNoise {
    first: i32,
    base: f64,
    modifiers: Vec<f64>,
    octaves: Vec<Octave>,
    normalization: f64,
    range: f32,
}

fn legacy_normalization(base: f64, modifiers: &[f64]) -> f64 {
    let Some(min) = modifiers.iter().position(|&a| a != 0.) else {
        return 0.;
    };
    let max = modifiers.iter().rposition(|&a| a != 0.).unwrap();
    base * 0.5 * TARGET_DEVIATION / (0.1 * (1. + 1. / (max - min + 1) as f64))
}

fn amplitude_scale(count: usize) -> f64 {
    let n = 1u64 << count;
    (n / 2) as f64 / (n - 1) as f64
}

impl NormalNoise {
    /// One modifier per octave, in increasing frequency order. Use 1 for a
    /// default modifier and 0 to skip an octave.
    pub fn new(
        first: i32,
        base: f64,
        modifiers: &[f64],
        mode: Normalization,
    ) -> Result<Self, NoiseError> {
        if !(f64::from(1.0e-5_f32)..=1_000_000.).contains(&base) {
            return Err(NoiseError::InvalidAmplitude);
        }
        Self::build(first, base, modifiers, mode)
    }

    /// Reproduce NormalNoise.createParity's conversion of older amplitude lists.
    pub fn create_parity(first: i32, modifiers: &[f64]) -> Result<Self, NoiseError> {
        let unit = Self::build(first, 1., modifiers, Normalization::Enabled)?;
        if unit.normalization == 0. {
            return Ok(unit);
        }
        let adjusted = legacy_normalization(1., modifiers) / unit.normalization;
        Self::build(first, adjusted, modifiers, Normalization::Enabled)
    }

    fn build(
        first: i32,
        base: f64,
        modifiers: &[f64],
        mode: Normalization,
    ) -> Result<Self, NoiseError> {
        if !(-32..=32).contains(&first) || !(1..=32).contains(&modifiers.len()) {
            return Err(NoiseError::InvalidOctave);
        }
        let mut frequency = 2_f64.powi(first);
        let mut amplitude = base;
        if mode != Normalization::Disabled {
            amplitude *= amplitude_scale(modifiers.len());
        }
        let mut octaves = Vec::new();
        for (i, &modifier) in modifiers.iter().enumerate() {
            if !(0.0..=1_000_000.).contains(&modifier) {
                return Err(NoiseError::InvalidAmplitude);
            }
            if modifier != 0. {
                octaves.push(Octave {
                    index: first + i as i32,
                    frequency,
                    amplitude: amplitude * modifier,
                });
            }
            frequency *= 2.;
            amplitude *= 0.5;
        }
        // DoubleStream.sum uses compensated summation, whereas the variance
        // loop is a direct add in the source.
        let (mut target, mut correction, mut variance) = (0., 0., 0.);
        for octave in &octaves {
            let value = octave.amplitude.abs();
            let compensated = value - correction;
            let next = target + compensated;
            correction = (next - target) - compensated;
            target = next;
            let deviation = PERLIN_DEVIATION * value;
            variance += deviation * deviation;
        }
        target -= correction;
        let mut normalization = if variance == 0. {
            0.
        } else {
            target * TARGET_DEVIATION / (variance.sqrt() * std::f64::consts::SQRT_2)
        };
        if mode == Normalization::Legacy && normalization != 0. {
            let old = legacy_normalization(base, modifiers);
            target *= old / normalization;
            normalization = old;
        }
        Ok(Self {
            first,
            base,
            modifiers: modifiers.to_vec(),
            octaves,
            normalization,
            range: (target * TARGET_DEVIATION * 6.) as f32,
        })
    }

    pub fn range(&self) -> [f32; 2] {
        [-self.range, self.range]
    }

    /// Two independent positional factories, interleaved by octave.
    pub fn create(&self, random: &mut impl RandomSource) -> NoiseStack {
        let sources = [random.fork_positional(), random.fork_positional()];
        let mut layers = Vec::with_capacity(self.octaves.len() * 2);
        for octave in &self.octaves {
            let key = format!("octave_{}", octave.index);
            let amplitude = (self.normalization * octave.amplitude) as f32;
            for (source, scale) in sources.iter().zip([1., SECOND_SCALE]) {
                let noise = PerlinNoise::new(&mut source.from_hash_of(&key));
                layers.push(Layer {
                    noise,
                    frequency: octave.frequency * scale,
                    amplitude,
                });
            }
        }
        NoiseStack(layers)
    }

    /// Legacy Nether generation consumes sequential draws, including 262
    /// skips per missing layer, starting at octave zero.
    pub fn create_for_legacy_nether_biome(
        &self,
        random: &mut impl RandomSource,
    ) -> Result<NoiseStack, NoiseError> {
        let count = self.modifiers.len();
        if self.first + count as i32 > 1 {
            return Err(NoiseError::PositiveLegacyOctave);
        }
        let zero = (-self.first) as usize;
        let mut layers = Vec::new();
        let factor = (self.normalization * self.base) as f32;
        for scale in [1., SECOND_SCALE] {
            let mut levels = vec![None; count];
            let initial = PerlinNoise::new(random);
            if zero < count && self.modifiers[zero] != 0. {
                levels[zero] = Some(initial);
            }
            for i in (0..zero).rev() {
                if i < count && self.modifiers[i] != 0. {
                    levels[i] = Some(PerlinNoise::new(random));
                } else {
                    random.consume_count(262);
                }
            }
            let mut frequency = 2_f64.powi(self.first);
            let mut amplitude = amplitude_scale(count);
            for (noise, modifier) in levels.into_iter().zip(&self.modifiers) {
                if let Some(noise) = noise {
                    layers.push(Layer {
                        noise,
                        frequency: frequency * scale,
                        amplitude: (amplitude * modifier) as f32 * factor,
                    });
                }
                frequency *= 2.;
                amplitude *= 0.5;
            }
        }
        Ok(NoiseStack(layers))
    }
}

#[derive(Clone)]
struct Layer {
    noise: PerlinNoise,
    frequency: f64,
    amplitude: f32,
}

#[derive(Clone)]
pub struct NoiseStack(Vec<Layer>);

impl Noise for NoiseStack {
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let mut value = 0.;
        for layer in &self.0 {
            let f = layer.frequency;
            value += layer.amplitude * layer.noise.get(x * f, y * f, z * f);
        }
        value
    }

    fn get_2d(&self, x: f64, z: f64) -> f32 {
        let mut value = 0.;
        for layer in &self.0 {
            let f = layer.frequency;
            value += layer.amplitude * layer.noise.get_2d(x * f, z * f);
        }
        value
    }

    fn add_to_volume(
        &self,
        values: &mut [f32],
        volume: DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) -> Result<(), NoiseError> {
        if values.len() != volume.count {
            return Err(NoiseError::BufferSize);
        }
        for layer in &self.0 {
            let f = layer.frequency;
            layer.noise.add_to_volume(
                values,
                volume,
                xz_scale * f,
                y_scale * f,
                amplitude * layer.amplitude,
            )?;
        }
        Ok(())
    }
}
