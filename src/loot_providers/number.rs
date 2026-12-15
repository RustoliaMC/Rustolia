//! Shared holder codecs, provider operands, and resolution.

use std::{
    collections::BTreeMap,
    io::{self, Read},
};

use serde_json::{Value, json};

use crate::{
    components::ComponentValueCodec,
    environment_attributes::{EnvironmentAttribute, EnvironmentAttributes},
    nbt::Tag,
    protocol::{put_string, read_string},
    random::RandomSource,
    triggers::loot::{LootCondition, LootContext, LootRuntime},
};

use super::{
    codec::{self, Fields, array, field, id, identifier, invalid, optional, string},
    context::{Evaluation, EvaluationError, ProviderContext, ProviderRegistry},
    path::NbtPath,
    validation::Validation,
};

/// Registry-aware decoding for nested provider holders, attributes and predicates.
pub struct DecodeContext<'a, C> {
    pub components: &'a C,
    pub attribute: fn(&str) -> Option<&'static EnvironmentAttribute>,
    pub condition: fn(&Value, &C) -> io::Result<LootCondition>,
}

impl<'a, C: ComponentValueCodec> DecodeContext<'a, C> {
    pub fn new(components: &'a C) -> Self {
        Self {
            components,
            attribute: EnvironmentAttributes::get,
            condition: LootCondition::from_json,
        }
    }
}

pub trait Number: Copy + Default {
    fn from_json(value: &Value) -> io::Result<Self>;
    fn to_json(self) -> io::Result<Value>;
    fn read(input: &mut &[u8]) -> io::Result<Self>;
    fn write(self, output: &mut Vec<u8>);
    fn is_default(self) -> bool;
}

impl Number for i32 {
    fn from_json(value: &Value) -> io::Result<Self> {
        codec::int(value)
    }
    fn to_json(self) -> io::Result<Value> {
        Ok(json!(self))
    }
    fn read(input: &mut &[u8]) -> io::Result<Self> {
        let mut bytes = [0; 4];
        input.read_exact(&mut bytes)?;
        Ok(i32::from_be_bytes(bytes))
    }
    fn write(self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.to_be_bytes());
    }
    fn is_default(self) -> bool {
        self == 0
    }
}

impl Number for f32 {
    fn from_json(value: &Value) -> io::Result<Self> {
        codec::float(value)
    }
    fn to_json(self) -> io::Result<Value> {
        codec::float_json(self)
    }
    fn read(input: &mut &[u8]) -> io::Result<Self> {
        Ok(f32::from_bits(i32::read(input)? as u32))
    }
    fn write(self, output: &mut Vec<u8>) {
        (self.to_bits() as i32).write(output);
    }
    fn is_default(self) -> bool {
        self.to_bits() == 0
    }
}

pub trait NumberProvider: Clone + Sized {
    type Output: Number;
    const REGISTRY: &'static str;
    fn decode(
        value: &Value,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self>;
    fn encode(&self) -> io::Result<Value>;
    fn constant(value: Self::Output) -> Self;
    fn is_default(&self) -> bool;
    fn providers(registry: &ProviderRegistry) -> &BTreeMap<String, Self>;
    fn tags(registry: &ProviderRegistry) -> &BTreeMap<String, Vec<String>>;
    fn evaluate<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
    ) -> Result<Self::Output, EvaluationError>;
    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()>;
    fn checked(value: Self::Output) -> Result<Self::Output, EvaluationError>;
}

#[derive(Clone, Debug)]
pub enum Holder<P> {
    Direct(Box<P>),
    Reference(String),
}

impl<P: NumberProvider> Holder<P> {
    pub fn direct(provider: P) -> Self {
        Self::Direct(Box::new(provider))
    }

