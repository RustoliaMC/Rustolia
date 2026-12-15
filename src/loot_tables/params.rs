//! Typed loot parameters and the vanilla context-key sets.

use super::{
    codec::{id, invalid},
    predicates,
    table::{LootRegistry, LootStack},
};
use crate::{
    chat::Component,
    components::{DataComponentGetter, DataComponentMap},
    environment_attributes::{AttributeValue, EnvironmentAttribute, Position},
    loot_providers::{Evaluation, ProviderContext, number::ProviderCondition},
    nbt::{Compound, Tag},
    predicates::{
        damage::DamageSourceView,
        entity::{EntityContext, EntityView},
        item::ItemView,
        world::BlockEntityView,
    },
    random::RandomSource,
    registry::BlockState,
    triggers::loot::EntityTarget,
};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    io,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LootContextParams {
    ThisEntity,
    InteractingEntity,
    TargetEntity,
    LastDamagePlayer,
    DamageSource,
    AttackingEntity,
    DirectAttackingEntity,
    Origin,
    BlockState,
    BlockEntity,
    Tool,
    ExplosionRadius,
    EnchantmentLevel,
    EnchantmentActive,
    AdditionalCostComponentAllowed,
    Container,
}

impl LootContextParams {
    pub const fn id(self) -> &'static str {
        match self {
            Self::ThisEntity => "minecraft:this_entity",
            Self::InteractingEntity => "minecraft:interacting_entity",
            Self::TargetEntity => "minecraft:target_entity",
            Self::LastDamagePlayer => "minecraft:last_damage_player",
            Self::DamageSource => "minecraft:damage_source",
            Self::AttackingEntity => "minecraft:attacking_entity",
            Self::DirectAttackingEntity => "minecraft:direct_attacking_entity",
            Self::Origin => "minecraft:origin",
            Self::BlockState => "minecraft:block_state",
            Self::BlockEntity => "minecraft:block_entity",
            Self::Tool => "minecraft:tool",
            Self::ExplosionRadius => "minecraft:explosion_radius",
            Self::EnchantmentLevel => "minecraft:enchantment_level",
            Self::EnchantmentActive => "minecraft:enchantment_active",
            Self::AdditionalCostComponentAllowed => "minecraft:additional_cost_component_allowed",
            Self::Container => "minecraft:container",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamSet {
    pub id: &'static str,
    pub required: &'static [LootContextParams],
    pub optional: &'static [LootContextParams],
}

impl ParamSet {
    pub fn allows(self, key: LootContextParams) -> bool {
        self.required.contains(&key) || self.optional.contains(&key)
    }

    pub fn validate(self, keys: impl IntoIterator<Item = LootContextParams>) -> io::Result<()> {
        let mut missing = self.required.to_vec();
        for key in keys {
            if !self.allows(key) {
                return Err(invalid(format!(
                    "parameter {} is not allowed in {}",
                    key.id(),
                    self.id
                )));
            }
            missing.retain(|required| *required != key);
        }
        if let Some(key) = missing.first() {
            return Err(invalid(format!(
                "missing parameter {} in {}",
                key.id(),
                self.id
            )));
        }
        Ok(())
    }
}

pub struct LootContextParamSets;

impl LootContextParamSets {
    pub const EMPTY: ParamSet = ParamSet {
        id: "minecraft:empty",
        required: &[],
        optional: &[],
    };
    pub const ALL_PARAMS: ParamSet = ParamSet {
        id: "minecraft:generic",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::LastDamagePlayer,
            LootContextParams::DamageSource,
            LootContextParams::AttackingEntity,
            LootContextParams::DirectAttackingEntity,
            LootContextParams::Origin,
            LootContextParams::BlockState,
            LootContextParams::BlockEntity,
            LootContextParams::Tool,
            LootContextParams::ExplosionRadius,
            LootContextParams::AdditionalCostComponentAllowed,
            LootContextParams::Container,
            LootContextParams::InteractingEntity,
            LootContextParams::TargetEntity,
            LootContextParams::EnchantmentActive,
            LootContextParams::EnchantmentLevel,
        ],
        optional: &[],
    };
    pub const CHEST: ParamSet = ParamSet {
        id: "minecraft:chest",
        required: &[LootContextParams::Origin],
        optional: &[LootContextParams::ThisEntity],
    };
    pub const COMMAND: ParamSet = ParamSet {
        id: "minecraft:command",
        required: &[LootContextParams::Origin],
        optional: &[LootContextParams::ThisEntity],
    };
    pub const COMMAND_SLOT_SOURCE: ParamSet = ParamSet {
        id: "minecraft:command_slot_source",
        required: &[LootContextParams::Origin, LootContextParams::Container],
        optional: &[LootContextParams::ThisEntity],
    };
    pub const COMMAND_COMPUTE_DEFAULT: ParamSet = ParamSet {
        id: "minecraft:command_compute_default",
        required: &[LootContextParams::Origin],
        optional: &[LootContextParams::ThisEntity],
    };
    pub const COMMAND_COMPUTE_POSITION: ParamSet = ParamSet {
        id: "minecraft:command_compute_position",
        required: &[LootContextParams::Origin, LootContextParams::BlockState],
        optional: &[
            LootContextParams::ThisEntity,
            LootContextParams::BlockEntity,
        ],
    };
    pub const COMMAND_COMPUTE_ENTITY: ParamSet = ParamSet {
        id: "minecraft:command_compute_entity",
        required: &[LootContextParams::Origin, LootContextParams::TargetEntity],
        optional: &[LootContextParams::ThisEntity],
    };
    pub const SELECTOR: ParamSet = ParamSet {
        id: "minecraft:selector",
        required: &[LootContextParams::Origin, LootContextParams::ThisEntity],
        optional: &[],
    };
    pub const VILLAGER_TRADE: ParamSet = ParamSet {
        id: "minecraft:villager_trade",
        required: &[
            LootContextParams::Origin,
            LootContextParams::ThisEntity,
            LootContextParams::AdditionalCostComponentAllowed,
        ],
        optional: &[],
    };
    pub const FISHING: ParamSet = ParamSet {
        id: "minecraft:fishing",
        required: &[LootContextParams::Origin, LootContextParams::Tool],
        optional: &[LootContextParams::ThisEntity],
    };
    pub const ENTITY: ParamSet = ParamSet {
        id: "minecraft:entity",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::Origin,
            LootContextParams::DamageSource,
        ],
        optional: &[
            LootContextParams::AttackingEntity,
            LootContextParams::DirectAttackingEntity,
            LootContextParams::LastDamagePlayer,
        ],
    };
    pub const EQUIPMENT: ParamSet = ParamSet {
        id: "minecraft:equipment",
        required: &[LootContextParams::Origin, LootContextParams::ThisEntity],
        optional: &[],
    };
    pub const ARCHAEOLOGY: ParamSet = ParamSet {
        id: "minecraft:archaeology",
        required: &[
            LootContextParams::Origin,
            LootContextParams::ThisEntity,
            LootContextParams::Tool,
        ],
        optional: &[],
    };
    pub const GIFT: ParamSet = ParamSet {
        id: "minecraft:gift",
        required: &[LootContextParams::Origin, LootContextParams::ThisEntity],
        optional: &[],
    };
    pub const PIGLIN_BARTER: ParamSet = ParamSet {
        id: "minecraft:barter",
        required: &[LootContextParams::ThisEntity],
        optional: &[],
    };
    pub const VAULT: ParamSet = ParamSet {
        id: "minecraft:vault",
        required: &[LootContextParams::Origin],
        optional: &[LootContextParams::ThisEntity, LootContextParams::Tool],
    };
    pub const ADVANCEMENT_REWARD: ParamSet = ParamSet {
        id: "minecraft:advancement_reward",
        required: &[LootContextParams::ThisEntity, LootContextParams::Origin],
        optional: &[],
    };
    pub const ADVANCEMENT_ENTITY: ParamSet = ParamSet {
        id: "minecraft:advancement_entity",
        required: &[LootContextParams::ThisEntity, LootContextParams::Origin],
        optional: &[],
    };
    pub const ADVANCEMENT_LOCATION: ParamSet = ParamSet {
        id: "minecraft:advancement_location",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::Origin,
            LootContextParams::Tool,
            LootContextParams::BlockState,
        ],
        optional: &[LootContextParams::BlockEntity],
    };
    pub const BLOCK_USE: ParamSet = ParamSet {
        id: "minecraft:block_use",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::Origin,
            LootContextParams::BlockState,
        ],
        optional: &[],
    };
    pub const BLOCK: ParamSet = ParamSet {
        id: "minecraft:block",
        required: &[
            LootContextParams::BlockState,
            LootContextParams::Origin,
            LootContextParams::Tool,
        ],
        optional: &[
            LootContextParams::ThisEntity,
            LootContextParams::BlockEntity,
            LootContextParams::ExplosionRadius,
        ],
    };
    pub const SHEARING: ParamSet = ParamSet {
        id: "minecraft:shearing",
        required: &[
            LootContextParams::Origin,
            LootContextParams::ThisEntity,
            LootContextParams::Tool,
        ],
        optional: &[],
    };
    pub const ENTITY_INTERACT: ParamSet = ParamSet {
        id: "minecraft:entity_interact",
        required: &[LootContextParams::TargetEntity, LootContextParams::Tool],
        optional: &[LootContextParams::InteractingEntity],
    };
    pub const BLOCK_INTERACT: ParamSet = ParamSet {
        id: "minecraft:block_interact",
        required: &[LootContextParams::BlockState, LootContextParams::Origin],
        optional: &[
            LootContextParams::BlockEntity,
            LootContextParams::InteractingEntity,
            LootContextParams::Tool,
        ],
    };
    pub const CONTAINER_PROCESS: ParamSet = ParamSet {
        id: "minecraft:container_process",
        required: &[
            LootContextParams::BlockEntity,
            LootContextParams::BlockState,
            LootContextParams::Container,
            LootContextParams::Origin,
        ],
        optional: &[],
    };
    pub const ENCHANTED_DAMAGE: ParamSet = ParamSet {
        id: "minecraft:enchanted_damage",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::EnchantmentLevel,
            LootContextParams::Origin,
            LootContextParams::DamageSource,
        ],
        optional: &[
            LootContextParams::DirectAttackingEntity,
            LootContextParams::AttackingEntity,
        ],
    };
    pub const ENCHANTED_ITEM: ParamSet = ParamSet {
        id: "minecraft:enchanted_item",
        required: &[LootContextParams::Tool, LootContextParams::EnchantmentLevel],
        optional: &[],
    };
    pub const ENCHANTED_LOCATION: ParamSet = ParamSet {
        id: "minecraft:enchanted_location",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::EnchantmentLevel,
            LootContextParams::Origin,
            LootContextParams::EnchantmentActive,
        ],
        optional: &[],
    };
    pub const ENCHANTED_ENTITY: ParamSet = ParamSet {
        id: "minecraft:enchanted_entity",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::EnchantmentLevel,
            LootContextParams::Origin,
        ],
        optional: &[],
    };
    pub const HIT_BLOCK: ParamSet = ParamSet {
        id: "minecraft:hit_block",
        required: &[
            LootContextParams::ThisEntity,
            LootContextParams::EnchantmentLevel,
            LootContextParams::Origin,
            LootContextParams::BlockState,
        ],
        optional: &[],
    };
    pub const VALUES: &[ParamSet] = &[
        Self::EMPTY,
        Self::ALL_PARAMS,
        Self::CHEST,
        Self::COMMAND,
        Self::COMMAND_SLOT_SOURCE,
        Self::COMMAND_COMPUTE_DEFAULT,
        Self::COMMAND_COMPUTE_POSITION,
        Self::COMMAND_COMPUTE_ENTITY,
        Self::SELECTOR,
        Self::VILLAGER_TRADE,
        Self::FISHING,
        Self::ENTITY,
        Self::EQUIPMENT,
        Self::ARCHAEOLOGY,
        Self::GIFT,
        Self::PIGLIN_BARTER,
        Self::VAULT,
        Self::ADVANCEMENT_REWARD,
        Self::ADVANCEMENT_ENTITY,
        Self::ADVANCEMENT_LOCATION,
        Self::BLOCK_USE,
        Self::BLOCK,
        Self::SHEARING,
        Self::ENTITY_INTERACT,
        Self::BLOCK_INTERACT,
        Self::CONTAINER_PROCESS,
        Self::ENCHANTED_DAMAGE,
        Self::ENCHANTED_ITEM,
        Self::ENCHANTED_LOCATION,
        Self::ENCHANTED_ENTITY,
        Self::HIT_BLOCK,
    ];
    pub fn get(name: &str) -> io::Result<ParamSet> {
        let name = id(name)?;
        Self::VALUES
            .iter()
            .copied()
            .find(|set| set.id == name)
            .ok_or_else(|| invalid(format!("unknown loot parameter set {name}")))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum LootContextArg {
    Entity(EntityTarget),
    BlockEntity,
    Tool,
}

impl LootContextArg {
    pub fn entity(name: &str) -> io::Result<EntityTarget> {
        Ok(match name {
            "this" => EntityTarget::This,
            "attacker" => EntityTarget::Attacker,
            "direct_attacker" => EntityTarget::DirectAttacker,
            "attacking_player" => EntityTarget::AttackingPlayer,
            "target_entity" => EntityTarget::TargetEntity,
            "interacting_entity" => EntityTarget::InteractingEntity,
            _ => return Err(invalid(format!("unknown entity target {name}"))),
        })
    }

    pub fn from_name(name: &str) -> io::Result<Self> {
        match name {
            "block_entity" => Ok(Self::BlockEntity),
            "tool" => Ok(Self::Tool),
            _ => Self::entity(name).map(Self::Entity),
        }
    }

    pub const fn parameter(self) -> LootContextParams {
        use LootContextParams::*;
        match self {
            Self::Entity(target) => match target {
                EntityTarget::This => ThisEntity,
                EntityTarget::Attacker => AttackingEntity,
                EntityTarget::DirectAttacker => DirectAttackingEntity,
                EntityTarget::AttackingPlayer => LastDamagePlayer,
                EntityTarget::TargetEntity => TargetEntity,
                EntityTarget::InteractingEntity => InteractingEntity,
            },
            Self::BlockEntity => BlockEntity,
            Self::Tool => Tool,
        }
    }

    pub fn components<'a>(self, params: &'a LootParams<'_>) -> Option<&'a dyn DataComponentGetter> {
        match self {
            Self::Entity(target) => params.entity(target).map(EntityView::components),
            Self::BlockEntity => params.block_entity().map(BlockEntityView::components),
            Self::Tool => params.tool().map(|item| item.components),
        }
    }
}

pub enum LootParam<'a> {
    Entity(EntityTarget, &'a dyn EntityView),
    DamageSource(DamageSourceView<'a>),
    Origin(Position),
    BlockState(&'a BlockState),
    BlockEntity(&'a dyn BlockEntityView),
    Tool(ItemView<'a>),
    ExplosionRadius(f32),
    EnchantmentLevel(i32),
    EnchantmentActive(bool),
    AdditionalCostComponentAllowed,
    Container(&'a [LootStack]),
}

impl LootParam<'_> {
    pub fn key(&self) -> LootContextParams {
        use LootContextParams::*;
        match self {
            Self::Entity(target, _) => LootContextArg::Entity(*target).parameter(),
            Self::DamageSource(_) => DamageSource,
            Self::Origin(_) => Origin,
            Self::BlockState(_) => BlockState,
            Self::BlockEntity(_) => BlockEntity,
            Self::Tool(_) => Tool,
            Self::ExplosionRadius(_) => ExplosionRadius,
            Self::EnchantmentLevel(_) => EnchantmentLevel,
            Self::EnchantmentActive(_) => EnchantmentActive,
            Self::AdditionalCostComponentAllowed => AdditionalCostComponentAllowed,
            Self::Container(_) => Container,
        }
    }
}

/// Server-owned services used by loot generation.
pub trait LootWorld {
    fn entity_context(&self, origin: Option<Position>) -> EntityContext<'_>;
    fn item_components(&self, _id: &str) -> DataComponentMap {
        DataComponentMap::default()
    }
    fn item_enabled(&self, _id: &str) -> bool {
        true
    }
    fn can_fit_in_container(&self, _id: &str) -> bool {
        true
    }
    fn shares_block_property(&self, _source: &str, _actual: &str, _property: &str) -> bool {
        false
    }
    fn use_alternative_luck_formula(&self) -> bool {
        false
    }
    fn split_overstacked_loot(&self) -> bool {
        true
    }
    fn storage(&self, _id: &str) -> Option<&Compound> {
        None
    }
    fn weather(&self) -> (bool, bool) {
        (false, false)
    }
    fn clock_ticks(&self, _clock: &str) -> Option<i64> {
        None
    }
    fn score_holder<'a>(&'a self, _entity: &'a dyn EntityView) -> Option<&'a str> {
        None
    }
    fn score(&self, _holder: &str, _objective: &str) -> Option<i32> {
        None
    }
    fn attribute(
        &self,
        attribute: &EnvironmentAttribute,
        _origin: Option<Position>,
    ) -> AttributeValue {
        attribute.default_value()
    }
    fn block_entity_components<'a>(
        &self,
        entity: &'a dyn BlockEntityView,
    ) -> &'a dyn DataComponentGetter {
        entity.components()
    }
    fn copy_name(
        &self,
        source: LootContextArg,
        params: &LootParams<'_>,
    ) -> Option<Option<Component>> {
        let components = source.components(params)?;
        components
            .get("minecraft:custom_name")
            .map(|tag| crate::chat::ComponentSerialization::from_nbt(tag).ok())
    }
    fn profile(&self, _entity: &dyn EntityView) -> Option<Tag> {
        None
    }
    fn resolve_text(&self, text: &Component, _target: Option<&dyn EntityView>) -> Component {
        text.clone()
    }
    fn smelt(&self, _item: &LootStack) -> Option<LootStack> {
        None
    }
    fn slots(&self, _source: &Value, _params: &LootParams<'_>) -> Option<Vec<LootStack>> {
        None
    }
    fn block_entity_slots(&self, _entity: &dyn BlockEntityView, _slots: &[u16]) -> Vec<LootStack> {
        Vec::new()
    }
    fn exploration_map(&self, _stack: &mut LootStack, _options: &Value, _params: &LootParams<'_>) {}
}

pub type DynamicDrop<'a> = Box<dyn Fn(&mut Vec<LootStack>) + 'a>;

pub struct LootParams<'a> {
    pub world: &'a dyn LootWorld,
    pub registry: &'a LootRegistry,
    pub luck: f32,
    values: BTreeMap<LootContextParams, LootParam<'a>>,
    dynamic_drops: BTreeMap<String, DynamicDrop<'a>>,
    pub(super) active_predicates: RefCell<HashSet<String>>,
}

impl<'a> LootParams<'a> {
    pub fn builder(world: &'a dyn LootWorld, registry: &'a LootRegistry) -> LootParamsBuilder<'a> {
        LootParamsBuilder(Self {
            world,
            registry,
            luck: 0.0,
            values: BTreeMap::new(),
            dynamic_drops: BTreeMap::new(),
            active_predicates: RefCell::default(),
        })
    }

    pub fn get(&self, key: LootContextParams) -> Option<&LootParam<'a>> {
        self.values.get(&key)
    }
    pub fn entity(&self, target: EntityTarget) -> Option<&'a dyn EntityView> {
        match self.get(LootContextArg::Entity(target).parameter()) {
            Some(LootParam::Entity(_, value)) => Some(*value),
            _ => None,
        }
    }
    pub fn origin(&self) -> Option<Position> {
        match self.get(LootContextParams::Origin) {
            Some(LootParam::Origin(value)) => Some(*value),
            _ => None,
        }
    }
    pub fn block_entity(&self) -> Option<&'a dyn BlockEntityView> {
        match self.get(LootContextParams::BlockEntity) {
            Some(LootParam::BlockEntity(value)) => Some(*value),
            _ => None,
        }
    }
    pub fn block(&self) -> Option<&'a BlockState> {
        match self.get(LootContextParams::BlockState) {
            Some(LootParam::BlockState(value)) => Some(*value),
            _ => None,
        }
    }
    pub fn tool(&self) -> Option<ItemView<'a>> {
        match self.get(LootContextParams::Tool) {
            Some(LootParam::Tool(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn add_dynamic_drops(&self, id: &str, output: &mut Vec<LootStack>) {
        if let Some(drop) = self.dynamic_drops.get(id) {
            drop(output);
        }
    }
}

pub struct LootParamsBuilder<'a>(LootParams<'a>);

impl<'a> LootParamsBuilder<'a> {
    pub fn with(mut self, value: LootParam<'a>) -> Self {
        self.0.values.insert(value.key(), value);
        self
    }

    pub fn without(mut self, key: LootContextParams) -> Self {
        self.0.values.remove(&key);
        self
    }

    pub fn with_luck(mut self, luck: f32) -> Self {
        self.0.luck = luck;
        self
    }

    pub fn with_dynamic_drop(mut self, name: &str, drop: DynamicDrop<'a>) -> io::Result<Self> {
        let name = id(name)?;
        if self.0.dynamic_drops.insert(name.clone(), drop).is_some() {
            return Err(invalid(format!("duplicate dynamic drop {name}")));
        }
        Ok(self)
    }

    pub fn build(self, set: ParamSet) -> io::Result<LootParams<'a>> {
        set.validate(self.0.values.keys().copied())?;
        Ok(self.0)
    }
}

