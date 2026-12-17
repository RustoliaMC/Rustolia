use super::*;
use crate::climate::Spline;
use crate::noise::{Noise, NormalNoise};
use std::{cell::RefCell, mem};

pub(super) type Id = usize;

pub(super) struct Program {
    pub settings: TerrainSettings,
    pub nodes: Vec<Node>,
    pub info: Vec<Info>,
    pub noises: Vec<(String, NormalNoise)>,
    pub blended: Vec<[f64; 5]>,
    pub density: Id,
    pub surface: Id,
    pub aquifer: Option<aquifer::Config>,
    pub ore_start: usize,
    pub ores: Option<[[Id; 3]; 2]>,
}

/// Nodes are appended after their inputs so all edges point backwards.
/// Values are rounded as float except where Java uses double coordinates.
pub(super) enum Node {
    Constant(f32),
    OuterIslands,
    Slice(Id),
    Distance,
    Unary(Id, fn(f32) -> f32),
    Binary(Id, Id, fn(f32, f32) -> f32),
    Gradient(i32, i32, f32, f32),
    Lerp(Id, Id, Id),
    Clamp(Id, f32, f32),
    Range(Id, f32, f32, Id, Id),
    Select(Id, Vec<f32>, Vec<Id>),
    Shift(usize, bool),
    Noise(usize, f64, f64, [Option<Id>; 3]),
    Blended(usize),
    Curve(Spline),
    Interpolate(Id, i32, i32),
    FindSurface(Id, Id, i32, i32),
}

/// Track total depth across named references as well as the shape of
/// sampling dependencies. Only the surface search may feed a second grid.
pub(super) struct Info {
    flat: bool,
    pub depth: usize,
    grid: bool,
    search: bool,
}

impl Node {
    pub fn info(&self, inputs: &[Info]) -> Option<Info> {
        let mut info = Info {
            flat: true,
            depth: 1,
            grid: false,
            search: false,
        };
        let mut add = |id: &Id| {
            let child = &inputs[*id];
            info.flat &= child.flat;
            info.depth = info.depth.max(1 + child.depth);
            info.grid |= child.grid;
            info.search |= child.search;
        };
        match self {
            Self::Constant(_) | Self::Shift(..) | Self::OuterIslands => {}
            Self::Slice(id) => {
                add(id);
                info.flat = true;
            }
            Self::Gradient(..) | Self::Blended(_) | Self::Distance => info.flat = false,
            Self::Clamp(a, ..) | Self::Unary(a, _) => add(a),
            Self::Binary(a, b, _) => [a, b].into_iter().for_each(add),
            Self::Lerp(a, b, c) | Self::Range(a, _, _, b, c) => [a, b, c].into_iter().for_each(add),
            Self::Select(a, _, children) => {
                add(a);
                children.iter().for_each(add);
            }
            Self::Noise(_, _, y, shifts) => {
                shifts.iter().flatten().for_each(add);
                info.flat &= *y == 0.;
            }
            Self::Curve(curve) => {
                fn visit(curve: &Spline, add: &mut impl FnMut(&Id)) {
                    if let Spline::Curve { axis, knots } = curve {
                        add(axis);
                        for knot in knots {
                            visit(&knot.value, add);
                        }
                    }
                }
                visit(curve, &mut add);
            }
            Self::Interpolate(input, _, _) => {
                add(input);
                if info.grid {
                    return None;
                }
                info.grid = true;
            }
            Self::FindSurface(a, b, ..) => {
                add(a);
                add(b);
                if info.search || info.grid {
                    return None;
                }
                info.flat = true;
                info.search = true;
            }
        }
        Some(info)
    }
}

type Samples = Vec<Option<([i32; 3], f32)>>;

thread_local! {
    // Carvers can hold a density evaluator and an aquifer evaluator at once.
    static SAMPLE_BUFFERS: RefCell<[Samples; 2]> = const { RefCell::new([Vec::new(), Vec::new()]) };
}

pub(super) struct Evaluator<'a> {
    owner: &'a TerrainSampler,
    cache: Samples,
    /// In volume mode, a precomputed column per interpolator replaces the
    /// scalar eight-neighbor trilinear interpolation.
    pub columns: Vec<Option<Vec<f32>>>,
}

