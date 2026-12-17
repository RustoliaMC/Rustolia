//! Density function codec and graph metadata.
use super::generators::{DensityAxis, DistanceMetric, TilingMode};
use super::spline::CubicSpline;
use super::synth::NoiseHolder;
use crate::phys::BlockPos;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Debug, Clone)]
pub enum DensityFunction {
    Reference(String),
    Direct(DensityOp),
    #[doc(hidden)]
    PreparedCache {
        index: usize,
        input: Box<Self>,
    },
}

impl PartialEq for DensityFunction {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Reference(a), Self::Reference(b)) => a == b,
            (
                Self::Direct(DensityOp::Constant { value: a }),
                Self::Direct(DensityOp::Constant { value: b }),
            ) => a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
            (Self::Direct(a), Self::Direct(b)) => a == b,
            (
                Self::PreparedCache {
                    index: a,
                    input: ai,
                },
                Self::PreparedCache {
                    index: b,
                    input: bi,
                },
            ) => a == b && ai == bi,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DensityOp {
    #[serde(rename = "minecraft:constant", alias = "constant")]
    Constant {
        #[serde(alias = "argument")]
        value: f32,
    },
    #[serde(rename = "minecraft:gradient", alias = "gradient")]
    Gradient {
        axis: DensityAxis,
        #[serde(default, skip_serializing_if = "is_clamped")]
        tiling: TilingMode,
        from_coordinate: i32,
        to_coordinate: i32,
        from_value: f32,
        to_value: f32,
    },
    #[serde(rename = "minecraft:distance_to_point", alias = "distance_to_point")]
    DistanceToPoint {
        point: BlockPos,
        metric: DistanceMetric,
    },
    #[serde(rename = "minecraft:end_outer_islands", alias = "end_outer_islands")]
    EndOuterIslands,
    #[serde(rename = "minecraft:blend_alpha", alias = "blend_alpha")]
    BlendAlpha,
    #[serde(rename = "minecraft:blend_offset", alias = "blend_offset")]
    BlendOffset,
    #[serde(rename = "minecraft:beardifier", alias = "beardifier")]
    Beardifier,
    #[serde(rename = "minecraft:noise", alias = "noise")]
    Noise {
        noise: NoiseHolder,
        xz_scale: f64,
        y_scale: f64,
        #[serde(default = "zero", skip_serializing_if = "is_zero")]
        shift_x: Box<DensityFunction>,
        #[serde(default = "zero", skip_serializing_if = "is_zero")]
        shift_y: Box<DensityFunction>,
        #[serde(default = "zero", skip_serializing_if = "is_zero")]
        shift_z: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:shift", alias = "shift")]
    Shift { noise: NoiseHolder },
    #[serde(rename = "minecraft:shift_a", alias = "shift_a")]
    ShiftA { noise: NoiseHolder },
    #[serde(rename = "minecraft:shift_b", alias = "shift_b")]
    ShiftB { noise: NoiseHolder },
    #[serde(rename = "minecraft:add", alias = "add")]
    Add {
        #[serde(alias = "argument1")]
        left: Box<DensityFunction>,
        #[serde(alias = "argument2")]
        right: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:sub", alias = "sub")]
    Sub {
        #[serde(alias = "argument1")]
        left: Box<DensityFunction>,
        #[serde(alias = "argument2")]
        right: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:mul", alias = "mul")]
    Mul {
        #[serde(alias = "argument1")]
        left: Box<DensityFunction>,
        #[serde(alias = "argument2")]
        right: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:div", alias = "div")]
    Div {
        #[serde(alias = "argument1")]
        left: Box<DensityFunction>,
        #[serde(alias = "argument2")]
        right: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:min", alias = "min")]
    Min {
        #[serde(alias = "argument1")]
        left: Box<DensityFunction>,
        #[serde(alias = "argument2")]
        right: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:max", alias = "max")]
    Max {
        #[serde(alias = "argument1")]
        left: Box<DensityFunction>,
        #[serde(alias = "argument2")]
        right: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:abs", alias = "abs")]
    Abs { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:square", alias = "square")]
    Square { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:cube", alias = "cube")]
    Cube { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:sqrt", alias = "sqrt")]
    Sqrt { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:half_negative", alias = "half_negative")]
    HalfNegative { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:quarter_negative", alias = "quarter_negative")]
    QuarterNegative { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:reciprocal", alias = "reciprocal")]
    Reciprocal { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:negate", alias = "negate")]
    Negate { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:squeeze", alias = "squeeze")]
    Squeeze { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:log", alias = "log")]
    Log { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:sign", alias = "sign")]
    Sign { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:blend_density", alias = "blend_density")]
    BlendDensity { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:cache", alias = "cache")]
    Cache { input: Box<DensityFunction> },
    #[serde(rename = "minecraft:floor", alias = "floor")]
    Floor {
        input: Box<DensityFunction>,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        multiple: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:round", alias = "round")]
    Round {
        input: Box<DensityFunction>,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        multiple: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:ceil", alias = "ceil")]
    Ceil {
        input: Box<DensityFunction>,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        multiple: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:truncate", alias = "truncate")]
    Truncate {
        input: Box<DensityFunction>,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        multiple: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:clamp", alias = "clamp")]
    Clamp {
        input: Box<DensityFunction>,
        min: f32,
        max: f32,
    },
    #[serde(rename = "minecraft:find_top_surface", alias = "find_top_surface")]
    FindTopSurface {
        density: Box<DensityFunction>,
        upper_bound: Box<DensityFunction>,
        lower_bound: i32,
        cell_height: i32,
    },
    #[serde(rename = "minecraft:interpolated", alias = "interpolated")]
    Interpolated {
        input: Box<DensityFunction>,
        cell_size_xz: i32,
        cell_size_y: i32,
    },
    #[serde(rename = "minecraft:interval_select", alias = "interval_select")]
    IntervalSelect {
        input: Box<DensityFunction>,
        thresholds: Vec<f32>,
        functions: Vec<DensityFunction>,
    },
    #[serde(rename = "minecraft:lerp", alias = "lerp")]
    Lerp {
        alpha: Box<DensityFunction>,
        first: Box<DensityFunction>,
        second: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:pow", alias = "pow")]
    Pow {
        base: Box<DensityFunction>,
        exponent: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:range_choice", alias = "range_choice")]
    RangeChoice {
        input: Box<DensityFunction>,
        min_inclusive: f32,
        max_exclusive: f32,
        when_in_range: Box<DensityFunction>,
        when_out_of_range: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:slice", alias = "slice")]
    Slice {
        axis: DensityAxis,
        coordinate: i32,
        input: Box<DensityFunction>,
    },
    #[serde(rename = "minecraft:spline", alias = "spline")]
    Spline { spline: Box<CubicSpline> },
    #[serde(rename = "minecraft:old_blended_noise", alias = "old_blended_noise")]
    OldBlendedNoise {
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    },
}

fn zero() -> Box<DensityFunction> {
    Box::new(DensityFunction::constant(0.))
}
fn one() -> Box<DensityFunction> {
    Box::new(DensityFunction::constant(1.))
}
fn is_zero(d: &DensityFunction) -> bool {
    d.as_constant().is_some_and(|v| v.to_bits() == 0)
}
fn is_one(d: &DensityFunction) -> bool {
    d.as_constant() == Some(1.)
}
fn is_clamped(t: &TilingMode) -> bool {
    *t == TilingMode::ClampToEdge
}

impl Serialize for DensityFunction {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Reference(id) => id.serialize(s),
            Self::Direct(DensityOp::Constant { value }) => value.serialize(s),
            Self::Direct(op) => op.serialize(s),
            Self::PreparedCache { .. } => {
                Err(serde::ser::Error::custom("prepared cache has no codec"))
            }
        }
    }
}

impl<'de> Deserialize<'de> for DensityFunction {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(d)?;
        match &value {
            Value::Number(number) => {
                let value = number.as_f64().unwrap_or(f64::NAN) as f32;
                noise_value(value).map_err(serde::de::Error::custom)?;
                Ok(Self::constant(value))
            }
            Value::String(id) if super::valid_identifier(id) => {
                Ok(Self::Reference(super::identifier(id)))
            }
            Value::Object(fields)
                if matches!(
                    fields.get("type").and_then(Value::as_str),
                    Some("minecraft:y_clamped_gradient" | "y_clamped_gradient")
                ) =>
            {
                let mut fields = fields.clone();
                fields.insert("type".into(), Value::from("gradient"));
                fields.insert("axis".into(), Value::from("y"));
                for (from, to) in [("from_y", "from_coordinate"), ("to_y", "to_coordinate")] {
                    if let Some(v) = fields.remove(from) {
                        fields.insert(to.into(), v);
                    }
                }
                serde_json::from_value(Value::Object(fields)).map_err(serde::de::Error::custom)
            }
            Value::Object(_) => {
                let op: DensityOp =
                    serde_json::from_value(value).map_err(serde::de::Error::custom)?;
                op.validate().map_err(serde::de::Error::custom)?;
                Ok(Self::Direct(op))
            }
            _ => Err(serde::de::Error::custom(
                "expected density constant, reference or typed object",
            )),
        }
    }
}

fn noise_value(value: f32) -> Result<(), &'static str> {
    if (-1_000_000.0..=1_000_000.0).contains(&value) {
        Ok(())
    } else {
        Err("density value outside codec range")
    }
}

impl DensityOp {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Constant { value } => noise_value(*value)?,
            Self::Gradient {
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
                ..
            } => {
                noise_value(*from_value)?;
                noise_value(*to_value)?;
                if from_coordinate == to_coordinate {
                    return Err("equal gradient endpoints");
                }
            }
            Self::Clamp { min, max, .. } => {
                noise_value(*min)?;
                noise_value(*max)?;
                if min > max {
                    return Err("reversed clamp bounds");
                }
            }
            Self::RangeChoice {
                min_inclusive,
                max_exclusive,
                ..
            } => {
                noise_value(*min_inclusive)?;
                noise_value(*max_exclusive)?;
            }
            Self::IntervalSelect {
                thresholds,
                functions,
                ..
            } => {
                if functions.len() < 2
                    || functions.len() - 1 != thresholds.len()
                    || !thresholds
                        .windows(2)
                        .all(|pair| pair[0].total_cmp(&pair[1]).is_le())
                {
                    return Err("invalid interval selection");
                }
                for &value in thresholds {
                    noise_value(value)?;
                }
            }
            Self::Interpolated {
                cell_size_xz,
                cell_size_y,
                ..
            } if *cell_size_xz <= 0 || *cell_size_y <= 0 => {
                return Err("interpolation cell sizes must be positive");
            }
            Self::FindTopSurface {
                lower_bound,
                cell_height,
                ..
            } if *cell_height <= 0 || !(-4064..=4062).contains(lower_bound) => {
                return Err("invalid surface search bounds");
            }
            Self::Spline { spline } => spline.validate()?,
            Self::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } if (![xz_scale, y_scale, xz_factor, y_factor]
                .into_iter()
                .all(|value| (0.001..=1000.).contains(value))
                || !(1.0..=8.).contains(smear_scale_multiplier)) =>
            {
                return Err("invalid legacy blended noise scales");
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn rewrite_children<E>(
        &self,
        f: &mut impl FnMut(&DensityFunction) -> Result<DensityFunction, E>,
    ) -> Result<Self, E> {
        let mut result = self.clone();
        match &mut result {
            Self::Noise {
                shift_x,
                shift_y,
                shift_z,
                ..
            } => {
                **shift_x = f(shift_x)?;
                **shift_y = f(shift_y)?;
                **shift_z = f(shift_z)?;
            }
            Self::Add { left, right, .. }
            | Self::Sub { left, right, .. }
            | Self::Mul { left, right, .. }
            | Self::Div { left, right, .. }
            | Self::Min { left, right, .. }
            | Self::Max { left, right, .. } => {
                **left = f(left)?;
                **right = f(right)?;
            }
            Self::Abs { input, .. }
            | Self::Square { input, .. }
            | Self::Cube { input, .. }
            | Self::Sqrt { input, .. }
            | Self::HalfNegative { input, .. }
            | Self::QuarterNegative { input, .. }
            | Self::Reciprocal { input, .. }
            | Self::Negate { input, .. }
            | Self::Squeeze { input, .. }
            | Self::Log { input, .. }
            | Self::Sign { input, .. }
            | Self::BlendDensity { input, .. }
            | Self::Cache { input, .. }
            | Self::Clamp { input, .. }
            | Self::Interpolated { input, .. }
            | Self::Slice { input, .. } => {
                **input = f(input)?;
            }
            Self::Floor {
                input, multiple, ..
            }
            | Self::Round {
                input, multiple, ..
            }
            | Self::Ceil {
                input, multiple, ..
            }
            | Self::Truncate {
                input, multiple, ..
            } => {
                **input = f(input)?;
                **multiple = f(multiple)?;
            }
            Self::FindTopSurface {
                density,
                upper_bound,
                ..
            } => {
                **density = f(density)?;
                **upper_bound = f(upper_bound)?;
            }
            Self::Lerp {
                alpha,
                first,
                second,
                ..
            } => {
                **alpha = f(alpha)?;
                **first = f(first)?;
                **second = f(second)?;
            }
            Self::Pow { base, exponent, .. } => {
                **base = f(base)?;
                **exponent = f(exponent)?;
            }
            Self::RangeChoice {
                input,
                when_in_range,
                when_out_of_range,
                ..
            } => {
                **input = f(input)?;
                **when_in_range = f(when_in_range)?;
                **when_out_of_range = f(when_out_of_range)?;
            }
            Self::IntervalSelect {
                input, functions, ..
            } => {
                **input = f(input)?;
                *functions = functions.iter().map(f).collect::<Result<_, _>>()?;
            }
            Self::Spline { spline } => spline.rewrite_coordinates(f)?,
            _ => {}
        }
        Ok(result)
    }

    fn child_axes(&self) -> u8 {
        match self {
            Self::Noise {
                shift_x,
                shift_y,
                shift_z,
                ..
            } => shift_x.domain_axes() | shift_y.domain_axes() | shift_z.domain_axes(),
            Self::Add { left, right, .. }
            | Self::Sub { left, right, .. }
            | Self::Mul { left, right, .. }
            | Self::Div { left, right, .. }
            | Self::Min { left, right, .. }
            | Self::Max { left, right, .. } => left.domain_axes() | right.domain_axes(),
            Self::Abs { input, .. }
            | Self::Square { input, .. }
            | Self::Cube { input, .. }
            | Self::Sqrt { input, .. }
            | Self::HalfNegative { input, .. }
            | Self::QuarterNegative { input, .. }
            | Self::Reciprocal { input, .. }
            | Self::Negate { input, .. }
            | Self::Squeeze { input, .. }
            | Self::Log { input, .. }
            | Self::Sign { input, .. }
            | Self::BlendDensity { input, .. }
            | Self::Cache { input, .. }
            | Self::Clamp { input, .. }
            | Self::Interpolated { input, .. }
            | Self::Slice { input, .. } => input.domain_axes(),
            Self::Floor {
                input, multiple, ..
            }
            | Self::Round {
                input, multiple, ..
            }
            | Self::Ceil {
                input, multiple, ..
            }
            | Self::Truncate {
                input, multiple, ..
            } => input.domain_axes() | multiple.domain_axes(),
            Self::FindTopSurface {
                density,
                upper_bound,
                ..
            } => density.domain_axes() | upper_bound.domain_axes(),
            Self::Lerp {
                alpha,
                first,
                second,
                ..
            } => alpha.domain_axes() | first.domain_axes() | second.domain_axes(),
            Self::Pow { base, exponent, .. } => base.domain_axes() | exponent.domain_axes(),
            Self::RangeChoice {
                input,
                when_in_range,
                when_out_of_range,
                ..
            } => {
                input.domain_axes() | when_in_range.domain_axes() | when_out_of_range.domain_axes()
            }
            Self::IntervalSelect {
                input, functions, ..
            } => functions.iter().fold(input.domain_axes(), |axes, child| {
                axes | child.domain_axes()
            }),
            Self::Spline { spline } => spline.domain_axes(),
            _ => 0,
        }
    }

    pub fn domain_axes(&self) -> u8 {
        match self {
            Self::Constant { .. } => 0,
            Self::Gradient { axis, .. } => axis.bit(),
            Self::EndOuterIslands
            | Self::ShiftA { .. }
            | Self::ShiftB { .. }
            | Self::BlendAlpha
            | Self::BlendOffset => 5,
            Self::Noise {
                xz_scale, y_scale, ..
            } => {
                self.child_axes()
                    | if *xz_scale == 0. { 0 } else { 5 }
                    | if *y_scale == 0. { 0 } else { 2 }
            }
            Self::Beardifier
            | Self::Shift { .. }
            | Self::DistanceToPoint { .. }
            | Self::OldBlendedNoise { .. } => 7,
            Self::Slice { axis, .. } => self.child_axes() & !axis.bit(),
            Self::FindTopSurface { .. } => self.child_axes() & !2,
            _ => self.child_axes(),
        }
    }
}

impl DensityFunction {
    pub fn constant(value: f32) -> Self {
        Self::Direct(DensityOp::Constant { value })
    }
    pub fn as_constant(&self) -> Option<f32> {
        match self {
            Self::Direct(DensityOp::Constant { value }) => Some(*value),
            _ => None,
        }
    }
    pub fn domain_axes(&self) -> u8 {
        match self {
            Self::Direct(op) => op.domain_axes(),
            Self::Reference(_) => 7,
            Self::PreparedCache { input, .. } => input.domain_axes(),
        }
    }
}

/// Registry bootstrap IDs and constructors shared by density graph builders.
pub struct DensityFunctions;

impl DensityFunctions {
    pub const TYPE_IDS: &'static [&'static str] = &[
        "minecraft:constant",
        "minecraft:gradient",
        "minecraft:distance_to_point",
        "minecraft:end_outer_islands",
        "minecraft:blend_alpha",
        "minecraft:blend_offset",
        "minecraft:beardifier",
        "minecraft:noise",
        "minecraft:shift",
        "minecraft:shift_a",
        "minecraft:shift_b",
        "minecraft:add",
        "minecraft:sub",
        "minecraft:mul",
        "minecraft:div",
        "minecraft:min",
        "minecraft:max",
        "minecraft:abs",
        "minecraft:square",
        "minecraft:cube",
        "minecraft:sqrt",
        "minecraft:half_negative",
        "minecraft:quarter_negative",
        "minecraft:reciprocal",
        "minecraft:negate",
        "minecraft:squeeze",
        "minecraft:log",
        "minecraft:sign",
        "minecraft:blend_density",
        "minecraft:cache",
        "minecraft:floor",
        "minecraft:round",
        "minecraft:ceil",
        "minecraft:truncate",
        "minecraft:clamp",
        "minecraft:find_top_surface",
        "minecraft:interpolated",
        "minecraft:interval_select",
        "minecraft:lerp",
        "minecraft:pow",
        "minecraft:range_choice",
        "minecraft:slice",
        "minecraft:spline",
        "minecraft:old_blended_noise",
    ];

    pub fn constant(value: f32) -> DensityFunction {
        DensityFunction::constant(value)
    }
    pub fn zero() -> DensityFunction {
        DensityFunction::constant(0.)
    }

    pub fn decode_direct(value: Value) -> Result<DensityFunction, String> {
        if value.is_string() {
            return Err("direct density function cannot be a registry reference".into());
        }
        serde_json::from_value(value).map_err(|error| error.to_string())
    }
}

macro_rules! unary_constructors {
    ($($method:ident => $variant:ident),+ $(,)?) => {
        $(pub fn $method(input: DensityFunction) -> DensityFunction {
            DensityFunction::Direct(DensityOp::$variant { input: Box::new(input) })
        })+
    };
}

macro_rules! binary_constructors {
    ($($method:ident => $variant:ident),+ $(,)?) => {
        $(pub fn $method(left: DensityFunction, right: DensityFunction) -> DensityFunction {
            DensityFunction::Direct(DensityOp::$variant { left: Box::new(left), right: Box::new(right) })
        })+
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    Floor,
    Round,
    Ceil,
    Truncate,
}

impl DensityFunctions {
    pub const MAX_REASONABLE_NOISE_VALUE: f32 = 1_000_000.;
    pub const fn bootstrap() -> &'static [&'static str] {
        Self::TYPE_IDS
    }

    unary_constructors! {
        abs => Abs, square => Square, cube => Cube, sqrt => Sqrt,
        half_negative => HalfNegative, quarter_negative => QuarterNegative,
        reciprocal => Reciprocal, negate => Negate, squeeze => Squeeze,
        log => Log, sign => Sign, cache => Cache, blend_density => BlendDensity,
    }

    binary_constructors! { add => Add, sub => Sub, mul => Mul, div => Div, min => Min, max => Max }

    pub fn gradient(
        axis: DensityAxis,
        tiling: TilingMode,
        from_coordinate: i32,
        to_coordinate: i32,
        from_value: f32,
        to_value: f32,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Gradient {
            axis,
            tiling,
            from_coordinate,
            to_coordinate,
            from_value,
            to_value,
        })
    }
    pub fn y_clamped_gradient(
        from: i32,
        to: i32,
        from_value: f32,
        to_value: f32,
    ) -> DensityFunction {
        Self::gradient(
            DensityAxis::Y,
            TilingMode::ClampToEdge,
            from,
            to,
            from_value,
            to_value,
        )
    }
    pub fn distance_to_point(point: BlockPos, metric: DistanceMetric) -> DensityFunction {
        DensityFunction::Direct(DensityOp::DistanceToPoint { point, metric })
    }
    pub fn end_outer_islands() -> DensityFunction {
        DensityFunction::Direct(DensityOp::EndOuterIslands)
    }
    pub fn blend_alpha() -> DensityFunction {
        DensityFunction::Direct(DensityOp::BlendAlpha)
    }
    pub fn blend_offset() -> DensityFunction {
        DensityFunction::Direct(DensityOp::BlendOffset)
    }
    pub fn beardifier() -> DensityFunction {
        DensityFunction::Direct(DensityOp::Beardifier)
    }
    pub fn noise(noise: NoiseHolder, xz_scale: f64, y_scale: f64) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Noise {
            noise,
            xz_scale,
            y_scale,
            shift_x: zero(),
            shift_y: zero(),
            shift_z: zero(),
        })
    }
    pub fn shifted_noise_2d(
        shift_x: DensityFunction,
        shift_z: DensityFunction,
        xz_scale: f64,
        noise: NoiseHolder,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Noise {
            noise,
            xz_scale,
            y_scale: 0.,
            shift_x: Box::new(shift_x),
            shift_y: zero(),
            shift_z: Box::new(shift_z),
        })
    }
    pub fn mapped_noise(
        noise: NoiseHolder,
        xz_scale: f64,
        y_scale: f64,
        min: f32,
        max: f32,
    ) -> DensityFunction {
        Self::remap(Self::noise(noise, xz_scale, y_scale), -1., 1., min, max)
    }
    pub fn shift(noise: NoiseHolder) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Shift { noise })
    }
    pub fn shift_a(noise: NoiseHolder) -> DensityFunction {
        DensityFunction::Direct(DensityOp::ShiftA { noise })
    }
    pub fn shift_b(noise: NoiseHolder) -> DensityFunction {
        DensityFunction::Direct(DensityOp::ShiftB { noise })
    }
    pub fn slice(axis: DensityAxis, coordinate: i32, input: DensityFunction) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Slice {
            axis,
            coordinate,
            input: Box::new(input),
        })
    }
    pub fn slice_y(input: DensityFunction, y: i32) -> DensityFunction {
        Self::slice(DensityAxis::Y, y, input)
    }
    pub fn clamp(input: DensityFunction, min: f32, max: f32) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Clamp {
            input: Box::new(input),
            min,
            max,
        })
    }
    pub fn interpolated(
        input: DensityFunction,
        cell_size_xz: i32,
        cell_size_y: i32,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Interpolated {
            input: Box::new(input),
            cell_size_xz,
            cell_size_y,
        })
    }
    pub fn find_top_surface(
        density: DensityFunction,
        upper_bound: DensityFunction,
        lower_bound: i32,
        cell_height: i32,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::FindTopSurface {
            density: Box::new(density),
            upper_bound: Box::new(upper_bound),
            lower_bound,
            cell_height,
        })
    }
    pub fn range_choice(
        input: DensityFunction,
        min_inclusive: f32,
        max_exclusive: f32,
        when_in_range: DensityFunction,
        when_out_of_range: DensityFunction,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::RangeChoice {
            input: Box::new(input),
            min_inclusive,
            max_exclusive,
            when_in_range: Box::new(when_in_range),
            when_out_of_range: Box::new(when_out_of_range),
        })
    }
    pub fn interval_select(
        input: DensityFunction,
        thresholds: Vec<f32>,
        functions: Vec<DensityFunction>,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::IntervalSelect {
            input: Box::new(input),
            thresholds,
            functions,
        })
    }
    pub fn lerp(
        alpha: DensityFunction,
        first: DensityFunction,
        second: DensityFunction,
    ) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Lerp {
            alpha: Box::new(alpha),
            first: Box::new(first),
            second: Box::new(second),
        })
    }
    pub fn pow(base: DensityFunction, exponent: DensityFunction) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Pow {
            base: Box::new(base),
            exponent: Box::new(exponent),
        })
    }
    pub fn spline(spline: CubicSpline) -> DensityFunction {
        DensityFunction::Direct(DensityOp::Spline {
            spline: Box::new(spline),
        })
    }
    pub fn round(
        kind: Rounding,
        input: DensityFunction,
        multiple: Option<DensityFunction>,
    ) -> DensityFunction {
        let input = Box::new(input);
        let multiple = multiple.map_or_else(one, Box::new);
        DensityFunction::Direct(match kind {
            Rounding::Floor => DensityOp::Floor { input, multiple },
            Rounding::Round => DensityOp::Round { input, multiple },
            Rounding::Ceil => DensityOp::Ceil { input, multiple },
            Rounding::Truncate => DensityOp::Truncate { input, multiple },
        })
    }

    pub fn remap(
        input: DensityFunction,
        from_min: f32,
        from_max: f32,
        to_min: f32,
        to_max: f32,
    ) -> DensityFunction {
        let factor = (to_max - to_min) / (from_max - from_min);
        let offset = to_min - from_min * factor;
        let scaled = Self::mul(input, Self::constant(factor));
        if offset == 0. {
            scaled
        } else {
            Self::add(scaled, Self::constant(offset))
        }
    }
    pub fn clamped_map(
        input: DensityFunction,
        from_min: f32,
        from_max: f32,
        to_min: f32,
        to_max: f32,
    ) -> DensityFunction {
        Self::remap(
            Self::clamp(input, from_min, from_max),
            from_min,
            from_max,
            to_min,
            to_max,
        )
    }
}
