//! Resolve holders, prepare shared caches and slice uniform axes before compiling samplers.
use super::generators::{self, DensityAxis};
use super::ops::DensityOp::*;
use super::sampler::{Sampler, sampler};
use super::synth::{BlendedNoise, NoiseHolder, NoiseParameters};
use super::{
    CacheId, CachingDensitySampler, ContextBoundSampler, DensityBuffer, DensityFunction,
    DensitySampler, DensitySamplerSet, DensityVolume, SamplerContext, clamp, lerp, max, min,
};
use crate::noise::{EndIslands, Noise as _, NoiseStack};
use crate::phys::BlockPos;
use crate::random::{
    LegacyRandomSource, PositionalRandomFactory, RandomSource, XoroshiroRandomSource,
};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub struct CompileContext {
    pub seed: i64,
    pub legacy_random: bool,
    pub densities: HashMap<String, DensityFunction>,
    pub noises: HashMap<String, NoiseParameters>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    MissingDensity(String),
    MissingNoise(String),
    ReferenceCycle(String),
    InvalidNoise(String),
    InvalidDensity(&'static str),
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingDensity(id) => write!(f, "missing density function {id}"),
            Self::MissingNoise(id) => write!(f, "missing noise {id}"),
            Self::ReferenceCycle(id) => write!(f, "cyclic density function reference {id}"),
            Self::InvalidNoise(id) => write!(f, "invalid noise parameters for {id}"),
            Self::InvalidDensity(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CompileError {}

pub enum DfRewriteRule {
    InlineReference,
    SliceUniformAxes { parent_axes: u8 },
}

impl DfRewriteRule {
    pub const INLINE_REFERENCE: Self = Self::InlineReference;
    pub const SLICE_UNIFORM_AXES: Self = Self::SliceUniformAxes { parent_axes: 7 };

    pub fn rewrite(
        &self,
        function: &DensityFunction,
        context: &CompileContext,
    ) -> Result<DensityFunction, CompileError> {
        match self {
            Self::InlineReference => match function {
                DensityFunction::Reference(id) => context
                    .densities
                    .get(id)
                    .cloned()
                    .ok_or_else(|| CompileError::MissingDensity(id.clone())),
                _ => Ok(function.clone()),
            },
            Self::SliceUniformAxes { parent_axes } => Ok(slice_uniform(function, *parent_axes)),
        }
    }
}

fn slice_uniform(function: &DensityFunction, parent_axes: u8) -> DensityFunction {
    if matches!(
        function,
        DensityFunction::Direct(Constant { .. } | Gradient { .. })
    ) {
        return function.clone();
    }
    let axes = function.domain_axes();
    let mut rewritten = match function {
        DensityFunction::Direct(op) => DensityFunction::Direct(
            op.rewrite_children(&mut |child| {
                Ok::<_, std::convert::Infallible>(slice_uniform(child, axes))
            })
            .unwrap(),
        ),
        _ => function.clone(),
    };
    let mut removed = parent_axes & !axes;
    let mut inner = &rewritten;
    while let DensityFunction::Direct(Slice { axis, input, .. }) = inner {
        removed &= !axis.bit();
        inner = input;
    }
    for axis in [DensityAxis::X, DensityAxis::Z, DensityAxis::Y] {
        if removed & axis.bit() != 0 {
            rewritten = DensityFunction::Direct(Slice {
                axis,
                coordinate: 0,
                input: Box::new(rewritten),
            });
        }
    }
    rewritten
}

static NEXT_COMPILER: AtomicU64 = AtomicU64::new(0);

pub struct DensityFunctionCompiler {
    context: CompileContext,
    id: u64,
    samplers: Vec<(DensityFunction, Sampler)>,
    prepared: Vec<(DensityFunction, DensityFunction)>,
    caches: HashMap<usize, Sampler>,
    next_cache: usize,
    noise_samplers: HashMap<String, Arc<NoiseStack>>,
}

impl DensityFunctionCompiler {
    pub fn new(context: CompileContext) -> Self {
        Self {
            context,
            id: NEXT_COMPILER.fetch_add(1, Ordering::Relaxed),
            samplers: Vec::new(),
            prepared: Vec::new(),
            caches: HashMap::new(),
            next_cache: 0,
            noise_samplers: HashMap::new(),
        }
    }

    pub fn optimize(
        &mut self,
        function: &DensityFunction,
    ) -> Result<DensityFunction, CompileError> {
        Ok(slice_uniform(
            &self.inline_and_prepare(function, &mut HashSet::new(), &mut 65536, 0)?,
            7,
        ))
    }

    fn inline_and_prepare(
        &mut self,
        function: &DensityFunction,
        active: &mut HashSet<String>,
        remaining: &mut usize,
        depth: usize,
    ) -> Result<DensityFunction, CompileError> {
        // A small acyclic holder graph can expand exponentially when inlined.
        if depth > 128 || *remaining == 0 {
            return Err(CompileError::InvalidDensity(
                "density graph exceeds expansion limit",
            ));
        }
        *remaining -= 1;
        match function {
            DensityFunction::Reference(id) => {
                if !active.insert(id.clone()) {
                    return Err(CompileError::ReferenceCycle(id.clone()));
                }
                let resolved = DfRewriteRule::INLINE_REFERENCE.rewrite(function, &self.context)?;
                let result = self.inline_and_prepare(&resolved, active, remaining, depth + 1);
                active.remove(id);
                result
            }
            DensityFunction::Direct(Cache { input }) => {
                if let Some((_, prepared)) =
                    self.prepared.iter().find(|(key, _)| key == input.as_ref())
                {
                    return Ok(prepared.clone());
                }
                let index = self.next_cache;
                self.next_cache += 1;
                let rewritten = self.inline_and_prepare(input, active, remaining, depth + 1)?;
                let prepared = DensityFunction::PreparedCache {
                    index,
                    input: Box::new(slice_uniform(&rewritten, 7)),
                };
                self.prepared.push((*input.clone(), prepared.clone()));
                Ok(prepared)
            }
            DensityFunction::Direct(op) => {
                op.validate().map_err(CompileError::InvalidDensity)?;
                Ok(DensityFunction::Direct(op.rewrite_children(&mut |f| {
                    self.inline_and_prepare(f, active, remaining, depth + 1)
                })?))
            }
            DensityFunction::PreparedCache { .. } => Ok(function.clone()),
        }
    }

    pub fn get_sampler(&mut self, function: &DensityFunction) -> Result<Sampler, CompileError> {
        if let Some((_, sampler)) = self.samplers.iter().find(|(key, _)| key == function) {
            return Ok(Arc::clone(sampler));
        }
        let rewritten = self.optimize(function)?;
        let sampler = self.compile(&rewritten)?;
        self.samplers.push((function.clone(), Arc::clone(&sampler)));
        Ok(sampler)
    }

    pub(crate) fn noise(&mut self, holder: &NoiseHolder) -> Result<Arc<NoiseStack>, CompileError> {
        let (id, parameters) = match holder {
            NoiseHolder::Reference(id) => {
                if let Some(cached) = self.noise_samplers.get(id) {
                    return Ok(Arc::clone(cached));
                }
                (
                    id.as_str(),
                    self.context
                        .noises
                        .get(id)
                        .ok_or_else(|| CompileError::MissingNoise(id.clone()))?,
                )
            }
            NoiseHolder::Inline(p) => ("minecraft:unregistered", p),
        };
        let invalid = |_| CompileError::InvalidNoise(id.to_owned());
        let params = parameters.build().map_err(invalid)?;
        let seed = self.context.seed;
        let noise = Arc::new(match id {
            "minecraft:nether/temperature" => params
                .create_for_legacy_nether_biome(&mut LegacyRandomSource::new(seed))
                .map_err(invalid)?,
            "minecraft:nether/vegetation" => params
                .create_for_legacy_nether_biome(&mut LegacyRandomSource::new(seed.wrapping_add(1)))
                .map_err(invalid)?,
            _ if self.context.legacy_random => params.create(
                &mut LegacyRandomSource::new(seed)
                    .fork_positional()
                    .from_hash_of(id),
            ),
            _ => params.create(
                &mut XoroshiroRandomSource::new(seed)
                    .fork_positional()
                    .from_hash_of(id),
            ),
        });
        if matches!(holder, NoiseHolder::Reference(_)) {
            self.noise_samplers
                .insert(id.to_owned(), Arc::clone(&noise));
        }
        Ok(noise)
    }

    fn compile(&mut self, function: &DensityFunction) -> Result<Sampler, CompileError> {
        let op = match function {
            DensityFunction::Direct(op) => op,
            DensityFunction::Reference(id) => return Err(CompileError::MissingDensity(id.clone())),
            DensityFunction::PreparedCache { index, input } => {
                if let Some(cached) = self.caches.get(index) {
                    return Ok(cached.clone());
                }
                let cache: Sampler = Arc::new(CachingDensitySampler {
                    id: CacheId {
                        compiler: self.id,
                        index: *index,
                    },
                    input: self.compile(input)?,
                });
                self.caches.insert(*index, cache.clone());
                return Ok(cache);
            }
        };
        Ok(match op {
            Constant { value } => Arc::new(ConstantSampler(*value)),
            Gradient {
                axis,
                tiling,
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
            } => {
                let (axis, tiling, from, to, start, end) = (
                    *axis,
                    *tiling,
                    *from_coordinate,
                    *to_coordinate,
                    *from_value,
                    *to_value,
                );
                sampler(move |_, p| {
                    generators::gradient(p[axis.axis().index()], from, to, start, end, tiling)
                })
            }
            DistanceToPoint { point, metric } => {
                let (point, metric) = (*point, *metric);
                sampler(move |_, p| metric.distance(point, p))
            }
            EndOuterIslands => {
                let islands = EndIslands::new(self.context.seed);
                sampler(move |_, [x, _, z]| islands.outer(x, z))
            }
            BlendAlpha | BlendOffset | Beardifier => {
                let (field, value) = match op {
                    BlendAlpha => (super::blending::Blender::ALPHA_KEY, 1.),
                    BlendOffset => (super::blending::Blender::OFFSET_KEY, 0.),
                    _ => ("minecraft:beardifier", 0.),
                };
                Arc::new(ContextBoundSampler {
                    field,
                    fallback: Arc::new(ConstantSampler(value)),
                })
            }
            Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_y,
                shift_z,
            } => {
                let noise = self.noise(noise)?;
                let scale = [*xz_scale, *y_scale, *xz_scale];
                if [shift_x, shift_y, shift_z]
                    .iter()
                    .all(|s| s.as_constant().is_some_and(|v| v.to_bits() == 0))
                {
                    Arc::new(UnshiftedNoise {
                        noise,
                        scale,
                        mode: NoiseMode::Normal,
                    })
                } else {
                    Arc::new(ShiftedNoise {
                        noise,
                        scale,
                        shifts: [
                            self.compile(shift_x)?,
                            self.compile(shift_y)?,
                            self.compile(shift_z)?,
                        ],
                    })
                }
            }
            Shift { noise } | ShiftA { noise } | ShiftB { noise } => {
                let mode = if matches!(op, ShiftB { .. }) {
                    NoiseMode::ShiftB
                } else {
                    NoiseMode::Shift
                };
                let y = if matches!(op, ShiftA { .. }) {
                    0.
                } else {
                    0.25
                };
                Arc::new(UnshiftedNoise {
                    noise: self.noise(noise)?,
                    scale: [0.25, y, 0.25],
                    mode,
                })
            }
            OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } => {
                let config = [
                    *xz_scale,
                    *y_scale,
                    *xz_factor,
                    *y_factor,
                    *smear_scale_multiplier,
                ];
                let seed = self.context.seed;
                if self.context.legacy_random {
                    Arc::new(BlendedNoise::new(
                        &mut LegacyRandomSource::new(seed),
                        config,
                    ))
                } else {
                    Arc::new(BlendedNoise::new(
                        &mut XoroshiroRandomSource::new(seed)
                            .fork_positional()
                            .from_hash_of("minecraft:terrain"),
                        config,
                    ))
                }
            }
            Slice {
                axis,
                coordinate,
                input,
            } => Arc::new(SliceSampler {
                axis: axis.axis().index(),
                coordinate: *coordinate,
                input: self.compile(input)?,
            }),
            Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } => Arc::new(InterpolatedSampler {
                input: self.compile(input)?,
                cell: [*cell_size_xz, *cell_size_y, *cell_size_xz],
            }),
            Spline { spline } => Arc::new(spline.compile(&mut |child| self.compile(child))?),
            Clamp { input, min, max } => {
                let (lo, hi) = (*min, *max);
                map(self.compile(input)?, move |x| clamp(x, lo, hi))
            }
            Cache { .. } => return Err(CompileError::InvalidDensity("unprepared density cache")),
            BlendDensity { input } => Arc::new(BlendSampler(self.compile(input)?)),
            FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => Arc::new(SurfaceSampler {
                density: self.compile(density)?,
                upper: self.compile(upper_bound)?,
                lower: *lower_bound,
                height: *cell_height,
            }),
            RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let (lo, hi) = (*min_inclusive, *max_exclusive);

                let selector = SelectSampler {
                    input: self.compile(input)?,
                    branches: vec![
                        self.compile(when_out_of_range)?,
                        self.compile(when_in_range)?,
                    ],
                    select: move |value| usize::from(value >= lo && value < hi),
                };
                Arc::new(selector)
            }
            IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let thresholds = thresholds.clone();
                Arc::new(SelectSampler {
                    input: self.compile(input)?,
                    branches: functions
                        .iter()
                        .map(|f| self.compile(f))
                        .collect::<Result<_, _>>()?,
                    select: move |value: f32| {
                        thresholds.partition_point(|cut| {
                            value.partial_cmp(cut) != Some(std::cmp::Ordering::Less)
                        })
                    },
                })
            }
            Lerp {
                alpha,
                first,
                second,
            } => Arc::new(LerpSampler {
                alpha: self.compile(alpha)?,
                first: self.compile(first)?,
                second: self.compile(second)?,
            }),
            Floor { input, multiple }
            | Round { input, multiple }
            | Ceil { input, multiple }
            | Truncate { input, multiple } => {
                let round: fn(f32) -> f32 = match op {
                    Floor { .. } => f32::floor,
                    Ceil { .. } => f32::ceil,
                    Truncate { .. } => f32::trunc,
                    _ => java_round,
                };
                let compiled = self.compile(input)?;
                if multiple.as_constant() == Some(1.) {
                    map(compiled, round)
                } else {
                    let multiple = self.compile(multiple)?;
                    Arc::new(BinarySampler {
                        left: compiled,
                        right: multiple,
                        skip: never_skip,
                        bulk_apply: move |x, m| if m == 0. { x } else { round(x / m) * m },
                        apply: move |x, m| if m == 0. { x } else { round(x / m) * m },
                    })
                }
            }
            Pow { base, exponent } => {
                let compiled = self.compile(base)?;
                match (base.as_constant(), exponent.as_constant()) {
                    (None, Some(e)) => map(compiled, move |x| {
                        let power = match e.abs() {
                            0.5 => x.sqrt(),
                            1. => x,
                            2. => x * x,
                            3. => x * x * x,
                            _ => return java_pow(x, e),
                        };
                        if e < 0. { 1. / power } else { power }
                    }),
                    _ => Arc::new(BinarySampler {
                        left: compiled,
                        right: self.compile(exponent)?,
                        skip: never_skip,
                        apply: java_pow,
                        bulk_apply: java_pow,
                    }),
                }
            }
            Add { left, right }
            | Sub { left, right }
            | Mul { left, right }
            | Div { left, right }
            | Min { left, right }
            | Max { left, right } => self.compile_binary(op, left, right)?,
            Abs { input }
            | Square { input }
            | Cube { input }
            | Sqrt { input }
            | HalfNegative { input }
            | QuarterNegative { input }
            | Reciprocal { input }
            | Negate { input }
            | Squeeze { input }
            | Log { input }
            | Sign { input } => {
                let apply: fn(f32) -> f32 = match op {
                    Abs { .. } => f32::abs,
                    Square { .. } => |x| x * x,
                    Cube { .. } => |x| x * x * x,
                    Sqrt { .. } => f32::sqrt,
                    HalfNegative { .. } => |x| if x > 0. { x } else { x * 0.5 },
                    QuarterNegative { .. } => |x| if x > 0. { x } else { x * 0.25 },
                    Reciprocal { .. } => |x| 1. / x,
                    Negate { .. } => |x| -x,
                    Squeeze { .. } => |x| {
                        let x = clamp(x, -1., 1.);
                        x / 2. - x * x * x / 24.
                    },
                    Log { .. } => |x| f64::from(x).ln() as f32,
                    Sign { .. } => |x| if x == 0. || x.is_nan() { x } else { x.signum() },
                    _ => unreachable!(),
                };
                map(self.compile(input)?, apply)
            }
        })
    }

    fn compile_binary(
        &mut self,
        op: &super::ops::DensityOp,
        left: &DensityFunction,
        right: &DensityFunction,
    ) -> Result<Sampler, CompileError> {
        let l = self.compile(left)?;
        let r = self.compile(right)?;
        let apply: fn(f32, f32) -> f32 = match op {
            Add { .. } => |a, b| a + b,
            Sub { .. } => |a, b| a - b,
            Mul { .. } => |a, b| a * b,
            Div { .. } => |a, b| a / b,
            Min { .. } => min,
            Max { .. } => max,
            _ => unreachable!(),
        };
        let [lmin, lmax] = self.range(left);
        let [rmin, rmax] = self.range(right);
        if matches!(op, Min { .. }) {
            if lmax < rmin {
                return Ok(l);
            }
            if rmax < lmin {
                return Ok(r);
            }
        }
        if matches!(op, Max { .. }) {
            if lmin > rmax {
                return Ok(l);
            }
            if rmin > lmax {
                return Ok(r);
            }
        }
        if let Some(a) = left.as_constant() {
            return Ok(match op {
                Add { .. } | Mul { .. } | Min { .. } | Max { .. } => map(r, move |b| apply(b, a)),
                _ => map(r, move |b| apply(a, b)),
            });
        }
        if let Some(b) = right.as_constant() {
            return Ok(match op {
                Sub { .. } => map(l, move |a| a + (-b)),
                Div { .. } => {
                    let reciprocal = 1. / b;
                    map(l, move |a| a * reciprocal)
                }
                _ => map(l, move |a| apply(a, b)),
            });
        }
        let (zero, minimum, maximum) = (
            matches!(op, Mul { .. } | Div { .. }),
            matches!(op, Min { .. }),
            matches!(op, Max { .. }),
        );
        Ok(Arc::new(BinarySampler {
            left: l,
            right: r,
            apply,
            bulk_apply: match op {
                Min { .. } => |a, b| if b < a { b } else { a },
                Max { .. } => |a, b| if b > a { b } else { a },
                _ => apply,
            },
            skip: move |a| {
                if zero && a == 0. {
                    Some(0.)
                } else if minimum && a <= rmin || maximum && a >= rmax {
                    Some(a)
                } else {
                    None
                }
            },
        }))
    }

    pub fn range(&self, function: &DensityFunction) -> [f32; 2] {
        super::interval::range(function, &self.context.noises)
    }
}

