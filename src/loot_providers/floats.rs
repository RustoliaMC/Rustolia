//! Float providers, including their registry IDs and cooking defaults.

use std::{collections::BTreeMap, io, sync::LazyLock};

use serde_json::Value;

use crate::{components::ComponentValueCodec, nbt::Tag, random::RandomSource};

use super::{
    codec::{Fields, array, field, fields, float, float_json, id, invalid, typed},
    context::{Evaluation, EvaluationError, ProviderContext, ProviderRegistry},
    ints::ContextIntProvider,
    number::{
        AggregateProvider, BinaryProvider, ConditionalProvider, DecodeContext, DispatcherProvider,
        DistributionProvider, EnvironmentAttributeProvider, Holder, HolderSet, Number,
        NumberProvider, PowerProvider, ProviderCondition, ProviderFields, RangeProvider,
        Resolvable, StorageValue, UnaryProvider, environment_value, provider_codec, safe,
    },
    validation::Validation,
};

provider_codec! {
    ContextFloatProvider, ContextFloatProviderTypes, ContextFloatProviders, f32, "minecraft:context_float_provider";
    Absolute(UnaryProvider<Self>) => "abs",
    Average(AggregateProvider<Self>) => "avg",
    Ceiling(UnaryProvider<Self>) => "ceil",
    ConditionalValue(ConditionalProvider<Self>) => "conditional",
    Cosine(UnaryProvider<Self>) => "cos",
    Difference(BinaryProvider<Self>) => "sub",
    EnchantmentLevelProvider(EnchantmentLevelProvider) => "enchantment_level",
    EnvironmentAttributeValue(EnvironmentAttributeValue) => "environment_attribute",
    Floor(UnaryProvider<Self>) => "floor",
    FromInt(UnaryProvider<ContextIntProvider>) => "from_int",
    Length(AggregateProvider<Self>) => "length",
    Maximum(AggregateProvider<Self>) => "max",
    Minimum(AggregateProvider<Self>) => "min",
    Modulus(BinaryProvider<Self>) => "mod",
    Negate(UnaryProvider<Self>) => "negate",
    NumberDispatcher(DispatcherProvider<Self>) => "number_dispatcher",
    Power(PowerProvider<Self>) => "pow",
    Product(AggregateProvider<Self>) => "mul",
    Quotient(BinaryProvider<Self>) => "div",
    Round(UnaryProvider<Self>) => "round",
    Sine(UnaryProvider<Self>) => "sin",
    SquareRoot(UnaryProvider<Self>) => "sqrt",
    StorageValue(StorageValue<Self>) => "storage",
    Sum(AggregateProvider<Self>) => "add",
    Truncate(UnaryProvider<Self>) => "truncate",
    UniformGenerator(RangeProvider<Self>) => "uniform",
    WeightedListValue(DistributionProvider<Self>) => "weighted_list",
}

pub type ResolvableFloat = Resolvable<ContextFloatProvider>;

environment_value!(to_float);

impl NumberProvider for ContextFloatProvider {
    type Output = f32;
    const REGISTRY: &'static str = "minecraft:context_float_provider";

    fn decode(
        value: &Value,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Self::decode_direct(value, codecs)
    }

    fn encode(&self) -> io::Result<Value> {
        self.encode_direct()
    }

    fn constant(value: f32) -> Self {
        Self::ConstantValue(value)
    }

    fn is_default(&self) -> bool {
        matches!(self, Self::ConstantValue(value) if Number::is_default(*value))
    }

    fn providers(registry: &ProviderRegistry) -> &BTreeMap<String, Self> {
        &registry.floats
    }
    fn tags(registry: &ProviderRegistry) -> &BTreeMap<String, Vec<String>> {
        &registry.float_tags
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        self.validate(validation)
    }

    fn checked(value: f32) -> Result<f32, EvaluationError> {
        if value.is_finite() {
            Ok(value)
        } else {
            Err(EvaluationError::NonFinite)
        }
    }

