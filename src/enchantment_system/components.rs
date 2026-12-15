use super::{
    ConditionalEffect, TargetedConditionalEffect,
    codec::{self, invalid},
    conditional::ParameterSet,
    effects::{
        DamageImmunity, EnchantmentAttributeEffect, EnchantmentEntityEffect,
        EnchantmentLocationBasedEffect, EnchantmentValueEffect, SoundEvent, decode_sound,
        optional_sound_event, validate_sound,
    },
};
use crate::{
    components::{ComponentValueCodec, DataComponentMap, DataComponentType},
    nbt::Tag,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug)]
pub enum EffectComponent {
    Value(Vec<ConditionalEffect<EnchantmentValueEffect>>),
    Immunity(Vec<ConditionalEffect<DamageImmunity>>),
    PostAttack(Vec<TargetedConditionalEffect<EnchantmentEntityEffect>>),
    Entity(Vec<ConditionalEffect<EnchantmentEntityEffect>>),
    EquipmentDrops(Vec<TargetedConditionalEffect<EnchantmentValueEffect>>),
    Location(Vec<ConditionalEffect<EnchantmentLocationBasedEffect>>),
    Attributes(Vec<EnchantmentAttributeEffect>),
    SpecialValue(EnchantmentValueEffect),
    ChargingSounds(Vec<ChargingSounds>),
    Sounds(Vec<SoundEvent>),
    Unit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChargingSounds {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_sound_event"
    )]
    pub start: Option<SoundEvent>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_sound_event"
    )]
    pub mid: Option<SoundEvent>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_sound_event"
    )]
    pub end: Option<SoundEvent>,
}

#[derive(Clone, Debug, Default)]
pub struct EnchantmentEffectComponents(BTreeMap<String, EffectComponent>);

#[derive(Clone, Copy)]
enum Codec {
    Value(ParameterSet),
    Immunity,
    PostAttack,
    Entity(ParameterSet),
    Drops,
    Location,
    Attributes,
    SpecialValue,
    ChargingSounds,
    Sounds,
    Unit,
}

macro_rules! component_types {
    ($($name:ident => $id:literal, $codec:expr;)+) => {
        $(pub const $name: &'static str = $id;)+
        pub const TYPE_IDS: &'static [&'static str] = &[$($id),+];

        fn codec(id: &str) -> Option<Codec> {
            match id {
                $($id => Some($codec),)+
                _ => None,
            }
        }
    };
}