impl DensitySamplerSet for DensityFunctionCompiler {
    type Error = CompileError;
    fn get(&mut self, function: &DensityFunction) -> Result<Sampler, Self::Error> {
        self.get_sampler(function)
    }
}

pub(crate) fn java_round(x: f32) -> f32 {
    (f64::from(x) + 0.5).floor() as i32 as f32
}
pub(crate) fn java_pow(base: f32, exponent: f32) -> f32 {
    if exponent.is_infinite() && base.abs() == 1. || base.is_nan() && exponent != 0. {
        f32::NAN
    } else {
        f64::from(base).powf(f64::from(exponent)) as f32
    }
}

struct ConstantSampler(f32);
impl DensitySampler for ConstantSampler {
    fn sample_value(&self, _: &mut SamplerContext, _: BlockPos) -> f32 {
        self.0
    }
    fn sample_volume(
        &self,
        _: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        assert_eq!(out.size(), volume.size());
        out.fill(self.0);
    }
}

struct MapSampler<F> {
    input: Sampler,
    apply: F,
}
fn map(input: Sampler, apply: impl Fn(f32) -> f32 + Send + Sync + 'static) -> Sampler {
    Arc::new(MapSampler { input, apply })
}
impl<F: Fn(f32) -> f32 + Send + Sync> DensitySampler for MapSampler<F> {
    fn sample_value(&self, cx: &mut SamplerContext, p: BlockPos) -> f32 {
        (self.apply)(self.input.sample_value(cx, p))
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.input.sample_volume(cx, out, volume);
        out.values_mut()
            .iter_mut()
            .for_each(|x| *x = (self.apply)(*x));
    }
}

