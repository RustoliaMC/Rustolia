//! Bounds for compiled density graphs, used for range-dependent sampler selection.
use super::ops::DensityOp::*;
use super::synth::{NoiseHolder, NoiseParameters, SmearedPerlinNoise};
use super::{DensityFunction, clamp, max, min};
use std::collections::HashMap;

type Bounds = [f32; 2];
const UNBOUNDED: Bounds = [f32::NEG_INFINITY, f32::INFINITY];
const INVALID: Bounds = [f32::NAN; 2];

fn exact(x: f32) -> Bounds {
    [x, x]
}
fn valid(a: Bounds) -> bool {
    !a[0].is_nan() && !a[1].is_nan()
}
fn enclose(values: impl IntoIterator<Item = f32>) -> Bounds {
    values
        .into_iter()
        .filter(|v| !v.is_nan())
        .fold(INVALID, |[lo, hi], x| {
            if lo.is_nan() {
                [x, x]
            } else {
                [min(lo, x), max(hi, x)]
            }
        })
}
fn union(values: impl IntoIterator<Item = Bounds>) -> Bounds {
    enclose(values.into_iter().filter(|bounds| valid(*bounds)).flatten())
}
fn multiply(a: f32, b: f32) -> f32 {
    if a == 0. || b == 0. { 0. } else { a * b }
}
fn mul(a: Bounds, b: Bounds) -> Bounds {
    if valid(a) && valid(b) {
        enclose(a.into_iter().flat_map(|a| b.map(|b| multiply(a, b))))
    } else {
        INVALID
    }
}
fn reciprocal([lo, hi]: Bounds) -> Bounds {
    if lo.is_nan() || hi.is_nan() || lo == 0. && hi == 0. {
        INVALID
    } else if lo > 0. || hi < 0. {
        [1. / hi, 1. / lo]
    } else if hi == 0. {
        [f32::NEG_INFINITY, 1. / lo]
    } else if lo == 0. {
        [1. / hi, f32::INFINITY]
    } else {
        UNBOUNDED
    }
}
fn pow(base: Bounds, exponent: Bounds) -> Bounds {
    if !valid(base) || !valid(exponent) {
        return INVALID;
    }
    let [lo, hi] = base;
    let mut result = union(base.map(|b| pow_fixed(b, exponent)));
    if lo < 0. && hi >= 0. {
        result = union([result, pow_fixed(-0., exponent)]);
    }
    if lo <= 0. && hi > 0. {
        result = union([result, pow_fixed(0., exponent)]);
    }
    result
}

fn pow_fixed(base: f32, [lo, hi]: Bounds) -> Bounds {
    let power = |x| super::compiler::java_pow(base, x);
    if lo == hi {
        let value = power(lo);
        return exact(value);
    }
    if base == 0. {
        let range = if hi < 0. {
            exact(f32::INFINITY)
        } else if lo > 0. {
            exact(0.)
        } else if hi == 0. {
            [1., f32::INFINITY]
        } else if lo == 0. {
            [0., 1.]
        } else {
            [0., f32::INFINITY]
        };
        return mul(range, exact(1_f32.copysign(base)));
    }
    if base == 1. {
        return exact(1.);
    }
    if base > 0. {
        return enclose([power(lo), power(hi)]);
    }
    let [a, b] = [lo.ceil(), hi.floor()];
    if b < a {
        return INVALID;
    }
    let mut result = enclose([power(a), power(b)]);
    if a.is_infinite() {
        result = union([result, exact(-power(a))]);
    } else if a + 1. < b {
        result = union([result, exact(power(a + 1.))]);
    }
    if b.is_infinite() {
        result = union([result, exact(-power(b))]);
    } else if b - 1. > a {
        result = union([result, exact(power(b - 1.))]);
    }
    result
}

fn interpolation(alpha: Bounds, first: Bounds, second: Bounds) -> Bounds {
    if !valid(alpha) || !valid(first) || !valid(second) {
        return INVALID;
    }
    union(first.into_iter().flat_map(|a| {
        second.map(|b| {
            if a.is_finite() && b.is_finite() {
                return enclose(alpha.map(|t| a + multiply(t, b - a)));
            }
            if a == b {
                return exact(a);
            }
            let values = alpha.map(|t| {
                let p = multiply(1. - t, a);
                let q = multiply(t, b);
                if !p.is_infinite() || !q.is_infinite() {
                    p + q
                } else if t <= 0. {
                    if b > a {
                        f32::NEG_INFINITY
                    } else {
                        f32::INFINITY
                    }
                } else if t >= 1. {
                    if b > a {
                        f32::INFINITY
                    } else {
                        f32::NEG_INFINITY
                    }
                } else {
                    f32::NAN
                }
            });
            if valid(values) {
                enclose(values)
            } else {
                INVALID
            }
        })
    }))
}

