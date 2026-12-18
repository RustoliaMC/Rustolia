//! Scalar and volume gradient noise used by the pinned Canvas world generator.
//! Sample positions are doubles. Interpolated Perlin values, derivatives and
//! accumulated layer values round at Java float precision.

mod end;
pub use end::EndIslands;
mod normal;
mod perlin;
mod simplex;

pub use normal::{NoiseStack, NormalNoise, Normalization};
pub use perlin::PerlinNoise;
pub use simplex::SimplexNoise;

use crate::random::RandomSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseError {
    InvalidOctave,
    InvalidAmplitude,
    PositiveLegacyOctave,
    InvalidVolume,
    BufferSize,
}

impl std::fmt::Display for NoiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidOctave => "invalid base octave or octave count",
            Self::InvalidAmplitude => "noise amplitude outside the allowed range",
            Self::PositiveLegacyOctave => "positive legacy octaves are unsupported",
            Self::InvalidVolume => "invalid noise grid dimensions or coordinates",
            Self::BufferSize => "noise buffer does not match grid dimensions",
        })
    }
}

impl std::error::Error for NoiseError {}

/// A positive regular grid of block coordinates. Axes are X, Y, Z.
/// The buffer is contiguous along Y, then X, then Z, as in DensityVolume.
#[derive(Clone, Copy, Debug)]
pub struct DensityVolume {
    size: [usize; 3],
    origin: [i32; 3],
    step: [i32; 3],
    count: usize,
}

impl DensityVolume {
    pub fn new(size: [usize; 3], origin: [i32; 3], step: [i32; 3]) -> Result<Self, NoiseError> {
        let mut count = 1usize;
        for axis in 0..3 {
            if size[axis] == 0 || step[axis] <= 0 || size[axis] > i32::MAX as usize {
                return Err(NoiseError::InvalidVolume);
            }
            let last = i64::from(origin[axis]) + (size[axis] - 1) as i64 * i64::from(step[axis]);
            count = count
                .checked_mul(size[axis])
                .ok_or(NoiseError::InvalidVolume)?;
            if last > i64::from(i32::MAX) || count > i32::MAX as usize {
                return Err(NoiseError::InvalidVolume);
            }
        }
        Ok(Self {
            size,
            origin,
            step,
            count,
        })
    }

    pub fn sample_count(self) -> usize {
        self.count
    }

    fn coord(self, axis: usize, index: usize) -> f64 {
        f64::from(self.origin[axis]) + index as f64 * f64::from(self.step[axis])
    }
}

pub trait Noise {
    fn get(&self, x: f64, y: f64, z: f64) -> f32;
    fn get_2d(&self, x: f64, z: f64) -> f32;

    /// Add scaled samples to a preexisting buffer. Layered noise overrides
    /// this method to preserve Java's multiplication and accumulation order.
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
        let [sx, sy, sz] = volume.size;
        let mut index = 0;
        for iz in 0..sz {
            let z = volume.coord(2, iz) * xz_scale;
            for ix in 0..sx {
                let x = volume.coord(0, ix) * xz_scale;
                for iy in 0..sy {
                    let y = volume.coord(1, iy) * y_scale;
                    values[index] += amplitude * self.get(x, y, z);
                    index += 1;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
struct GradientNoise {
    offset: [f64; 3],
    perm: [u8; 256],
}

const GRADIENTS: [[i8; 3]; 16] = [
    [1, 1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [-1, -1, 0],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
    [1, 1, 0],
    [0, -1, 1],
    [-1, 1, 0],
    [0, -1, -1],
];

impl GradientNoise {
    fn new(source: &mut impl RandomSource, scale: f64) -> Self {
        let offset = std::array::from_fn(|_| source.next_double() * scale);
        let mut perm = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            let j = i + source.next_bounded((256 - i) as i32) as usize;
            perm.swap(i, j);
        }
        Self { offset, perm }
    }

    #[inline]
    fn p(&self, index: i32) -> i32 {
        i32::from(self.perm[index as u8 as usize])
    }
}