fn never_skip(_: f32) -> Option<f32> {
    None
}

struct BinarySampler<F, B, S> {
    left: Sampler,
    right: Sampler,
    apply: F,
    bulk_apply: B,
    skip: S,
}
impl<
    F: Fn(f32, f32) -> f32 + Send + Sync,
    B: Fn(f32, f32) -> f32 + Send + Sync,
    S: Fn(f32) -> Option<f32> + Send + Sync,
> DensitySampler for BinarySampler<F, B, S>
{
    fn sample_value(&self, cx: &mut SamplerContext, p: BlockPos) -> f32 {
        let a = self.left.sample_value(cx, p);
        (self.skip)(a).unwrap_or_else(|| (self.apply)(a, self.right.sample_value(cx, p)))
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.left.sample_volume(cx, out, volume);
        let mut right = cx.acquire_buffer(volume);
        self.right.sample_volume(cx, &mut right, volume);
        for (a, &b) in out.values_mut().iter_mut().zip(right.values()) {
            *a = (self.bulk_apply)(*a, b);
        }
    }
}

struct LerpSampler {
    alpha: Sampler,
    first: Sampler,
    second: Sampler,
}
fn lerp_selected(t: f32, a: f32, b: f32) -> f32 {
    if t == 0. {
        a
    } else if t == 1. {
        b
    } else {
        lerp(t, a, b)
    }
}
impl DensitySampler for LerpSampler {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        match self.alpha.sample_value(cx, pos) {
            0. => self.first.sample_value(cx, pos),
            1. => self.second.sample_value(cx, pos),
            t => lerp(
                t,
                self.first.sample_value(cx, pos),
                self.second.sample_value(cx, pos),
            ),
        }
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.alpha.sample_volume(cx, out, volume);
        let mut first = cx.acquire_buffer(volume);
        self.first.sample_volume(cx, &mut first, volume);
        let mut second = cx.acquire_buffer(volume);
        self.second.sample_volume(cx, &mut second, volume);
        for ((t, &a), &b) in out
            .values_mut()
            .iter_mut()
            .zip(first.values())
            .zip(second.values())
        {
            *t = lerp_selected(*t, a, b);
        }
    }
}