impl<R: RandomSource> ProviderContext<R> for LootParams<'_> {
    fn test_condition(
        &self,
        condition: &ProviderCondition,
        evaluation: &mut Evaluation<'_, R, Self>,
    ) -> bool {
        predicates::matches_provider_condition(condition, evaluation)
    }
    fn storage(&self, id: &str) -> Option<&Compound> {
        self.world.storage(id)
    }
    fn entity(&self, target: EntityTarget) -> Option<&dyn EntityView> {
        self.entity(target)
    }
    fn block_entity(&self) -> Option<&dyn BlockEntityView> {
        self.block_entity()
    }
    fn origin(&self) -> Option<Position> {
        self.origin()
    }
    fn score_holder(&self, target: EntityTarget) -> Option<&str> {
        self.world.score_holder(self.entity(target)?)
    }
    fn score(&self, holder: &str, objective: &str) -> Option<i32> {
        self.world.score(holder, objective)
    }
    fn enchantment_level(&self) -> Option<i32> {
        match self.get(LootContextParams::EnchantmentLevel) {
            Some(LootParam::EnchantmentLevel(value)) => Some(*value),
            _ => None,
        }
    }
    fn attribute(
        &self,
        attribute: &EnvironmentAttribute,
        origin: Option<Position>,
    ) -> AttributeValue {
        self.world.attribute(attribute, origin)
    }
}
