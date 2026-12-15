use super::{
    super::{EnchantedItemInUse, EquipmentSlot, LevelBasedValue, codec},
    AllOf, EffectRuntime, EnchantmentEntityEffect,
};
use crate::{components::ComponentValueCodec, phys::Vec3};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributeOperation {
    AddValue,
    AddMultipliedBase,
    AddMultipliedTotal,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnchantmentAttributeEffect {
    #[serde(deserialize_with = "codec::deserialize_id")]
    pub id: String,
    #[serde(deserialize_with = "codec::deserialize_id")]
    pub attribute: String,
    pub amount: LevelBasedValue,
    pub operation: AttributeOperation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier<'a> {
    pub id: String,
    pub attribute: &'a str,
    pub amount: f64,
    pub operation: AttributeOperation,
}

impl EnchantmentAttributeEffect {
    pub fn modifier(&self, level: i32, slot_name: &str) -> AttributeModifier<'_> {
        AttributeModifier {
            id: format!("{}/{slot_name}", self.id),
            attribute: &self.attribute,
            amount: f64::from(self.amount.calculate(level)),
            operation: self.operation,
        }
    }

    pub fn validate(&self, codecs: &impl ComponentValueCodec) -> io::Result<()> {
        codecs.validate_holder("minecraft:attribute", &self.attribute, false)
    }
}

#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum EnchantmentLocationBasedEffect {
    AllOf(AllOf<Self>),
    Attribute(EnchantmentAttributeEffect),
    Entity(EnchantmentEntityEffect),
}

impl EnchantmentLocationBasedEffect {
    pub const TYPE_IDS: &'static [&'static str] = &[
        "minecraft:all_of",
        "minecraft:apply_mob_effect",
        "minecraft:attribute",
        "minecraft:change_item_damage",
        "minecraft:damage_entity",
        "minecraft:explode",
        "minecraft:ignite",
        "minecraft:apply_impulse",
        "minecraft:apply_exhaustion",
        "minecraft:play_sound",
        "minecraft:replace_block",
        "minecraft:replace_disk",
        "minecraft:run_function",
        "minecraft:set_block_properties",
        "minecraft:spawn_particles",
        "minecraft:summon_entity",
    ];

    pub fn from_json(value: &Value) -> io::Result<Self> {
        match codec::kind(value)?.as_str() {
            "minecraft:all_of" => codec::decode(value).map(Self::AllOf),
            "minecraft:attribute" => codec::decode(value).map(Self::Attribute),
            _ => EnchantmentEntityEffect::from_json(value).map(Self::Entity),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::AllOf(list) => json!({"type": "minecraft:all_of", "effects": list.effects}),
            Self::Attribute(effect) => {
                let mut value = json!(effect);
                value["type"] = json!("minecraft:attribute");
                value
            }
            Self::Entity(effect) => effect.to_json(),
        }
    }

    pub fn validate(&self, codecs: &impl ComponentValueCodec) -> io::Result<()> {
        match self {
            Self::AllOf(list) => list
                .effects
                .iter()
                .try_for_each(|effect| effect.validate(codecs)),
            Self::Attribute(effect) => effect.validate(codecs),
            Self::Entity(effect) => effect.validate(codecs),
        }
    }

    pub fn on_changed_block(
        &self,
        level: i32,
        item: &mut EnchantedItemInUse<'_>,
        entity: u64,
        position: Vec3,
        became_active: bool,
        world: &mut impl EffectRuntime,
    ) {
        match self {
            Self::AllOf(list) => {
                for effect in &list.effects {
                    effect.on_changed_block(level, item, entity, position, became_active, world);
                }
            }
            Self::Attribute(effect) if became_active && world.entity(entity).living => {
                if let Some(slot) = item.slot {
                    world.attribute(entity, effect.modifier(level, slot.name()), true);
                }
            }
            Self::Entity(effect) => effect.apply(level, item, entity, position, world),
            _ => {}
        }
    }

    pub fn on_deactivated(
        &self,
        level: i32,
        slot: EquipmentSlot,
        entity: u64,
        world: &mut impl EffectRuntime,
    ) {
        match self {
            Self::AllOf(list) => {
                for effect in &list.effects {
                    effect.on_deactivated(level, slot, entity, world);
                }
            }
            Self::Attribute(effect) if world.entity(entity).living => {
                world.attribute(entity, effect.modifier(level, slot.name()), false)
            }
            _ => {}
        }
    }
}

impl Serialize for EnchantmentLocationBasedEffect {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for EnchantmentLocationBasedEffect {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_json(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}
