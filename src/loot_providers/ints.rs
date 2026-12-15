//! Integer providers, including their registry IDs and built-in definitions.

use std::{collections::BTreeMap, io};

use serde_json::{Value, json};

use crate::{
    components::{ComponentValueCodec, NbtValues},
    nbt::Tag,
    random::RandomSource,
};

use super::{
    codec::{Fields, field, string},
    context::{Evaluation, EvaluationError, ProviderContext, ProviderRegistry},
    floats::ContextFloatProvider,
    number::{
        AggregateProvider, BinaryProvider, Case, ConditionalProvider, DecodeContext,
        DispatcherProvider, DistributionProvider, EnvironmentAttributeProvider, Holder, HolderSet,
        Number, NumberProvider, PowerProvider, ProviderCondition, ProviderFields, RangeProvider,
        Resolvable, StorageValue, UnaryProvider, encode_fallback, environment_value, fallback,
        provider_codec, safe,
    },
    score::{ScoreboardNameProvider, ScoreboardNameProviders},
    validation::Validation,
};

provider_codec! {
    ContextIntProvider, ContextIntProviderTypes, ContextIntProviders, i32, "minecraft:context_int_provider";
    Absolute(UnaryProvider<Self>) => "abs",
    Average(AggregateProvider<Self>) => "avg",
    BinomialDistributionGenerator(BinomialDistributionGenerator) => "binomial",
    ConditionalValue(ConditionalProvider<Self>) => "conditional",
    Difference(BinaryProvider<Self>) => "sub",
    EnvironmentAttributeValue(EnvironmentAttributeValue) => "environment_attribute",
    FromFloat(UnaryProvider<ContextFloatProvider>) => "from_float",
    Maximum(AggregateProvider<Self>) => "max",
    Minimum(AggregateProvider<Self>) => "min",
    FloorModulus(BinaryProvider<Self>) => "floor_mod",
    FloorQuotient(BinaryProvider<Self>) => "floor_div",
    Modulus(BinaryProvider<Self>) => "mod",
    Quotient(BinaryProvider<Self>) => "div",
    Negate(UnaryProvider<Self>) => "negate",
    NumberDispatcher(DispatcherProvider<Self>) => "number_dispatcher",
    Power(PowerProvider<Self>) => "pow",
    Product(AggregateProvider<Self>) => "mul",
    ScoreboardValue(ScoreboardValue) => "score",
    StorageValue(StorageValue<Self>) => "storage",
    Sum(AggregateProvider<Self>) => "add",
    UniformGenerator(RangeProvider<Self>) => "uniform",
    WeightedListValue(DistributionProvider<Self>) => "weighted_list",
}

pub type ResolvableInt = Resolvable<ContextIntProvider>;

environment_value!(to_int);

impl NumberProvider for ContextIntProvider {
    type Output = i32;
    const REGISTRY: &'static str = "minecraft:context_int_provider";

    fn decode(
        value: &Value,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Self::decode_direct(value, codecs)
    }

    fn encode(&self) -> io::Result<Value> {
        self.encode_direct()
    }

    fn constant(value: i32) -> Self {
        Self::ConstantValue(value)
    }

    fn is_default(&self) -> bool {
        matches!(self, Self::ConstantValue(value) if Number::is_default(*value))
    }

    fn providers(registry: &ProviderRegistry) -> &BTreeMap<String, Self> {
        &registry.ints
    }
    fn tags(registry: &ProviderRegistry) -> &BTreeMap<String, Vec<String>> {
        &registry.int_tags
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        self.validate(validation)
    }

    fn checked(value: i32) -> Result<i32, EvaluationError> {
        Ok(value)
    }