    pub fn constant(value: P::Output) -> Self {
        Self::direct(P::constant(value))
    }

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::from_json_with(value, &DecodeContext::new(codecs))
    }

    pub fn from_json_with(
        value: &Value,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        if value.is_string() {
            let id = id(value)?;
            codecs.components.validate_holder(P::REGISTRY, &id, false)?;
            Ok(Self::Reference(id))
        } else {
            P::decode(value, codecs).map(Self::direct)
        }
    }

    pub fn to_json(&self) -> io::Result<Value> {
        match self {
            Self::Direct(provider) => provider.encode(),
            Self::Reference(key) => Ok(json!(key)),
        }
    }

    pub fn evaluate<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
    ) -> Result<P::Output, EvaluationError> {
        match self {
            Self::Direct(provider) => provider.evaluate(evaluation),
            Self::Reference(key) => evaluate_reference::<P, _, _>(key, evaluation),
        }
    }

    pub fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        match self {
            Self::Direct(provider) => provider.validate(validation),
            Self::Reference(key) => validate_reference::<P>(key, validation),
        }
    }

    pub fn get<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
    ) -> Result<P::Output, EvaluationError> {
        safe(self.evaluate(evaluation).and_then(P::checked))
    }

    fn is_default(&self) -> bool {
        matches!(self, Self::Direct(provider) if provider.is_default())
    }
}

fn evaluate_reference<P: NumberProvider, R: RandomSource, C: ProviderContext<R>>(
    key: &str,
    evaluation: &mut Evaluation<'_, R, C>,
) -> Result<P::Output, EvaluationError> {
    let provider = P::providers(evaluation.registry)
        .get(key)
        .ok_or_else(|| missing::<P>(key))?;
    evaluation.with_reference(P::REGISTRY, key, |evaluation| provider.evaluate(evaluation))
}

fn validate_reference<P: NumberProvider>(
    id: &str,
    validation: &mut Validation<'_>,
) -> io::Result<()> {
    let provider = P::providers(validation.registry)
        .get(id)
        .ok_or_else(|| invalid(missing::<P>(id)))?;
    validation.reference(P::REGISTRY, id, |validation| provider.validate(validation))
}

fn missing<P: NumberProvider>(id: &str) -> EvaluationError {
    EvaluationError::MissingReference {
        registry: P::REGISTRY,
        id: id.to_owned(),
    }
}

pub(super) fn safe<T: Default>(result: Result<T, EvaluationError>) -> Result<T, EvaluationError> {
    match result {
        Err(error) if error.arithmetic() => Ok(T::default()),
        result => result,
    }
}

#[derive(Clone, Debug)]
pub enum HolderSet<P> {
    Direct(Vec<Holder<P>>),
    Tag(String),
}

impl<P: NumberProvider> HolderSet<P> {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::from_json_with(value, &DecodeContext::new(codecs))
    }

    pub fn from_json_with(
        value: &Value,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        if let Some(tag) = value.as_str().and_then(|name| name.strip_prefix('#')) {
            let id = identifier(tag)?;
            codecs.components.validate_holder(P::REGISTRY, &id, true)?;
            return Ok(Self::Tag(id));
        }
        let values = value
            .as_array()
            .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
        values
            .iter()
            .map(|value| Holder::from_json_with(value, codecs))
            .collect::<io::Result<_>>()
            .map(Self::Direct)
    }

    pub fn to_json(&self) -> io::Result<Value> {
        match self {
            Self::Tag(id) => Ok(json!(format!("#{id}"))),
            Self::Direct(values) => match values.as_slice() {
                [one] => one.to_json(),
                many => many
                    .iter()
                    .map(Holder::to_json)
                    .collect::<io::Result<Vec<_>>>()
                    .map(Value::Array),
            },
        }
    }

    fn validate_nonempty(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        let count = match self {
            Self::Direct(values) => {
                for value in values {
                    value.validate(validation)?;
                }
                values.len()
            }
            Self::Tag(tag) => {
                let key = format!("#{tag}");
                let members = P::tags(validation.registry)
                    .get(tag)
                    .ok_or_else(|| invalid(missing::<P>(&key)))?;
                validation.reference(P::REGISTRY, &key, |validation| {
                    for id in members {
                        validate_reference::<P>(id, validation)?;
                    }
                    Ok(())
                })?;
                members.len()
            }
        };
        if count == 0 {
            return Err(invalid(
                "aggregate inputs must contain at least one provider",
            ));
        }
        Ok(())
    }

    pub(super) fn fold<T, R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
        initial: T,
        mut combine: impl FnMut(T, P::Output) -> T,
    ) -> Result<T, EvaluationError> {
        match self {
            Self::Direct(values) => values.iter().try_fold(initial, |total, value| {
                Ok(combine(total, value.evaluate(evaluation)?))
            }),
            Self::Tag(tag) => {
                let members = P::tags(evaluation.registry)
                    .get(tag)
                    .ok_or_else(|| missing::<P>(&format!("#{tag}")))?;
                evaluation.with_reference(P::REGISTRY, &format!("#{tag}"), |evaluation| {
                    members.iter().try_fold(initial, |total, key| {
                        Ok(combine(
                            total,
                            evaluate_reference::<P, _, _>(key, evaluation)?,
                        ))
                    })
                })
            }
        }
    }
}