    fn evaluate<R: RandomSource, C: ProviderContext<R>>(
        &self,
        eval: &mut Evaluation<'_, R, C>,
    ) -> Result<f32, EvaluationError> {
        use ContextFloatProvider::*;
        Ok(match self {
            ConstantValue(value) => *value,
            Absolute(value) => value.input.evaluate(eval)?.abs(),
            Average(value) => {
                let (sum, count) = value.inputs.fold(eval, (0.0, 0i32), |(sum, count), next| {
                    (sum + next, count.wrapping_add(1))
                })?;
                sum / count as f32
            }
            Ceiling(value) => (value.input.evaluate(eval)?.ceil() as i32) as f32,
            ConditionalValue(value) => value.select(eval).evaluate(eval)?,
            Cosine(value) => sin_table(value.input.evaluate(eval)?, 16_384.0),
            Difference(value) => value.left.evaluate(eval)? - value.right.evaluate(eval)?,
            EnchantmentLevelProvider(value) => value
                .amount
                .calculate(eval.context.enchantment_level().unwrap_or(0))?,
            EnvironmentAttributeValue(value) => {
                let attribute = value.0.attribute;
                attribute
                    .attribute_type
                    .to_float(&eval.attribute(attribute))
                    .ok_or(EvaluationError::InvalidAttribute(attribute.key))?
            }
            Floor(value) => value.input.evaluate(eval)?.floor(),
            FromInt(value) => value.input.evaluate(eval)? as f32,
            Length(value) => value
                .inputs
                .fold(eval, 0.0, |sum, next| sum + next * next)?
                .sqrt(),
            Maximum(value) => value.inputs.fold(eval, -f32::MAX, java_max)?,
            Minimum(value) => value.inputs.fold(eval, f32::MAX, java_min)?,
            Modulus(value) => {
                let divisor = value.right.evaluate(eval)?;
                if divisor == 0.0 {
                    f32::NAN
                } else {
                    value.left.evaluate(eval)? % divisor
                }
            }
            Negate(value) => -value.input.evaluate(eval)?,
            NumberDispatcher(value) => value.select(eval).evaluate(eval)?,
            Power(value) => {
                let base = value.base.evaluate(eval)?;
                let exponent = value.exponent.evaluate(eval)?;
                if base == 0.0 && exponent == 0.0 {
                    f32::NAN
                } else {
                    java_pow(base, exponent)
                }
            }
            Product(value) => value.inputs.fold(eval, 1.0, |left, right| left * right)?,
            Quotient(value) => value.left.evaluate(eval)? / value.right.evaluate(eval)?,
            Round(value) => ((f64::from(value.input.evaluate(eval)?) + 0.5).floor() as i32) as f32,
            Sine(value) => sin_table(value.input.evaluate(eval)?, 0.0),
            SquareRoot(value) => value.input.evaluate(eval)?.sqrt(),
            StorageValue(value) => match value.access.numeric_tag(eval.context) {
                Some(Tag::Byte(number)) => number as f32,
                Some(Tag::Short(number)) => number as f32,
                Some(Tag::Int(number)) => number as f32,
                Some(Tag::Long(number)) => number as f32,
                Some(Tag::Float(bits)) => f32::from_bits(bits),
                Some(Tag::Double(bits)) => f64::from_bits(bits) as f32,
                _ => value.fallback.evaluate(eval)?,
            },
            Sum(value) => value.inputs.fold(eval, 0.0, |left, right| left + right)?,
            Truncate(value) => value.input.evaluate(eval)?.trunc(),
            UniformGenerator(value) => {
                let min = value.min.evaluate(eval)?;
                let max = value.max.evaluate(eval)?;
                if min >= max {
                    min
                } else {
                    eval.random.next_float() * (max - min) + min
                }
            }
            WeightedListValue(value) => value.select(eval.random).evaluate(eval)?,
        })
    }
}

impl ContextFloatProvider {
    pub fn to_json(&self) -> io::Result<Value> {
        self.encode_direct()
    }

    pub fn get_float<R: RandomSource, C: ProviderContext<R>>(
        &self,
        eval: &mut Evaluation<'_, R, C>,
    ) -> Result<f32, EvaluationError> {
        safe(self.get_float_or_throw(eval))
    }

    pub fn get_float_or_throw<R: RandomSource, C: ProviderContext<R>>(
        &self,
        eval: &mut Evaluation<'_, R, C>,
    ) -> Result<f32, EvaluationError> {
        self.evaluate(eval).and_then(Self::checked)
    }
}