struct SelectSampler<F> {
    input: Sampler,
    branches: Vec<Sampler>,
    select: F,
}
impl<F: Fn(f32) -> usize + Send + Sync> DensitySampler for SelectSampler<F> {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        let chosen = (self.select)(self.input.sample_value(cx, pos));
        self.branches[chosen].sample_value(cx, pos)
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.input.sample_volume(cx, out, volume);
        let buffers = self
            .branches
            .iter()
            .map(|branch| {
                let mut buffer = cx.acquire_buffer(volume);
                branch.sample_volume(cx, &mut buffer, volume);
                buffer
            })
            .collect::<Vec<_>>();
        for (index, value) in out.values_mut().iter_mut().enumerate() {
            *value = buffers[(self.select)(*value)].get(index);
        }
    }
}

struct BlendSampler(Sampler);
impl DensitySampler for BlendSampler {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        let value = self.0.sample_value(cx, pos);
        cx.blender().map_or(value, |b| b.blend_density(pos, value))
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.0.sample_volume(cx, out, volume);
        if let Some(blender) = cx.blender() {
            for (v, p) in out.values_mut().iter_mut().zip(volume.blocks()) {
                *v = blender.blend_density(p, *v);
            }
        }
    }
}

struct SliceSampler {
    axis: usize,
    coordinate: i32,
    input: Sampler,
}
impl DensitySampler for SliceSampler {
    fn sample_value(&self, cx: &mut SamplerContext, mut pos: BlockPos) -> f32 {
        pos[self.axis] = self.coordinate;
        self.input.sample_value(cx, pos)
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let mut shape = volume.dimensions();
        let mut origin = volume.origin();
        if shape[self.axis] == 1 && origin[self.axis] == self.coordinate {
            self.input.sample_volume(cx, out, volume);
            return;
        }
        shape[self.axis] = 1;
        origin[self.axis] = self.coordinate;
        let slice = DensityVolume::new(shape, origin, volume.step()).unwrap();
        let mut buffer = cx.acquire_buffer(slice);
        self.input.sample_volume(cx, &mut buffer, slice);
        for (value, mut pos) in out.values_mut().iter_mut().zip(volume.blocks()) {
            pos[self.axis] = self.coordinate;
            *value = buffer.get(slice.index_of_block(pos).unwrap());
        }
    }
}