impl EnchantmentEffectComponents {
    component_types! {
        DAMAGE_PROTECTION => "minecraft:damage_protection", Codec::Value(ParameterSet::Damage);
        DAMAGE_IMMUNITY => "minecraft:damage_immunity", Codec::Immunity;
        DAMAGE => "minecraft:damage", Codec::Value(ParameterSet::Damage);
        SMASH_DAMAGE_PER_FALLEN_BLOCK => "minecraft:smash_damage_per_fallen_block", Codec::Value(ParameterSet::Damage);
        KNOCKBACK => "minecraft:knockback", Codec::Value(ParameterSet::Damage);
        ARMOR_EFFECTIVENESS => "minecraft:armor_effectiveness", Codec::Value(ParameterSet::Damage);
        POST_ATTACK => "minecraft:post_attack", Codec::PostAttack;
        POST_PIERCING_ATTACK => "minecraft:post_piercing_attack", Codec::Entity(ParameterSet::Damage);
        HIT_BLOCK => "minecraft:hit_block", Codec::Entity(ParameterSet::HitBlock);
        ITEM_DAMAGE => "minecraft:item_damage", Codec::Value(ParameterSet::Item);
        EQUIPMENT_DROPS => "minecraft:equipment_drops", Codec::Drops;
        LOCATION_CHANGED => "minecraft:location_changed", Codec::Location;
        TICK => "minecraft:tick", Codec::Entity(ParameterSet::Entity);
        AMMO_USE => "minecraft:ammo_use", Codec::Value(ParameterSet::Item);
        PROJECTILE_PIERCING => "minecraft:projectile_piercing", Codec::Value(ParameterSet::Item);
        PROJECTILE_SPAWNED => "minecraft:projectile_spawned", Codec::Entity(ParameterSet::Entity);
        PROJECTILE_SPREAD => "minecraft:projectile_spread", Codec::Value(ParameterSet::Entity);
        PROJECTILE_COUNT => "minecraft:projectile_count", Codec::Value(ParameterSet::Entity);
        TRIDENT_RETURN_ACCELERATION => "minecraft:trident_return_acceleration", Codec::Value(ParameterSet::Entity);
        FISHING_TIME_REDUCTION => "minecraft:fishing_time_reduction", Codec::Value(ParameterSet::Entity);
        FISHING_LUCK_BONUS => "minecraft:fishing_luck_bonus", Codec::Value(ParameterSet::Entity);
        BLOCK_EXPERIENCE => "minecraft:block_experience", Codec::Value(ParameterSet::Item);
        MOB_EXPERIENCE => "minecraft:mob_experience", Codec::Value(ParameterSet::Entity);
        REPAIR_WITH_XP => "minecraft:repair_with_xp", Codec::Value(ParameterSet::Item);
        ATTRIBUTES => "minecraft:attributes", Codec::Attributes;
        CROSSBOW_CHARGE_TIME => "minecraft:crossbow_charge_time", Codec::SpecialValue;
        CROSSBOW_CHARGING_SOUNDS => "minecraft:crossbow_charging_sounds", Codec::ChargingSounds;
        TRIDENT_SOUND => "minecraft:trident_sound", Codec::Sounds;
        PREVENT_EQUIPMENT_DROP => "minecraft:prevent_equipment_drop", Codec::Unit;
        PREVENT_ARMOR_CHANGE => "minecraft:prevent_armor_change", Codec::Unit;
        TRIDENT_SPIN_ATTACK_STRENGTH => "minecraft:trident_spin_attack_strength", Codec::SpecialValue;
    }

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let mut components = BTreeMap::new();
        for (id, value) in codec::object(value)? {
            let id = codec::identifier(id)?;
            let kind = Self::codec(&id)
                .ok_or_else(|| invalid(format!("unknown enchantment effect component {id}")))?;
            if components.insert(id, kind.decode(value, codecs)?).is_some() {
                return Err(invalid("duplicate enchantment effect component"));
            }
        }
        Ok(Self(components))
    }

    pub fn get(&self, id: &str) -> Option<&EffectComponent> {
        self.0.get(codec::identifier(id).ok()?.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &EffectComponent)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn to_json(&self) -> Value {
        Value::Object(
            self.iter()
                .map(|(id, effect)| (id.to_owned(), effect.to_json()))
                .collect(),
        )
    }

    /// Exposes the persistent effect registry through the shared component map.
    pub fn to_component_map(&self) -> io::Result<DataComponentMap> {
        DataComponentMap::from_json(&self.to_json(), &EffectComponentCodec)
    }
}

struct EffectComponentCodec;

impl ComponentValueCodec for EffectComponentCodec {
    fn component_type(&self, id: &str) -> Option<DataComponentType> {
        EnchantmentEffectComponents::TYPE_IDS
            .iter()
            .copied()
            .find(|key| *key == id)
            .map(|id| DataComponentType {
                id,
                persistent: true,
                explicit_stream_codec: false,
                cache_encoding: false,
                ignore_swap_animation: false,
            })
    }

    fn decode_persistent(&self, id: &str, value: &Tag) -> io::Result<Tag> {
        self.require_persistent(id)?;
        Ok(value.clone())
    }
}

fn list<T>(value: &Value, decode: impl FnMut(&Value) -> io::Result<T>) -> io::Result<Vec<T>> {
    value
        .as_array()
        .ok_or_else(|| invalid("expected enchantment effect list"))?
        .iter()
        .map(decode)
        .collect()
}

