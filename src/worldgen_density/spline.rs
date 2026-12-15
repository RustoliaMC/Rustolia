//! Recursive cubic splines with Hermite interpolation and linear extension.
use super::sampler::{Sampler, SamplerContext};
use super::{DensityBuffer, DensityFunction, DensitySampler, DensityVolume, lerp, max, min};
use crate::phys::BlockPos;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CubicSpline {
    Constant(f32),
    Multipoint {
        coordinate: Box<DensityFunction>,
        points: Vec<SplinePoint>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplinePoint {
    pub location: f32,
    pub value: CubicSpline,
    pub derivative: f32,
}

impl CubicSpline {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if let Self::Multipoint { points, .. } = self {
            if points.is_empty() {
                return Err("multipoint spline requires at least one point");
            }
            for point in points {
                point.value.validate()?;
            }
        }
        Ok(())
    }

    pub(crate) fn domain_axes(&self) -> u8 {
        match self {
            Self::Constant(_) => 0,
            Self::Multipoint { coordinate, points } => {
                points.iter().fold(coordinate.domain_axes(), |axes, point| {
                    axes | point.value.domain_axes()
                })
            }
        }
    }

    pub(crate) fn rewrite_coordinates<E>(
        &mut self,
        f: &mut impl FnMut(&DensityFunction) -> Result<DensityFunction, E>,
    ) -> Result<(), E> {
        if let Self::Multipoint { coordinate, points } = self {
            **coordinate = f(coordinate)?;
            for point in points {
                point.value.rewrite_coordinates(f)?;
            }
        }
        Ok(())
    }

    pub(crate) fn range(&self, f: &impl Fn(&DensityFunction) -> [f32; 2]) -> [f32; 2] {
        let (coordinate, points) = match self {
            Self::Constant(value) => return [*value; 2],
            Self::Multipoint { coordinate, points } if !points.is_empty() => (coordinate, points),
            Self::Multipoint { .. } => return [f32::NAN; 2],
        };
        let [input_min, input_max] = f(coordinate);
        if input_min.is_nan() || input_max.is_nan() {
            return [f32::NAN; 2];
        }
        let ranges = points.iter().map(|p| p.value.range(f)).collect::<Vec<_>>();
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &[a, b] in &ranges {
            lo = min(lo, a);
            hi = max(hi, b);
        }
        let last = points.len() - 1;
        for (index, edge, outside) in [
            (0, input_min, input_min < points[0].location),
            (last, input_max, input_max > points[last].location),
        ] {
            if outside {
                let p = &points[index];
                let [a, b] = ranges[index];
                lo = min(lo, extend(edge, p.location, a, p.derivative));
                hi = max(hi, extend(edge, p.location, b, p.derivative));
            }
        }
        for (points, ranges) in points.windows(2).zip(ranges.windows(2)) {
            let [a, b] = points else { unreachable!() };
            if a.derivative == 0. && b.derivative == 0. {
                continue;
            }
            let [lo1, hi1] = ranges[0];
            let [lo2, hi2] = ranges[1];
            let span = b.location - a.location;
            let p1 = a.derivative * span;
            let p2 = b.derivative * span;
            lo = min(
                lo,
                min(lo1, lo2) + 0.25 * min(p1 - hi2 + lo1, -p2 + lo2 - hi1),
            );
            hi = max(
                hi,
                max(hi1, hi2) + 0.25 * max(p1 - lo2 + hi1, -p2 + hi2 - lo1),
            );
        }
        [lo, hi]
    }

    pub(crate) fn compile<E>(
        &self,
        f: &mut impl FnMut(&DensityFunction) -> Result<Sampler, E>,
    ) -> Result<SplineSampler, E> {
        let mut coordinates: Vec<(&DensityFunction, Sampler)> = Vec::new();
        let tree = self.compile_nodes(&mut |coordinate| {
            if let Some(i) = coordinates.iter().position(|(key, _)| *key == coordinate) {
                return Ok(i);
            }
            let index = coordinates.len();
            coordinates.push((coordinate, f(coordinate)?));
            Ok(index)
        })?;
        Ok(SplineSampler {
            tree,
            coordinates: coordinates
                .into_iter()
                .map(|(_, sampler)| sampler)
                .collect(),
        })
    }

    fn compile_nodes<'a, E>(
        &'a self,
        f: &mut impl FnMut(&'a DensityFunction) -> Result<usize, E>,
    ) -> Result<CompiledSpline, E> {
        Ok(match self {
            Self::Constant(value) => CompiledSpline::Constant(*value),
            Self::Multipoint { coordinate, points } => {
                let coordinate = f(coordinate)?;
                let points = points
                    .iter()
                    .map(|p| Ok((p.location, p.derivative, p.value.compile_nodes(f)?)))
                    .collect::<Result<_, E>>()?;
                CompiledSpline::Multipoint { coordinate, points }
            }
        })
    }
}

fn extend(input: f32, location: f32, value: f32, derivative: f32) -> f32 {
    if derivative == 0. {
        value
    } else {
        value + derivative * (input - location)
    }
}

enum CompiledSpline {
    Constant(f32),
    Multipoint {
        coordinate: usize,
        points: Vec<(f32, f32, Self)>,
    },
}

impl CompiledSpline {
    fn sample(&self, coord: &mut impl FnMut(usize) -> f32) -> f32 {
        let (coordinate, points) = match self {
            Self::Constant(value) => return *value,
            Self::Multipoint { coordinate, points } if !points.is_empty() => (coordinate, points),
            Self::Multipoint { .. } => return f32::NAN,
        };
        let input = coord(*coordinate);
        let mut index = 0;
        let mut length = points.len();
        while length > 0 {
            let half = length / 2;
            let middle = index + half;
            if input < points[middle].0 {
                length = half;
            } else {
                index = middle + 1;
                length -= half + 1;
            }
        }
        if index == 0 || index == points.len() {
            let (location, derivative, value) = &points[index.saturating_sub(1)];
            return extend(input, *location, value.sample(coord), *derivative);
        }
        let (x1, d1, f1) = &points[index - 1];
        let (x2, d2, f2) = &points[index];
        let span = x2 - x1;
        let t = (input - x1) / span;
        let y1 = f1.sample(coord);
        let y2 = f2.sample(coord);
        let a = d1 * span - (y2 - y1);
        let b = -d2 * span + (y2 - y1);
        lerp(t, y1, y2) + t * (1. - t) * lerp(t, a, b)
    }
}

pub(crate) struct SplineSampler {
    tree: CompiledSpline,
    coordinates: Vec<Sampler>,
}

impl DensitySampler for SplineSampler {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        let mut values = vec![f32::NAN; self.coordinates.len()];
        self.tree.sample(&mut |index| {
            if values[index].is_nan() {
                values[index] = self.coordinates[index].sample_value(cx, pos);
            }
            values[index]
        })
    }

    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let mut buffers = Vec::with_capacity(self.coordinates.len());
        buffers.resize_with(self.coordinates.len(), || None);
        for (index, slot) in out.values_mut().iter_mut().enumerate() {
            *slot = self.tree.sample(&mut |coordinate| {
                buffers[coordinate]
                    .get_or_insert_with(|| {
                        let mut buffer = cx.acquire_buffer(volume);
                        self.coordinates[coordinate].sample_volume(cx, &mut buffer, volume);
                        buffer
                    })
                    .get(index)
            });
        }
    }
}