pub(crate) fn range(graph: &DensityFunction, noises: &HashMap<String, NoiseParameters>) -> Bounds {
    let DensityFunction::Direct(op) = graph else {
        return match graph {
            DensityFunction::PreparedCache { input, .. } => range(input, noises),
            _ => UNBOUNDED,
        };
    };
    let child = |f: &DensityFunction| range(f, noises);
    let noise = |holder: &NoiseHolder| {
        let params = match holder {
            NoiseHolder::Inline(parameters) => Some(parameters),
            NoiseHolder::Reference(key) => noises.get(key),
        };
        params
            .and_then(|p| p.build().ok())
            .map_or(UNBOUNDED, |p| p.range())
    };
    match op {
        Constant { value } => exact(*value),
        Gradient {
            from_value,
            to_value,
            ..
        } => enclose([*from_value, *to_value]),
        DistanceToPoint { .. } => [0., f32::INFINITY],
        EndOuterIslands => [-0.84375, 0.5625],
        BlendAlpha => [0., 1.],
        BlendOffset | Beardifier => UNBOUNDED,
        Noise { noise: holder, .. } => noise(holder),
        Shift { noise: holder } | ShiftA { noise: holder } | ShiftB { noise: holder } => {
            mul(noise(holder), exact(4.))
        }
        Add { left, right }
        | Sub { left, right }
        | Mul { left, right }
        | Div { left, right }
        | Min { left, right }
        | Max { left, right } => {
            let a = child(left);
            let b = child(right);
            if !valid(a) || !valid(b) {
                return INVALID;
            }
            let result = match op {
                Add { .. } => [a[0] + b[0], a[1] + b[1]],
                Sub { .. } => [a[0] - b[1], a[1] - b[0]],
                Mul { .. } => mul(a, b),
                Div { .. } => mul(a, reciprocal(b)),
                Min { .. } => [min(a[0], b[0]), min(a[1], b[1])],
                Max { .. } => [max(a[0], b[0]), max(a[1], b[1])],
                _ => unreachable!(),
            };
            if valid(result) { result } else { INVALID }
        }
        Abs { input } | Square { input } => {
            let [lo, hi] = child(input);
            if lo.is_nan() || hi.is_nan() {
                return INVALID;
            }
            let apply = if matches!(op, Abs { .. }) {
                f32::abs
            } else {
                |x| x * x
            };
            let bounds = enclose([apply(lo), apply(hi)]);
            if lo <= 0. && hi >= 0. {
                [0., bounds[1]]
            } else {
                bounds
            }
        }
        Sqrt { input } => pow(child(input), exact(0.5)),
        Cube { input } => enclose(child(input).map(|x| x * x * x)),
        HalfNegative { input } => enclose(child(input).map(|x| if x > 0. { x } else { x * 0.5 })),
        QuarterNegative { input } => {
            enclose(child(input).map(|x| if x > 0. { x } else { x * 0.25 }))
        }
        Reciprocal { input } => reciprocal(child(input)),
        Negate { input } => {
            let [lo, hi] = child(input);
            [0. - hi, 0. - lo]
        }
        Squeeze { input } => enclose(child(input).map(|x| {
            let x = clamp(x, -1., 1.);
            x / 2. - x * x * x / 24.
        })),
        Log { input } => {
            let [lo, hi] = child(input);
            if hi < 0. || !valid([lo, hi]) {
                INVALID
            } else {
                [
                    f64::from(max(lo, 0.)).ln() as f32,
                    f64::from(hi).ln() as f32,
                ]
            }
        }
        Sign { input } => child(input).map(|x| if x == 0. || x.is_nan() { x } else { x.signum() }),
        Floor { input, multiple }
        | Round { input, multiple }
        | Ceil { input, multiple }
        | Truncate { input, multiple } => {
            let m = child(multiple);
            let value = mul(child(input), reciprocal(m));
            let apply: fn(f32) -> f32 = match op {
                Floor { .. } => f32::floor,
                Round { .. } => super::compiler::java_round,
                Ceil { .. } => f32::ceil,
                _ => f32::trunc,
            };
            if valid(value) {
                mul(enclose(value.map(apply)), m)
            } else {
                INVALID
            }
        }
        Clamp { input, min, max } => child(input).map(|x| clamp(x, *min, *max)),
        FindTopSurface {
            upper_bound,
            lower_bound,
            ..
        } => [
            *lower_bound as f32,
            max(*lower_bound as f32, child(upper_bound)[1]),
        ],
        Interpolated { input, .. }
        | Slice { input, .. }
        | Cache { input }
        | BlendDensity { input } => child(input),
        IntervalSelect { functions, .. } => union(functions.iter().map(child)),
        RangeChoice {
            when_in_range,
            when_out_of_range,
            ..
        } => union([child(when_in_range), child(when_out_of_range)]),
        Lerp {
            alpha,
            first,
            second,
        } => interpolation(child(alpha), child(first), child(second)),
        Pow { base, exponent } => pow(child(base), child(exponent)),
        Spline { spline } => spline.range(&child),
        OldBlendedNoise {
            y_scale,
            smear_scale_multiplier,
            ..
        } => {
            let scale = y_scale * 684.412 * smear_scale_multiplier;
            let amplitude = f64::from(0.99998474_f32) / 65535.;
            let bound = (0..16).fold(0., |sum, i| {
                let freq = 2_f64.powi(-i);
                sum + SmearedPerlinNoise::range_for(scale * freq)[1] * (amplitude / freq) as f32
            });
            [-bound, bound]
        }
    }
}
