//! Vanilla multi-noise biome search. Density functions feed six float
//! coordinates, always ordered temperature, humidity, continentalness,
//! erosion, depth and weirdness. One searcher owns each worker's previous
//! leaf, matching the patched Java thread-local tie breaker.

mod end;
mod index;
mod read;
mod sampler;
mod zoom;
pub use zoom::BiomeZoom;

pub use sampler::{BiomePreset, BiomeResolver, ClimateColumn, ClimateSampler};
pub(crate) use sampler::{Knot, OwnedClimateSampler, QuartBiomeSource, Spline};

use index::Node;
use std::io;

pub const VANILLA_CLIMATE: &str = "target/registry/climate.bin";
const MAX_ENTRIES: usize = 65_536;

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

pub fn quantize(value: f32) -> i64 {
    (value * 10_000.) as i64
}
pub fn unquantize(value: i64) -> f32 {
    value as f32 / 10_000.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetPoint(pub [i64; 6]);

impl TargetPoint {
    pub fn new(values: [f32; 6]) -> Self {
        Self(values.map(quantize))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub min: i64,
    pub max: i64,
}

impl Parameter {
    pub fn point(value: f32) -> Self {
        let n = quantize(value);
        Self { min: n, max: n }
    }

    pub fn span(min: f32, max: f32) -> io::Result<Self> {
        if !(-2.0..=2.0).contains(&min) || !(-2.0..=2.0).contains(&max) || min > max {
            return Err(invalid("invalid climate parameter range"));
        }
        Ok(Self {
            min: quantize(min),
            max: quantize(max),
        })
    }

    pub fn distance(self, value: i64) -> i64 {
        let above = value.wrapping_sub(self.max);
        if above > 0 {
            above
        } else {
            self.min.wrapping_sub(value).max(0)
        }
    }
}

/// A biome's inclusive six-dimensional box and its penalty on the seventh
/// dimension. Several boxes may identify the same biome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParameterPoint {
    pub axes: [Parameter; 6],
    pub offset: i64,
    pub biome: u32,
}

impl ParameterPoint {
    pub fn fitness(&self, target: TargetPoint) -> i64 {
        let mut result = self.offset.wrapping_mul(self.offset);
        for (axis, value) in self.axes.iter().zip(target.0) {
            let d = axis.distance(value);
            result = result.wrapping_add(d.wrapping_mul(d));
        }
        result
    }
}

pub struct Climate {
    pub overworld: ParameterList,
    pub nether: ParameterList,
    offsets: [sampler::Spline; 2],
    end: end::EndBiomes,
}

pub struct ParameterList {
    points: Vec<ParameterPoint>,
    root: Node,
}

impl ParameterList {
    /// Input order participates in Java's stable sorts and brute-force ties.
    pub fn new(points: Vec<ParameterPoint>) -> io::Result<Self> {
        if points.is_empty() || points.len() > MAX_ENTRIES {
            return Err(invalid("invalid climate parameter count"));
        }
        for p in &points {
            if !(0..=10_000).contains(&p.offset)
                || p.axes
                    .iter()
                    .any(|v| v.min > v.max || v.min < -20_000 || v.max > 20_000)
            {
                return Err(invalid("invalid quantized climate parameter"));
            }
        }
        let root = Node::build(&points);
        Ok(Self { points, root })
    }

    pub fn points(&self) -> &[ParameterPoint] {
        &self.points
    }

    pub fn searcher(&self) -> BiomeSearch<'_> {
        BiomeSearch {
            list: self,
            previous: None,
        }
    }

    /// Java findValueBruteForce. Equal distances favor the earliest input,
    /// which can differ from the optimized tree's current candidate.
    pub fn brute_force(&self, target: TargetPoint) -> u32 {
        self.points
            .iter()
            .min_by_key(|p| p.fitness(target))
            .unwrap()
            .biome
    }
}

pub struct BiomeSearch<'a> {
    list: &'a ParameterList,
    previous: Option<usize>,
}

impl<'a> BiomeSearch<'a> {
    pub fn reset(&mut self) {
        self.previous = None;
    }

    pub fn nearest(&mut self, target: TargetPoint) -> &'a ParameterPoint {
        let best = self
            .previous
            .map(|i| (i, self.list.points[i].fitness(target)));
        let index = self.list.root.nearest(target, best);
        self.previous = Some(index);
        &self.list.points[index]
    }

    /// Return a runtime ID in the snapshot's minecraft:worldgen/biome table.
    pub fn find(&mut self, target: TargetPoint) -> u32 {
        self.nearest(target).biome
    }

    /// Resolve quart coordinates through a caller-supplied density sampler.
    /// Its argument is the block position, including negative coordinates.
    pub fn sample_quart(
        &mut self,
        quart: [i32; 3],
        sampler: impl FnOnce([i32; 3]) -> [f32; 6],
    ) -> u32 {
        self.find(TargetPoint::new(sampler(quart.map(|v| v << 2))))
    }
}

/// Precomputed climate buffers used by MultiNoiseBiomeSource's chunk resolver.
/// Volume storage is Y-fastest, then X, then Z. Search order is determined
/// separately by the caller, preserving previous-leaf behavior on ties.
pub struct ClimateGrid<'a> {
    origin: [i32; 3],
    size: [usize; 3],
    channels: [&'a [f32]; 6],
}

impl<'a> ClimateGrid<'a> {
    pub fn new(origin: [i32; 3], size: [usize; 3], channels: [&'a [f32]; 6]) -> io::Result<Self> {
        let count = size
            .iter()
            .try_fold(1usize, |n, &s| n.checked_mul(s))
            .ok_or_else(|| invalid("climate grid size overflow"))?;
        if count == 0 || count > i32::MAX as usize || channels.iter().any(|v| v.len() != count) {
            return Err(invalid("invalid climate grid size"));
        }
        Ok(Self {
            origin,
            size,
            channels,
        })
    }

    pub fn target(&self, quart: [i32; 3]) -> Option<TargetPoint> {
        let mut relative = [0; 3];
        for i in 0..3 {
            relative[i] = usize::try_from(quart[i].checked_sub(self.origin[i])?).ok()?;
            if relative[i] >= self.size[i] {
                return None;
            }
        }
        let [x, y, z] = relative;
        let i = y + self.size[1] * (x + self.size[0] * z);
        Some(TargetPoint::new(self.channels.map(|c| c[i])))
    }
}
