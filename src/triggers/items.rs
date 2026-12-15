use super::{
    holders, id, object,
    simple::{Fields, TriggerContext},
};
use crate::{
    components::{
        ComponentValueCodec, DataComponentGetter,
        predicates::{DataComponentPredicate, HolderSet, PotionsPredicate},
    },
    nbt::Tag,
    predicates::{Ints, ItemPredicate, item::ItemView},
};
use serde_json::Value;
use std::io;

pub(super) fn item_matches(
    predicate: &Option<ItemPredicate>,
    item: ItemView<'_>,
    context: &TriggerContext<'_>,
) -> bool {
    predicate
        .as_ref()
        .is_none_or(|test| item.matches(test, context.components))
}

pub(super) fn greedy_matches<T: Copy, P>(
    predicates: &[P],
    candidates: &[T],
    mut test: impl FnMut(&P, T) -> bool,
) -> bool {
    if predicates.is_empty() {
        return true;
    }
    let mut remaining = candidates.to_vec();
    predicates.iter().all(|predicate| {
        remaining
            .iter()
            .position(|item| test(predicate, *item))
            .is_some_and(|index| {
                remaining.remove(index);
                true
            })
    })
}

fn component_int(item: ItemView<'_>, component: &str, default: i32) -> i32 {
    match item.components.get(component) {
        Some(Tag::Int(value)) => *value,
        _ => default,
    }
}

fn is_empty(item: ItemView<'_>) -> bool {
    item.count <= 0 || item.id == "minecraft:air"
}

macro_rules! item_trigger {
    ($name:ident) => {
        condition!($name { item: Option<ItemPredicate> = Fields::item });

        impl $name {
            pub fn matches(&self, context: &TriggerContext<'_>, item: ItemView<'_>) -> bool {
                item_matches(&self.item, item, context)
            }
        }
    };
}

item_trigger!(ConsumeItemTrigger);
item_trigger!(FilledBucketTrigger);
item_trigger!(ShotCrossbowTrigger);
item_trigger!(UsedTotemTrigger);
item_trigger!(UsingItemTrigger);

condition!(EnchantedItemTrigger {
    item: Option<ItemPredicate> = Fields::item,
    levels: Ints = Fields::ints,
});

impl EnchantedItemTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, item: ItemView<'_>, levels: i32) -> bool {
        item_matches(&self.item, item, context) && self.levels.matches(levels)
    }
}

condition!(ItemDurabilityTrigger {
    item: Option<ItemPredicate> = Fields::item,
    durability: Ints = Fields::ints,
    delta: Ints = Fields::ints,
});

impl ItemDurabilityTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        item: ItemView<'_>,
        new_damage: i32,
    ) -> bool {
        let max = component_int(item, "minecraft:max_damage", 0);
        let old_damage = component_int(item, "minecraft:damage", 0).max(0).min(max);
        item_matches(&self.item, item, context)
            && self.durability.matches(max.wrapping_sub(new_damage))
            && self.delta.matches(old_damage.wrapping_sub(new_damage))
    }
}

condition!(BrewedPotionTrigger {
    potion: Option<PotionsPredicate> = potion,
});

fn potion(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
) -> io::Result<Option<PotionsPredicate>> {
    fields.optional(name, |value| {
        match DataComponentPredicate::from_json("minecraft:potion_contents", value, fields.codecs)?
        {
            DataComponentPredicate::Potions(predicate) => Ok(predicate),
            _ => unreachable!("potion_contents always decodes as a potion predicate"),
        }
    })
}

impl BrewedPotionTrigger {
    /// The component view contains the PotionContents produced by brewing.
    pub fn matches(&self, context: &TriggerContext<'_>, potion: &dyn DataComponentGetter) -> bool {
        self.potion
            .as_ref()
            .is_none_or(|test| test.matches(potion, context.components))
    }
}

condition!(InventoryChangeTrigger {
    slots: InventorySlots = inventory_slots,
    items: Vec<ItemPredicate> = Fields::item_list,
});

#[derive(Clone, Copy, Debug, Default)]
pub struct InventorySlots {
    pub occupied: Ints,
    pub full: Ints,
    pub empty: Ints,
}

fn inventory_slots(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
) -> io::Result<InventorySlots> {
    Ok(fields
        .optional(name, |value| {
            let slots = Fields::new(value, fields.codecs)?;
            Ok(InventorySlots {
                occupied: slots.ints("occupied")?,
                full: slots.ints("full")?,
                empty: slots.ints("empty")?,
            })
        })?
        .unwrap_or_default())
}

