//! Legacy three-stack terrain generator used by both Nether and Overworld.

use crate::noise::PerlinNoise;
use crate::random::RandomSource;

pub(super) struct Blended {
    low: Stack,
    high: Stack,
    selector: Stack,
}

struct Stack {
    layers: Vec<PerlinNoise>,
    scale: [f64; 3],
    smear: f64,
    amplitude: f64,
}

impl Stack {
    fn sample(&self, block: [i32; 3]) -> f32 {
        let mut point = std::array::from_fn(|i| f64::from(block[i]) * self.scale[i]);
        let mut amplitude = self.amplitude;
        let mut smear = self.smear;
        let mut sum = 0.;
        for octave in &self.layers {
            sum += amplitude as f32 * octave.smeared(point, smear);
            point = point.map(|v| v * 0.5);
            smear *= 0.5;
            amplitude *= 2.;
        }
        sum
    }
}

impl Blended {
    pub fn new(random: &mut impl RandomSource, [xz, y, dxz, dy, smear]: [f64; 5]) -> Self {
        let (xz, y) = (xz * 684.412, y * 684.412);
        let mut stack = |count, xz, y, smear, factor| Stack {
            layers: (0..count).map(|_| PerlinNoise::new(random)).collect(),
            scale: [xz, y, xz],
            smear,
            amplitude: factor / ((1u32 << count) - 1) as f64,
        };
        let amplitude = f64::from(0.99998474_f32);
        Self {
            low: stack(16, xz, y, y * smear, amplitude),
            high: stack(16, xz, y, y * smear, amplitude),
            selector: stack(8, xz / dxz, y / dy, y * smear / dy, 12.75),
        }
    }

    pub fn sample(&self, block: [i32; 3]) -> f32 {
        let alpha = self.selector.sample(block) + 0.5;
        if alpha <= 0. {
            self.low.sample(block)
        } else if alpha >= 1. {
            self.high.sample(block)
        } else {
            super::lerp(alpha, self.low.sample(block), self.high.sample(block))
        }
    }
}