struct SurfaceSampler {
    density: Sampler,
    upper: Sampler,
    lower: i32,
    height: i32,
}
impl SurfaceSampler {
    fn scan(&self, cx: &mut SamplerContext, [x, _, z]: BlockPos, upper: f32) -> f32 {
        let mut y = ((upper / self.height as f32).floor() as i32).wrapping_mul(self.height);
        while y > self.lower {
            if self.density.sample_value(cx, [x, y, z]) > 0. {
                return y as f32;
            }
            y -= self.height;
        }
        self.lower as f32
    }
}
impl DensitySampler for SurfaceSampler {
    fn sample_value(&self, cx: &mut SamplerContext, mut pos: BlockPos) -> f32 {
        pos[1] = 0;
        let upper = self.upper.sample_value(cx, pos);
        self.scan(cx, pos, upper)
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let [sx, _, sz] = volume.dimensions();
        let [x, _, z] = volume.origin();
        let flat = DensityVolume::new([sx, 1, sz], [x, 0, z], volume.step()).unwrap();
        let mut upper = cx.acquire_buffer(flat);
        self.upper.sample_volume(cx, &mut upper, flat);
        for (index, pos) in flat.blocks().enumerate() {
            let value = self.scan(cx, pos, upper.get(index));
            out.set_range(
                index * volume.dimensions()[1],
                volume.dimensions()[1],
                value,
            );
        }
    }
}