impl ContextFloatProviders {
    pub const COOKING_DEFAULT_SPEED_MULTIPLIER: &str = "minecraft:cooking/speed_default";
    pub const COOKING_NORMAL_SPEED_MULTIPLIER: &str = "minecraft:cooking/normal_speed_multiplier";
    pub const COOKING_FAST_SPEED_MULTIPLIER: &str = "minecraft:cooking/fast_speed_multiplier";
    pub const BREWING_DEFAULT_SPEED_MULTIPLIER: &str = "minecraft:brewing/speed_default";

    pub fn bootstrap() -> BTreeMap<String, ContextFloatProvider> {
        use ContextFloatProvider as F;
        BTreeMap::from([
            (
                Self::COOKING_NORMAL_SPEED_MULTIPLIER.into(),
                F::ConstantValue(1.0),
            ),
            (
                Self::COOKING_FAST_SPEED_MULTIPLIER.into(),
                F::ConstantValue(2.0),
            ),
            (
                Self::BREWING_DEFAULT_SPEED_MULTIPLIER.into(),
                F::ConstantValue(1.0),
            ),
            (
                Self::COOKING_DEFAULT_SPEED_MULTIPLIER.into(),
                F::ConditionalValue(ConditionalProvider {
                    condition: ProviderCondition::fast_cooking(),
                    on_true: Holder::Reference(Self::COOKING_FAST_SPEED_MULTIPLIER.into()),
                    on_false: Holder::Reference(Self::COOKING_NORMAL_SPEED_MULTIPLIER.into()),
                }),
            ),
        ])
    }
}

fn java_min(left: f32, right: f32) -> f32 {
    if left.is_nan() || left < right || (left == right && left.is_sign_negative()) {
        left
    } else {
        right
    }
}

fn java_max(left: f32, right: f32) -> f32 {
    if left.is_nan() || left > right || (left == right && right.is_sign_negative()) {
        left
    } else {
        right
    }
}

fn java_pow(base: f32, exponent: f32) -> f32 {
    if exponent == 0.0 {
        1.0
    } else if exponent.is_nan() || base.is_nan() || (base.abs() == 1.0 && exponent.is_infinite()) {
        f32::NAN
    } else {
        f64::from(base).powf(f64::from(exponent)) as f32
    }
}

const SIN_SCALE: f64 = 10_430.378_350_470_453;
static SIN: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..65_536)
        .map(|index| (f64::from(index) / SIN_SCALE).sin() as f32)
        .collect()
});

fn sin_table(value: f32, offset: f64) -> f32 {
    let index = (f64::from(value) * SIN_SCALE + offset) as i64 & 65_535;
    SIN[index as usize]
}

#[derive(Clone, Debug)]
pub struct EnchantmentLevelProvider {
    pub amount: LevelBasedValue,
}

impl EnchantmentLevelProvider {
    pub const REFERENCED_CONTEXT_PARAM: &str = "enchantment_level";
}

