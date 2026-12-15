use super::{
    EnchantedItemInUse, EnchantmentEffectComponents as Components, EnchantmentLootContext,
    EnchantmentTarget,
    codec::{self, holders, validate_set},
    components::EffectComponent,
    effects::{EffectRuntime, EnchantmentLocationBasedEffect},
};
use crate::{
    chat::{Component, ComponentSerialization, TextColor},
    components::{
        ComponentValueCodec,
        predicates::{EquipmentSlotGroup, HolderSet, PredicateContext},
    },
    phys::Vec3,
    random::RandomSource,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Cost {
    #[serde(deserialize_with = "codec::deserialize_int")]
    pub base: i32,
    #[serde(deserialize_with = "codec::deserialize_int")]
    pub per_level_above_first: i32,
}

impl Cost {
    pub const fn constant(base: i32) -> Self {
        Self::dynamic(base, 0)
    }

    pub const fn dynamic(base: i32, per_level_above_first: i32) -> Self {
        Self {
            base,
            per_level_above_first,
        }
    }

    pub fn calculate(self, level: i32) -> i32 {
        self.base.wrapping_add(
            self.per_level_above_first
                .wrapping_mul(level.wrapping_sub(1)),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum EquipmentSlot {
    Mainhand,
    Offhand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

impl EquipmentSlot {
    pub const ALL: [Self; 8] = [
        Self::Mainhand,
        Self::Offhand,
        Self::Feet,
        Self::Legs,
        Self::Chest,
        Self::Head,
        Self::Body,
        Self::Saddle,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Mainhand => "mainhand",
            Self::Offhand => "offhand",
            Self::Feet => "feet",
            Self::Legs => "legs",
            Self::Chest => "chest",
            Self::Head => "head",
            Self::Body => "body",
            Self::Saddle => "saddle",
        }
    }

    pub fn matches(self, group: EquipmentSlotGroup) -> bool {
        use EquipmentSlotGroup as Group;
        match group {
            Group::Any => true,
            Group::Hand => matches!(self, Self::Mainhand | Self::Offhand),
            Group::Armor => matches!(
                self,
                Self::Feet | Self::Legs | Self::Chest | Self::Head | Self::Body
            ),
            _ => self.name() == slot_group_name(group),
        }
    }
}

pub(super) const fn slot_group_name(group: EquipmentSlotGroup) -> &'static str {
    use EquipmentSlotGroup::*;
    match group {
        Any => "any",
        Mainhand => "mainhand",
        Offhand => "offhand",
        Hand => "hand",
        Feet => "feet",
        Legs => "legs",
        Chest => "chest",
        Head => "head",
        Armor => "armor",
        Body => "body",
        Saddle => "saddle",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct EnchantmentDefinition {
    #[serde(with = "holders")]
    pub supported_items: HolderSet,
    #[serde(default, deserialize_with = "primary_items")]
    pub primary_items: Option<HolderSet>,
    #[serde(deserialize_with = "codec::deserialize_int")]
    pub weight: i32,
    #[serde(deserialize_with = "codec::deserialize_int")]
    pub max_level: i32,
    pub min_cost: Cost,
    pub max_cost: Cost,
    #[serde(deserialize_with = "codec::deserialize_int")]
    pub anvil_cost: i32,
    pub slots: Vec<EquipmentSlotGroup>,
}

fn primary_items<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<HolderSet>, D::Error> {
    holders::deserialize(deserializer).map(Some)
}

impl EnchantmentDefinition {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let definition: Self = codec::decode(value)?;
        if !(1..=1024).contains(&definition.weight)
            || !(1..=255).contains(&definition.max_level)
            || definition.anvil_cost < 0
        {
            return Err(codec::invalid(
                "enchantment definition field outside its permitted range",
            ));
        }
        validate_set(&definition.supported_items, "minecraft:item", codecs)?;
        if let Some(items) = &definition.primary_items {
            validate_set(items, "minecraft:item", codecs)?;
        }
        Ok(definition)
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "supported_items": codec::holder_json(&self.supported_items), "weight": self.weight,
            "max_level": self.max_level, "min_cost": self.min_cost, "max_cost": self.max_cost,
            "anvil_cost": self.anvil_cost, "slots": self.slots.iter().copied().map(slot_group_name).collect::<Vec<_>>(),
        });
        if let Some(items) = &self.primary_items {
            value["primary_items"] = codec::holder_json(items);
        }
        value
    }
}

#[derive(Clone, Debug)]
pub struct Enchantment {
    pub description: Component,
    pub definition: EnchantmentDefinition,
    pub exclusive_set: HolderSet,
    pub effects: Components,
}

impl Enchantment {
    pub const MAX_LEVEL: i32 = 255;

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let description = ComponentSerialization::from_json(codec::required(value, "description")?)
            .map_err(codec::invalid)?;
        let definition = EnchantmentDefinition::from_json(value, codecs)?;
        let exclusive_set = value
            .get("exclusive_set")
            .map(HolderSet::from_json)
            .transpose()?
            .unwrap_or_else(|| HolderSet::Direct(Vec::new()));
        validate_set(&exclusive_set, crate::enchantments::REGISTRY, codecs)?;
        let effects = value
            .get("effects")
            .map(|effects| Components::from_json(effects, codecs))
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            description,
            definition,
            exclusive_set,
            effects,
        })
    }

    pub fn to_json(&self) -> io::Result<Value> {
        let mut value = self.definition.to_json();
        value["description"] =
            ComponentSerialization::to_json(&self.description).map_err(codec::invalid)?;
        if !matches!(&self.exclusive_set, HolderSet::Direct(ids) if ids.is_empty()) {
            value["exclusive_set"] = codec::holder_json(&self.exclusive_set);
        }
        if !self.effects.is_empty() {
            value["effects"] = self.effects.to_json();
        }
        Ok(value)
    }

    pub fn min_level(&self) -> i32 {
        1
    }
    pub fn max_level(&self) -> i32 {
        self.definition.max_level
    }
    pub fn weight(&self) -> i32 {
        self.definition.weight
    }
    pub fn anvil_cost(&self) -> i32 {
        self.definition.anvil_cost
    }
    pub fn min_cost(&self, level: i32) -> i32 {
        self.definition.min_cost.calculate(level)
    }
    pub fn max_cost(&self, level: i32) -> i32 {
        self.definition.max_cost.calculate(level)
    }

    pub fn matching_slot(&self, slot: EquipmentSlot) -> bool {
        self.definition
            .slots
            .iter()
            .any(|&group| slot.matches(group))
    }

    pub fn is_supported_item(&self, item: &str, tags: &dyn PredicateContext) -> bool {
        self.definition
            .supported_items
            .contains(tags, "minecraft:item", item)
    }

    pub fn is_primary_item(&self, item: &str, tags: &dyn PredicateContext) -> bool {
        self.is_supported_item(item, tags)
            && self
                .definition
                .primary_items
                .as_ref()
                .is_none_or(|items| items.contains(tags, "minecraft:item", item))
    }

    pub fn are_compatible(
        left: (&str, &Self),
        right: (&str, &Self),
        tags: &dyn PredicateContext,
    ) -> bool {
        let registry = crate::enchantments::REGISTRY;
        left.0 != right.0
            && !left.1.exclusive_set.contains(tags, registry, right.0)
            && !right.1.exclusive_set.contains(tags, registry, left.0)
    }

    pub fn full_name(&self, level: i32, curse: bool) -> Component {
        let mut name = self.description.clone();
        if name.style.color.is_none() {
            name = name.with_color(TextColor::from_rgb(if curse { 0xff5555 } else { 0xaaaaaa }));
        }
        if level != 1 || self.max_level() != 1 {
            name.append_text(" ");
            name.append(Component::translatable(
                format!("enchantment.level.{level}"),
                vec![],
            ));
        }
        name
    }

    pub fn modify_value(
        &self,
        component: &str,
        context: &EnchantmentLootContext<'_>,
        random: &mut impl RandomSource,
        value: f32,
    ) -> f32 {
        self.modify_value_with(component, context, value, |effect, level, value| {
            effect.process(level, random, value)
        })
    }

    /// The caller can borrow the same random stream as the loot runtime
    /// after each requirement check.
    pub fn modify_value_with(
        &self,
        component: &str,
        context: &EnchantmentLootContext<'_>,
        value: f32,
        mut process: impl FnMut(&super::effects::EnchantmentValueEffect, i32, f32) -> f32,
    ) -> f32 {
        match self.effects.get(component) {
            Some(EffectComponent::Value(effects)) => effects
                .iter()
                .filter(|effect| effect.matches(context))
                .fold(value, |value, effect| {
                    process(&effect.effect, context.level, value)
                }),
            Some(EffectComponent::SpecialValue(effect)) => process(effect, context.level, value),
            _ => value,
        }
    }

    pub fn immune_to_damage(&self, context: &EnchantmentLootContext<'_>) -> bool {
        matches!(self.effects.get(Components::DAMAGE_IMMUNITY), Some(EffectComponent::Immunity(effects)) if effects.iter().any(|effect| effect.matches(context)))
    }

    pub fn apply_entity_effects(
        &self,
        component: &str,
        context: &EnchantmentLootContext<'_>,
        item: &mut EnchantedItemInUse<'_>,
        entity: u64,
        position: Vec3,
        world: &mut impl EffectRuntime,
    ) {
        self.apply_entity_effects_with_level(
            component, context, item, entity, position, world, Some,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep the enchantment context and caller-supplied callbacks explicit"
    )]
    pub fn apply_entity_effects_with_level(
        &self,
        component: &str,
        context: &EnchantmentLootContext<'_>,
        item: &mut EnchantedItemInUse<'_>,
        entity: u64,
        position: Vec3,
        world: &mut impl EffectRuntime,
        mut level: impl FnMut(i32) -> Option<i32>,
    ) {
        if let Some(EffectComponent::Entity(effects)) = self.effects.get(component) {
            for effect in effects {
                if effect.matches(context)
                    && let Some(level) = level(context.level)
                {
                    effect.effect.apply(level, item, entity, position, world);
                }
            }
        }
    }

    pub fn post_attack(
        &self,
        enchanted: EnchantmentTarget,
        context: &EnchantmentLootContext<'_>,
        item: &mut EnchantedItemInUse<'_>,
        mut target_id: impl FnMut(EnchantmentTarget) -> Option<u64>,
        world: &mut impl EffectRuntime,
    ) {
        if let Some(EffectComponent::PostAttack(effects)) =
            self.effects.get(Components::POST_ATTACK)
        {
            for effect in effects
                .iter()
                .filter(|effect| effect.enchanted == enchanted && effect.matches(context))
            {
                if let Some(entity) = target_id(effect.affected) {
                    effect.conditional.effect.apply(
                        context.level,
                        item,
                        entity,
                        world.entity(entity).position,
                        world,
                    );
                }
            }
        }
    }

    pub fn equipment_drop_chance(
        &self,
        enchanted: EnchantmentTarget,
        context: &EnchantmentLootContext<'_>,
        random: &mut impl RandomSource,
        chance: f32,
    ) -> f32 {
        if let Some(EffectComponent::EquipmentDrops(effects)) =
            self.effects.get(Components::EQUIPMENT_DROPS)
        {
            effects
                .iter()
                .filter(|effect| {
                    effect.enchanted == enchanted
                        && effect.affected == EnchantmentTarget::Victim
                        && effect.matches(context)
                })
                .fold(chance, |value, effect| {
                    effect
                        .conditional
                        .effect
                        .process(context.level, random, value)
                })
        } else {
            chance
        }
    }
}