impl Codec {
    fn decode(
        self,
        value: &Value,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<EffectComponent> {
        Ok(match self {
            Self::Value(params) => EffectComponent::Value(list(value, |effect| {
                ConditionalEffect::decode(effect, codecs, Some(params))
            })?),
            Self::Immunity => EffectComponent::Immunity(list(value, |effect| {
                ConditionalEffect::decode(effect, codecs, Some(ParameterSet::Damage))
            })?),
            Self::PostAttack => EffectComponent::PostAttack(list(value, |effect| {
                let effect = TargetedConditionalEffect::<EnchantmentEntityEffect>::from_json(
                    effect, codecs,
                )?;
                effect.conditional.effect.validate(codecs)?;
                Ok(effect)
            })?),
            Self::Entity(params) => EffectComponent::Entity(list(value, |effect| {
                let effect = ConditionalEffect::<EnchantmentEntityEffect>::decode(
                    effect,
                    codecs,
                    Some(params),
                )?;
                effect.effect.validate(codecs)?;
                Ok(effect)
            })?),
            Self::Drops => EffectComponent::EquipmentDrops(list(value, |effect| {
                TargetedConditionalEffect::equipment_drops_from_json(effect, codecs)
            })?),
            Self::Location => EffectComponent::Location(list(value, |effect| {
                let effect = ConditionalEffect::<EnchantmentLocationBasedEffect>::decode(
                    effect,
                    codecs,
                    Some(ParameterSet::Location),
                )?;
                effect.effect.validate(codecs)?;
                Ok(effect)
            })?),
            Self::Attributes => EffectComponent::Attributes(list(value, |effect| {
                let effect: EnchantmentAttributeEffect = codec::decode(effect)?;
                effect.validate(codecs)?;
                Ok(effect)
            })?),
            Self::SpecialValue => {
                EffectComponent::SpecialValue(EnchantmentValueEffect::from_json(value)?)
            }
            Self::ChargingSounds => EffectComponent::ChargingSounds(list(value, |value| {
                let sounds: ChargingSounds = codec::decode(value)?;
                for sound in [
                    sounds.start.as_ref(),
                    sounds.mid.as_ref(),
                    sounds.end.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    validate_sound(sound, codecs)?;
                }
                Ok(sounds)
            })?),
            Self::Sounds => EffectComponent::Sounds(list(value, |value| {
                let sound = decode_sound(value)?;
                validate_sound(&sound, codecs)?;
                Ok(sound)
            })?),
            Self::Unit => {
                codec::object(value)?;
                EffectComponent::Unit
            }
        })
    }
}

impl EffectComponent {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Value(effects) => {
                Value::Array(effects.iter().map(ConditionalEffect::to_json).collect())
            }
            Self::Immunity(effects) => {
                Value::Array(effects.iter().map(ConditionalEffect::to_json).collect())
            }
            Self::PostAttack(effects) => Value::Array(
                effects
                    .iter()
                    .map(TargetedConditionalEffect::to_json)
                    .collect(),
            ),
            Self::Entity(effects) => {
                Value::Array(effects.iter().map(ConditionalEffect::to_json).collect())
            }
            Self::EquipmentDrops(effects) => Value::Array(
                effects
                    .iter()
                    .map(TargetedConditionalEffect::equipment_drops_to_json)
                    .collect(),
            ),
            Self::Location(effects) => {
                Value::Array(effects.iter().map(ConditionalEffect::to_json).collect())
            }
            Self::Attributes(effects) => json!(effects),
            Self::SpecialValue(effect) => effect.to_json(),
            Self::ChargingSounds(sounds) => json!(sounds),
            Self::Sounds(sounds) => json!(sounds),
            Self::Unit => Value::Object(Map::new()),
        }
    }
}
