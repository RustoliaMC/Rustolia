//! Registry codecs and item upgrades for datapack enchantment providers.

use super::{
    Enchantable, EnchantmentHelper, EnchantmentRegistry, HolderLookup, ItemEnchantments,
    codec::{self, dispatch, holders, members},
};
use crate::{
    components::{ComponentValueCodec, predicates::HolderSet},
    enchantments::REGISTRY,
    player_data::Item,
    random::RandomSource,
    value_providers::{IntProvider, IntProviders},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::io;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SingleEnchantment {
    #[serde(deserialize_with = "codec::deserialize_id")]
    pub enchantment: String,
    #[serde(with = "int_provider")]
    pub level: IntProvider,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnchantmentsByCost {
    #[serde(with = "holders")]
    pub enchantments: HolderSet,
    #[serde(with = "int_provider")]
    pub cost: IntProvider,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnchantmentsByCostWithDifficulty {
    #[serde(with = "holders")]
    pub enchantments: HolderSet,
    #[serde(deserialize_with = "min_cost")]
    pub min_cost: i32,
    #[serde(deserialize_with = "max_cost_span")]
    pub max_cost_span: i32,
}

dispatch! {
    pub enum EnchantmentProvider {
        ByCost(EnchantmentsByCost) => "minecraft:by_cost",
        ByCostWithDifficulty(EnchantmentsByCostWithDifficulty) => "minecraft:by_cost_with_difficulty",
        Single(SingleEnchantment) => "minecraft:single",
    }
}

pub struct EnchantmentProviderTypes;

impl EnchantmentProviderTypes {
    pub const IDS: &'static [&'static str] = EnchantmentProvider::TYPE_IDS;
}

impl EnchantmentProvider {
    pub fn validate(&self, codecs: &impl ComponentValueCodec) -> io::Result<()> {
        match self {
            Self::ByCost(provider) => codec::validate_set(&provider.enchantments, REGISTRY, codecs),
            Self::ByCostWithDifficulty(provider) => {
                codec::validate_set(&provider.enchantments, REGISTRY, codecs)
            }
            Self::Single(provider) => {
                codecs.validate_holder(REGISTRY, &provider.enchantment, false)
            }
        }
    }

    /// `difficulty` is the local difficulty's special multiplier.
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep the enchantment context and caller-supplied callbacks explicit"
    )]
    pub fn enchant(
        &self,
        item: &Item,
        levels: &mut ItemEnchantments,
        enchantable: Option<Enchantable>,
        random: &mut impl RandomSource,
        difficulty: f32,
        registry: &EnchantmentRegistry,
        tags: &impl HolderLookup,
    ) -> io::Result<()> {
        let (set, cost) = match self {
            Self::Single(provider) => {
                let enchantment = registry
                    .get(&provider.enchantment)
                    .ok_or_else(|| codec::invalid("unknown provided enchantment"))?;
                let level = provider
                    .level
                    .sample(random)
                    .clamp(enchantment.min_level(), enchantment.max_level());
                return levels.upgrade(&provider.enchantment, level);
            }
            Self::ByCost(provider) => (&provider.enchantments, provider.cost.sample(random)),
            Self::ByCostWithDifficulty(provider) => (
                &provider.enchantments,
                provider.min_cost
                    + random.next_bounded((difficulty * provider.max_cost_span as f32) as i32 + 1),
            ),
        };
        let members = members(set, REGISTRY, tags);
        let source = members.iter().filter_map(|id| {
            registry
                .get(id)
                .map(|enchantment| (id.as_str(), enchantment))
        });
        for choice in
            EnchantmentHelper::select_enchantment(random, item, enchantable, cost, source, tags)
        {
            levels.upgrade(&choice.enchantment, choice.level)?;
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep the enchantment context and caller-supplied callbacks explicit"
    )]
    pub fn apply(
        &self,
        item: &mut Item,
        current: Option<ItemEnchantments>,
        enchantable: Option<Enchantable>,
        random: &mut impl RandomSource,
        difficulty: f32,
        registry: &EnchantmentRegistry,
        tags: &impl HolderLookup,
    ) -> io::Result<ItemEnchantments> {
        EnchantmentHelper::update_enchantments(item, current, false, |item, levels| {
            self.enchant(
                item,
                levels,
                enchantable,
                random,
                difficulty,
                registry,
                tags,
            )
        })
    }
}

impl EnchantmentsByCostWithDifficulty {
    pub const MAX_ALLOWED_VALUE_PART: i32 = 10_000;
}

pub struct VanillaEnchantmentProviders;

impl VanillaEnchantmentProviders {
    pub const MOB_SPAWN_EQUIPMENT: &'static str = "minecraft:mob_spawn_equipment";
    pub const PILLAGER_SPAWN_CROSSBOW: &'static str = "minecraft:pillager_spawn_crossbow";
    pub const RAID_PILLAGER_POST_WAVE_3: &'static str = "minecraft:raid/pillager_post_wave_3";
    pub const RAID_PILLAGER_POST_WAVE_5: &'static str = "minecraft:raid/pillager_post_wave_5";
    pub const RAID_VINDICATOR: &'static str = "minecraft:raid/vindicator";
    pub const RAID_VINDICATOR_POST_WAVE_5: &'static str = "minecraft:raid/vindicator_post_wave_5";
    pub const ENDERMAN_LOOT_DROP: &'static str = "minecraft:enderman_loot_drop";

    pub fn bootstrap(
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Vec<(String, EnchantmentProvider)>> {
        let value = serde_json::from_str(include_str!("../vanilla/providers.json"))
            .map_err(codec::invalid)?;
        codec::object(&value)?
            .iter()
            .map(|(id, value)| {
                let provider = EnchantmentProvider::from_json(value)?;
                provider.validate(codecs)?;
                Ok((id.clone(), provider))
            })
            .collect()
    }
}

fn min_cost<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    cost_part(deserializer, 1)
}

fn max_cost_span<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    cost_part(deserializer, 0)
}

fn cost_part<'de, D: Deserializer<'de>>(deserializer: D, minimum: i32) -> Result<i32, D::Error> {
    let value = codec::deserialize_int(deserializer)?;
    if (minimum..=EnchantmentsByCostWithDifficulty::MAX_ALLOWED_VALUE_PART).contains(&value) {
        Ok(value)
    } else {
        Err(serde::de::Error::custom(
            "provider cost outside its permitted range",
        ))
    }
}

mod int_provider {
    use super::*;
    pub fn serialize<S: Serializer>(value: &IntProvider, serializer: S) -> Result<S::Ok, S::Error> {
        IntProviders::to_json(value).serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<IntProvider, D::Error> {
        IntProviders::from_json(&Value::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}
