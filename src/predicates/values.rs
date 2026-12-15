use super::bounds::bound;
use super::{
    Doubles, Ints, MapEntries, array, decode, holder_set, identifiers, invalid, object, optional,
    required, string,
};
use crate::components::{
    ComponentValueCodec, DataComponentGetter, NbtValues,
    predicates::{HolderSet, PredicateContext},
};
use crate::nbt::{Compound, Tag};
use crate::properties::GameMode;
use serde::Deserialize;
use serde_json::Value;
use std::io;

#[derive(Clone, Debug, Default)]
pub struct DistancePredicate {
    pub x: Doubles,
    pub y: Doubles,
    pub z: Doubles,
    pub horizontal: Doubles,
    pub absolute: Doubles,
}

impl DistancePredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            x: bound(fields, "x")?,
            y: bound(fields, "y")?,
            z: bound(fields, "z")?,
            horizontal: bound(fields, "horizontal")?,
            absolute: bound(fields, "absolute")?,
        })
    }

    pub fn matches(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let [x, y, z] = std::array::from_fn(|axis| (from[axis] - to[axis]) as f32);
        self.x.matches(f64::from(x.abs()))
            && self.y.matches(f64::from(y.abs()))
            && self.z.matches(f64::from(z.abs()))
            && self.horizontal.matches_squared(f64::from(x * x + z * z))
            && self
                .absolute
                .matches_squared(f64::from(x * x + y * y + z * z))
    }
}

#[derive(Clone, Debug)]
pub struct TagPredicate {
    pub id: HolderSet,
    pub expected: bool,
}

impl TagPredicate {
    pub fn from_json(
        value: &Value,
        registry: &str,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            id: holder_set(required(fields, "id")?, registry, codecs)?,
            expected: decode(required(fields, "expected")?)?,
        })
    }

    pub fn matches(&self, registry: &str, value: &str, context: &dyn PredicateContext) -> bool {
        self.id.contains(context, registry, value) == self.expected
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnchantmentPredicate {
    pub enchantments: Option<HolderSet>,
    pub levels: Ints,
}

impl EnchantmentPredicate {
    const REGISTRY: &str = "minecraft:enchantment";

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            enchantments: optional(fields, "enchantments", |value| {
                holder_set(value, Self::REGISTRY, codecs)
            })?,
            levels: bound(fields, "levels")?,
        })
    }

    pub fn contained_in<'a>(
        &self,
        enchantments: impl IntoIterator<Item = (&'a str, i32)>,
        context: &dyn PredicateContext,
    ) -> bool {
        enchantments.into_iter().any(|(id, level)| {
            self.enchantments
                .as_ref()
                .is_none_or(|set| level != 0 && set.contains(context, Self::REGISTRY, id))
                && self.levels.matches(level)
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FoodPredicate {
    pub level: Ints,
    pub saturation: Doubles,
}

impl FoodPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            level: bound(fields, "level")?,
            saturation: bound(fields, "saturation")?,
        })
    }

    pub fn matches(&self, level: i32, saturation: f32) -> bool {
        self.level.matches(level) && self.saturation.matches(f64::from(saturation))
    }
}

#[derive(Clone, Debug)]
pub struct GameTypePredicate(pub Vec<GameMode>);

impl Default for GameTypePredicate {
    fn default() -> Self {
        Self(vec![
            GameMode::Survival,
            GameMode::Creative,
            GameMode::Adventure,
            GameMode::Spectator,
        ])
    }
}

