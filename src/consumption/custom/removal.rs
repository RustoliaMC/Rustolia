//! DataComponentPatch.PatchKey uses !id with an empty compound in NBT
//! and a second list of registry indices on the wire.
use super::*;

pub(crate) const NO_FOOD: &str = "!minecraft:food";
pub(crate) const NO_USE: &str = "!minecraft:consumable";
pub(crate) const NO_EFFECTS: &str = "!minecraft:use_effects";
pub(crate) const NO_REMAINDER: &str = "!minecraft:use_remainder";
pub(crate) const NO_COOLDOWN: &str = "!minecraft:use_cooldown";
pub(crate) const NO_PROTECTION: &str = "!minecraft:death_protection";

pub(crate) const NO_OMINOUS_AMPLIFIER: &str = "!minecraft:ominous_bottle_amplifier";

pub(crate) const KEYS: [&str; 7] = [
    NO_FOOD,
    NO_USE,
    NO_EFFECTS,
    NO_REMAINDER,
    NO_COOLDOWN,
    NO_PROTECTION,
    NO_OMINOUS_AMPLIFIER,
];

pub(crate) fn key(component: &str) -> Option<&'static str> {
    Some(match component {
        FOOD => NO_FOOD,
        USE => NO_USE,
        USE_EFFECTS => NO_EFFECTS,
        REMAINDER => NO_REMAINDER,
        COOLDOWN => NO_COOLDOWN,
        DEATH_PROTECTION => NO_PROTECTION,
        Item::OMINOUS_AMPLIFIER => NO_OMINOUS_AMPLIFIER,
        _ => return None,
    })
}

/// PatchedDataComponentMap.applyPatch discards a removal for an absent
/// default. Stack templates retain these entries until materialization.
pub(crate) fn has_default(id: &str, negative: &str) -> bool {
    let Some(item) = id.strip_prefix("minecraft:") else {
        return false;
    };
    match negative {
        NO_EFFECTS => true,
        NO_PROTECTION => id == TOTEM,
        NO_OMINOUS_AMPLIFIER => item == "ominous_bottle",
        NO_COOLDOWN => matches!(item, "wind_charge" | "ender_pearl" | "chorus_fruit"),
        NO_REMAINDER => default_remainder(id).is_some(),
        NO_USE if matches!(item, "milk_bucket" | "potion" | "ominous_bottle") => true,
        // Items registered with Item.Properties.food also receive CONSUMABLE.
        NO_USE | NO_FOOD => matches!(
            item,
            "apple"
                | "mushroom_stew"
                | "bread"
                | "porkchop"
                | "cooked_porkchop"
                | "golden_apple"
                | "enchanted_golden_apple"
                | "cod"
                | "salmon"
                | "tropical_fish"
                | "pufferfish"
                | "cooked_cod"
                | "cooked_salmon"
                | "cookie"
                | "melon_slice"
                | "dried_kelp"
                | "beef"
                | "cooked_beef"
                | "chicken"
                | "cooked_chicken"
                | "rotten_flesh"
                | "spider_eye"
                | "carrot"
                | "potato"
                | "baked_potato"
                | "poisonous_potato"
                | "golden_carrot"
                | "pumpkin_pie"
                | "rabbit"
                | "cooked_rabbit"
                | "rabbit_stew"
                | "mutton"
                | "cooked_mutton"
                | "chorus_fruit"
                | "beetroot"
                | "beetroot_soup"
                | "suspicious_stew"
                | "sweet_berries"
                | "glow_berries"
                | "honey_bottle"
        ),
        _ => false,
    }
}