/// Components store just a literal or a key, with the caller's default for a missing key.
#[derive(Clone, Debug)]
pub enum Resolvable<P: NumberProvider> {
    Constant(P::Output),
    Reference(String),
}

impl<P: NumberProvider> Resolvable<P> {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        if value.is_string() {
            id(value).map(Self::Reference)
        } else {
            P::Output::from_json(value).map(Self::Constant)
        }
    }

    pub fn to_json(&self) -> io::Result<Value> {
        match self {
            Self::Constant(value) => value.to_json(),
            Self::Reference(key) => Ok(json!(key)),
        }
    }

    pub fn read(input: &mut &[u8]) -> io::Result<Self> {
        let mut flag = [0];
        input.read_exact(&mut flag)?;
        if flag[0] != 0 {
            P::Output::read(input).map(Self::Constant)
        } else {
            identifier(read_string(input, 32_767)?).map(Self::Reference)
        }
    }

    pub fn write(&self, output: &mut Vec<u8>) {
        match self {
            Self::Constant(value) => {
                output.push(1);
                value.write(output);
            }
            Self::Reference(key) => {
                output.push(0);
                put_string(output, key);
            }
        }
    }

    pub fn get<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
        default: P::Output,
    ) -> Result<P::Output, EvaluationError> {
        match self {
            Self::Constant(value) => Ok(*value),
            Self::Reference(key) if self.get_provider(evaluation.registry).is_some() => {
                safe(evaluate_reference::<P, _, _>(key, evaluation).and_then(P::checked))
            }
            Self::Reference(_) => Ok(default),
        }
    }

    pub fn get_provider<'a>(&self, registry: &'a ProviderRegistry) -> Option<&'a P> {
        match self {
            Self::Reference(key) => P::providers(registry).get(key),
            Self::Constant(_) => None,
        }
    }

    pub fn get_from_item<T, R: RandomSource, C: ProviderContext<R>>(
        component: Option<&T>,
        getter: impl FnOnce(&T) -> &Self,
        evaluation: &mut Evaluation<'_, R, C>,
        default: P::Output,
    ) -> Result<P::Output, EvaluationError> {
        component.map_or(Ok(default), |value| getter(value).get(evaluation, default))
    }
}

/// Retain the predicate JSON for the surrounding loot codec and its typed view
/// for the existing advancement predicate runtime.
#[derive(Clone, Debug)]
pub struct ProviderCondition {
    source: Value,
    condition: LootCondition,
}

impl ProviderCondition {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::from_json_with(value, &DecodeContext::new(codecs))
    }

    pub fn from_json_with(
        value: &Value,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        let condition = (codecs.condition)(value, codecs.components)?;
        let source = match &condition {
            LootCondition::Reference(id) => json!(id),
            _ => value.clone(),
        };
        Ok(Self { source, condition })
    }

    pub fn to_json(&self) -> &Value {
        &self.source
    }

    pub fn condition(&self) -> &LootCondition {
        &self.condition
    }

    pub fn matches(&self, context: &LootContext<'_>, runtime: &dyn LootRuntime) -> bool {
        self.condition.matches(context, runtime)
    }

    pub(super) fn test<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
    ) -> bool {
        evaluation.context.test_condition(self, evaluation)
    }

    pub(super) fn fast_cooking() -> Self {
        let key = "minecraft:block/fast_cooking";
        Self {
            source: json!(key),
            condition: LootCondition::Reference(key.into()),
        }
    }
}

pub(super) trait ProviderFields: Sized {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self>;
    fn encode(&self) -> io::Result<Fields>;
    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()>;
}

macro_rules! operands {
    ($name:ident { $($field:ident),+ }) => {
        #[derive(Clone, Debug)]
        pub struct $name<P> {
            $(pub $field: Holder<P>,)+
        }

        impl<P: NumberProvider> ProviderFields for $name<P> {
            fn decode(fields: &Fields, codecs: &DecodeContext<'_, impl ComponentValueCodec>) -> io::Result<Self> {
                Ok(Self { $($field: Holder::from_json_with(field(fields, stringify!($field))?, codecs)?,)+ })
            }
            fn encode(&self) -> io::Result<Fields> {
                Ok(Fields::from_iter([ $((stringify!($field).into(), self.$field.to_json()?),)+ ]))
            }
            fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
                $(self.$field.validate(validation)?;)+
                Ok(())
            }
        }
    };
}

