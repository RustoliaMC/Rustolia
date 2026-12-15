//! Typed Paper item-component values and the pinned component adapter registry.

mod bridges;
mod items;
mod profile;
mod registry;
mod text;

pub use bridges::*;
pub use items::*;
pub(super) use profile::parse_uuid as profile_uuid;
pub use profile::*;
pub use registry::*;
pub use text::*;

pub use crate::item_components_crafting::{
    HolderSet, Identifier as Key, ItemTemplate,
    component::{
        AttackRange as PaperAttackRange, AttributeDisplay as PaperAttributeModifierDisplay,
        BlocksAttacks as PaperBlocksAttacks, CustomModelData as PaperCustomModelData,
        DamageReduction as PaperDamageReduction,
        ItemAttributeModifiers as PaperItemAttributeModifiers,
        ItemDamageFunction as PaperItemDamageFunction, KineticCondition,
        KineticWeapon as PaperKineticWeapon, LodestoneTracker as PaperLodestoneTracker,
        MapDecoration, MapDecorations as PaperMapDecorations, MobVisibility as PaperMobVisibility,
        PiercingWeapon as PaperPiercingWeapon, RegistryValue,
        SeededContainerLoot as PaperSeededContainerLoot,
        SulfurCubeContent as PaperSulfurCubeContent, SwingAnimation as PaperSwingAnimation,
        TooltipDisplay as PaperTooltipDisplay, Weapon as PaperWeapon,
    },
    consume_effects::{ConsumeEffect as PaperConsumableEffect, EffectInstance},
    equipment::{EquipmentSlot, Equippable as PaperEquippable, Sound},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentError(pub String);

impl std::fmt::Display for ComponentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ComponentError {}

impl From<serde_json::Error> for ComponentError {
    fn from(error: serde_json::Error) -> Self {
        Self(error.to_string())
    }
}

fn check(valid: bool, message: &'static str) -> Result<(), ComponentError> {
    if valid {
        Ok(())
    } else {
        Err(ComponentError(message.into()))
    }
}

/// An immutable Paper view. A builder starts from a copy and validates before publishing.
#[derive(Clone, Debug, PartialEq)]
pub struct PaperValue<T>(T);

impl<T> PaperValue<T> {
    pub fn value(&self) -> &T {
        &self.0
    }
    pub fn into_value(self) -> T {
        self.0
    }
}

impl<T: Clone> PaperValue<T> {
    pub fn to_builder(&self) -> ComponentBuilder<T> {
        ComponentBuilder(self.0.clone())
    }
}

#[derive(Clone, Debug)]
pub struct ComponentBuilder<T>(T);

impl<T: Default> Default for ComponentBuilder<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

impl<T> ComponentBuilder<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn configure(mut self, edit: impl FnOnce(&mut T)) -> Self {
        edit(&mut self.0);
        self
    }

    pub fn build(self, component: TypedComponent<T>) -> Result<PaperValue<T>, ComponentError>
    where
        T: Serialize + serde::de::DeserializeOwned,
    {
        component.encode(&self.0)?;
        Ok(PaperValue(self.0))
    }
}

fn yes() -> bool {
    true
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_false(value: &bool) -> bool {
    !value
}
fn one() -> f32 {
    1.0
}
fn is_one(value: &f32) -> bool {
    *value == 1.0
}
fn zero(value: &i32) -> bool {
    *value == 0
}

fn serialize_text<S: Serializer>(
    text: &crate::chat::Component,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    crate::chat::ComponentSerialization::to_json(text)
        .map_err(serde::ser::Error::custom)?
        .serialize(serializer)
}

fn deserialize_text<'de, D: Deserializer<'de>>(
    source: D,
) -> Result<crate::chat::Component, D::Error> {
    crate::chat::ComponentSerialization::from_json(&Value::deserialize(source)?)
        .map_err(serde::de::Error::custom)
}