#[derive(Clone, Copy)]
enum NoiseMode {
    Normal,
    Shift,
    ShiftB,
}
struct UnshiftedNoise {
    noise: Arc<NoiseStack>,
    scale: [f64; 3],
    mode: NoiseMode,
}
impl DensitySampler for UnshiftedNoise {
    fn sample_value(&self, _: &mut SamplerContext, [x, y, z]: BlockPos) -> f32 {
        let [a, b, c] = self.scale;
        match self.mode {
            NoiseMode::Normal => {
                self.noise
                    .get(f64::from(x) * a, f64::from(y) * b, f64::from(z) * c)
            }
            NoiseMode::Shift => {
                self.noise
                    .get(f64::from(x) * a, f64::from(y) * b, f64::from(z) * c)
                    * 4.
            }
            NoiseMode::ShiftB => self.noise.get(f64::from(z) * a, f64::from(x) * b, 0.) * 4.,
        }
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let [a, b, _] = self.scale;
        out.fill(0.);
        if matches!(self.mode, NoiseMode::ShiftB) {
            let [sx, sy, sz] = volume.dimensions();
            let [x, _, z] = volume.origin();
            let [dx, _, dz] = volume.step();
            let transposed = DensityVolume::new([sz, sx, 1], [z, x, 0], [dz, dx, 1]).unwrap();
            let mut buffer = cx.acquire_buffer(transposed);
            buffer.fill(0.);
            self.noise
                .add_to_volume(buffer.values_mut(), transposed.noise_volume(), a, b, 4.)
                .unwrap();
            for z in 0..sz {
                for x in 0..sx {
                    out.set_range(
                        volume.index_unchecked([x, 0, z]),
                        sy,
                        buffer.get(transposed.index_unchecked([z, x, 0])),
                    );
                }
            }
        } else {
            self.noise
                .add_to_volume(out.values_mut(), volume.noise_volume(), a, b, 1.)
                .unwrap();
            if matches!(self.mode, NoiseMode::Shift) {
                out.values_mut().iter_mut().for_each(|value| *value *= 4.);
            }
        }
    }
}