    fn evaluate<R: RandomSource, C: ProviderContext<R>>(
        &self,
        eval: &mut Evaluation<'_, R, C>,
    ) -> Result<i32, EvaluationError> {
        use ContextIntProvider::*;
        use EvaluationError::{DivisionByZero, InvalidPower, InvalidRandomBound, Overflow};
        Ok(match self {
            ConstantValue(value) => *value,
            Absolute(value) => value.input.evaluate(eval)?.checked_abs().ok_or(Overflow)?,
            Average(value) => {
                let (sum, count) =
                    value
                        .inputs
                        .fold(eval, (0i64, 0i64), |(sum, count), next| {
                            (sum.wrapping_add(i64::from(next)), count + 1)
                        })?;
                if count == 0 {
                    return Err(DivisionByZero);
                }
                long_to_int(sum / count)?
            }
            BinomialDistributionGenerator(value) => {
                let trials = value.n.evaluate(eval)?;
                let probability = value
                    .p
                    .evaluate(eval)
                    .and_then(ContextFloatProvider::checked)?;
                (0..trials)
                    .filter(|_| eval.random.next_float() < probability)
                    .count() as i32
            }
            ConditionalValue(value) => value.select(eval).evaluate(eval)?,
            Difference(value) => value
                .left
                .evaluate(eval)?
                .checked_sub(value.right.evaluate(eval)?)
                .ok_or(Overflow)?,
            EnvironmentAttributeValue(value) => {
                let attribute = value.0.attribute;
                attribute
                    .attribute_type
                    .to_int(&eval.attribute(attribute))
                    .ok_or(EvaluationError::InvalidAttribute(attribute.key))?
            }
            FromFloat(value) => {
                let input = value
                    .input
                    .evaluate(eval)
                    .and_then(ContextFloatProvider::checked)?;
                long_to_int(input as i64)?
            }
            Maximum(value) => value.inputs.fold(eval, i32::MIN, i32::max)?,
            Minimum(value) => value.inputs.fold(eval, i32::MAX, i32::min)?,
            FloorModulus(value) => {
                let left = value.left.evaluate(eval)?;
                let right = divisor(value.right.evaluate(eval)?)?;
                let remainder = left.wrapping_rem(right);
                if remainder != 0 && (remainder ^ right) < 0 {
                    remainder + right
                } else {
                    remainder
                }
            }
            FloorQuotient(value) => {
                let left = value.left.evaluate(eval)?;
                let right = divisor(value.right.evaluate(eval)?)?;
                let quotient = left.checked_div(right).ok_or(Overflow)?;
                if (left ^ right) < 0 && left % right != 0 {
                    quotient - 1
                } else {
                    quotient
                }
            }
            Modulus(value) => value
                .left
                .evaluate(eval)?
                .wrapping_rem(divisor(value.right.evaluate(eval)?)?),
            Quotient(value) => value
                .left
                .evaluate(eval)?
                .wrapping_div(divisor(value.right.evaluate(eval)?)?),
            Negate(value) => value.input.evaluate(eval)?.checked_neg().ok_or(Overflow)?,
            NumberDispatcher(value) => value.select(eval).evaluate(eval)?,
            Power(value) => {
                let base = value.base.evaluate(eval)?;
                let exponent = value.exponent.evaluate(eval)?;
                if exponent < 0 || (base == 0 && exponent == 0) {
                    return Err(InvalidPower);
                }
                base.checked_pow(exponent as u32).ok_or(Overflow)?
            }
            Product(value) => long_to_int(value.inputs.fold(eval, 1i64, |total, next| {
                total.wrapping_mul(i64::from(next))
            })?)?,
            ScoreboardValue(value) => match value
                .target
                .get(eval.context)
                .and_then(|holder| eval.context.score(holder, &value.score))
            {
                Some(score) => score,
                None => value.fallback.evaluate(eval)?,
            },
            StorageValue(value) => match value.access.numeric_tag(eval.context) {
                Some(Tag::Byte(number)) => i32::from(number),
                Some(Tag::Short(number)) => i32::from(number),
                Some(Tag::Int(number)) => number,
                Some(Tag::Long(number)) => number as i32,
                Some(Tag::Float(bits)) => f32::from_bits(bits) as i32,
                Some(Tag::Double(bits)) => f64::from_bits(bits) as i32,
                _ => value.fallback.evaluate(eval)?,
            },
            Sum(value) => long_to_int(value.inputs.fold(eval, 0i64, |total, next| {
                total.wrapping_add(i64::from(next))
            })?)?,
            UniformGenerator(value) => {
                let min = value.min.evaluate(eval)?;
                let max = value.max.evaluate(eval)?;
                if min >= max {
                    min
                } else {
                    let bound = max.wrapping_sub(min).wrapping_add(1);
                    if bound <= 0 {
                        return Err(InvalidRandomBound(bound));
                    }
                    eval.random.next_bounded(bound).wrapping_add(min)
                }
            }
            WeightedListValue(value) => value.select(eval.random).evaluate(eval)?,
        })
    }
}

fn long_to_int(value: i64) -> Result<i32, EvaluationError> {
    i32::try_from(value).map_err(|_| EvaluationError::Overflow)
}

fn divisor(value: i32) -> Result<i32, EvaluationError> {
    if value == 0 {
        Err(EvaluationError::DivisionByZero)
    } else {
        Ok(value)
    }
}

impl ContextIntProvider {
    pub fn to_json(&self) -> io::Result<Value> {
        self.encode_direct()
    }

    pub fn get_int<R: RandomSource, C: ProviderContext<R>>(
        &self,
        eval: &mut Evaluation<'_, R, C>,
    ) -> Result<i32, EvaluationError> {
        safe(self.evaluate(eval))
    }
}

