use super::{
    items::item_matches,
    loot::{LootCondition, LootContext},
    simple::{Fields, TriggerContext},
};
use crate::predicates::{ItemPredicate, MobEffectsPredicate, entity::EntityView, item::ItemView};

condition!(BredAnimalsTrigger {
    parent: Option<LootCondition> = Fields::loot,
    partner: Option<LootCondition> = Fields::loot,
    child: Option<LootCondition> = Fields::loot,
});

impl BredAnimalsTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        parent: &dyn EntityView,
        partner: &dyn EntityView,
        child: Option<&dyn EntityView>,
    ) -> bool {
        let pair = |parent, partner| {
            context.entity_matches(&self.parent, Some(parent))
                && context.entity_matches(&self.partner, Some(partner))
        };
        (self.child.is_none()
            || child.is_some_and(|child| context.entity_matches(&self.child, Some(child))))
            && (pair(parent, partner) || pair(partner, parent))
    }
}

condition!(CuredZombieVillagerTrigger {
    zombie: Option<LootCondition> = Fields::loot,
    villager: Option<LootCondition> = Fields::loot,
});

impl CuredZombieVillagerTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        zombie: &dyn EntityView,
        villager: &dyn EntityView,
    ) -> bool {
        context.entity_matches(&self.zombie, Some(zombie))
            && context.entity_matches(&self.villager, Some(villager))
    }
}

condition!(EffectsChangedTrigger {
    effects: Option<MobEffectsPredicate> = |fields: &Fields<'_, _>, name| {
        fields.optional(name, |value| MobEffectsPredicate::from_json(value, fields.codecs))
    },
    source: Option<LootCondition> = Fields::loot,
});

impl EffectsChangedTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, source: Option<&dyn EntityView>) -> bool {
        self.effects.as_ref().is_none_or(|test| {
            context
                .player
                .living()
                .is_some_and(|player| test.matches(|id| player.effect(id)))
        }) && context.optional_entity_matches(&self.source, source)
    }
}

condition!(ChanneledLightningTrigger { victims: Vec<LootCondition> = Fields::loot_list });

impl ChanneledLightningTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, victims: &[&dyn EntityView]) -> bool {
        self.victims.iter().all(|test| {
            victims.iter().any(|&victim| {
                test.matches(
                    &LootContext::for_entity(context, Some(victim)),
                    context.loot,
                )
            })
        })
    }
}

condition!(LightningStrikeTrigger {
    lightning: Option<LootCondition> = Fields::loot,
    bystander: Option<LootCondition> = Fields::loot,
});

impl LightningStrikeTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        lightning: &dyn EntityView,
        bystanders: &[&dyn EntityView],
    ) -> bool {
        context.entity_matches(&self.lightning, Some(lightning))
            && self.bystander.as_ref().is_none_or(|test| {
                bystanders.iter().any(|&bystander| {
                    test.matches(
                        &LootContext::for_entity(context, Some(bystander)),
                        context.loot,
                    )
                })
            })
    }
}

condition!(FishingRodHookedTrigger {
    rod: Option<ItemPredicate> = Fields::item,
    entity: Option<LootCondition> = Fields::loot,
    item: Option<ItemPredicate> = Fields::item,
});

/// The hooked entity, or the bobber itself if no entity was hooked.
#[derive(Clone, Copy)]
pub struct FishingCatch<'a> {
    pub entity: &'a dyn EntityView,
    /// Stack carried by the entity if it is an ItemEntity.
    pub entity_item: Option<ItemView<'a>>,
    pub loot: &'a [ItemView<'a>],
}

impl FishingRodHookedTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        rod: ItemView<'_>,
        catch: FishingCatch<'_>,
    ) -> bool {
        item_matches(&self.rod, rod, context)
            && context.entity_matches(&self.entity, Some(catch.entity))
            && self.item.as_ref().is_none_or(|test| {
                let entity_matched = catch
                    .entity_item
                    .is_some_and(|item| item.matches(test, context.components));
                // Canvas still checks the generated loot after a matching ItemEntity.
                let loot_matched = catch
                    .loot
                    .iter()
                    .any(|item| item.matches(test, context.components));
                entity_matched || loot_matched
            })
    }
}

condition!(PickedUpItemTrigger {
    item: Option<ItemPredicate> = Fields::item,
    entity: Option<LootCondition> = Fields::loot,
});

impl PickedUpItemTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        item: ItemView<'_>,
        entity: Option<&dyn EntityView>,
    ) -> bool {
        item_matches(&self.item, item, context) && context.entity_matches(&self.entity, entity)
    }
}

condition!(PlayerInteractTrigger {
    item: Option<ItemPredicate> = Fields::item,
    entity: Option<LootCondition> = Fields::loot,
});

impl PlayerInteractTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        item: ItemView<'_>,
        entity: &dyn EntityView,
    ) -> bool {
        item_matches(&self.item, item, context)
            && context.entity_matches(&self.entity, Some(entity))
    }
}

macro_rules! entity_trigger {
    ($name:ident) => {
        condition!($name { entity: Option<LootCondition> = Fields::loot });
        impl $name {
            pub fn matches(&self, context: &TriggerContext<'_>, entity: &dyn EntityView) -> bool {
                context.entity_matches(&self.entity, Some(entity))
            }
        }
    };
}

entity_trigger!(SummonedEntityTrigger);
entity_trigger!(TameAnimalTrigger);

condition!(TradeTrigger {
    villager: Option<LootCondition> = Fields::loot,
    item: Option<ItemPredicate> = Fields::item,
});

impl TradeTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        villager: &dyn EntityView,
        item: ItemView<'_>,
    ) -> bool {
        context.entity_matches(&self.villager, Some(villager))
            && item_matches(&self.item, item, context)
    }
}
