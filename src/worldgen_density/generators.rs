//! Coordinate and context generators for density graphs.
use crate::phys::{Axis, BlockPos};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DensityAxis {
    X,
    Y,
    Z,
}

impl DensityAxis {
    pub const fn axis(self) -> Axis {
        match self {
            Self::X => Axis::X,
            Self::Y => Axis::Y,
            Self::Z => Axis::Z,
        }
    }
    pub const fn bit(self) -> u8 {
        1 << self.axis().index()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistanceMetric {
    Euclidean,
    EuclideanSquared,
    Manhattan,
    Chebyshev,
}

impl DistanceMetric {
    pub fn compute(self, [x, y, z]: [f32; 3]) -> f32 {
        match self {
            Self::Euclidean => (x * x + y * y + z * z).sqrt(),
            Self::EuclideanSquared => x * x + y * y + z * z,
            Self::Manhattan => x.abs() + y.abs() + z.abs(),
            Self::Chebyshev => super::max(super::max(x.abs(), y.abs()), z.abs()),
        }
    }

    pub fn compute_2d(self, x: f32, z: f32) -> f32 {
        self.compute([x, 0., z])
    }

    pub(crate) fn distance(self, origin: BlockPos, pos: BlockPos) -> f32 {
        self.compute(std::array::from_fn(|axis| {
            origin[axis].wrapping_sub(pos[axis]) as f32
        }))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TilingMode {
    #[default]
    ClampToEdge,
    Repeat,
    MirroredRepeat,
}

pub(crate) fn gradient(
    coordinate: i32,
    from: i32,
    to: i32,
    start: f32,
    end: f32,
    tiling: TilingMode,
) -> f32 {
    let span = to.wrapping_sub(from);
    let relative = coordinate.wrapping_sub(from);
    let step = (end - start) / span as f32;
    let local = match tiling {
        TilingMode::ClampToEdge => coordinate
            .clamp(from.min(to), from.max(to))
            .wrapping_sub(from),
        TilingMode::Repeat | TilingMode::MirroredRepeat => {
            let (relative_wide, span_wide) = (i64::from(relative), i64::from(span));
            let tile = if span_wide < 0 {
                (-relative_wide).div_euclid(-span_wide)
            } else {
                relative_wide.div_euclid(span_wide)
            };
            let local = relative.wrapping_sub((tile as i32).wrapping_mul(span));
            if tiling == TilingMode::MirroredRepeat && tile & 1 != 0 {
                span.wrapping_sub(local)
            } else {
                local
            }
        }
    };
    start + local as f32 * step
}
