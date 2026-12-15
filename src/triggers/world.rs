use super::{
    items::item_matches,
    loot::{LootCondition, LootContext},
    simple::{Fields, TriggerContext},
};
use crate::{
    components::{ComponentValueCodec, predicates::HolderSet},
    predicates::{
        DistancePredicate, Doubles, Ints, ItemPredicate, LocationPredicate,
        StatePropertiesPredicate,
        entity::{EntityContext, EntityView},
        item::ItemView,
        world::{BlockPos, Position, StateKind},
    },
    registry::BlockState,
};
use std::io;

const BLOCK: &str = "minecraft:block";

fn blocks(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<HolderSet>> {
    fields.holders(name, BLOCK)
}

fn state(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<StatePropertiesPredicate>> {
    fields.optional(name, StatePropertiesPredicate::from_json)
}

fn block_matches(
    blocks: &Option<HolderSet>,
    state: &Option<StatePropertiesPredicate>,
    context: &TriggerContext<'_>,
    block: &BlockState,
) -> bool {
    blocks
        .as_ref()
        .is_none_or(|ids| ids.contains(context.components, BLOCK, &block.name))
        && state.as_ref().is_none_or(|test| {
            test.matches(block, |property| {
                context
                    .world
                    .property_domain(StateKind::Block, block, property)
            })
        })
}

macro_rules! block_trigger {
    ($name:ident) => {
        condition!($name {
            blocks: Option<HolderSet> = blocks,
            state: Option<StatePropertiesPredicate> = state,
        });

        impl $name {
            pub fn matches(&self, context: &TriggerContext<'_>, block: &BlockState) -> bool {
                block_matches(&self.blocks, &self.state, context, block)
            }
        }
    };
}

block_trigger!(EnterBlockTrigger);
block_trigger!(SlideDownBlockTrigger);

condition!(BeeNestDestroyedTrigger {
    blocks: Option<HolderSet> = blocks,
    state: Option<StatePropertiesPredicate> = state,
    item: Option<ItemPredicate> = Fields::item,
    num_bees_inside: Ints = Fields::ints,
});

impl BeeNestDestroyedTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        block: &BlockState,
        item: ItemView<'_>,
        bees: i32,
    ) -> bool {
        block_matches(&self.blocks, &self.state, context, block)
            && item_matches(&self.item, item, context)
            && self.num_bees_inside.matches(bees)
    }
}

fn location_matches(
    predicate: &Option<LootCondition>,
    context: &TriggerContext<'_>,
    pos: BlockPos,
    tool: Option<ItemView<'_>>,
) -> bool {
    predicate.as_ref().is_none_or(|test| {
        test.matches(
            &LootContext {
                context: EntityContext {
                    origin: Some(pos.map(|axis| f64::from(axis) + 0.5)),
                    world: context.world,
                    components: context.components,
                },
                entity: Some(context.player),
                block: Some(context.world.block_state(pos)),
                block_entity: tool.and_then(|_| context.world.block_entity(pos)),
                tool,
            },
            context.loot,
        )
    })
}

macro_rules! tool_location_trigger {
    ($name:ident) => {
        condition!($name { location: Option<LootCondition> = Fields::loot });
        impl $name {
            pub fn matches(
                &self, context: &TriggerContext<'_>, pos: BlockPos, tool: ItemView<'_>,
            ) -> bool {
                location_matches(&self.location, context, pos, Some(tool))
            }
        }
    };
}

tool_location_trigger!(AnyBlockInteractionTrigger);
tool_location_trigger!(ItemUsedOnLocationTrigger);

condition!(DefaultBlockInteractionTrigger { location: Option<LootCondition> = Fields::loot });

impl DefaultBlockInteractionTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, pos: BlockPos) -> bool {
        location_matches(&self.location, context, pos, None)
    }
}

condition!(ChangeDimensionTrigger {
    from: Option<String> = Fields::id,
    to: Option<String> = Fields::id,
});

impl ChangeDimensionTrigger {
    pub fn matches(&self, _context: &TriggerContext<'_>, from: &str, to: &str) -> bool {
        self.from.as_deref().is_none_or(|id| id == from)
            && self.to.as_deref().is_none_or(|id| id == to)
    }
}

fn start_position(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<LocationPredicate>> {
    fields.optional(name, |value| {
        LocationPredicate::from_json(value, fields.codecs)
    })
}

fn distance(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<DistancePredicate>> {
    fields.optional(name, DistancePredicate::from_json)
}

fn travel_matches(
    location: &Option<LocationPredicate>,
    distance: &Option<DistancePredicate>,
    context: &TriggerContext<'_>,
    start: Position,
) -> bool {
    location
        .as_ref()
        .is_none_or(|test| test.matches(context.world, start, context.components))
        && distance
            .as_ref()
            .is_none_or(|test| test.matches(start, context.player.position()))
}

condition!(DistanceTrigger {
    start_position: Option<LocationPredicate> = start_position,
    distance: Option<DistancePredicate> = distance,
});
condition!(FallAfterExplosionTrigger {
    start_position: Option<LocationPredicate> = start_position,
    distance: Option<DistancePredicate> = distance,
    cause: Option<LootCondition> = Fields::loot,
});

impl DistanceTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, start: Position) -> bool {
        travel_matches(&self.start_position, &self.distance, context, start)
    }
}

impl FallAfterExplosionTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        start: Position,
        cause: Option<&dyn EntityView>,
    ) -> bool {
        travel_matches(&self.start_position, &self.distance, context, start)
            && context.optional_entity_matches(&self.cause, cause)
    }
}

condition!(LevitationTrigger {
    distance: Option<DistancePredicate> = distance,
    duration: Ints = Fields::ints,
});

impl LevitationTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, start: Position, duration: i32) -> bool {
        self.distance
            .as_ref()
            .is_none_or(|test| test.matches(start, context.player.position()))
            && self.duration.matches(duration)
    }
}

condition!(ConstructBeaconTrigger {
    level: Ints = Fields::ints
});

impl ConstructBeaconTrigger {
    pub fn matches(&self, _context: &TriggerContext<'_>, levels: i32) -> bool {
        self.level.matches(levels)
    }
}

condition!(TargetBlockTrigger {
    signal_strength: Ints = Fields::ints,
    projectile: Option<LootCondition> = Fields::loot,
});

impl TargetBlockTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        projectile: &dyn EntityView,
        _hit: Position,
        strength: i32,
    ) -> bool {
        self.signal_strength.matches(strength)
            && context.entity_matches(&self.projectile, Some(projectile))
    }
}

condition!(UsedEnderEyeTrigger {
    distance: Doubles = |fields: &Fields<'_, _>, name| {
        fields
            .optional(name, Doubles::from_json)
            .map(Option::unwrap_or_default)
    },
});

impl UsedEnderEyeTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, feature: BlockPos) -> bool {
        let [x, _, z] = context.player.position();
        let dx = x - f64::from(feature[0]);
        let dz = z - f64::from(feature[2]);
        self.distance.matches_squared(dx * dx + dz * dz)
    }
}
