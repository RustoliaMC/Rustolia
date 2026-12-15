use super::{Holder, ItemStack, Key};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelCost {
    pub base: i32,
    pub per_level_above_first: i32,
}
impl LevelCost {
    pub fn at(self, level: i32) -> i32 {
        self.base.wrapping_add(
            self.per_level_above_first
                .wrapping_mul(level.wrapping_sub(1)),
        )
    }
}

#[derive(Clone, Debug)]
pub struct Enchantment {
    pub description: String,
    pub translation: Option<String>,
    pub max_level: i32,
    pub min_cost: LevelCost,
    pub max_cost: LevelCost,
    pub anvil_cost: i32,
    pub weight: i32,
    pub tags: BTreeSet<Key>,
    pub supported_items: BTreeSet<Key>,
    pub primary_items: Option<BTreeSet<Key>>,
    pub exclusive_with: BTreeSet<Key>,
    pub slots: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnchantmentDisplay<'a> {
    pub description: &'a str,
    pub default_color: &'static str,
    pub level_translation_key: Option<String>,
}

pub type CraftEnchantment = Holder<Enchantment>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsupportedEnchantmentQuery {
    ItemTarget,
    Rarity,
    DamageIncrease,
    TranslationKey,
}

impl CraftEnchantment {
    pub fn start_level(&self) -> i32 {
        1
    }
    pub fn can_enchant(&self, stack: &ItemStack) -> bool {
        self.value.supported_items.contains(&stack.item)
    }
    pub fn conflicts_with(&self, other: &Self) -> bool {
        self.key == other.key
            || self.value.exclusive_with.contains(&other.key)
            || other.value.exclusive_with.contains(&self.key)
    }
    fn tagged(&self, tag: &str) -> bool {
        self.value.tags.iter().any(|key| key.as_str() == tag)
    }
    pub fn is_treasure(&self) -> bool {
        self.tagged("minecraft:treasure")
    }
    pub fn is_cursed(&self) -> bool {
        self.tagged("minecraft:curse")
    }
    pub fn is_tradeable(&self) -> bool {
        self.tagged("minecraft:tradeable")
    }
    pub fn is_discoverable(&self) -> bool {
        [
            "minecraft:in_enchanting_table",
            "minecraft:on_random_loot",
            "minecraft:on_mob_spawn_equipment",
            "minecraft:tradeable",
            "minecraft:on_traded_equipment",
        ]
        .iter()
        .any(|tag| self.tagged(tag))
    }
    pub fn registry_translation_key(&self) -> String {
        let (namespace, path) = self.key.parts();
        format!("enchantment.{namespace}.{}", path.replace('/', "."))
    }
    pub fn display_name(&self, level: i32) -> EnchantmentDisplay<'_> {
        EnchantmentDisplay {
            description: &self.value.description,
            default_color: if self.is_cursed() { "red" } else { "gray" },
            level_translation_key: (level != 1 || self.value.max_level != 1)
                .then(|| format!("enchantment.level.{level}")),
        }
    }
    pub fn translation_key(&self) -> Result<&str, UnsupportedEnchantmentQuery> {
        self.value
            .translation
            .as_deref()
            .ok_or(UnsupportedEnchantmentQuery::TranslationKey)
    }
    pub fn legacy_name(&self) -> String {
        let (ns, name) = self.key.parts();
        if ns != "minecraft" {
            return self.key.to_string();
        }
        match name {
            "protection" => "PROTECTION_ENVIRONMENTAL",
            "fire_protection" => "PROTECTION_FIRE",
            "feather_falling" => "PROTECTION_FALL",
            "blast_protection" => "PROTECTION_EXPLOSIONS",
            "projectile_protection" => "PROTECTION_PROJECTILE",
            "respiration" => "OXYGEN",
            "aqua_affinity" => "WATER_WORKER",
            "sharpness" => "DAMAGE_ALL",
            "smite" => "DAMAGE_UNDEAD",
            "bane_of_arthropods" => "DAMAGE_ARTHROPODS",
            "looting" => "LOOT_BONUS_MOBS",
            "efficiency" => "DIG_SPEED",
            "unbreaking" => "DURABILITY",
            "fortune" => "LOOT_BONUS_BLOCKS",
            "power" => "ARROW_DAMAGE",
            "punch" => "ARROW_KNOCKBACK",
            "flame" => "ARROW_FIRE",
            "infinity" => "ARROW_INFINITE",
            "luck_of_the_sea" => "LUCK",
            other => return other.to_ascii_uppercase(),
        }
        .into()
    }
    pub fn item_target(&self) -> Result<(), UnsupportedEnchantmentQuery> {
        Err(UnsupportedEnchantmentQuery::ItemTarget)
    }
    pub fn rarity(&self) -> Result<(), UnsupportedEnchantmentQuery> {
        Err(UnsupportedEnchantmentQuery::Rarity)
    }
    pub fn damage_increase(&self) -> Result<f32, UnsupportedEnchantmentQuery> {
        Err(UnsupportedEnchantmentQuery::DamageIncrease)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tag_compatibility_and_legacy_projection() {
        let key = |value: &str| value.parse::<Key>().unwrap();
        let enchant = Holder {
            key: key("sharpness"),
            value: Enchantment {
                description: "Sharpness".into(),
                translation: Some("enchantment.minecraft.sharpness".into()),
                max_level: 5,
                min_cost: LevelCost {
                    base: 1,
                    per_level_above_first: 11,
                },
                max_cost: LevelCost {
                    base: 21,
                    per_level_above_first: 11,
                },
                anvil_cost: 1,
                weight: 10,
                tags: [key("tradeable")].into(),
                supported_items: [key("stone_sword")].into(),
                primary_items: None,
                exclusive_with: [key("smite")].into(),
                slots: BTreeSet::new(),
            }
            .into(),
        };
        assert!(enchant.conflicts_with(&enchant));
        assert!(enchant.is_discoverable() && enchant.is_tradeable());
        assert_eq!(enchant.legacy_name(), "DAMAGE_ALL");
        assert_eq!(enchant.value.min_cost.at(5), 45);
        assert!(enchant.can_enchant(&ItemStack {
            item: key("stone_sword"),
            count: 1,
            components: Default::default()
        }));
    }
}
