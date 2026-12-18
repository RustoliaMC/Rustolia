use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{AttributeType, AttributeValue, LerpFunction};

macro_rules! operations {
    ($($name:ident => $id:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum OperationId { $($name),+ }

        impl OperationId {
            pub const ALL: &[Self] = &[$(Self::$name),+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$name => $id,)+
                }
            }

            pub fn by_name(id: &str) -> Option<Self> {
                match id {
                    $($id => Some(Self::$name),)+
                    _ => None,
                }
            }
        }
    };
}

operations! {
    Override => "override",
    AlphaBlend => "alpha_blend",
    Add => "add",
    Subtract => "subtract",
    Multiply => "multiply",
    BlendToGray => "blend_to_gray",
    Minimum => "minimum",
    Maximum => "maximum",
    And => "and",
    Nand => "nand",
    Or => "or",
    Nor => "nor",
    Xor => "xor",
    Xnor => "xnor",
    Append => "append",
    Overlay => "overlay",
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatWithAlpha {
    pub value: f32,
    pub alpha: f32,
}

impl FloatWithAlpha {
    pub const fn new(value: f32) -> Self {
        Self { value, alpha: 1.0 }
    }

    pub fn lerp(alpha: f32, from: Self, to: Self) -> Self {
        Self {
            value: LerpFunction::float(alpha, from.value, to.value),
            alpha: LerpFunction::float(alpha, from.alpha, to.alpha),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlendToGray {
    pub brightness: f32,
    pub factor: f32,
}

impl BlendToGray {
    pub fn lerp(alpha: f32, from: Self, to: Self) -> Self {
        Self {
            brightness: LerpFunction::float(alpha, from.brightness, to.brightness),
            factor: LerpFunction::float(alpha, from.factor, to.factor),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum MobCategory {
    Monster,
    Creature,
    Ambient,
    Axolotls,
    UndergroundWaterCreature,
    WaterCreature,
    WaterAmbient,
    Misc,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpawnerData {
    #[serde(rename = "type")]
    pub entity_type: String,
    /// An integer constant or a provider value resolved by the world integration.
    pub count: Value,
    pub weight: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MobSpawnCost {
    pub energy_budget: f64,
    pub charge: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MobSpawnSettings {
    /// Map presence distinguishes an empty override from an undefined category.
    pub spawns_by_category: BTreeMap<MobCategory, Vec<SpawnerData>>,
    pub spawn_costs: BTreeMap<String, MobSpawnCost>,
}

pub struct ListModifier;

impl ListModifier {
    pub fn append<T>(mut subject: Vec<T>, mut argument: Vec<T>) -> Vec<T> {
        if subject.is_empty() {
            return argument;
        }
        subject.append(&mut argument);
        subject
    }
}

pub struct MobSpawnSettingsModifier;

impl MobSpawnSettingsModifier {
    pub fn overlay(mut first: MobSpawnSettings, second: MobSpawnSettings) -> MobSpawnSettings {
        first.spawns_by_category.extend(second.spawns_by_category);
        first.spawn_costs.extend(second.spawn_costs);
        first
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanModifier {
    And,
    Nand,
    Or,
    Nor,
    Xor,
    Xnor,
}

impl BooleanModifier {
    pub fn apply(self, subject: bool, argument: bool) -> bool {
        match self {
            Self::And => argument && subject,
            Self::Nand => !argument || !subject,
            Self::Or => argument || subject,
            Self::Nor => !argument && !subject,
            Self::Xor => argument ^ subject,
            Self::Xnor => argument == subject,
        }
    }
}

/// Operations shared by float and integer modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithmeticOperation {
    Add,
    Subtract,
    Multiply,
    Minimum,
    Maximum,
}

pub struct FloatModifier;

impl FloatModifier {
    pub fn apply(operation: ArithmeticOperation, subject: f32, argument: f32) -> f32 {
        use ArithmeticOperation::*;
        match operation {
            Add => subject + argument,
            Subtract => subject - argument,
            Multiply => subject * argument,
            Minimum => java_min(subject, argument),
            Maximum => java_max(subject, argument),
        }
    }

    pub fn alpha_blend(subject: f32, argument: FloatWithAlpha) -> f32 {
        LerpFunction::float(argument.alpha, subject, argument.value)
    }
}

pub struct IntegerModifier;

impl IntegerModifier {
    pub fn apply(operation: ArithmeticOperation, subject: i32, argument: i32) -> i32 {
        use ArithmeticOperation::*;
        match operation {
            Add => subject.wrapping_add(argument),
            Subtract => subject.wrapping_sub(argument),
            Multiply => subject.wrapping_mul(argument),
            Minimum => subject.min(argument),
            Maximum => subject.max(argument),
        }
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

pub struct ColorModifier;

impl ColorModifier {
    pub fn add<const N: usize>(mut subject: [f32; N], argument: [f32; 3]) -> [f32; N] {
        for (channel, argument) in subject.iter_mut().zip(argument) {
            *channel = java_min(*channel + argument, 1.0);
        }
        subject
    }

    pub fn subtract<const N: usize>(mut subject: [f32; N], argument: [f32; 3]) -> [f32; N] {
        for (channel, argument) in subject.iter_mut().zip(argument) {
            *channel = java_max(*channel - argument, 0.0);
        }
        subject
    }

    pub fn multiply<const N: usize>(subject: [f32; N], argument: [f32; N]) -> [f32; N] {
        if subject == [1.0; N] {
            return argument;
        }
        if argument == [1.0; N] {
            return subject;
        }
        std::array::from_fn(|channel| subject[channel] * argument[channel])
    }

    pub fn blend_to_gray<const N: usize>(subject: [f32; N], argument: BlendToGray) -> [f32; N] {
        let [red, green, blue, ..] = subject.as_slice() else {
            panic!("RGB color requires three channels");
        };
        let gray = red * 0.3 + green * 0.59 + blue * 0.11;
        let mut target = subject;
        let brightness = java_max(0.0, java_min(gray * argument.brightness, 1.0));
        target[..3].fill(brightness);
        LerpFunction::color_components(argument.factor, subject, target)
    }

    pub fn alpha_blend_rgb(destination: [f32; 3], [red, green, blue, alpha]: [f32; 4]) -> [f32; 3] {
        if alpha == 0.0 {
            return destination;
        }
        LerpFunction::color_components(alpha, destination, [red, green, blue])
    }

    pub fn alpha_blend_argb(destination: [f32; 4], source: [f32; 4]) -> [f32; 4] {
        let source_alpha = source[3];
        if source_alpha == 1.0 {
            return source;
        }
        if source_alpha == 0.0 {
            return destination;
        }
        let alpha = source_alpha + destination[3] * (1.0 - source_alpha);
        let blend = |channel: usize| {
            (source[channel] * source_alpha + destination[channel] * (alpha - source_alpha)) / alpha
        };
        [blend(0), blend(1), blend(2), alpha]
    }
}

/// A modifier argument stored independently of the subject it will modify.
#[derive(Clone, Debug, PartialEq)]
pub enum ModifierArgument {
    Value(AttributeValue),
    FloatWithAlpha(FloatWithAlpha),
    BlendToGray(BlendToGray),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArgumentType {
    Value(AttributeType),
    FloatWithAlpha,
    BlendToGray,
}

impl ArgumentType {
    pub(crate) fn accepts(self, argument: &ModifierArgument) -> bool {
        match (self, argument) {
            (Self::Value(value_type), ModifierArgument::Value(value)) => value_type.accepts(value),
            (Self::FloatWithAlpha, ModifierArgument::FloatWithAlpha(_))
            | (Self::BlendToGray, ModifierArgument::BlendToGray(_)) => true,
            _ => false,
        }
    }
}

/// The Canvas operation ID and its library dispatch for a given attribute type.
pub type AttributeModifier = OperationId;

impl AttributeType {
    pub fn allows_modifier(self, modifier: AttributeModifier) -> bool {
        modifier.argument_type(self).is_some()
    }

    pub fn modifiers(self) -> impl Iterator<Item = AttributeModifier> {
        OperationId::ALL
            .iter()
            .copied()
            .filter(move |&modifier| self.allows_modifier(modifier))
    }
}

impl OperationId {
    pub(crate) fn argument_type(self, subject: AttributeType) -> Option<ArgumentType> {
        use AttributeType as T;
        use OperationId::*;
        let argument = match (self, subject) {
            (Override, _) => ArgumentType::Value(subject),
            (And | Nand | Or | Nor | Xor | Xnor, T::Boolean) => ArgumentType::Value(T::Boolean),
            (Add | Subtract | Multiply | Minimum | Maximum, T::Float | T::AngleDegrees) => {
                ArgumentType::Value(T::Float)
            }
            (Add | Subtract | Multiply | Minimum | Maximum, T::Integer) => {
                ArgumentType::Value(T::Integer)
            }
            (AlphaBlend, T::Float | T::AngleDegrees) => ArgumentType::FloatWithAlpha,
            (Add | Subtract, T::Rgb | T::Argb) => ArgumentType::Value(T::Rgb),
            (Multiply, T::Rgb | T::Argb) => ArgumentType::Value(subject),
            (AlphaBlend, T::Rgb | T::Argb) => ArgumentType::Value(T::Argb),
            (BlendToGray, T::Rgb | T::Argb) => ArgumentType::BlendToGray,
            (Append, T::AmbientParticles) => ArgumentType::Value(T::AmbientParticles),
            (Overlay, T::MobSpawnSettings) => ArgumentType::Value(T::MobSpawnSettings),
            _ => return None,
        };
        Some(argument)
    }

    pub fn argument_keyframe_lerp(
        self,
        subject: AttributeType,
        alpha: f32,
        from: ModifierArgument,
        to: ModifierArgument,
    ) -> Option<ModifierArgument> {
        let argument_type = self.argument_type(subject)?;
        match (argument_type, from, to) {
            (
                ArgumentType::Value(kind),
                ModifierArgument::Value(from),
                ModifierArgument::Value(to),
            ) if kind.accepts(&from) && kind.accepts(&to) => {
                Some(ModifierArgument::Value(kind.keyframe_lerp(alpha, from, to)))
            }
            (
                ArgumentType::FloatWithAlpha,
                ModifierArgument::FloatWithAlpha(from),
                ModifierArgument::FloatWithAlpha(to),
            ) => Some(ModifierArgument::FloatWithAlpha(FloatWithAlpha::lerp(
                alpha, from, to,
            ))),
            (
                ArgumentType::BlendToGray,
                ModifierArgument::BlendToGray(from),
                ModifierArgument::BlendToGray(to),
            ) => Some(ModifierArgument::BlendToGray(BlendToGray::lerp(
                alpha, from, to,
            ))),
            _ => None,
        }
    }

    pub(crate) fn apply(
        self,
        subject: AttributeValue,
        argument: &ModifierArgument,
    ) -> AttributeValue {
        use AttributeValue as V;
        match (subject, argument) {
            (_, ModifierArgument::Value(argument)) if self == Self::Override => argument.clone(),
            (V::Float(subject), ModifierArgument::FloatWithAlpha(argument)) => {
                V::Float(FloatModifier::alpha_blend(subject, *argument))
            }
            (V::Rgb(subject), ModifierArgument::BlendToGray(argument)) => {
                V::Rgb(ColorModifier::blend_to_gray(subject, *argument))
            }
            (V::Argb(subject), ModifierArgument::BlendToGray(argument)) => {
                V::Argb(ColorModifier::blend_to_gray(subject, *argument))
            }
            (subject, ModifierArgument::Value(argument)) => self.apply_value(subject, argument),
            _ => unreachable!("modifier arguments are checked when an entry is constructed"),
        }
    }

    fn apply_value(self, subject: AttributeValue, argument: &AttributeValue) -> AttributeValue {
        use AttributeValue as V;
        use OperationId::*;
        match (self, subject, argument) {
            (operation, V::Boolean(subject), V::Boolean(argument)) => {
                let operation = match operation {
                    And => BooleanModifier::And,
                    Nand => BooleanModifier::Nand,
                    Or => BooleanModifier::Or,
                    Nor => BooleanModifier::Nor,
                    Xor => BooleanModifier::Xor,
                    Xnor => BooleanModifier::Xnor,
                    _ => unreachable!("invalid boolean modifier"),
                };
                V::Boolean(operation.apply(subject, *argument))
            }
            (operation, V::Float(subject), V::Float(argument)) => V::Float(FloatModifier::apply(
                operation.arithmetic(),
                subject,
                *argument,
            )),
            (operation, V::Integer(subject), V::Integer(argument)) => V::Integer(
                IntegerModifier::apply(operation.arithmetic(), subject, *argument),
            ),
            (Add, V::Rgb(subject), V::Rgb(argument)) => {
                V::Rgb(ColorModifier::add(subject, *argument))
            }
            (Subtract, V::Rgb(subject), V::Rgb(argument)) => {
                V::Rgb(ColorModifier::subtract(subject, *argument))
            }
            (Multiply, V::Rgb(subject), V::Rgb(argument)) => {
                V::Rgb(ColorModifier::multiply(subject, *argument))
            }
            (Add, V::Argb(subject), V::Rgb(argument)) => {
                V::Argb(ColorModifier::add(subject, *argument))
            }
            (Subtract, V::Argb(subject), V::Rgb(argument)) => {
                V::Argb(ColorModifier::subtract(subject, *argument))
            }
            (Multiply, V::Argb(subject), V::Argb(argument)) => {
                V::Argb(ColorModifier::multiply(subject, *argument))
            }
            (AlphaBlend, V::Rgb(subject), V::Argb(argument)) => {
                V::Rgb(ColorModifier::alpha_blend_rgb(subject, *argument))
            }
            (AlphaBlend, V::Argb(subject), V::Argb(argument)) => {
                V::Argb(ColorModifier::alpha_blend_argb(subject, *argument))
            }
            (Append, V::AmbientParticles(subject), V::AmbientParticles(argument)) => {
                V::AmbientParticles(ListModifier::append(subject, argument.clone()))
            }
            (Overlay, V::MobSpawnSettings(subject), V::MobSpawnSettings(argument)) => {
                V::MobSpawnSettings(MobSpawnSettingsModifier::overlay(subject, argument.clone()))
            }
            _ => unreachable!("modifier arguments are checked when an entry is constructed"),
        }
    }

    fn arithmetic(self) -> ArithmeticOperation {
        match self {
            Self::Add => ArithmeticOperation::Add,
            Self::Subtract => ArithmeticOperation::Subtract,
            Self::Multiply => ArithmeticOperation::Multiply,
            Self::Minimum => ArithmeticOperation::Minimum,
            Self::Maximum => ArithmeticOperation::Maximum,
            _ => unreachable!("invalid arithmetic modifier"),
        }
    }
}