operands!(UnaryProvider { input });
operands!(BinaryProvider { left, right });
operands!(PowerProvider { base, exponent });
operands!(RangeProvider { min, max });

#[derive(Clone, Debug)]
pub struct AggregateProvider<P> {
    pub inputs: HolderSet<P>,
}

impl<P: NumberProvider> ProviderFields for AggregateProvider<P> {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Ok(Self {
            inputs: HolderSet::from_json_with(field(fields, "inputs")?, codecs)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        Ok(Fields::from_iter([(
            "inputs".into(),
            self.inputs.to_json()?,
        )]))
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        self.inputs.validate_nonempty(validation)
    }
}

pub(super) fn fallback<P: NumberProvider>(
    fields: &Fields,
    key: &str,
    codecs: &DecodeContext<'_, impl ComponentValueCodec>,
) -> io::Result<Holder<P>> {
    optional(fields, key).map_or_else(
        || Ok(Holder::constant(P::Output::default())),
        |value| Holder::from_json_with(value, codecs),
    )
}

pub(super) fn encode_fallback<P: NumberProvider>(
    fields: &mut Fields,
    key: &str,
    value: &Holder<P>,
) -> io::Result<()> {
    if !value.is_default() {
        fields.insert(key.into(), value.to_json()?);
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct ConditionalProvider<P> {
    pub condition: ProviderCondition,
    pub on_true: Holder<P>,
    pub on_false: Holder<P>,
}

impl<P: NumberProvider> ConditionalProvider<P> {
    pub(super) fn select<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
    ) -> &Holder<P> {
        if self.condition.test(evaluation) {
            &self.on_true
        } else {
            &self.on_false
        }
    }
}

impl<P: NumberProvider> ProviderFields for ConditionalProvider<P> {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Ok(Self {
            condition: ProviderCondition::from_json_with(field(fields, "condition")?, codecs)?,
            on_true: Holder::from_json_with(field(fields, "on_true")?, codecs)?,
            on_false: fallback(fields, "on_false", codecs)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        let mut fields = Fields::from_iter([
            ("condition".into(), self.condition.to_json().clone()),
            ("on_true".into(), self.on_true.to_json()?),
        ]);
        encode_fallback(&mut fields, "on_false", &self.on_false)?;
        Ok(fields)
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        (validation.validate_condition)(&self.condition, validation.allowed_parameters)?;
        self.on_true.validate(validation)?;
        self.on_false.validate(validation)
    }
}

#[derive(Clone, Debug)]
pub struct Case<P> {
    pub condition: ProviderCondition,
    pub value: Holder<P>,
}

#[derive(Clone, Debug)]
pub struct DispatcherProvider<P> {
    pub cases: Vec<Case<P>>,
    pub default: Holder<P>,
}

impl<P: NumberProvider> DispatcherProvider<P> {
    pub(super) fn select<R: RandomSource, C: ProviderContext<R>>(
        &self,
        evaluation: &mut Evaluation<'_, R, C>,
    ) -> &Holder<P> {
        self.cases
            .iter()
            .find(|case| case.condition.test(evaluation))
            .map_or(&self.default, |case| &case.value)
    }
}

impl<P: NumberProvider> ProviderFields for DispatcherProvider<P> {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        let cases = array(field(fields, "cases")?)?
            .iter()
            .map(|value| {
                let fields = codec::fields(value)?;
                Ok(Case {
                    condition: ProviderCondition::from_json_with(
                        field(fields, "condition")?,
                        codecs,
                    )?,
                    value: Holder::from_json_with(field(fields, "value")?, codecs)?,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            cases,
            default: fallback(fields, "default", codecs)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        let cases = self
            .cases
            .iter()
            .map(|case| {
                Ok(json!({"condition":case.condition.to_json(), "value":case.value.to_json()?}))
            })
            .collect::<io::Result<_>>()?;
        let mut fields = Fields::from_iter([("cases".into(), Value::Array(cases))]);
        encode_fallback(&mut fields, "default", &self.default)?;
        Ok(fields)
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        for case in &self.cases {
            (validation.validate_condition)(&case.condition, validation.allowed_parameters)?;
            case.value.validate(validation)?;
        }
        self.default.validate(validation)
    }
}

#[derive(Clone, Debug)]
pub struct DistributionProvider<P> {
    entries: Vec<(Holder<P>, i32)>,
    total: i32,
}

impl<P: NumberProvider> DistributionProvider<P> {
    pub fn new(entries: Vec<(Holder<P>, i32)>) -> io::Result<Self> {
        let total = entries.iter().try_fold(0i32, |total, (_, weight)| {
            if *weight < 0 {
                return Err(invalid("negative weight"));
            }
            total
                .checked_add(*weight)
                .ok_or_else(|| invalid("total weight exceeds i32"))
        })?;
        if total == 0 {
            return Err(invalid("weighted list requires positive total weight"));
        }
        Ok(Self { entries, total })
    }

    pub fn entries(&self) -> &[(Holder<P>, i32)] {
        &self.entries
    }

    pub(super) fn select(&self, random: &mut impl RandomSource) -> &Holder<P> {
        let mut selection = random.next_bounded(self.total);
        for (value, weight) in &self.entries {
            selection -= weight;
            if selection < 0 {
                return value;
            }
        }
        unreachable!("selection exceeded total weight")
    }
}

impl<P: NumberProvider> ProviderFields for DistributionProvider<P> {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Self::new(
            array(field(fields, "distribution")?)?
                .iter()
                .map(|entry| {
                    let entry = codec::fields(entry)?;
                    Ok((
                        Holder::from_json_with(field(entry, "data")?, codecs)?,
                        codec::int(field(entry, "weight")?)?,
                    ))
                })
                .collect::<io::Result<_>>()?,
        )
    }

    fn encode(&self) -> io::Result<Fields> {
        let entries = self
            .entries
            .iter()
            .map(|(value, weight)| Ok(json!({"data": value.to_json()?, "weight": weight})))
            .collect::<io::Result<_>>()?;
        Ok(Fields::from_iter([(
            "distribution".into(),
            Value::Array(entries),
        )]))
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        for (value, _) in &self.entries {
            value.validate(validation)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EnvironmentAttributeProvider {
    pub attribute: &'static EnvironmentAttribute,
}

impl EnvironmentAttributeProvider {
    pub fn referenced_context_param(&self) -> Option<&'static str> {
        self.attribute.positional.then_some("origin")
    }

    pub(super) fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        let key = id(field(fields, "attribute")?)?;
        (codecs.attribute)(&key)
            .map(|attribute| Self { attribute })
            .ok_or_else(|| invalid(format!("unknown environment attribute {key}")))
    }

    pub(super) fn encode(&self) -> Fields {
        Fields::from_iter([("attribute".into(), json!(self.attribute.key))])
    }
}

#[derive(Clone, Debug)]
pub struct StoredNumberAccess {
    pub storage: String,
    path: NbtPath,
}

impl StoredNumberAccess {
    pub fn new(storage: &str, path: &str) -> io::Result<Self> {
        Ok(Self {
            storage: identifier(storage)?,
            path: NbtPath::parse(path)?,
        })
    }

    pub fn path(&self) -> &str {
        self.path.as_str()
    }

    pub fn numeric_tag<R: RandomSource>(&self, context: &impl ProviderContext<R>) -> Option<Tag> {
        self.path.single_number(context.storage(&self.storage)?)
    }
}

#[derive(Clone, Debug)]
pub struct StorageValue<P> {
    pub access: StoredNumberAccess,
    pub fallback: Holder<P>,
}

impl<P: NumberProvider> ProviderFields for StorageValue<P> {
    fn decode(
        fields: &Fields,
        codecs: &DecodeContext<'_, impl ComponentValueCodec>,
    ) -> io::Result<Self> {
        Ok(Self {
            access: StoredNumberAccess::new(
                string(field(fields, "storage")?)?,
                string(field(fields, "path")?)?,
            )?,
            fallback: fallback(fields, "fallback", codecs)?,
        })
    }

    fn encode(&self) -> io::Result<Fields> {
        let mut fields = Fields::from_iter([
            ("storage".into(), json!(self.access.storage)),
            ("path".into(), json!(self.access.path())),
        ]);
        encode_fallback(&mut fields, "fallback", &self.fallback)?;
        Ok(fields)
    }

    fn validate(&self, validation: &mut Validation<'_>) -> io::Result<()> {
        self.fallback.validate(validation)
    }
}

macro_rules! provider_codec {
    ($provider:ident, $types:ident, $codecs:ident, $number:ty, $registry:literal;
     $($variant:ident($payload:ty) => $id:literal),+ $(,)?) => {
        #[derive(Clone, Debug)]
        #[allow(clippy::large_enum_variant, reason = "Preserve the public variant payloads and match patterns")]
        pub enum $provider {
            ConstantValue($number),
            $($variant($payload),)+
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $types {
            ConstantValue,
            $($variant,)+
        }

        impl $types {
            pub const ALL: &'static [Self] = &[Self::ConstantValue, $(Self::$variant,)+];

            pub fn id(self) -> &'static str {
                match self {
                    Self::ConstantValue => "minecraft:constant",
                    $(Self::$variant => concat!("minecraft:", $id),)+
                }
            }
        }

        impl $provider {
            pub fn provider_type(&self) -> $types {
                match self {
                    Self::ConstantValue(_) => $types::ConstantValue,
                    $(Self::$variant(_) => $types::$variant,)+
                }
            }

            fn decode_direct(value: &Value, codecs: &DecodeContext<'_, impl ComponentValueCodec>) -> io::Result<Self> {
                if value.is_number() {
                    return <$number as Number>::from_json(value).map(Self::ConstantValue);
                }
                let fields = super::codec::fields(value)?;
                match super::codec::id(super::codec::field(fields, "type")?)?.as_str() {
                    "minecraft:constant" => <$number as Number>::from_json(super::codec::field(fields, "value")?).map(Self::ConstantValue),
                    $(concat!("minecraft:", $id) => <$payload as ProviderFields>::decode(fields, codecs).map(Self::$variant),)+
                    kind => Err(super::codec::invalid(format!("unknown {} type {kind}", $registry))),
                }
            }

            pub fn validate(&self, validation: &mut super::validation::Validation<'_>) -> io::Result<()> {
                match self {
                    Self::ConstantValue(_) => Ok(()),
                    $(Self::$variant(value) => value.validate(validation),)+
                }
            }

            fn encode_direct(&self) -> io::Result<Value> {
                let fields = match self {
                    Self::ConstantValue(value) => return Number::to_json(*value),
                    $(Self::$variant(value) => value.encode()?,)+
                };
                Ok(super::codec::typed(self.provider_type().id(), fields))
            }
        }

        pub struct $codecs;

        impl $codecs {
            pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Holder<$provider>> {
                Holder::from_json(value, codecs)
            }

            pub fn direct_from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<$provider> {
                $provider::decode_direct(value, &DecodeContext::new(codecs))
            }

            pub fn list_from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<HolderSet<$provider>> {
                HolderSet::from_json(value, codecs)
            }

            pub fn exactly(value: $number) -> Holder<$provider> {
                Holder::constant(value)
            }
        }
    };
}
pub(super) use provider_codec;

macro_rules! environment_value {
    ($conversion:ident) => {
        #[derive(Clone, Copy, Debug)]
        pub struct EnvironmentAttributeValue(pub EnvironmentAttributeProvider);

        impl ProviderFields for EnvironmentAttributeValue {
            fn decode(
                fields: &Fields,
                codecs: &DecodeContext<'_, impl ComponentValueCodec>,
            ) -> io::Result<Self> {
                let value = Self(EnvironmentAttributeProvider::decode(fields, codecs)?);
                value.check_conversion()?;
                Ok(value)
            }

            fn encode(&self) -> io::Result<Fields> {
                self.check_conversion()?;
                Ok(self.0.encode())
            }

            fn validate(
                &self,
                validation: &mut super::validation::Validation<'_>,
            ) -> io::Result<()> {
                validation.require(self.0.referenced_context_param())
            }
        }

        impl EnvironmentAttributeValue {
            fn check_conversion(&self) -> io::Result<()> {
                let attribute = self.0.attribute;
                if attribute
                    .attribute_type
                    .$conversion(&attribute.default_value())
                    .is_none()
                {
                    return Err(super::codec::invalid(format!(
                        "attribute {} has no numeric conversion",
                        attribute.key,
                    )));
                }
                Ok(())
            }
        }
    };
}
pub(super) use environment_value;
