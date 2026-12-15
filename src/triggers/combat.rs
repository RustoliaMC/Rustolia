use super::{
    invalid,
    items::greedy_matches,
    loot::{LootCondition, LootContext},
    simple::{Fields, TriggerContext},
};
use crate::predicates::{
    DamagePredicate, DamageSourcePredicate, Ints, ItemPredicate, damage::DamageSourceView,
    entity::EntityView, item::ItemView,
};
use std::{collections::HashSet, io};

condition!(KilledTrigger {
    entity: Option<LootCondition> = Fields::loot,
    killing_blow: Option<DamageSourcePredicate> = |fields: &Fields<'_, _>, name| {
        fields.optional(name, |value| DamageSourcePredicate::from_json(value, fields.codecs))
    },
});

impl KilledTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        entity: &dyn EntityView,
        source: &DamageSourceView<'_>,
    ) -> bool {
        self.killing_blow
            .as_ref()
            .is_none_or(|test| test.matches(&context.entity_context(), source))
            && context.entity_matches(&self.entity, Some(entity))
    }
}

condition!(KilledByArrowTrigger {
    victims: Vec<LootCondition> = Fields::loot_list,
    unique_entity_types: Ints = Fields::ints,
    fired_from_weapon: Option<ItemPredicate> = Fields::item,
});

impl KilledByArrowTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        victims: &[&dyn EntityView],
        weapon: Option<ItemView<'_>>,
    ) -> bool {
        self.fired_from_weapon
            .as_ref()
            .is_none_or(|test| weapon.is_some_and(|item| item.matches(test, context.components)))
            && greedy_matches(&self.victims, victims, |test, victim| {
                test.matches(
                    &LootContext::for_entity(context, Some(victim)),
                    context.loot,
                )
            })
            && self.unique_entity_types.matches(
                victims
                    .iter()
                    .map(|victim| victim.entity_type())
                    .collect::<HashSet<_>>()
                    .len() as i32,
            )
    }
}

condition!(EntityHurtPlayerTrigger { damage: Option<DamagePredicate> = damage_predicate });
condition!(PlayerHurtEntityTrigger {
    damage: Option<DamagePredicate> = damage_predicate,
    entity: Option<LootCondition> = Fields::loot,
});

fn damage_predicate(
    fields: &Fields<'_, impl crate::components::ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<DamagePredicate>> {
    fields.optional(name, |value| {
        DamagePredicate::from_json(value, fields.codecs)
    })
}

pub struct Hurt<'a> {
    pub source: DamageSourceView<'a>,
    pub original_damage: f32,
    pub actual_damage: f32,
    pub blocked: bool,
}

impl Hurt<'_> {
    fn matches(&self, predicate: &Option<DamagePredicate>, context: &TriggerContext<'_>) -> bool {
        predicate.as_ref().is_none_or(|test| {
            test.matches(
                &context.entity_context(),
                &self.source,
                self.original_damage,
                self.actual_damage,
                self.blocked,
            )
        })
    }
}

impl EntityHurtPlayerTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, hurt: &Hurt<'_>) -> bool {
        hurt.matches(&self.damage, context)
    }
}

impl PlayerHurtEntityTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        victim: &dyn EntityView,
        hurt: &Hurt<'_>,
    ) -> bool {
        hurt.matches(&self.damage, context) && context.entity_matches(&self.entity, Some(victim))
    }
}

condition!(SpearMobsTrigger { count: Option<i32> = positive_count });

fn positive_count(
    fields: &Fields<'_, impl crate::components::ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<i32>> {
    let count = fields.decoded::<i32>(name)?;
    if count.is_some_and(|count| count <= 0) {
        return Err(invalid("count must be positive"));
    }
    Ok(count)
}

impl SpearMobsTrigger {
    pub fn matches(&self, _context: &TriggerContext<'_>, count: i32) -> bool {
        self.count.is_none_or(|minimum| count >= minimum)
    }
}