#[derive(Clone, Debug)]
pub struct BinomialDistributionGenerator {
    pub n: Holder<ContextIntProvider>,
    pub p: Holder<ContextFloatProvider>,
}

impl ProviderFields for BinomialDistributionGenerator {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Ok(Self {
            n: Holder::from_json_with(field(fields, "n")?, codecs)?,
            p: Holder::from_json_with(field(fields, "p")?, codecs)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        Ok(Fields::from_iter([
            ("n".into(), self.n.to_json()?),
            ("p".into(), self.p.to_json()?),
        ]))
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        self.n.validate(validation)?;
        self.p.validate(validation)
    }
}

#[derive(Clone, Debug)]
pub struct ScoreboardValue {
    pub target: ScoreboardNameProvider,
    pub score: String,
    pub fallback: Holder<ContextIntProvider>,
}

impl ProviderFields for ScoreboardValue {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Ok(Self {
            target: ScoreboardNameProviders::from_json(field(fields, "target")?)?,
            score: string(field(fields, "score")?)?.to_owned(),
            fallback: fallback(fields, "fallback", codecs)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        let mut fields = Fields::from_iter([
            ("target".into(), self.target.to_json()),
            ("score".into(), json!(self.score)),
        ]);
        encode_fallback(&mut fields, "fallback", &self.fallback)?;
        Ok(fields)
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        validation.require(self.target.referenced_context_param())?;
        self.fallback.validate(validation)
    }
}

impl ContextIntProviders {
    pub const COOKING_NORMAL_BURN_TIME_REDUCTION_FACTOR: &str =
        "minecraft:cooking/normal_burn_time_reduction_factor";
    pub const COOKING_FAST_BURN_TIME_REDUCTION_FACTOR: &str =
        "minecraft:cooking/fast_burn_time_reduction_factor";
    pub const BREWING_DEFAULT_USES: &str = "minecraft:brewing/uses_default";

    pub fn bootstrap() -> BTreeMap<String, ContextIntProvider> {
        use ContextIntProvider as I;
        let mut providers = BTreeMap::from([
            (
                Self::COOKING_NORMAL_BURN_TIME_REDUCTION_FACTOR.into(),
                I::ConstantValue(1),
            ),
            (
                Self::COOKING_FAST_BURN_TIME_REDUCTION_FACTOR.into(),
                I::ConstantValue(2),
            ),
            (Self::BREWING_DEFAULT_USES.into(), I::ConstantValue(20)),
            (
                "minecraft:compostable/always_add_one".into(),
                I::ConstantValue(1),
            ),
        ]);
        let divisor = Holder::direct(I::ConditionalValue(ConditionalProvider {
            condition: ProviderCondition::fast_cooking(),
            on_true: Holder::Reference(Self::COOKING_FAST_BURN_TIME_REDUCTION_FACTOR.into()),
            on_false: Holder::Reference(Self::COOKING_NORMAL_BURN_TIME_REDUCTION_FACTOR.into()),
        }));
        for (key, time) in [
            ("bamboo", 50),
            ("wool_slabs", 50),
            ("wool_carpets", 67),
            ("dry_plants", 100),
            ("wood_items_extra_small", 100),
            ("wool", 100),
            ("wood_slabs", 150),
            ("wood_items_large", 200),
            ("roots", 300),
            ("wood_blocks", 300),
            ("wood_items_small", 300),
            ("hanging_signs", 800),
            ("boats", 1200),
            ("coal", 1600),
            ("blaze_rod", 2400),
            ("dried_kelp_block", 4001),
            ("coal_block", 16000),
            ("lava_bucket", 20000),
        ] {
            providers.insert(
                format!("minecraft:cooking/time_{key}"),
                I::Quotient(BinaryProvider {
                    left: Holder::constant(time),
                    right: divisor.clone(),
                }),
            );
        }
        let empty_composter = ProviderCondition::from_json(&json!({
            "type":"minecraft:match_block", "blocks":"minecraft:composter", "state":{"level":"0"}
        }), &NbtValues).expect("built-in composting predicate");
        for (key, chance) in [
            ("low", 30),
            ("low_medium", 50),
            ("medium", 65),
            ("medium_high", 85),
        ] {
            let distribution = DistributionProvider::new(vec![
                (Holder::constant(1), chance),
                (Holder::constant(0), 100 - chance),
            ])
            .expect("built-in composting weights");
            providers.insert(
                format!("minecraft:compostable/{key}"),
                I::NumberDispatcher(DispatcherProvider {
                    cases: vec![Case {
                        condition: empty_composter.clone(),
                        value: Holder::constant(1),
                    }],
                    default: Holder::direct(I::WeightedListValue(distribution)),
                }),
            );
        }
        providers
    }
}