/// Location effect state for one enchantment in one slot on one entity.
#[derive(Default)]
pub struct ActiveLocationEffects(Vec<(Value, EnchantmentLocationBasedEffect)>);

impl ActiveLocationEffects {
    pub fn update(
        &mut self,
        enchantment: &Enchantment,
        mut context: EnchantmentLootContext<'_>,
        item: &mut EnchantedItemInUse<'_>,
        entity: u64,
        world: &mut impl EffectRuntime,
    ) {
        let Some(slot) = item.slot else { return };
        if !enchantment.matching_slot(slot) {
            self.stop(context.level, slot, entity, world);
            return;
        }
        let Some(EffectComponent::Location(effects)) =
            enchantment.effects.get(Components::LOCATION_CHANGED)
        else {
            return;
        };
        for entry in effects {
            let key = entry.effect.to_json();
            let active = self.0.iter().position(|(value, _)| *value == key);
            context.active = Some(active.is_some());
            if entry.matches(&context) {
                if active.is_none() {
                    self.0.push((key, entry.effect.clone()));
                }
                entry.effect.on_changed_block(
                    context.level,
                    item,
                    entity,
                    world.entity(entity).position,
                    active.is_none(),
                    world,
                );
            } else if let Some(index) = active {
                self.0
                    .remove(index)
                    .1
                    .on_deactivated(context.level, slot, entity, world);
            }
        }
    }

    pub fn stop(
        &mut self,
        level: i32,
        slot: EquipmentSlot,
        entity: u64,
        world: &mut impl EffectRuntime,
    ) {
        for (_, effect) in self.0.drain(..) {
            effect.on_deactivated(level, slot, entity, world);
        }
    }
}