impl<'a> Evaluator<'a> {
    pub fn new(owner: &'a TerrainSampler) -> Self {
        let mut cache = SAMPLE_BUFFERS.with_borrow_mut(|buffers| {
            buffers
                .iter_mut()
                .find(|buffer| buffer.capacity() != 0)
                .map(mem::take)
                .unwrap_or_default()
        });
        cache.resize(owner.program.nodes.len(), None);
        Self {
            owner,
            cache,
            columns: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.cache.fill(None);
    }

    pub fn sample(&mut self, index: Id, [x, y, z]: [i32; 3]) -> f32 {
        let owner = self.owner;
        let p = [x, if owner.program.info[index].flat { 0 } else { y }, z];
        if let Some((prev, value)) = self.cache[index]
            && prev == p
        {
            return value;
        }
        let value = match &owner.program.nodes[index] {
            Node::Constant(v) => *v,
            Node::OuterIslands => owner.islands.as_ref().unwrap().outer(x, z),
            Node::Distance => {
                let [x, y, z] = p.map(|n| n as f32);
                (x * x + y * y + z * z).sqrt()
            }
            Node::Slice(input) => self.sample(*input, [x, 0, z]),
            Node::Unary(a, op) => op(self.sample(*a, p)),
            Node::Binary(a, b, op) => op(self.sample(*a, p), self.sample(*b, p)),
            Node::Gradient(lo, hi, start, step) => start + (y.clamp(*lo, *hi) - lo) as f32 * step,
            Node::Clamp(id, lo, hi) => self.sample(*id, p).clamp(*lo, *hi),
            Node::Range(id, lo, hi, yes, no) => {
                let v = self.sample(*id, p);
                self.sample(if *lo <= v && v < *hi { *yes } else { *no }, p)
            }
            Node::Select(id, thresholds, choices) => {
                let v = self.sample(*id, p);
                self.sample(choices[thresholds.partition_point(|&t| t <= v)], p)
            }
            Node::Lerp(alpha, low, high) => match self.sample(*alpha, p) {
                0. => self.sample(*low, p),
                1. => self.sample(*high, p),
                v => lerp(v, self.sample(*low, p), self.sample(*high, p)),
            },
            Node::Curve(curve) => curve.sample_with(&mut |axis| self.sample(axis, p)),
            Node::Shift(noise, swap) => {
                let x = f64::from(x) * 0.25;
                let z = f64::from(z) * 0.25;
                let noise = &owner.noises[*noise];
                4. * if *swap {
                    noise.get(z, x, 0.)
                } else {
                    noise.get(x, 0., z)
                }
            }
            Node::Noise(noise, xz_scale, y_scale, shifts) => {
                let [sx, sy, sz] =
                    shifts.map(|id| id.map_or(0., |id| f64::from(self.sample(id, p))));
                owner.noises[*noise].get(
                    f64::from(x) * xz_scale + sx,
                    f64::from(y) * y_scale + sy,
                    f64::from(z) * xz_scale + sz,
                )
            }
            Node::Blended(noise) => owner.blended[*noise].sample(p),
            Node::Interpolate(input, width, height) => {
                if let Some(Some(column)) = self.columns.get(index) {
                    column[(y - owner.settings().min_y) as usize]
                } else {
                    self.interpolate(*input, p, *width, *height)
                }
            }
            Node::FindSurface(density, upper, lower, height) => {
                let bound = self.sample(*upper, p).clamp(-4096., 4096.);
                let mut y = (bound / *height as f32).floor() as i32 * height;
                while y > *lower && self.sample(*density, [x, y, z]) <= 0. {
                    y -= height;
                }
                y.max(*lower) as f32
            }
        };
        self.cache[index] = Some((p, value));
        value
    }

    fn interpolate(&mut self, input: Id, pos: [i32; 3], width: i32, height: i32) -> f32 {
        let steps = [width, height, width];
        let rel: [i32; 3] = std::array::from_fn(|i| pos[i].rem_euclid(steps[i]));
        if rel == [0; 3] {
            return self.sample(input, pos);
        }
        let [x, y, z] = std::array::from_fn(|i| pos[i].wrapping_sub(rel[i]));
        let [tx, ty, tz] = std::array::from_fn(|i| rel[i] as f32 / steps[i] as f32);
        let mut plane = |z| {
            let mut line = |y| {
                lerp(
                    tx,
                    self.sample(input, [x, y, z]),
                    self.sample(input, [x.wrapping_add(width), y, z]),
                )
            };
            lerp(ty, line(y), line(y.wrapping_add(height)))
        };
        lerp(tz, plane(z), plane(z.wrapping_add(width)))
    }
}

impl Drop for Evaluator<'_> {
    fn drop(&mut self) {
        self.cache.clear();
        let _ = SAMPLE_BUFFERS.try_with(|buffers| {
            if let Some(slot) = buffers
                .borrow_mut()
                .iter_mut()
                .find(|buffer| buffer.capacity() == 0)
            {
                *slot = mem::take(&mut self.cache);
            }
        });
    }
}