/// One inventory change, with slot counts shared by all listeners for the event.
#[derive(Clone, Copy)]
pub struct InventoryChange<'a> {
    inventory: &'a [ItemView<'a>],
    changed: ItemView<'a>,
    occupied: i32,
    full: i32,
    empty: i32,
}

impl<'a> InventoryChange<'a> {
    pub fn new(inventory: &'a [ItemView<'a>], changed: ItemView<'a>) -> Self {
        let mut event = Self {
            inventory,
            changed,
            occupied: 0,
            full: 0,
            empty: 0,
        };
        for &item in inventory {
            if is_empty(item) {
                event.empty += 1;
            } else {
                event.occupied += 1;
                if item.count >= component_int(item, "minecraft:max_stack_size", 1) {
                    event.full += 1;
                }
            }
        }
        event
    }
}

impl InventoryChangeTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, event: InventoryChange<'_>) -> bool {
        if !self.slots.occupied.matches(event.occupied)
            || !self.slots.full.matches(event.full)
            || !self.slots.empty.matches(event.empty)
        {
            return false;
        }

        match self.items.as_slice() {
            [] => true,
            [test] => !is_empty(event.changed) && event.changed.matches(test, context.components),
            tests => {
                let mut remaining: Vec<_> = tests.iter().collect();
                for &item in event.inventory {
                    if remaining.is_empty() {
                        break;
                    }
                    if !is_empty(item) {
                        // An entire stack may satisfy several independent inventory predicates.
                        remaining.retain(|test| !item.matches(test, context.components));
                    }
                }
                remaining.is_empty()
            }
        }
    }
}

const RECIPE: &str = "minecraft:recipe";
const LOOT_TABLE: &str = "minecraft:loot_table";

fn keyed_holders(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
    registry: &str,
    inline: impl Fn(&Value) -> io::Result<()>,
) -> io::Result<HolderSet> {
    let value = fields.required(name)?;
    // Direct (inline) holders have no resource key, so none can match an event key.
    if let Some(entries) = value.as_array() {
        if entries.first().is_some_and(Value::is_object) {
            for entry in entries {
                inline(entry)?;
            }
            return Ok(HolderSet::Direct(Vec::new()));
        }
    } else if value.is_object() {
        inline(value)?;
        return Ok(HolderSet::Direct(Vec::new()));
    }
    holders(value, registry, fields.codecs)
}

fn recipes(fields: &Fields<'_, impl ComponentValueCodec>, name: &str) -> io::Result<HolderSet> {
    keyed_holders(fields, name, RECIPE, |value| {
        let serializer = id(Fields::new(value, fields.codecs)?.required("type")?)?;
        fields
            .codecs
            .validate_holder("minecraft:recipe_serializer", &serializer, false)
    })
}

fn loot_tables(fields: &Fields<'_, impl ComponentValueCodec>, name: &str) -> io::Result<HolderSet> {
    keyed_holders(fields, name, LOOT_TABLE, |value| {
        let definition = Fields::new(value, fields.codecs)?;
        definition.id("type")?;
        definition.id("random_sequence")?;
        definition.optional("pools", |value| {
            super::list(value, |pool| object(pool).map(drop))
        })?;
        Ok(())
    })
}

condition!(RecipeUnlockedTrigger {
    recipes: HolderSet = recipes
});
condition!(RecipeCraftedTrigger {
    recipes: HolderSet = recipes,
    ingredients: Vec<ItemPredicate> = Fields::item_list,
});
condition!(LootTableTrigger {
    loot_tables: HolderSet = loot_tables
});

impl RecipeUnlockedTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, recipe: &str) -> bool {
        self.recipes.contains(context.components, RECIPE, recipe)
    }
}

impl RecipeCraftedTrigger {
    pub fn matches(
        &self,
        context: &TriggerContext<'_>,
        recipe: &str,
        used: &[ItemView<'_>],
    ) -> bool {
        self.recipes.contains(context.components, RECIPE, recipe)
            && greedy_matches(&self.ingredients, used, |test, item| {
                item.matches(test, context.components)
            })
    }
}

impl LootTableTrigger {
    pub fn matches(&self, context: &TriggerContext<'_>, table: &str) -> bool {
        self.loot_tables
            .contains(context.components, LOOT_TABLE, table)
    }
}