struct ShiftedNoise {
    noise: Arc<NoiseStack>,
    scale: [f64; 3],
    shifts: [Sampler; 3],
}
impl DensitySampler for ShiftedNoise {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        let [x, y, z] = std::array::from_fn(|i| {
            f64::from(pos[i]) * self.scale[i] + f64::from(self.shifts[i].sample_value(cx, pos))
        });
        self.noise.get(x, y, z)
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        self.shifts[0].sample_volume(cx, out, volume);
        let mut y = cx.acquire_buffer(volume);
        let mut z = cx.acquire_buffer(volume);
        self.shifts[1].sample_volume(cx, &mut y, volume);
        self.shifts[2].sample_volume(cx, &mut z, volume);
        for (i, p) in volume.blocks().enumerate() {
            let [x, y, z] = [out.get(i), y.get(i), z.get(i)].map(f64::from);
            out.set(
                i,
                self.noise.get(
                    f64::from(p[0]) * self.scale[0] + x,
                    f64::from(p[1]) * self.scale[1] + y,
                    f64::from(p[2]) * self.scale[2] + z,
                ),
            );
        }
    }
}

struct InterpolatedSampler {
    input: Sampler,
    cell: BlockPos,
}
impl DensitySampler for InterpolatedSampler {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        let local: BlockPos = std::array::from_fn(|i| pos[i].rem_euclid(self.cell[i]));
        if local == [0; 3] {
            return self.input.sample_value(cx, pos);
        }
        let origin = std::array::from_fn(|i| pos[i].wrapping_sub(local[i]));
        let sample = DensityVolume::new([2; 3], origin, self.cell).unwrap();
        let mut buffer = cx.acquire_buffer(sample);
        self.input.sample_volume(cx, &mut buffer, sample);
        let [x, y, z] = std::array::from_fn(|i| local[i] as f32 / self.cell[i] as f32);
        let read = |x, y, z| buffer.get(sample.index_unchecked([x, y, z]));
        let layer = |k| {
            lerp(
                y,
                lerp(x, read(0, 0, k), read(1, 0, k)),
                lerp(x, read(0, 1, k), read(1, 1, k)),
            )
        };
        lerp(z, layer(0), layer(1))
    }
    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let origin = volume.origin();
        let shape = volume.dimensions();
        let floor: BlockPos = std::array::from_fn(|i| origin[i].div_euclid(self.cell[i]));
        let end = volume.max_block();
        let grid = DensityVolume::new(
            std::array::from_fn(|i| {
                (end[i].div_euclid(self.cell[i]) - floor[i]
                    + 1
                    + i32::from(end[i].rem_euclid(self.cell[i]) != 0)) as usize
            }),
            std::array::from_fn(|i| floor[i] * self.cell[i]),
            self.cell,
        )
        .unwrap();
        let mut buffer = cx.acquire_buffer(grid);
        self.input.sample_volume(cx, &mut buffer, grid);
        let reciprocal: [f32; 3] = self.cell.map(|size| 1. / size as f32);
        for z in 0..shape[2] {
            for x in 0..shape[0] {
                let [px, _, pz] = volume.block([x, 0, z]);
                let ix = (px.div_euclid(self.cell[0]) - floor[0]) as usize;
                let iz = (pz.div_euclid(self.cell[2]) - floor[2]) as usize;
                let ax = px.rem_euclid(self.cell[0]) as f32 * reciprocal[0];
                let az = pz.rem_euclid(self.cell[2]) as f32 * reciprocal[2];
                let layer = |iy: usize| {
                    let limits = grid.dimensions();
                    let at = |x: usize, z: usize| {
                        buffer.get(grid.index_unchecked([
                            x.min(limits[0] - 1),
                            iy.min(limits[1] - 1),
                            z.min(limits[2] - 1),
                        ]))
                    };
                    lerp(
                        ax,
                        lerp(az, at(ix, iz), at(ix, iz + 1)),
                        lerp(az, at(ix + 1, iz), at(ix + 1, iz + 1)),
                    )
                };
                let mut current_cell = i64::MIN;
                let mut value = 0.;
                let mut delta = 0.;
                let mut previous_y = origin[1];
                for y in 0..shape[1] {
                    let py = volume.block([x, y, z])[1];
                    let cell = py.div_euclid(self.cell[1]);
                    if i64::from(cell) != current_cell {
                        current_cell = i64::from(cell);
                        let index = (cell - floor[1]) as usize;
                        let low = layer(index);
                        delta = (layer(index + 1) - low) * reciprocal[1];
                        let start = (cell * self.cell[1]).max(origin[1]);
                        value = low + delta * (start - cell * self.cell[1]) as f32;
                        previous_y = start;
                    }
                    for _ in previous_y..py {
                        value += delta;
                    }
                    out.set(volume.index_unchecked([x, y, z]), value);
                    previous_y = py;
                }
            }
        }
    }
}
