//! Float-precision cubic splines used by Canvas's Overworld terrain provider.

use super::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Continents,
    Erosion,
    Weirdness,
    Ridges,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainInput {
    pub continents: f32,
    pub erosion: f32,
    pub weirdness: f32,
    pub ridges: f32,
}

impl TerrainInput {
    pub fn new(continents: f32, erosion: f32, weirdness: f32) -> Self {
        Self {
            continents,
            erosion,
            weirdness,
            ridges: peaks_and_valleys(weirdness),
        }
    }

    fn coordinate(self, axis: Axis) -> f32 {
        match axis {
            Axis::Continents => self.continents,
            Axis::Erosion => self.erosion,
            Axis::Weirdness => self.weirdness,
            Axis::Ridges => self.ridges,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spline(SplineKind);

#[derive(Clone, Debug, PartialEq)]
enum SplineKind {
    Constant(f32),
    Multipoint(Axis, Box<[Knot]>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Knot {
    pub location: f32,
    pub value: Spline,
    pub derivative: f32,
}

impl Spline {
    pub fn constant(value: f32) -> Result<Self> {
        if value.is_finite() {
            Ok(Self(SplineKind::Constant(value)))
        } else {
            Err(Error::data("spline", "constant must be finite"))
        }
    }

    pub fn multipoint(axis: Axis, knots: impl Into<Box<[Knot]>>) -> Result<Self> {
        let knots = knots.into();
        if knots.is_empty() {
            return Err(Error::data("spline", "at least one knot is required"));
        }
        if knots.iter().any(|knot| {
            !knot.location.is_finite()
                || !knot.derivative.is_finite()
                || knot.value.inspect().is_err_and(|value| !value.is_finite())
        }) {
            return Err(Error::data(
                "spline",
                "knot locations, constants and derivatives must be finite",
            ));
        }
        if knots.windows(2).any(|pair| {
            pair[0].location >= pair[1].location
                || !(pair[1].location - pair[0].location).is_finite()
        }) {
            return Err(Error::data(
                "spline",
                "knot locations must be strictly increasing with finite spans",
            ));
        }
        Ok(Self(SplineKind::Multipoint(axis, knots)))
    }

    pub fn inspect(&self) -> std::result::Result<(Axis, &[Knot]), f32> {
        match &self.0 {
            SplineKind::Constant(value) => Err(*value),
            SplineKind::Multipoint(axis, knots) => Ok((*axis, knots)),
        }
    }

    pub fn sample(&self, input: TerrainInput) -> Result<f32> {
        if [
            input.continents,
            input.erosion,
            input.weirdness,
            input.ridges,
        ]
        .into_iter()
        .any(|value| !value.is_finite())
        {
            return Err(Error::data("spline", "input must be finite"));
        }
        let value = self.evaluate(input);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(Error::data("spline", "sample overflowed"))
        }
    }

    fn evaluate(&self, input: TerrainInput) -> f32 {
        let (axis, knots) = match self.inspect() {
            Ok(points) => points,
            Err(constant) => return constant,
        };
        let x = input.coordinate(axis);
        let upper = knots.partition_point(|point| x >= point.location);
        if upper == 0 || upper == knots.len() {
            let edge = &knots[upper.saturating_sub(1)];
            let value = edge.value.evaluate(input);
            return if edge.derivative == 0.0 {
                value
            } else {
                value + edge.derivative * (x - edge.location)
            };
        }
        let left = &knots[upper - 1];
        let right = &knots[upper];
        let span = right.location - left.location;
        let t = (x - left.location) / span;
        let y1 = left.value.evaluate(input);
        let y2 = right.value.evaluate(input);
        let a = left.derivative * span - (y2 - y1);
        let b = -right.derivative * span + (y2 - y1);
        lerp(t, y1, y2) + t * (1.0 - t) * lerp(t, a, b)
    }
}

pub fn peaks_and_valleys(weirdness: f32) -> f32 {
    -((weirdness.abs() - 0.6666667).abs() - 0.33333334) * 3.0
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

fn nested(location: f32, value: Spline) -> Knot {
    Knot {
        location,
        value,
        derivative: 0.0,
    }
}

fn knot(location: f32, value: f32, derivative: f32, transform: Transform) -> Knot {
    // Canvas applies the transform to values only. The original gradients
    // are retained even for the amplified offset spline.
    Knot {
        location,
        value: Spline(SplineKind::Constant(transform(value))),
        derivative,
    }
}

type Transform = fn(f32) -> f32;

fn identity(value: f32) -> f32 {
    value
}
fn double(value: f32) -> f32 {
    value * 2.0
}
fn amplified_offset(value: f32) -> f32 {
    if value < 0.0 { value } else { double(value) }
}
fn amplified_factor(value: f32) -> f32 {
    1.25 - 6.25 / (value + 5.0)
}

fn linear_knots(axis: Axis, transform: Transform, points: &[(f32, f32)]) -> Result<Spline> {
    Spline::multipoint(
        axis,
        points
            .iter()
            .map(|&(x, y)| knot(x, y, 0.0, transform))
            .collect::<Vec<_>>(),
    )
}

pub fn overworld_offset(amplified: bool) -> Result<Spline> {
    let transform = if amplified {
        amplified_offset
    } else {
        identity
    };
    let beach = erosion_offset([-0.15, 0.0, 0.0, 0.1, 0.0, -0.03], false, false, transform)?;
    let low = erosion_offset([-0.1, 0.03, 0.1, 0.1, 0.01, -0.03], false, false, transform)?;
    let mid = erosion_offset([-0.1, 0.03, 0.1, 0.7, 0.01, -0.03], true, true, transform)?;
    let high = erosion_offset([-0.05, 0.03, 0.1, 1.0, 0.01, 0.01], true, true, transform)?;
    Spline::multipoint(
        Axis::Continents,
        vec![
            knot(-1.1, 0.044, 0.0, transform),
            knot(-1.02, -0.2222, 0.0, transform),
            knot(-0.51, -0.2222, 0.0, transform),
            knot(-0.44, -0.12, 0.0, transform),
            knot(-0.18, -0.12, 0.0, transform),
            nested(-0.16, beach.clone()),
            nested(-0.15, beach),
            nested(-0.1, low),
            nested(0.25, mid),
            nested(1.0, high),
        ],
    )
}

pub fn overworld_factor(amplified: bool) -> Result<Spline> {
    let transform = if amplified {
        amplified_factor
    } else {
        identity
    };
    Spline::multipoint(
        Axis::Continents,
        vec![
            knot(-0.19, 3.95, 0.0, identity),
            nested(-0.15, erosion_factor(6.25, true, identity)?),
            nested(-0.1, erosion_factor(5.47, true, transform)?),
            nested(0.03, erosion_factor(5.08, true, transform)?),
            nested(0.06, erosion_factor(4.69, false, transform)?),
        ],
    )
}

pub fn overworld_jaggedness(amplified: bool) -> Result<Spline> {
    let transform = if amplified { double } else { identity };
    Spline::multipoint(
        Axis::Continents,
        vec![
            knot(-0.11, 0.0, 0.0, transform),
            nested(0.03, erosion_jaggedness([1.0, 0.5, 0.0, 0.0], transform)?),
            nested(0.65, erosion_jaggedness([1.0, 1.0, 1.0, 0.0], transform)?),
        ],
    )
}

fn erosion_jaggedness([peak0, peak1, high0, high1]: [f32; 4], t: Transform) -> Result<Spline> {
    let ridge0 = ridge_jaggedness(peak0, high0, t)?;
    let ridge1 = ridge_jaggedness(peak1, high1, t)?;
    Spline::multipoint(
        Axis::Erosion,
        vec![
            nested(-1.0, ridge0),
            nested(-0.78, ridge1.clone()),
            nested(-0.5775, ridge1),
            knot(-0.375, 0.0, 0.0, t),
        ],
    )
}

fn ridge_jaggedness(peak: f32, high: f32, t: Transform) -> Result<Spline> {
    let start = peaks_and_valleys(0.4);
    let end = peaks_and_valleys(0.56666666);
    let at = |x, factor| {
        if factor > 0.0 {
            Ok(nested(
                x,
                linear_knots(
                    Axis::Weirdness,
                    t,
                    &[(-0.01, 0.63 * factor), (0.01, 0.3 * factor)],
                )?,
            ))
        } else {
            Ok(knot(x, 0.0, 0.0, t))
        }
    };
    Spline::multipoint(
        Axis::Ridges,
        vec![
            knot(start, 0.0, 0.0, t),
            at((start + end) / 2.0, high)?,
            at(1.0, peak)?,
        ],
    )
}

fn erosion_factor(base: f32, shattered: bool, t: Transform) -> Result<Spline> {
    let base_curve = linear_knots(Axis::Weirdness, t, &[(-0.2, 6.3), (0.2, base)])?;
    let mut points = vec![
        nested(-0.6, base_curve.clone()),
        nested(
            -0.5,
            linear_knots(Axis::Weirdness, t, &[(-0.05, 6.3), (0.05, 2.67)])?,
        ),
        nested(-0.35, base_curve.clone()),
        nested(-0.25, base_curve.clone()),
        nested(
            -0.1,
            linear_knots(Axis::Weirdness, t, &[(-0.05, 2.67), (0.05, 6.3)])?,
        ),
        nested(0.03, base_curve.clone()),
    ];
    if shattered {
        let weirdness = linear_knots(Axis::Weirdness, t, &[(0.0, base), (0.1, 0.625)])?;
        let ridges = Spline::multipoint(
            Axis::Ridges,
            vec![knot(-0.9, base, 0.0, t), nested(-0.69, weirdness)],
        )?;
        points.extend([
            knot(0.35, base, 0.0, t),
            nested(0.45, ridges.clone()),
            nested(0.55, ridges),
            knot(0.62, base, 0.0, t),
        ]);
    } else {
        let hills = Spline::multipoint(
            Axis::Ridges,
            vec![nested(-0.7, base_curve.clone()), knot(-0.15, 1.37, 0.0, t)],
        )?;
        let peaks = Spline::multipoint(
            Axis::Ridges,
            vec![nested(0.45, base_curve), knot(0.7, 1.56, 0.0, t)],
        )?;
        points.extend([
            nested(0.05, peaks.clone()),
            nested(0.4, peaks),
            nested(0.45, hills.clone()),
            nested(0.55, hills),
            knot(0.58, base, 0.0, t),
        ]);
    }
    Spline::multipoint(Axis::Erosion, points)
}

/// Canvas's erosion-offset builder for custom terrain inputs.
pub fn erosion_offset(
    [low_valley, hill, tall_hill, mountain, plain, swamp]: [f32; 6],
    extreme_hills: bool,
    saddle: bool,
    transform: fn(f32) -> f32,
) -> Result<Spline> {
    let very_low = mountain_ridge(lerp(mountain, 0.6, 1.5), saddle, transform)?;
    let low = mountain_ridge(lerp(mountain, 0.6, 1.0), saddle, transform)?;
    let mountains = mountain_ridge(mountain, saddle, transform)?;
    let wide = ridge_offset(
        [
            low_valley - 0.15,
            0.5 * mountain,
            0.5 * mountain,
            0.5 * mountain,
            0.6 * mountain,
        ],
        0.5,
        transform,
    )?;
    let narrow = ridge_offset(
        [
            low_valley,
            plain * mountain,
            hill * mountain,
            0.5 * mountain,
            0.6 * mountain,
        ],
        0.5,
        transform,
    )?;
    let plains = ridge_offset([low_valley, plain, plain, hill, tall_hill], 0.5, transform)?;
    let mut knots = vec![
        nested(-0.85, very_low),
        nested(-0.7, low),
        nested(-0.4, mountains),
        nested(-0.35, wide),
        nested(-0.1, narrow),
        nested(0.2, plains.clone()),
    ];
    if extreme_hills {
        let extreme = Spline::multipoint(
            Axis::Ridges,
            vec![
                knot(-1.0, low_valley, 0.0, transform),
                nested(-0.4, plains.clone()),
                knot(0.0, tall_hill + 0.07, 0.0, transform),
            ],
        )?;
        knots.extend([
            nested(0.4, plains.clone()),
            nested(0.45, extreme.clone()),
            nested(0.55, extreme),
            nested(0.58, plains),
        ]);
    }
    knots.push(nested(
        0.7,
        ridge_offset([-0.02, swamp, swamp, hill, tall_hill], 0.0, transform)?,
    ));
    Spline::multipoint(Axis::Erosion, knots)
}

fn ridge_offset(
    [valley, low, mid, high, peaks]: [f32; 5],
    min_steepness: f32,
    t: Transform,
) -> Result<Spline> {
    let d1 = (0.5 * (low - valley)).max(min_steepness);
    let d2 = 5.0 * (mid - low);
    Spline::multipoint(
        Axis::Ridges,
        vec![
            knot(-1.0, valley, d1, t),
            knot(-0.4, low, d1.min(d2), t),
            knot(0.0, mid, d2, t),
            knot(0.4, high, 2.0 * (high - mid), t),
            knot(1.0, peaks, 0.7 * (peaks - high), t),
        ],
    )
}

fn mountain_ridge(modulation: f32, saddle: bool, t: Transform) -> Result<Spline> {
    let slope = 1.0 - (1.0 - modulation) * 0.5;
    let intercept = 0.5 * (1.0 - modulation);
    let continentalness = |ridge| {
        let adjusted = (ridge + 1.17) * 0.46082947;
        let value: f32 = adjusted * slope - intercept;
        value.max(if ridge < -0.7 { -0.2222 } else { 0.0 })
    };
    let low = continentalness(-1.0);
    let high = continentalness(1.0);
    let zero = intercept / (0.46082947 * slope) - 1.17;
    let points = if -0.65 < zero && zero < 1.0 {
        let before = continentalness(-0.75);
        let after = continentalness(-0.65);
        let at_zero = continentalness(zero);
        let d1 = (before - low) / (-0.75 - -1.0);
        let d2 = (high - at_zero) / (1.0 - zero);
        vec![
            knot(-1.0, low, d1, t),
            knot(-0.75, before, 0.0, t),
            knot(-0.65, after, 0.0, t),
            knot(zero - 0.01, at_zero, 0.0, t),
            knot(zero, at_zero, d2, t),
            knot(1.0, high, d2, t),
        ]
    } else {
        let d = (high - low) / (1.0 - -1.0);
        let mut points = if saddle {
            vec![
                knot(-1.0, low.max(0.2), 0.0, t),
                knot(0.0, lerp(0.5, low, high), d, t),
            ]
        } else {
            vec![knot(-1.0, low, d, t)]
        };
        points.push(knot(1.0, high, d, t));
        points
    };
    Spline::multipoint(Axis::Ridges, points)
}