impl ProviderFields for EnchantmentLevelProvider {
    fn decode(
        fields: &Fields,
        _codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Ok(Self {
            amount: LevelBasedValue::from_json(field(fields, "amount")?)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        Ok(Fields::from_iter([(
            "amount".into(),
            self.amount.to_json()?,
        )]))
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        validation.require(Some(Self::REFERENCED_CONTEXT_PARAM))
    }
}

#[derive(Clone, Debug)]
pub enum LevelBasedValue {
    Constant(f32),
    Clamped {
        value: Box<Self>,
        min: f32,
        max: f32,
    },
    Exponent {
        base: Box<Self>,
        power: Box<Self>,
    },
    Fraction {
        numerator: Box<Self>,
        denominator: Box<Self>,
    },
    LevelsSquared(f32),
    Linear {
        base: f32,
        per_level_above_first: f32,
    },
    Lookup {
        values: Vec<f32>,
        fallback: Box<Self>,
    },
}

impl LevelBasedValue {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        if value.is_number() {
            return float(value).map(Self::Constant);
        }
        let fields = fields(value)?;
        let float_field = |name| float(field(fields, name)?);
        let child = |name| Self::from_json(field(fields, name)?).map(Box::new);
        Ok(match id(field(fields, "type")?)?.as_str() {
            "minecraft:clamped" => {
                let min = float_field("min")?;
                let max = float_field("max")?;
                if max <= min {
                    return Err(invalid("maximum must exceed minimum"));
                }
                Self::Clamped {
                    value: child("value")?,
                    min,
                    max,
                }
            }
            "minecraft:exponent" => Self::Exponent {
                base: child("base")?,
                power: child("power")?,
            },
            "minecraft:fraction" => Self::Fraction {
                numerator: child("numerator")?,
                denominator: child("denominator")?,
            },
            "minecraft:levels_squared" => Self::LevelsSquared(float_field("added")?),
            "minecraft:linear" => Self::Linear {
                base: float_field("base")?,
                per_level_above_first: float_field("per_level_above_first")?,
            },
            "minecraft:lookup" => Self::Lookup {
                values: array(field(fields, "values")?)?
                    .iter()
                    .map(float)
                    .collect::<io::Result<_>>()?,
                fallback: child("fallback")?,
            },
            kind => {
                return Err(invalid(format!(
                    "unknown enchantment level based value {kind}"
                )));
            }
        })
    }

    pub fn to_json(&self) -> io::Result<Value> {
        Ok(match self {
            Self::Constant(value) => return float_json(*value),
            Self::Clamped { value, min, max } => {
                if max <= min {
                    return Err(invalid("maximum must exceed minimum"));
                }
                typed(
                    "minecraft:clamped",
                    [
                        ("value".into(), value.to_json()?),
                        ("min".into(), float_json(*min)?),
                        ("max".into(), float_json(*max)?),
                    ],
                )
            }
            Self::Exponent { base, power } => typed(
                "minecraft:exponent",
                [
                    ("base".into(), base.to_json()?),
                    ("power".into(), power.to_json()?),
                ],
            ),
            Self::Fraction {
                numerator,
                denominator,
            } => typed(
                "minecraft:fraction",
                [
                    ("numerator".into(), numerator.to_json()?),
                    ("denominator".into(), denominator.to_json()?),
                ],
            ),
            Self::LevelsSquared(added) => typed(
                "minecraft:levels_squared",
                [("added".into(), float_json(*added)?)],
            ),
            Self::Linear {
                base,
                per_level_above_first,
            } => typed(
                "minecraft:linear",
                [
                    ("base".into(), float_json(*base)?),
                    (
                        "per_level_above_first".into(),
                        float_json(*per_level_above_first)?,
                    ),
                ],
            ),
            Self::Lookup { values, fallback } => typed(
                "minecraft:lookup",
                [
                    (
                        "values".into(),
                        Value::Array(
                            values
                                .iter()
                                .copied()
                                .map(float_json)
                                .collect::<io::Result<_>>()?,
                        ),
                    ),
                    ("fallback".into(), fallback.to_json()?),
                ],
            ),
        })
    }

    pub fn calculate(&self, level: i32) -> Result<f32, EvaluationError> {
        Ok(match self {
            Self::Constant(value) => *value,
            Self::Clamped { value, min, max } => {
                let value = value.calculate(level)?;
                if value < *min {
                    *min
                } else {
                    java_min(value, *max)
                }
            }
            Self::Exponent { base, power } => {
                java_pow(base.calculate(level)?, power.calculate(level)?)
            }
            Self::Fraction {
                numerator,
                denominator,
            } => {
                let denominator = denominator.calculate(level)?;
                if denominator == 0.0 {
                    0.0
                } else {
                    numerator.calculate(level)? / denominator
                }
            }
            Self::LevelsSquared(added) => level.wrapping_mul(level) as f32 + added,
            Self::Linear {
                base,
                per_level_above_first,
            } => base + per_level_above_first * level.wrapping_sub(1) as f32,
            Self::Lookup { values, fallback } => {
                let index = usize::try_from(level)
                    .ok()
                    .and_then(|level| level.checked_sub(1))
                    .ok_or(EvaluationError::InvalidEnchantmentLevel(level))?;
                match values.get(index) {
                    Some(value) => *value,
                    None => fallback.calculate(level)?,
                }
            }
        })
    }
}