impl GameTypePredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        array(value)?
            .iter()
            .map(|value| match string(value)? {
                "survival" => Ok(GameMode::Survival),
                "creative" => Ok(GameMode::Creative),
                "adventure" => Ok(GameMode::Adventure),
                "spectator" => Ok(GameMode::Spectator),
                _ => Err(invalid("unknown game type")),
            })
            .collect::<io::Result<_>>()
            .map(Self)
    }

    pub fn matches(&self, mode: GameMode) -> bool {
        self.0.contains(&mode)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClientInput {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sneak: bool,
    pub sprint: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct InputPredicate {
    pub forward: Option<bool>,
    pub backward: Option<bool>,
    pub left: Option<bool>,
    pub right: Option<bool>,
    pub jump: Option<bool>,
    pub sneak: Option<bool>,
    pub sprint: Option<bool>,
}

impl InputPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        object(value)?;
        decode(value)
    }

    pub fn matches(&self, input: ClientInput) -> bool {
        [
            (self.forward, input.forward),
            (self.backward, input.backward),
            (self.left, input.left),
            (self.right, input.right),
            (self.jump, input.jump),
            (self.sneak, input.sneak),
            (self.sprint, input.sprint),
        ]
        .into_iter()
        .all(|(expected, actual)| expected.is_none_or(|value| value == actual))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MobEffectInstance {
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MobEffectInstancePredicate {
    pub amplifier: Ints,
    pub duration: Ints,
    pub ambient: Option<bool>,
    pub visible: Option<bool>,
}

impl MobEffectInstancePredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            amplifier: bound(fields, "amplifier")?,
            duration: bound(fields, "duration")?,
            ambient: optional(fields, "ambient", decode)?,
            visible: optional(fields, "visible", decode)?,
        })
    }

    pub fn matches(&self, effect: MobEffectInstance) -> bool {
        self.amplifier.matches(effect.amplifier)
            && self.duration.matches(effect.duration)
            && self.ambient.is_none_or(|value| value == effect.ambient)
            && self.visible.is_none_or(|value| value == effect.visible)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MobEffectsPredicate(pub MapEntries<MobEffectInstancePredicate>);

impl MobEffectsPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        identifiers(value, |id, value| {
            codecs.validate_holder("minecraft:mob_effect", id, false)?;
            MobEffectInstancePredicate::from_json(value)
        })
        .map(Self)
    }

    pub fn matches(&self, effect: impl Fn(&str) -> Option<MobEffectInstance>) -> bool {
        self.0
            .iter()
            .all(|(id, predicate)| effect(id).is_some_and(|effect| predicate.matches(effect)))
    }

    pub fn test(&self, id: &str, effect: MobEffectInstance) -> bool {
        self.0
            .get(id)
            .is_some_and(|predicate| predicate.matches(effect))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NbtPredicate(pub Compound);

impl NbtPredicate {
    pub const SELECTED_ITEM_TAG: &str = "SelectedItem";

    pub fn from_json(value: &Value) -> io::Result<Self> {
        if let Tag::Compound(value) = NbtValues.decode_json("minecraft:custom_data", value)? {
            Ok(Self(value))
        } else {
            Err(invalid("expected an NBT compound"))
        }
    }

    pub fn matches(&self, actual: Option<&Tag>) -> bool {
        matches!(actual, Some(Tag::Compound(actual)) if self.matches_compound(actual))
    }

    pub fn matches_components(&self, components: &dyn DataComponentGetter) -> bool {
        match components.get("minecraft:custom_data") {
            None => self.0.is_empty(),
            actual => self.matches(actual),
        }
    }

    pub fn matches_compound(&self, actual: &Compound) -> bool {
        matches_compound(&self.0, actual)
    }
}

fn matches_compound(expected: &Compound, actual: &Compound) -> bool {
    actual.len() >= expected.len()
        && expected.iter().all(|(key, expected)| {
            actual
                .get_utf16(key.as_utf16())
                .is_some_and(|actual| matches_nbt(expected, actual))
        })
}

fn matches_nbt(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(expected), Tag::Compound(actual)) => matches_compound(expected, actual),
        (Tag::List(expected), Tag::List(actual)) => {
            if expected.is_empty() {
                return actual.is_empty();
            }
            actual.len() >= expected.len()
                && expected
                    .iter()
                    .all(|expected| actual.iter().any(|actual| matches_nbt(expected, actual)))
        }
        (Tag::Float(expected), Tag::Float(actual)) => {
            expected == actual
                || (f32::from_bits(*expected).is_nan() && f32::from_bits(*actual).is_nan())
        }
        (Tag::Double(expected), Tag::Double(actual)) => {
            expected == actual
                || (f64::from_bits(*expected).is_nan() && f64::from_bits(*actual).is_nan())
        }
        _ => expected == actual,
    }
}
