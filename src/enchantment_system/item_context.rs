use super::{
    EnchantmentHelper, EnchantmentLootContext, EnchantmentLootRuntime, EnchantmentRegistry,
    ItemEnchantments,
};
use crate::{
    components::predicates::{HolderSet, RegistryContext},
    environment_attributes::{AttributeValue, EnvironmentAttribute},
    player_data::Item,
    predicates::{
        entity::{EntityContext, EntityView},
        item::ItemView,
        world::{BlockEntityView, BlockPos, PropertyDomain, StateKind, WorldView},
    },
    random::RandomSource,
    registry::{BlockState, RegistrySnapshot},
    triggers::loot::{LootCondition, LootContext, LootRuntime},
};
use serde_json::Value;
use std::cell::RefCell;

/// Item-only events supply a tool and enchantment level. Use the same
/// random stream for the requirements and their value effects.
pub(crate) fn modify(
    item: &Item,
    levels: &ItemEnchantments,
    registry: &RegistrySnapshot,
    definitions: &EnchantmentRegistry,
    component: &str,
    random: &mut impl RandomSource,
    mut value: f32,
) -> f32 {
    let runtime = ItemRuntime(RefCell::new(random));
    let tags = RegistryContext {
        registry,
        brewing: None,
        prototypes: &|_| None,
    };
    let world = ItemWorld(BlockState {
        name: "minecraft:air".into(),
        properties: vec![],
    });
    let mut context = EnchantmentLootContext {
        loot: LootContext {
            context: EntityContext {
                world: &world,
                components: &tags,
                origin: None,
            },
            entity: None,
            block: None,
            block_entity: None,
            tool: Some(ItemView {
                id: &item.id,
                count: i32::from(item.count),
                components: item.components(),
            }),
        },
        runtime: &runtime,
        level: 0,
        damage: None,
        active: None,
    };
    EnchantmentHelper::for_each(levels, None, definitions, |_, enchantment, level| {
        context.level = level;
        value =
            enchantment.modify_value_with(component, &context, value, |effect, level, value| {
                effect.process(level, &mut **runtime.0.borrow_mut(), value)
            });
    });
    value
}

struct ItemRuntime<'a, R>(RefCell<&'a mut R>);

impl<R: RandomSource> EnchantmentLootRuntime for ItemRuntime<'_, R> {}

impl<R: RandomSource> LootRuntime for ItemRuntime<'_, R> {
    fn condition(&self, _: &str) -> Option<&LootCondition> {
        None
    }
    fn condition_tag(&self, _: &str) -> Option<&[String]> {
        None
    }
    fn next_float(&self) -> f32 {
        self.0.borrow_mut().next_float()
    }
    fn weather(&self) -> (bool, bool) {
        (false, false)
    }
    fn clock_ticks(&self, _: &str) -> Option<i64> {
        None
    }
    fn score(&self, _: &dyn EntityView, _: &str) -> Option<i32> {
        None
    }
    fn attribute(&self, attribute: &EnvironmentAttribute, _: &LootContext<'_>) -> AttributeValue {
        attribute.default_value()
    }
    fn int_provider(&self, _: &Value, _: &LootContext<'_>) -> Option<i32> {
        None
    }
    fn float_provider(&self, _: &Value, _: &LootContext<'_>) -> Option<f32> {
        None
    }
}

struct ItemWorld(BlockState);

impl WorldView for ItemWorld {
    fn advancement_dimension(&self) -> &str {
        ""
    }
    fn is_loaded(&self, _: BlockPos) -> bool {
        false
    }
    fn block_state(&self, _: BlockPos) -> &BlockState {
        &self.0
    }
    fn fluid_state(&self, _: BlockPos) -> &BlockState {
        &self.0
    }
    fn block_entity(&self, _: BlockPos) -> Option<&dyn BlockEntityView> {
        None
    }
    fn biome(&self, _: BlockPos) -> &str {
        ""
    }
    fn has_structure_piece(&self, _: BlockPos, _: &HolderSet) -> bool {
        false
    }
    fn is_smokey(&self, _: BlockPos) -> bool {
        false
    }
    fn raw_brightness(&self, _: BlockPos) -> i32 {
        0
    }
    fn can_see_sky(&self, _: BlockPos) -> bool {
        false
    }
    fn property_domain(&self, _: StateKind, _: &BlockState, _: &str) -> Option<PropertyDomain<'_>> {
        None
    }
}
