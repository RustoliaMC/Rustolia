//! Mobs managed by the local play world.
mod hive;
mod simulation_bridge;
pub(crate) use hive::bee_flower;
mod age;
mod attributes;
pub(crate) use attributes::TransientModifiers;
mod frog;
mod squid;
pub(crate) mod sulfur;
pub(crate) use frog::Frog;
#[cfg(test)]
mod animal_comparison;
mod bee;
pub(crate) use bee::Bee;
mod behavior;
mod blaze;
mod ghast;
mod guardian;
pub(crate) use blaze::Volley;
pub(crate) mod offspring;
pub(crate) use behavior::{INFESTATION_HOSTS, aim_degrees, aim_degrees_f64, aim_radians};
pub(crate) mod carried;
mod damage;

/// EvokerFangs.tick expands its half-block width on the horizontal axes only.
pub(crate) fn fang_bounds([x, y, z]: [f64; 3]) -> crate::registry::CollisionBox {
    crate::registry::CollisionBox {
        min: [x - 0.45, y, z - 0.45],
        max: [x + 0.45, y + f64::from(0.8_f32), z + 0.45],
    }
}
mod effects;
mod fish;
mod nautilus;
pub(crate) use fish::{Activity as FishActivity, Fish};
pub(crate) mod allay;
mod copper;
mod environment;
mod equipment;
pub(crate) use copper::CopperGolem;
pub(crate) use equipment::{PluginEquipment, SpawnEnchanting};
mod protection;
pub(crate) use environment::{BeforeExtinguish, sky_darkening};
pub(crate) use equipment::Gear;
mod horse;
pub(crate) use horse::Horse;
mod camel;
mod loot;
pub(crate) use loot::{LootCredit, LootPlayer};
mod mannequin;
pub(crate) use mannequin::Mannequin;
mod nether;
pub(crate) use nether::Nether;
mod pillager;
pub(crate) use pillager::Pillager;
mod motion;
mod push;
pub(crate) use motion::{border_obstacles, cramming_candidate, push_groups};
pub(crate) use push::{
    PlayerContact, cramming_limit, player_pushable_mob, push_players, teams_allow,
};
mod ravager;
mod warden;
pub(crate) use ravager::{Ravager, roar_area};
pub(crate) use warden::Warden;
mod riding;
pub(crate) use riding::{Mount, Seat, VehicleMoveOutcome};
mod village_ai;
pub(crate) use village_ai::VillagerAi;
mod cat;
mod saved;
pub(crate) use cat::Cat;
mod rabbit;
mod wildlife;
mod wolf;
pub(crate) use wildlife::{Fox, Panda};
mod armadillo;
pub(crate) use armadillo::{Armadillo, Shell};
mod creaking;
mod goat;
mod wither;
pub(crate) use goat::{Goat, Ram};
pub(crate) use wither::Wither;
pub(crate) use wolf::Wolf;
mod villager;
pub(crate) use villager::Villager;

use crate::auxiliary::EntityPose;
use crate::entity_animals_variants::{cow::MushroomVariant, sniffer::Sniffer};
use crate::entity_combat_vehicles::monster::{Giant, illager::Illusioner};
use crate::entity_core::EntityTypeIds;
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource, RandomState};
use std::io;
use std::sync::Arc;

/// ConversionTracker constructor parameters and metadata keys.
pub(crate) struct Conversion {
    pub affliction_tag: &'static str,
    pub countdown_tag: &'static str,
    pub threshold: i16,
    pub metadata: [u8; 2],
}

/// Blocks.WOOL in DyeColor.getId order. DyeColor.byId falls back to white.
pub(crate) fn wool_item(color: u8) -> &'static str {
    const WOOL: [&str; 16] = [
        "minecraft:white_wool",
        "minecraft:orange_wool",
        "minecraft:magenta_wool",
        "minecraft:light_blue_wool",
        "minecraft:yellow_wool",
        "minecraft:lime_wool",
        "minecraft:pink_wool",
        "minecraft:gray_wool",
        "minecraft:light_gray_wool",
        "minecraft:cyan_wool",
        "minecraft:purple_wool",
        "minecraft:blue_wool",
        "minecraft:brown_wool",
        "minecraft:green_wool",
        "minecraft:red_wool",
        "minecraft:black_wool",
    ];
    WOOL.get(usize::from(color)).copied().unwrap_or(WOOL[0])
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ChickenVariant {
    Temperate,
    Cold,
    Warm,
}

impl ChickenVariant {
    pub const ALL: [Self; 3] = [Self::Cold, Self::Temperate, Self::Warm];

    pub fn id(self) -> &'static str {
        match self {
            Self::Temperate => crate::entity_animals_variants::chicken::DEFAULT,
            Self::Cold => "minecraft:cold",
            Self::Warm => "minecraft:warm",
        }
    }

    #[cfg(test)]
    pub fn egg(self) -> &'static str {
        match self {
            Self::Temperate => "minecraft:egg",
            Self::Cold => "minecraft:blue_egg",
            Self::Warm => "minecraft:brown_egg",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Cow,
    Mooshroom,
    Sniffer,
    SulfurCube,
    Cod,
    Salmon,
    TropicalFish,
    Pufferfish,
    Squid,
    GlowSquid,
    Dolphin,
    Nautilus,
    ZombieNautilus,
    Axolotl,
    Frog,
    Turtle,
    Bat,
    Piglin,
    PiglinBrute,
    Hoglin,
    Zoglin,
    Phantom(u8),
    Tadpole,
    Ravager,
    Warden,
    Horse,
    SkeletonHorse,
    ZombieHorse,
    Camel,
    CamelHusk,
    TraderLlama,
    Llama,
    Donkey,
    Mule,
    Pig,
    Sheep,
    Strider,
    Chicken,
    Witch,
    Villager,
    WanderingTrader,
    IronGolem,
    SnowGolem,
    CopperGolem,
    Guardian,
    ElderGuardian,
    Pillager,
    Vindicator,
    Vex,
    Evoker,
    Illusioner,
    Giant,
    Mannequin,
    Allay,
    Blaze,
    Ghast,
    HappyGhast,
    Breeze,
    Creeper,
    Cat,
    Parrot,
    Rabbit,
    Fox,
    Panda,
    PolarBear,
    Ocelot,
    Armadillo,
    Goat,
    Wolf,
    Bee,
    Zombie,
    ZombieVillager,
    ZombifiedPiglin,
    Drowned,
    Husk,
    Spider,
    CaveSpider,
    Skeleton,
    WitherSkeleton,
    // Conversion and checkpoint restore only. No independent spawn rule yet.
    Stray,
    Bogged,
    Parched,
    Enderman,
    Endermite,
    Creaking,
    Wither,
    Silverfish,
    // End city structure markers and checkpoint restore only.
    Shulker,
    // Size 1 before finalizeSpawn. Oozing bypasses it and requests size 2.
    Slime(u8),
    MagmaCube(u8),
}

impl Kind {
    pub const CLASSIC_SOUND: &'static str = "minecraft:classic";

    /// Vanilla sound registry entries in runtime ID order.
    pub fn farm_sounds(self) -> &'static [&'static str] {
        match self {
            Self::Cow => &[Self::CLASSIC_SOUND, "minecraft:moody"],
            Self::Pig => &["minecraft:big", Self::CLASSIC_SOUND, "minecraft:mini"],
            Self::Chicken => &[Self::CLASSIC_SOUND, "minecraft:picky"],
            _ => &[],
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::from_entity_type(EntityTypeIds::from_key(id)?)
    }

    fn from_entity_type(entity_type: EntityTypeIds) -> Option<Self> {
        Some(match entity_type {
            EntityTypeIds::COW => Self::Cow,
            EntityTypeIds::MOOSHROOM => Self::Mooshroom,
            EntityTypeIds::SNIFFER => Self::Sniffer,
            EntityTypeIds::SULFUR_CUBE => Self::SulfurCube,
            EntityTypeIds::COD => Self::Cod,
            EntityTypeIds::SALMON => Self::Salmon,
            EntityTypeIds::TROPICAL_FISH => Self::TropicalFish,
            EntityTypeIds::PUFFERFISH => Self::Pufferfish,
            EntityTypeIds::SQUID => Self::Squid,
            EntityTypeIds::GLOW_SQUID => Self::GlowSquid,
            EntityTypeIds::DOLPHIN => Self::Dolphin,
            EntityTypeIds::NAUTILUS => Self::Nautilus,
            EntityTypeIds::ZOMBIE_NAUTILUS => Self::ZombieNautilus,
            EntityTypeIds::AXOLOTL => Self::Axolotl,
            EntityTypeIds::FROG => Self::Frog,
            EntityTypeIds::TURTLE => Self::Turtle,
            EntityTypeIds::BAT => Self::Bat,
            EntityTypeIds::PIGLIN => Self::Piglin,
            EntityTypeIds::PIGLIN_BRUTE => Self::PiglinBrute,
            EntityTypeIds::HOGLIN => Self::Hoglin,
            EntityTypeIds::ZOGLIN => Self::Zoglin,
            EntityTypeIds::PHANTOM => Self::Phantom(0),
            EntityTypeIds::TADPOLE => Self::Tadpole,
            EntityTypeIds::PIG => Self::Pig,
            EntityTypeIds::RAVAGER => Self::Ravager,
            EntityTypeIds::WARDEN => Self::Warden,
            EntityTypeIds::HORSE => Self::Horse,
            EntityTypeIds::SKELETON_HORSE => Self::SkeletonHorse,
            EntityTypeIds::ZOMBIE_HORSE => Self::ZombieHorse,
            EntityTypeIds::CAMEL => Self::Camel,
            EntityTypeIds::CAMEL_HUSK => Self::CamelHusk,
            EntityTypeIds::TRADER_LLAMA => Self::TraderLlama,
            EntityTypeIds::LLAMA => Self::Llama,
            EntityTypeIds::DONKEY => Self::Donkey,
            EntityTypeIds::MULE => Self::Mule,
            EntityTypeIds::SHEEP => Self::Sheep,
            EntityTypeIds::CHICKEN => Self::Chicken,
            EntityTypeIds::RABBIT => Self::Rabbit,
            EntityTypeIds::FOX => Self::Fox,
            EntityTypeIds::PANDA => Self::Panda,
            EntityTypeIds::POLAR_BEAR => Self::PolarBear,
            EntityTypeIds::OCELOT => Self::Ocelot,
            EntityTypeIds::ARMADILLO => Self::Armadillo,
            EntityTypeIds::GOAT => Self::Goat,
            EntityTypeIds::WITCH => Self::Witch,
            EntityTypeIds::VILLAGER => Self::Villager,
            EntityTypeIds::WANDERING_TRADER => Self::WanderingTrader,
            EntityTypeIds::IRON_GOLEM => Self::IronGolem,
            EntityTypeIds::SNOW_GOLEM => Self::SnowGolem,
            EntityTypeIds::COPPER_GOLEM => Self::CopperGolem,
            EntityTypeIds::PILLAGER => Self::Pillager,
            EntityTypeIds::VINDICATOR => Self::Vindicator,
            EntityTypeIds::VEX => Self::Vex,
            EntityTypeIds::EVOKER => Self::Evoker,
            EntityTypeIds::ILLUSIONER => Self::Illusioner,
            EntityTypeIds::GIANT => Self::Giant,
            EntityTypeIds::MANNEQUIN => Self::Mannequin,
            EntityTypeIds::ALLAY => Self::Allay,
            EntityTypeIds::GUARDIAN => Self::Guardian,
            EntityTypeIds::ELDER_GUARDIAN => Self::ElderGuardian,
            EntityTypeIds::BLAZE => Self::Blaze,
            EntityTypeIds::GHAST => Self::Ghast,
            EntityTypeIds::HAPPY_GHAST => Self::HappyGhast,
            EntityTypeIds::BREEZE => Self::Breeze,
            EntityTypeIds::CREEPER => Self::Creeper,
            EntityTypeIds::CAT => Self::Cat,
            EntityTypeIds::PARROT => Self::Parrot,
            EntityTypeIds::WOLF => Self::Wolf,
            EntityTypeIds::BEE => Self::Bee,
            EntityTypeIds::ZOMBIE => Self::Zombie,
            EntityTypeIds::ZOMBIE_VILLAGER => Self::ZombieVillager,
            EntityTypeIds::ZOMBIFIED_PIGLIN => Self::ZombifiedPiglin,
            EntityTypeIds::DROWNED => Self::Drowned,
            EntityTypeIds::HUSK => Self::Husk,
            EntityTypeIds::SPIDER => Self::Spider,
            EntityTypeIds::CAVE_SPIDER => Self::CaveSpider,
            EntityTypeIds::SKELETON => Self::Skeleton,
            EntityTypeIds::STRAY => Self::Stray,
            EntityTypeIds::BOGGED => Self::Bogged,
            EntityTypeIds::PARCHED => Self::Parched,
            EntityTypeIds::WITHER_SKELETON => Self::WitherSkeleton,
            EntityTypeIds::ENDERMAN => Self::Enderman,
            EntityTypeIds::ENDERMITE => Self::Endermite,
            EntityTypeIds::CREAKING => Self::Creaking,
            EntityTypeIds::WITHER => Self::Wither,
            EntityTypeIds::SILVERFISH => Self::Silverfish,
            EntityTypeIds::SHULKER => Self::Shulker,
            EntityTypeIds::STRIDER => Self::Strider,
            EntityTypeIds::SLIME => Self::Slime(1),
            EntityTypeIds::MAGMA_CUBE => Self::MagmaCube(1),
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Cow => "minecraft:cow",
            Self::Mooshroom => "minecraft:mooshroom",
            Self::Sniffer => "minecraft:sniffer",
            Self::SulfurCube => "minecraft:sulfur_cube",
            Self::Cod => "minecraft:cod",
            Self::Salmon => "minecraft:salmon",
            Self::TropicalFish => "minecraft:tropical_fish",
            Self::Pufferfish => "minecraft:pufferfish",
            Self::Squid => "minecraft:squid",
            Self::GlowSquid => "minecraft:glow_squid",
            Self::Dolphin => "minecraft:dolphin",
            Self::Nautilus => "minecraft:nautilus",
            Self::ZombieNautilus => "minecraft:zombie_nautilus",
            Self::Axolotl => "minecraft:axolotl",
            Self::Frog => "minecraft:frog",
            Self::Turtle => "minecraft:turtle",
            Self::Bat => "minecraft:bat",
            Self::Piglin => "minecraft:piglin",
            Self::PiglinBrute => "minecraft:piglin_brute",
            Self::Hoglin => "minecraft:hoglin",
            Self::Zoglin => "minecraft:zoglin",
            Self::Phantom(_) => "minecraft:phantom",
            Self::Tadpole => "minecraft:tadpole",
            Self::Pig => "minecraft:pig",
            Self::Ravager => "minecraft:ravager",
            Self::Warden => "minecraft:warden",
            Self::Horse => "minecraft:horse",
            Self::SkeletonHorse => "minecraft:skeleton_horse",
            Self::ZombieHorse => "minecraft:zombie_horse",
            Self::Camel => "minecraft:camel",
            Self::CamelHusk => "minecraft:camel_husk",
            Self::TraderLlama => "minecraft:trader_llama",
            Self::Llama => "minecraft:llama",
            Self::Donkey => "minecraft:donkey",
            Self::Mule => "minecraft:mule",
            Self::Sheep => "minecraft:sheep",
            Self::Strider => "minecraft:strider",
            Self::Chicken => "minecraft:chicken",
            Self::Rabbit => "minecraft:rabbit",
            Self::Fox => "minecraft:fox",
            Self::Panda => "minecraft:panda",
            Self::PolarBear => "minecraft:polar_bear",
            Self::Ocelot => "minecraft:ocelot",
            Self::Armadillo => "minecraft:armadillo",
            Self::Goat => "minecraft:goat",
            Self::Witch => "minecraft:witch",
            Self::Villager => "minecraft:villager",
            Self::WanderingTrader => "minecraft:wandering_trader",
            Self::IronGolem => "minecraft:iron_golem",
            Self::SnowGolem => "minecraft:snow_golem",
            Self::CopperGolem => "minecraft:copper_golem",
            Self::Pillager => "minecraft:pillager",
            Self::Vindicator => "minecraft:vindicator",
            Self::Vex => "minecraft:vex",
            Self::Evoker => "minecraft:evoker",
            Self::Illusioner => "minecraft:illusioner",
            Self::Giant => "minecraft:giant",
            Self::Mannequin => "minecraft:mannequin",
            Self::Allay => "minecraft:allay",
            Self::Guardian => "minecraft:guardian",
            Self::ElderGuardian => "minecraft:elder_guardian",
            Self::Blaze => "minecraft:blaze",
            Self::Ghast => "minecraft:ghast",
            Self::HappyGhast => "minecraft:happy_ghast",
            Self::Breeze => "minecraft:breeze",
            Self::Creeper => "minecraft:creeper",
            Self::Cat => "minecraft:cat",
            Self::Parrot => "minecraft:parrot",
            Self::Wolf => "minecraft:wolf",
            Self::Bee => "minecraft:bee",
            Self::Zombie => "minecraft:zombie",
            Self::ZombieVillager => "minecraft:zombie_villager",
            Self::ZombifiedPiglin => "minecraft:zombified_piglin",
            Self::Drowned => "minecraft:drowned",
            Self::Husk => "minecraft:husk",
            Self::Spider => "minecraft:spider",
            Self::CaveSpider => "minecraft:cave_spider",
            Self::Skeleton => "minecraft:skeleton",
            Self::WitherSkeleton => "minecraft:wither_skeleton",
            Self::Stray => "minecraft:stray",
            Self::Bogged => "minecraft:bogged",
            Self::Parched => "minecraft:parched",
            Self::Enderman => "minecraft:enderman",
            Self::Endermite => "minecraft:endermite",
            Self::Creaking => "minecraft:creaking",
            Self::Wither => "minecraft:wither",
            Self::Silverfish => "minecraft:silverfish",
            Self::Shulker => "minecraft:shulker",
            Self::Slime(_) => "minecraft:slime",
            Self::MagmaCube(_) => "minecraft:magma_cube",
        }
    }

    pub(crate) fn conversion(self) -> Option<Conversion> {
        match self {
            Self::Skeleton => Some(Conversion {
                affliction_tag: "FreezingTime",
                countdown_tag: "StrayConversionTime",
                threshold: 140,
                metadata: [16, 8],
            }),
            Self::Zombie | Self::Husk => Some(Conversion {
                affliction_tag: "InWaterTime",
                countdown_tag: "DrownedConversionTime",
                threshold: 600,
                metadata: [18, 8],
            }),
            _ => None,
        }
    }

    /// WitherSkeleton.populateDefaultEquipmentSlots and its empty
    /// populateDefaultEquipmentEnchantments always yield the same main hand.
    pub(crate) fn wither_sword() -> crate::player_data::Item {
        crate::player_data::Item::new("minecraft:stone_sword", 1).expect("valid stone sword")
    }

    pub(crate) fn cube_size(self) -> Option<u8> {
        match self {
            Self::Slime(size) | Self::MagmaCube(size) => Some(size),
            _ => None,
        }
    }

    pub(crate) fn spider(self) -> bool {
        matches!(self, Self::Spider | Self::CaveSpider)
    }

    pub(crate) fn guardian(self) -> bool {
        matches!(self, Self::Guardian | Self::ElderGuardian)
    }

    pub(crate) fn fire_immune(self) -> bool {
        matches!(
            self,
            Self::Blaze
                | Self::Ghast
                | Self::Warden
                | Self::Vex
                | Self::Strider
                | Self::Zoglin
                | Self::ZombifiedPiglin
                | Self::Shulker
                | Self::WitherSkeleton
                | Self::Wither
                | Self::MagmaCube(_)
        )
    }

    pub(crate) fn sensitive_to_water(self) -> bool {
        matches!(
            self,
            Self::Blaze | Self::Strider | Self::Enderman | Self::SnowGolem
        )
    }

    // A shulker is an AbstractGolem. Its sound category is hostile but
    // EntityTypes.SHULKER allows peaceful difficulty and it never despawns.
    pub(crate) fn hostile(self) -> bool {
        self.monster()
            || matches!(
                self,
                Self::Hoglin | Self::Phantom(_) | Self::Ghast | Self::Slime(_) | Self::MagmaCube(_)
            )
    }

    /// Subclasses of Monster, as queried by ServerPlayer.getBedResult.
    pub(crate) fn monster(self) -> bool {
        matches!(
            self,
            Self::Witch
                | Self::Piglin
                | Self::PiglinBrute
                | Self::Zoglin
                | Self::Ravager
                | Self::Warden
                | Self::Guardian
                | Self::ElderGuardian
                | Self::Vex
                | Self::Pillager
                | Self::Vindicator
                | Self::Evoker
                | Self::Illusioner
                | Self::Giant
                | Self::Blaze
                | Self::Breeze
                | Self::Creeper
                | Self::Zombie
                | Self::ZombieVillager
                | Self::ZombifiedPiglin
                | Self::Drowned
                | Self::Husk
                | Self::Spider
                | Self::CaveSpider
                | Self::Skeleton
                | Self::WitherSkeleton
                | Self::Stray
                | Self::Bogged
                | Self::Parched
                | Self::Enderman
                | Self::Endermite
                | Self::Creaking
                | Self::Wither
                | Self::Silverfish
        )
    }

    pub(crate) fn undead(self) -> bool {
        matches!(
            self,
            Self::Phantom(_)
                | Self::Wither
                | Self::ZombieNautilus
                | Self::ZombieHorse
                | Self::SkeletonHorse
                | Self::CamelHusk
                | Self::Zoglin
                | Self::Zombie
                | Self::ZombieVillager
                | Self::ZombifiedPiglin
                | Self::Drowned
                | Self::Husk
                | Self::Skeleton
                | Self::WitherSkeleton
                | Self::Stray
                | Self::Bogged
                | Self::Parched
        )
    }

    /// EntityTypes.sized stores floats. Preserve the same rounding for collision.
    pub fn dimensions(self) -> [f64; 2] {
        let size: [f32; 2] = match self {
            Self::Cow => {
                let adult = crate::entity_animals_variants::cow::AbstractCow::ADULT_DIMENSIONS;
                [adult.width, adult.height]
            }
            Self::Mooshroom => [0.9, 1.4],
            Self::Sniffer => [1.9, 1.75],
            Self::SulfurCube => [0.49, 0.49],
            Self::Cod => [0.5, 0.3],
            Self::Salmon => [0.7, 0.4],
            Self::TropicalFish => [0.5, 0.4],
            Self::Pufferfish => [0.7, 0.7],
            Self::Squid | Self::GlowSquid => [0.8, 0.8],
            Self::Dolphin => [0.9, 0.6],
            Self::Nautilus | Self::ZombieNautilus => [0.875, 0.95],
            Self::Axolotl => [0.75, 0.42],
            Self::Frog => [0.5, 0.5],
            Self::Turtle => [1.2, 0.4],
            Self::Bat | Self::Parrot => [0.5, 0.9],
            Self::Piglin | Self::PiglinBrute => [0.6, 1.95],
            Self::Hoglin | Self::Zoglin => [1.3964844, 1.4],
            Self::Phantom(size) => {
                let scale = 1. + f32::from(size) * 0.15;
                [0.9 * scale, 0.5 * scale]
            }
            Self::Tadpole => [0.4, 0.3],
            Self::Pig => [0.9, 0.9],
            Self::TraderLlama | Self::Llama => [0.9, 1.87],
            Self::Ravager => [1.95, 2.2],
            Self::Warden => [0.9, 2.9],
            Self::Horse | Self::Mule | Self::SkeletonHorse | Self::ZombieHorse => [1.3964844, 1.6],
            Self::Camel | Self::CamelHusk => [1.7, 2.375],
            Self::Donkey => [1.3964844, 1.5],
            Self::Sheep => [0.9, 1.3],
            Self::Strider => [0.9, 1.7],
            Self::Shulker => [1., 1.],
            Self::Enderman => [0.6, 2.9],
            Self::Creaking => [0.9, 2.7],
            Self::Wither => [0.9, 3.5],
            Self::IronGolem => [1.4, 2.7],
            Self::SnowGolem => [0.7, 1.9],
            Self::CopperGolem => [0.49, 0.98],
            Self::Guardian => [0.85; 2],
            Self::ElderGuardian => [1.9975; 2],
            Self::Blaze | Self::Mannequin => [0.6, 1.8],
            Self::Giant => [3.6, 12.],
            Self::Ghast | Self::HappyGhast => [4., 4.],
            Self::Breeze => [0.6, 1.77],
            Self::Creeper => [0.6, 1.7],
            Self::Chicken => [0.4, 0.7],
            Self::Rabbit => [0.49, 0.6],
            Self::Fox => [0.6, 0.7],
            Self::Panda => [1.3, 1.25],
            Self::PolarBear => [1.4, 1.4],
            Self::Ocelot => [0.6, 0.7],
            Self::Armadillo => [0.7, 0.65],
            Self::Goat => [0.9, 1.3],
            Self::Allay => [0.35, 0.6],
            Self::Vex => [0.4, 0.8],
            Self::Witch
            | Self::Pillager
            | Self::Vindicator
            | Self::Evoker
            | Self::Illusioner
            | Self::Villager
            | Self::WanderingTrader
            | Self::Zombie
            | Self::ZombieVillager
            | Self::ZombifiedPiglin
            | Self::Drowned
            | Self::Husk => [0.6, 1.95],
            Self::Spider => [1.4, 0.9],
            Self::CaveSpider => [0.7, 0.5],
            Self::Skeleton | Self::Stray | Self::Bogged | Self::Parched => [0.6, 1.99],
            Self::WitherSkeleton => [0.7, 2.4],
            Self::Endermite | Self::Silverfish => [0.4, 0.3],
            Self::Cat => [0.6, 0.7],
            Self::Wolf => [0.6, 0.85],
            Self::Bee => [0.55, 0.5],
            Self::Slime(size) | Self::MagmaCube(size) => [0.52 * f32::from(size); 2],
        };
        size.map(f64::from)
    }

    pub fn max_health(self) -> f32 {
        match self {
            Self::Bee | Self::Cow | Self::Mooshroom | Self::Pig | Self::Cat => 10.,
            Self::SulfurCube => 4.,
            Self::Sniffer => 14.,
            Self::Horse | Self::Donkey | Self::Mule | Self::TraderLlama | Self::Llama => 30.,
            Self::SkeletonHorse => 15.,
            Self::ZombieHorse => 25.,
            Self::Camel | Self::CamelHusk => 32.,
            Self::Wolf | Self::Sheep | Self::Endermite | Self::Silverfish => 8.,
            Self::Chicken => 4.,
            Self::Rabbit => 3.,
            Self::Fox => 10.,
            Self::Panda => 20.,
            Self::PolarBear => 30.,
            Self::Ocelot => 10.,
            Self::Armadillo => 12.,
            Self::Goat => 10.,
            Self::Cod | Self::Salmon | Self::TropicalFish | Self::Pufferfish => 3.,
            Self::Squid | Self::GlowSquid | Self::Dolphin => 10.,
            Self::Nautilus | Self::ZombieNautilus => 15.,
            Self::Axolotl => 14.,
            Self::Tadpole => 6.,
            Self::Frog => 10.,
            Self::Turtle => 30.,
            Self::Bat | Self::Parrot => 6.,
            Self::Piglin => 16.,
            Self::PiglinBrute => 50.,
            Self::Hoglin | Self::Zoglin => 40.,
            Self::Phantom(_) => 20.,
            Self::Witch => 26.,
            Self::Vex => 14.,
            Self::Pillager | Self::Vindicator | Self::Evoker => 24.,
            Self::Illusioner => Illusioner::MAX_HEALTH as f32,
            Self::Giant => Giant::MAX_HEALTH as f32,
            Self::Allay | Self::Mannequin | Self::HappyGhast => 20.,
            Self::Villager | Self::WanderingTrader => 20.,
            Self::Ravager | Self::IronGolem => 100.,
            Self::SnowGolem => 4.,
            Self::CopperGolem => 12.,
            Self::Warden => 500.,
            Self::Guardian | Self::Breeze => 30.,
            Self::ElderGuardian => 80.,
            Self::Shulker => 30.,
            Self::Enderman => 40.,
            Self::Creaking => 1.,
            Self::Wither => 300.,
            Self::Ghast => 10.,
            Self::Blaze
            | Self::Creeper
            | Self::Zombie
            | Self::ZombieVillager
            | Self::ZombifiedPiglin
            | Self::Drowned
            | Self::Husk
            | Self::Skeleton
            | Self::Stray
            | Self::WitherSkeleton
            | Self::Strider => 20.,
            Self::Spider | Self::Bogged | Self::Parched => 16.,
            Self::CaveSpider => {
                crate::entity_combat_vehicles::monster::spider::CaveSpider::MAX_HEALTH as f32
            }
            Self::Slime(size) | Self::MagmaCube(size) => f32::from(size).powi(2),
        }
    }

    /// Base MOVEMENT_SPEED from each mob's createAttributes.
    pub fn speed(self) -> f64 {
        match self {
            Self::Cow | Self::Mooshroom => 0.2f32.into(),
            Self::Sniffer => 0.1f32.into(),
            Self::SulfurCube => 0.3f32.into(),
            Self::Strider | Self::Donkey | Self::Mule | Self::TraderLlama | Self::Llama => {
                0.175f32.into()
            }
            Self::Ravager => 0.3,
            Self::Warden => f64::from(0.3f32),
            Self::Horse | Self::ZombieHorse => 0.225f32.into(),
            Self::SkeletonHorse => 0.2f32.into(),
            Self::Camel | Self::CamelHusk => 0.09f32.into(),
            Self::Shulker | Self::Vex | Self::Bat | Self::Phantom(_) | Self::Mannequin => 0.7,
            Self::Piglin | Self::PiglinBrute => f64::from(0.35f32),
            Self::Hoglin | Self::Zoglin => f64::from(0.3f32),
            Self::Parrot => f64::from(0.2f32),
            Self::Rabbit | Self::Fox => f64::from(0.3f32),
            Self::Panda => f64::from(0.15f32),
            Self::PolarBear => 0.25,
            Self::Ocelot => f64::from(0.3f32),
            Self::Armadillo => 0.14,
            Self::Goat => f64::from(0.2f32),
            Self::Cod
            | Self::Salmon
            | Self::TropicalFish
            | Self::Pufferfish
            | Self::Squid
            | Self::GlowSquid => 0.7,
            Self::Axolotl | Self::Tadpole | Self::Frog => 1.,
            Self::Dolphin => 1.2,
            Self::Nautilus => 1.,
            Self::ZombieNautilus => f64::from(1.1f32),
            Self::Turtle => 0.25,
            Self::Villager | Self::WanderingTrader => 0.5,
            Self::IronGolem => 0.25,
            Self::SnowGolem | Self::CopperGolem => f64::from(0.2f32),
            Self::Vindicator | Self::Pillager => f64::from(0.35f32),
            Self::Allay => f64::from(0.1f32),
            Self::Guardian | Self::Evoker => 0.5,
            Self::Illusioner => Illusioner::MOVEMENT_SPEED,
            Self::Giant => Giant::MOVEMENT_SPEED,
            Self::Ghast => 0.7,
            Self::HappyGhast => 0.05,
            Self::Breeze => f64::from(0.63f32),
            Self::ElderGuardian => f64::from(0.3f32),
            Self::Pig
            | Self::Chicken
            | Self::Creeper
            | Self::Witch
            | Self::Skeleton
            | Self::Stray
            | Self::Bogged
            | Self::Parched
            | Self::WitherSkeleton
            | Self::Endermite
            | Self::Silverfish => 0.25,
            Self::Blaze
            | Self::Sheep
            | Self::Zombie
            | Self::ZombieVillager
            | Self::ZombifiedPiglin
            | Self::Drowned
            | Self::Husk => 0.23f32.into(),
            Self::Bee
            | Self::Wolf
            | Self::Cat
            | Self::Spider
            | Self::CaveSpider
            | Self::Enderman => 0.3f32.into(),
            Self::Creaking => 0.4f32.into(),
            Self::Wither => 0.6f32.into(),
            Self::Slime(size) | Self::MagmaCube(size) => (0.2f32 + 0.1 * f32::from(size)).into(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Trader {
    pub delay: i32,
    pub target: Option<[i32; 3]>,
    pub home: Option<[i32; 3]>,
    pub drinking: u8,
    pub milk: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Golem {
    pub player_created: bool,
    pub angry_at: Option<[u8; 16]>,
    pub anger_end: i64,
    pub swings: u32,
    pub cracked: bool,
}

/// NeutralMob stores only anger_end_time and angry_at across a reload.
/// Teleport sequences belong to the live entity, independently of damage.
#[derive(Clone, Debug, Default)]
pub(crate) struct EndermanMind {
    pub anger_end: i64,
    pub angry_at: Option<[u8; 16]>,
    pub stared_at: bool,
    pub pending: Option<i32>,
    pub aggro_delay: u8,
    pub pursuit_delay: u8,
    pub target_change_time: i32,
    pub teleports: u32,
    pub freeze: bool,
    pub mite: bool,
    pub anger_hit: u32,
    pub escape: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PiglinMind {
    pub ate_recently: u8,
    pub portal: bool,
    pub spear: bool,
    pub angry_at: Option<[u8; 16]>,
    pub anger_end: i64,
    pub alert_delay: u8,
    pub sound_delay: u8,
    pub alert: bool,
    pub hurt_sequence: Option<u32>,
}

impl Kind {
    pub(crate) fn raider(self) -> bool {
        matches!(
            self,
            Self::Vindicator
                | Self::Evoker
                | Self::Illusioner
                | Self::Pillager
                | Self::Witch
                | Self::Ravager
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RaidMember {
    pub id: i32,
    pub wave: i32,
    pub leader: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct VillagePatrol {
    pub destination: Option<[i32; 3]>,
    pub visited: Vec<[i32; 3]>,
}

/// A running raid goal is transient. Only raid membership survives a reload.
#[derive(Clone, Debug, Default)]
pub(crate) struct RaidMovement {
    pub celebrating: bool,
    pub pace: f64,
    pub objective: Option<[i32; 3]>,
    pub home: Option<[i32; 3]>,
    pub visited: Vec<[i32; 3]>,
    pub retry: u8,
    pub approaching: bool,
    pub horizontal_collision: bool,
    pub breach: Option<DoorBreach>,
    pub close_door: Option<[i32; 3]>,
}

#[derive(Clone, Debug)]
pub(crate) struct DoorBreach {
    pub upper: [i32; 3],
    pub state: u32,
    pub elapsed: u16,
    pub swing: u8,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct EggGoal {
    pub target: Option<[i32; 3]>,
    pub search_delay: i32,
    pub tries: i32,
    pub max_stay: i32,
    pub reached: i32,
}

#[derive(Clone, Debug)]
pub(crate) struct Phantom {
    pub anchor: Option<[i32; 3]>,
    pub spawning_entity: Option<[u8; 16]>,
    pub burn_in_day: bool,
    pub destination: [f64; 3],
    pub next_scan: i32,
    pub next_sweep: i32,
    pub next_cat_check: i32,
    pub sweeping: bool,
    pub stop_sweep: bool,
    pub collision: bool,
    pub angle: f32,
    pub radius: f32,
    pub height: f32,
    pub direction: f32,
    pub speed: f32,
}

impl Phantom {
    fn new(pos: [f64; 3]) -> Self {
        let [x, y, z] = crate::entity_ai_core::world::block_pos(pos);
        Self {
            anchor: Some([x, y + 5, z]),
            spawning_entity: None,
            burn_in_day: true,
            destination: [0.; 3],
            next_scan: 10,
            next_sweep: 0,
            next_cat_check: 0,
            sweeping: false,
            stop_sweep: false,
            collision: false,
            angle: 0.,
            radius: 0.,
            height: 0.,
            direction: 1.,
            speed: 0.1,
        }
    }
}

/// Transient navigation and goals. Rebuild these against the loaded terrain.
#[derive(Clone, Debug, Default)]
pub(crate) struct Brain {
    pub spear_goal: Option<Box<behavior::Spear>>,
    pub spider_effect: Option<crate::effects::Kind>,
    pub shoulder_ticks: u8,
    pub eaten_by_frog: Option<&'static str>,
    pub mc94054: bool,
    pub mc121706: bool,
    pub raid: Option<RaidMember>,
    pub march: Option<Box<RaidMovement>>,
    pub cannot_join_raid: bool,
    pub patrol_leader: bool,
    /// Vindicator keeps Johnny through later renames. Its selected
    /// fallback target, like the other goal state, is transient.
    pub johnny: bool,
    pub johnny_prey: Option<i32>,
    /// Fixed-level raid Sharpness or Quick Charge, stored in the held stack.
    pub raid_enchant: u8,
    pub bow: behavior::BowGoal,
    pub ranged_visible: u8,
    pub ranged_wait: u8,
    pub caravan: Option<i32>,
    pub caravan_speed: f64,
    pub caravan_wait: u8,
    pub llama_hurt: u32,
    pub trader_hurt: u32,
    pub breeze: Option<Box<behavior::Breeze>>,
    pub rider: std::sync::Weak<Seat>,
    /// Runtime link restored from the minecart's Passengers list.
    pub cart: Option<i32>,
    /// Restored from the vehicle's nested Passengers list.
    pub mob_mount: Option<i32>,
    pub jockey_rider: Option<i32>,
    pub previous_rider_id: Option<i32>,
    pub conversion_source: Option<(i32, [u8; 16])>,
    /// Zombie.finalizeSpawn chooses an existing chicken before a new one.
    pub jockey: Option<bool>,
    pub boarding_cooldown: u8,
    pub controlled: bool,
    pub boost_total: u16,
    pub boost_elapsed: Option<u16>,
    pub target: Option<[f64; 3]>,
    pub path: Vec<[i32; 3]>,
    ground_progress: Option<behavior::GroundProgress>,
    pub(crate) navigation_game_time: Option<i64>,
    ground_recompute: behavior::GroundRecompute,
    pub door_path: Option<Box<behavior::DoorPath>>,
    pub cooldown: i32,
    pub jump_delay: u8,
    pub flight: [f32; 2],
    pub hovering: bool,
    pub was_on_ground: bool,
    pub swell_target: Option<i32>,
    pub nearby_cat: Option<[f64; 3]>,
    pub avoiding_cat: bool,
    pub avoiding: bool,
    pub avoid_target: Option<[f64; 3]>,
    pub panic: i32,
    pub look_ticks: i32,
    pub look_target: Option<[f64; 3]>,
    pub looking_around: bool,
    pub head_yaw: f32,
    pub body_yaw: f32,
    pub last_head_yaw: f32,
    pub stable_ticks: i32,
    pub ambient_ticks: i32,
    pub block_goal: bool,
    pub graze_ticks: u16,
    pub graze_sequence: u32,
    pub heart_sequence: u32,
    pub command_swing: crate::commands::view::SwingState,
    pub pending_protection: bool,
    pub resurrection_sequence: u32,
    pub protection_teleport: u32,
    pub revived_hit: bool,
    pub age_lock_timer: u8,
    pub forced_age_timer: u8,
    pub mate: Option<i32>,
    pub love_ticks: u8,
    // Paper's breedItem is a transient copy from before hand consumption.
    pub breed_item: Option<std::sync::Arc<crate::player_data::Item>>,
    pub parent: Option<i32>,
    pub parent_delay: i32,
    pub spawn_animation: bool,
    pub prey: Option<i32>,
    pub unaware: bool,
    pub aggressive: Option<bool>,
    pub target_revision: u32,
    pub acquisition_reason: Option<TargetReason>,
    pub guardian: Guardian,
    pub drowned: behavior::Drowned,
    pub egg_goal: Option<Box<EggGoal>>,
    pub bat_target: Option<[i32; 3]>,
    pub bat_disturbed: bool,
    pub casting: Casting,
    pub illusioner: Option<Box<Illusioner>>,
    pub blaze_home_goal: Option<[f64; 3]>,
    pub vex: Vex,
    pub melee_check_delay: i32,
    pub retaliating: bool,
    pub pursuing: bool,
    pub unseen_ticks: i32,
    pub attack_delay: i32,
    pub raise_arm_ticks: u8,
    pub village_patrol: Option<Box<VillagePatrol>>,
    pub repath_delay: i32,
    pub in_powder_snow: bool,
    pub cold: bool,
    pub in_lava: bool,
    pub eyes_in_water: bool,
    pub witch: Option<Box<Witch>>,
    pub frost_speed: f32,
    pub powder_drag: bool,
    pub sun_protected: bool,
    pub sun_shelter: Option<[i32; 3]>,
    pub spider_dark: bool,
    pub blaze_charged: bool,
    pub ghast: ghast::Flight,
    pub blaze_step: u8,
    pub blaze_last_seen: u8,
    pub blaze_height: f32,
    pub blaze_height_timer: i32,
    pub shulker_face: u8,
    pub peek: u8,
    pub peek_amount: f32,
    pub covered: bool,
    pub shulker_teleport: bool,
    pub enderman: EndermanMind,
    pub creaking: creaking::CreakingMind,
    pub piglin: PiglinMind,
    pub leaping: bool,
    pub climbing: bool,
    pub collisions: i32,
    pub random: u64,
    // Successful onMobHurt callbacks pending the owner's hurt/death sounds.
    pub infested_hits: u32,
    /// Zombie.hurtServer captures the target before the next goal update.
    pub reinforcement_targets: Vec<i32>,
    pub arrows: u32,
    remove_arrow_time: u16,
    pub wake_friends: u8,
    // Per-viewer needsSync for pushes without a damage event.
    pub impulse_revision: u32,
    pub tempted: Option<i32>,
    pub tempting_stick: bool,
    pub no_action_time: i32,
    pub tempt_delay: [u8; 2],
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Vex {
    pub owner: Option<[u8; 16]>,
    pub origin: Option<[i32; 3]>,
    pub life: Option<i32>,
    pub charging: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Casting {
    pub spell: u8,
    pub ticks: i32,
    pub warmup: i32,
    pub cooldown: [i32; 3],
    pub sheep: Option<i32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Witch {
    pub potion: Option<Box<crate::player_data::Item>>,
    pub drinking: Option<u8>,
    pub friendly: Option<i32>,
    pub heal_delay: u8,
    pub attack_time: u8,
    pub see_time: u8,
    pub particles: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Allay {
    pub listener: Option<Box<allay::Listener>>,
    pub liked: Option<[u8; 16]>,
    pub held: Option<Box<crate::player_data::Item>>,
    pub cargo: Option<Box<crate::player_data::Item>>,
    pub cooldown: i64,
    pub pickup_delay: u8,
    pub dancing: bool,
    pub jukebox: Option<[i32; 3]>,
    pub wanted: Option<i32>,
    pub scan: u8,
    pub following: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Guardian {
    pub moving: bool,
    pub water: bool,
    pub target: i32,
    pub beam_sequence: u32,
    pub attack_time: i32,
    pub home: Option<[i32; 3]>,
    pub speed: f32,
    pub forced_stroll: bool,
}

impl Brain {
    /// Sound timing and goals draw from the same entity stream.
    pub fn rng(&self) -> LegacyRandomSource {
        LegacyRandomSource::from_state(RandomState {
            seed: self.random,
            gaussian: None,
        })
        .unwrap_or_else(|| LegacyRandomSource::new(self.random as i64))
    }

    fn seeded(uuid: [u8; 16], yaw: f32) -> Self {
        let id = u128::from_be_bytes(uuid);
        let seed = (id >> 64) as u64 ^ (id as u64).rotate_left(31);
        Self {
            head_yaw: yaw,
            body_yaw: yaw,
            last_head_yaw: yaw,
            random: seed.max(1),
            ..Self::default()
        }
    }
}

/// Paper.SpawnReason values tracked for despawning and natural spawn limits.
/// Loads without a recorded reason remain unclassified.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpawnOrigin {
    Egg,
    SpawnerEgg,
    DispenseEgg,
    Metamorphosis,
    Natural,
    Mount,
    Lightning,
    Trap,
    Jockey,
    ShoulderEntity,
    Bucket,
    Duplication,
    Rehydration,
    ChunkGen,
    Patrol,
    VillageInvasion,
    Reinforcements,
    Raid,
}

/// Only the holder UUID in Leashable.LeashData crosses a save boundary.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Leash {
    pub uuid: [u8; 16],
    pub holder: Option<i32>,
    /// Fence links save a BlockPos instead of the temporary holder UUID.
    pub post: Option<[i32; 3]>,
    pub pending: u8,
    pub knot_checks: Option<u32>,
    pub momentum: f64,
}

impl Leash {
    pub fn new(uuid: [u8; 16], holder: Option<i32>) -> Self {
        Self {
            uuid,
            holder,
            pending: 0,
            knot_checks: None,
            post: None,
            momentum: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SulfurCube {
    pub size: u8,
    pub fuse: i32,
    pub from_bucket: bool,
    pub archetypes: u16,
    pub pickup_timer: u8,
    pub push_sound_cooldown: u8,
    pub tnt_explodes: bool,
    pub just_primed: bool,
    pub hit_sound: bool,
}

impl Default for SulfurCube {
    fn default() -> Self {
        Self {
            size: 1,
            fuse: -1,
            from_bucket: false,
            archetypes: 0,
            pickup_timer: 0,
            push_sound_cooldown: 0,
            tnt_explodes: true,
            just_primed: false,
            hit_sound: false,
        }
    }
}

impl Mob {
    pub(crate) fn aggressive(&self) -> bool {
        self.brain.aggressive.unwrap_or_else(|| {
            self.brain.drowned.aiming && self.health > 0.
                || self.kind.zombie() && self.health > 0. && !self.no_ai && self.brain.pursuing
                    && self.brain.raise_arm_ticks >= 5 && self.brain.attack_delay < 10
                || self.kind.nether() && self.brain.prey.is_some()
                // Illusioner uses the aggressive bit for BowAndArrow.
                // The spell byte takes priority in its client arm pose.
                || self.kind == Kind::Illusioner && self.health > 0. && self.brain.pursuing
                || matches!(
                    self.kind,
                    Kind::Wolf
                        | Kind::Ravager
                        | Kind::IronGolem
                        | Kind::Skeleton
                        | Kind::WitherSkeleton
                        | Kind::Vindicator
                        | Kind::Stray
                        | Kind::Bogged
                        | Kind::Parched
                        | Kind::Spider
                        | Kind::CaveSpider
                        | Kind::Enderman
                        | Kind::Endermite
                        | Kind::Creaking
                        | Kind::Silverfish
                ) && self.brain.pursuing
        })
    }

    pub fn has_leash(&self) -> bool {
        self.leash_holder().is_some()
    }

    pub fn leash_holder(&self) -> Option<i32> {
        self.leash.and_then(|link| link.holder)
    }
}

impl Kind {
    pub fn supports_lead(self) -> bool {
        (self.farm_animal() && !matches!(self, Self::Panda | Self::Turtle))
            || self.ageable_water()
            || matches!(
                self,
                Self::Allay | Self::SulfurCube | Self::Zoglin | Self::Parrot
            )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Mob {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: Kind,
    pub pose: EntityPose,
    pub mannequin: Option<Arc<Mannequin>>,
    pub home_restriction: Option<([i32; 3], i32)>,
    pub health: f32,
    pub leash: Option<Leash>,
    pub portal_cooldown: i32,
    pub effects: crate::effects::ActiveEffects,
    pub(crate) attributes: crate::attributes::Attributes,
    pub(crate) transient_modifiers: crate::mobs::attributes::TransientModifiers,
    pub carried_block: Option<crate::chunk::BlockState>,
    pub air: i16,
    pub frozen: i32,
    pub affliction_time: i16,
    pub conversion_time: Option<u16>,
    pub freeze_locked: bool,
    pub fire_ticks: i16,
    pub fall_distance: f64,
    pub ticks: i32,
    endermite_life: u16,
    pub chicken_jockey: bool,
    pub egg_time: i32,
    pub chicken_variant: ChickenVariant,
    /// Cow and pig temperature variant. Chickens use `chicken_variant`.
    pub land_variant: ChickenVariant,
    pub sound_variant: &'static str,
    pub mooshroom_variant: MushroomVariant,
    pub mooshroom_lightning: Option<i32>,
    pub sniffer: Option<Box<Sniffer>>,
    pub sulfur_cube: Option<SulfurCube>,
    pub age: i32,
    pub forced_age: i32,
    pub age_locked: bool,
    pub in_love: i32,
    pub love_cause: Option<[u8; 16]>,
    pub wool_color: u8,
    pub sheared: bool,
    pub powered: bool,
    pub ignited: bool,
    pub fuse: i32,
    pub explosion_radius: i32,
    pub swell: i32,
    pub swell_dir: i32,
    pub saddle: Option<crate::player_data::Item>,
    // Mob retains the guaranteed drop chance after shearing the saddle.
    pub saddle_drop: bool,
    pub hurt_ticks: i32,
    pub(crate) damage_cooldown: u8,
    pub(crate) last_damage: f32,
    pub(crate) max_damage_ticks: i32,
    // Bukkit save eligibility is separate from Mob.PersistenceRequired (despawning).
    pub(crate) save_entity: bool,
    pub(crate) collidable: bool,
    pub(crate) can_pick_up: bool,
    pub damage_sequence: u32,
    /// Protection items in otherwise unoccupied hands. Species with their
    /// own hand state (e.g. Allay) retain that state as the single owner.
    pub(crate) protectors: Option<Box<[Option<crate::player_data::Item>; 2]>>,
    pub(crate) direct_hit: Option<DamageActor>,
    pub(crate) criterion_hit: Option<CriterionHit>,
    pub damage_type: &'static str,
    pub attacker: Option<i32>,
    /// Distinct direct source for a projectile DamageEvent. Like attacker,
    /// this is transient and paired with the most recent damage_sequence.
    pub damage_projectile: Option<i32>,
    pub kill_credit: Option<([u8; 16], u8)>,
    pub death_ticks: i32,
    pub persistent: bool,
    pub(crate) persistent_data: crate::auxiliary::PersistentData,
    pub extra_nbt: Option<std::sync::Arc<saved::ExtraNbt>>,
    pub(crate) scoreboard_tags: crate::auxiliary::EntityTags,
    pub(crate) waypoint: crate::protocol::waypoint::Icon,
    pub glowing_tag: bool,
    /// Entity.Invisible shared flag set by NBT, independent of the effect.
    pub invisible_tag: bool,
    pub custom_name: Option<String>,
    /// Text component compound behind `custom_name`, kept with the plain text
    /// it was derived from so a later rename discards it.
    pub(crate) custom_name_component: Option<(String, crate::nbt::Tag)>,
    pub name_revision: u32,
    pub name_visible: bool,
    pub no_ai: bool,
    pub silent: bool,
    pub no_gravity: bool,
    pub invulnerable: bool,
    pub spawn_origin: Option<SpawnOrigin>,
    pub from_spawner: bool,
    pub trial_spawned: bool,
    pub pillager: Option<Box<Pillager>>,
    // InventoryCarrier serializes only occupied slots in container order.
    pub pillager_inventory: Option<Arc<[crate::player_data::Item]>>,
    pub baby_zombie: bool,
    // Transient Paper world setting. Zombie.setBaby installs an ADD_MULTIPLIED_BASE modifier.
    pub baby_speed: f64,
    pub gear: Gear,
    pub(crate) drop_chances: Option<Box<equipment::DropChances>>,
    pub(crate) plugin_equipment: Option<Box<PluginEquipment>>,
    pub(crate) plugin_teleports: u32,
    pub horse: Horse,
    pub(crate) camel: camel::Camel,
    pub ravager: Option<Box<Ravager>>,
    pub warden: Option<Box<Warden>>,
    pub allay: Allay,
    pub fish: Fish,
    pub squid: Option<Box<squid::Squid>>,
    pub dolphin: Option<Box<fish::Dolphin>>,
    pub nautilus: nautilus::Nautilus,
    pub frog: Option<Box<Frog>>,
    pub turtle: Option<Box<fish::Turtle>>,
    pub bat_flags: i8,
    pub phantom: Option<Box<Phantom>>,
    pub nether: Option<Box<Nether>>,
    /// TamableAnimal state (owner, orders, pose, collar and tame events)
    /// is shared by wolves and cats. Only wolves equip armor or retain anger.
    pub wolf: Wolf,
    pub cat: Cat,
    pub parrot_variant: u8,
    pub rabbit: rabbit::Rabbit,
    pub fox: Option<Box<Fox>>,
    pub panda: Option<Box<Panda>>,
    pub bear_standing: bool,
    pub bear_warning: u8,
    pub armadillo: Option<Box<Armadillo>>,
    pub goat: Option<Box<Goat>>,
    pub wither: Option<Box<Wither>>,
    pub creaking_home: Option<[i32; 3]>,
    pub creaking_resin: u32,
    pub mouth: Option<Box<crate::player_data::Item>>,
    pub mouth_drop: bool,
    pub villager: Villager,
    pub trader: Trader,
    pub golem: Golem,
    pub(crate) copper: Option<Box<copper::CopperGolem>>,
    pub bee: Bee,
    pub brain: Brain,
}

impl Mob {
    /// Endermite.aiStep counts only active ticks without persistence.
    /// Returning true discards the mob without death, loot or XP.
    pub fn endermite_expired(&mut self) -> bool {
        if self.kind != Kind::Endermite {
            return false;
        }
        // Endermite.aiStep pauses the clock for persistent residents.
        // The despawn threshold itself applies independently of persistence.
        if !self.persistent {
            self.endermite_life = self.endermite_life.saturating_add(1);
        }
        self.endermite_life >= 2400
    }

    pub(crate) fn afflicted(&self) -> bool {
        match self.kind {
            Kind::Skeleton => self.brain.in_powder_snow,
            Kind::Zombie | Kind::Husk => self.brain.eyes_in_water,
            _ => false,
        }
    }

    /// Identify travel's ground jump before running it. The boolean records
    /// whether travel would also create a request from powder snow contact.
    pub(crate) fn ground_jump_request(
        &self,
        registry: &crate::registry::RegistrySnapshot,
        fluids: Option<&crate::fluids::Fluids>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        jump: bool,
    ) -> io::Result<Option<bool>> {
        if !self.pose.grounded
            || self.brain.jump_delay > 1
            || self.kind.horse_family() && self.brain.controlled && self.horse.jump_pending > 0.
        {
            return Ok(None);
        }
        let powder_candidate = !self.no_ai
            && !self.brain.controlled
            && (matches!(
                self.kind,
                Kind::Rabbit | Kind::Endermite | Kind::Silverfish | Kind::Fox
            )
                || self.plugin_equipment_slot(2).map_or_else(
                    || self.gear.leather_boots(),
                    |boots| {
                        boots.as_ref().is_some_and(|item| item.id == "minecraft:leather_boots")
                    },
                ));
        if !jump && !powder_candidate {
            return Ok(None);
        }
        self.pose.validate()?;
        let [x, y, z] = self.pose.pos.map(|v| v.floor() as i32);
        if block(x, y.clamp(-64, 319), z).is_none() {
            return Ok(None);
        }
        let mut view = crate::drops::motion::Blocks { registry, block };
        let powder_contact = powder_candidate
            && (self.brain.in_powder_snow
                || view
                    .at([x, y, z])?
                    .is_some_and(|(state, _)| state.name == "minecraft:powder_snow"))
            && view.at([x, y + 1, z])?.is_some_and(|(state, meta)| {
                state.name == "minecraft:powder_snow" || meta.collision.is_empty()
            });
        if !jump && !powder_contact {
            return Ok(None);
        }
        let [water, lava] = if let Some(fluids) = fluids {
            use crate::fluids::FluidKind;
            let contact = view.contact(fluids, self.body(self.pose.pos), self.eyes()[1])?;
            [
                contact.depth(FluidKind::Water),
                contact.depth(FluidKind::Lava),
            ]
        } else {
            self.immersion(registry, block)
        };
        if water.max(lava) > self.fluid_jump_threshold() {
            return Ok(None);
        }
        let powder_jump = powder_contact && water == 0. && lava == 0.;
        Ok((jump || powder_jump).then_some(powder_jump))
    }

    pub fn new(id: i32, kind: Kind, pose: EntityPose, persistent: bool) -> io::Result<Self> {
        if id <= 0 {
            return Err(invalid("invalid mob entity ID"));
        }
        pose.validate()?;
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        Ok(Self::initialize(id, uuid, kind, pose, persistent))
    }

    pub(crate) fn likes(&self, player: [u8; 16]) -> bool {
        self.kind == Kind::Allay && self.allay.liked == Some(player)
    }

    pub(crate) fn witch_drinking(&self) -> bool {
        self.brain
            .witch
            .as_deref()
            .is_some_and(|w| w.drinking.is_some())
    }

    pub(crate) fn carried_item(&self) -> Option<&crate::player_data::Item> {
        if let Some(copper) = &self.copper {
            copper.held.as_ref()
        } else if matches!(self.kind, Kind::Fox | Kind::Panda | Kind::Dolphin) {
            self.mouth.as_deref()
        } else if self.kind == Kind::Witch {
            self.brain.witch.as_deref()?.potion.as_deref()
        } else {
            self.allay.held.as_deref()
        }
    }

    pub(crate) fn main_hand(&self) -> Option<crate::player_data::Item> {
        if let Some(state) = &self.nether {
            return state.weapon.clone();
        }
        if let Some(item) = self.gear.trial_item() {
            return Some(item);
        }
        match self.kind {
            Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::Illusioner
                if !self.brain.bow.unarmed =>
            {
                Some(
                    crate::player_data::Item::new(Illusioner::DEFAULT_WEAPON, 1)
                        .expect("valid bow"),
                )
            }
            Kind::Zombie | Kind::Drowned | Kind::Husk | Kind::ZombieVillager => self.gear.weapon(),
            Kind::Pillager | Kind::Vindicator => {
                let (mut item, enchant) = if self.kind == Kind::Pillager {
                    (
                        self.pillager.as_deref()?.crossbow()?,
                        "minecraft:quick_charge",
                    )
                } else {
                    (
                        crate::player_data::Item::new("minecraft:iron_axe", 1).expect("valid axe"),
                        "minecraft:sharpness",
                    )
                };
                if self.brain.raid_enchant > 0 {
                    item.set_exact_levels(
                        "minecraft:enchantments",
                        [(
                            enchant,
                            crate::nbt::Tag::Int(self.brain.raid_enchant.into()),
                        )]
                        .into_iter()
                        .collect(),
                    );
                }
                Some(item)
            }
            Kind::Allay | Kind::Witch | Kind::Fox | Kind::Panda | Kind::CopperGolem => {
                self.carried_item().cloned()
            }
            Kind::Vex => Some(
                crate::player_data::Item::new("minecraft:iron_sword", 1).expect("valid vex sword"),
            ),
            Kind::WitherSkeleton => Some(Kind::wither_sword()),
            Kind::ZombifiedPiglin => {
                let name = if self.brain.piglin.spear {
                    "minecraft:golden_spear"
                } else {
                    "minecraft:golden_sword"
                };
                Some(crate::player_data::Item::new(name, 1).expect("valid piglin equipment"))
            }
            _ => None,
        }
    }

    fn initialize(id: i32, uuid: [u8; 16], kind: Kind, pose: EntityPose, persistent: bool) -> Self {
        Self::with_uuid(
            id,
            uuid,
            kind,
            pose,
            persistent || kind == Kind::CopperGolem,
        )
    }

    fn with_uuid(id: i32, uuid: [u8; 16], kind: Kind, pose: EntityPose, persistent: bool) -> Self {
        let mut brain = Brain::seeded(uuid, pose.rotation[0]);
        if kind == Kind::Illusioner {
            brain.illusioner = Some(Box::default());
        }
        if kind == Kind::Witch {
            brain.witch = Some(Box::default());
        }
        if kind == Kind::ZombifiedPiglin {
            let mut rng = brain.rng();
            brain.piglin.spear = rng.next_bounded(20) == 0;
            brain.piglin.anger_end = -1;
            brain.random = rng.state().seed;
        }
        let egg_time = if kind == Kind::Chicken {
            let mut rng = brain.rng();
            let ticks = simulation_bridge::chicken_egg_delay(&mut rng);
            brain.random = rng.state().seed;
            ticks
        } else {
            0
        };
        Self {
            id,
            uuid,
            kind,
            pose,
            mannequin: (kind == Kind::Mannequin).then(Arc::default),
            home_restriction: None,
            chicken_jockey: false,
            egg_time,
            leash: None,
            portal_cooldown: 0,
            chicken_variant: ChickenVariant::Temperate,
            land_variant: ChickenVariant::Temperate,
            sound_variant: Kind::CLASSIC_SOUND,
            mooshroom_variant: MushroomVariant::Red,
            mooshroom_lightning: None,
            sniffer: (kind == Kind::Sniffer).then(Box::default),
            sulfur_cube: (kind == Kind::SulfurCube).then(SulfurCube::default),
            age: 0,
            forced_age: 0,
            age_locked: false,
            in_love: 0,
            love_cause: None,
            wool_color: 0,
            sheared: false,
            powered: false,
            ignited: false,
            fuse: 30,
            explosion_radius: 3,
            swell: 0,
            swell_dir: -1,
            saddle: None,
            saddle_drop: false,
            health: kind.max_health(),
            effects: Default::default(),
            attributes: Default::default(),
            transient_modifiers: Default::default(),
            carried_block: None,
            air: kind.air_supply(),
            frozen: 0,
            affliction_time: 0,
            conversion_time: None,
            freeze_locked: false,
            fire_ticks: 0,
            fall_distance: 0.,
            ticks: 0,
            endermite_life: 0,
            hurt_ticks: 0,
            damage_cooldown: 0,
            max_damage_ticks: 20,
            save_entity: true,
            collidable: true,
            can_pick_up: false,
            last_damage: 0.,
            damage_sequence: 0,
            protectors: None,
            plugin_equipment: None,
            plugin_teleports: 0,
            direct_hit: None,
            criterion_hit: None,
            damage_type: "minecraft:generic",
            attacker: None,
            damage_projectile: None,
            kill_credit: None,
            death_ticks: 0,
            persistent,
            persistent_data: Default::default(),
            extra_nbt: None,
            scoreboard_tags: Default::default(),
            waypoint: Default::default(),
            glowing_tag: false,
            invisible_tag: false,
            custom_name: None,
            custom_name_component: None,
            name_revision: 0,
            name_visible: false,
            no_ai: false,
            silent: false,
            no_gravity: false,
            invulnerable: false,
            spawn_origin: None,
            from_spawner: false,
            trial_spawned: false,
            pillager: (kind == Kind::Pillager).then(Box::default),
            pillager_inventory: None,
            baby_zombie: false,
            baby_speed: 0.5,
            gear: Gear::default(),
            drop_chances: None,
            horse: Horse::new(kind),
            camel: Default::default(),
            ravager: (kind == Kind::Ravager).then(Box::default),
            warden: (kind == Kind::Warden).then(Box::default),
            allay: Default::default(),
            squid: kind
                .squid()
                .then(|| Box::new(squid::Squid::new(&mut brain))),
            dolphin: (kind == Kind::Dolphin).then(Box::default),
            nautilus: nautilus::Nautilus::default(),
            frog: (kind == Kind::Frog).then(Box::default),
            bat_flags: i8::from(kind == Kind::Bat),
            nether: kind.nether().then(|| Box::new(Nether::default())),
            phantom: matches!(kind, Kind::Phantom(_)).then(|| Box::new(Phantom::new(pose.pos))),
            turtle: (kind == Kind::Turtle).then(|| {
                Box::new(fish::Turtle {
                    home: pose.pos.map(|v| v.floor() as i32),
                    ..Default::default()
                })
            }),
            fish: {
                let mut fish = Fish {
                    from_bucket: kind == Kind::Tadpole,
                    ..Fish::default()
                };
                if kind.schooling() {
                    let mut random = brain.rng();
                    fish.reset_school_delay(&mut random);
                    brain.random = random.state().seed;
                }
                fish
            },
            wolf: Wolf::default(),
            cat: Cat::default(),
            parrot_variant: 0,
            rabbit: Default::default(),
            fox: (kind == Kind::Fox).then(Box::default),
            panda: (kind == Kind::Panda).then(Box::default),
            bear_standing: false,
            bear_warning: 0,
            armadillo: (kind == Kind::Armadillo).then(|| Box::new(Armadillo::new(&mut brain))),
            goat: (kind == Kind::Goat).then(Box::default),
            wither: (kind == Kind::Wither).then(Box::default),
            creaking_home: None,
            creaking_resin: 0,
            mouth: None,
            mouth_drop: false,
            villager: Villager::new(kind),
            trader: Trader {
                delay: if kind == Kind::TraderLlama { 47_999 } else { 0 },
                ..Trader::default()
            },
            golem: Golem {
                anger_end: -1,
                ..Default::default()
            },
            copper: (kind == Kind::CopperGolem)
                .then(|| Box::new(copper::CopperGolem::new(&mut brain))),
            bee: Bee::new(kind, &mut brain),
            brain,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetReason {
    ClosestPlayer,
    ClosestEntity,
    TargetAttackedEntity,
    TargetDied,
    TargetInvalid,
    ForgotTarget,
    TargetAttackedNearbyEntity,
    DefendVillage,
    TargetAttackedOwner,
    OwnerAttackedTarget,
    Tempt,
    Reinforcement,
}

/// Called before the attack goal uses a changed target. The outer None
/// cancels the change, while a successful inner None clears the target.
pub(crate) type TargetFilter<'a> =
    dyn Fn(&Mob, Option<i32>, Option<Target>, TargetReason) -> Option<Option<Target>> + 'a;

/// Player posture and equipment used by fresh combat target searches.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlayerVisibility {
    scale: f64,
    disguise: Option<Kind>,
}

impl PlayerVisibility {
    pub(crate) fn new(flags: u8, armor_count: usize, head: Option<&str>) -> Self {
        let mut scale = 1.;
        if flags & 2 != 0 {
            scale *= 0.8;
        }
        if flags & 32 != 0 {
            scale *= 0.7 * (armor_count as f64 / 4.).max(f64::from(0.1f32));
        }
        let disguise = match head {
            Some("minecraft:skeleton_skull") => Some(Kind::Skeleton),
            Some("minecraft:zombie_head") => Some(Kind::Zombie),
            Some("minecraft:creeper_head") => Some(Kind::Creeper),
            Some("minecraft:piglin_head") => Some(Kind::Piglin),
            _ => None,
        };
        Self { scale, disguise }
    }

    pub(crate) fn range(self, targeter: Kind, follow_range: f64) -> f64 {
        let disguise = self.disguise == Some(targeter)
            || (self.disguise == Some(Kind::Piglin) && targeter == Kind::PiglinBrute);
        (follow_range * self.scale * if disguise { 0.5 } else { 1. }).max(2.)
    }

    pub(crate) fn affects_range(self) -> bool {
        self.scale != 1. || self.disguise.is_some()
    }
}

/// Immutable player information visible to an entity tick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub id: i32,
    pub pos: [f64; 3],
    pub vulnerable: bool,
    pub lures: u32,
    pub tempt_range: f64,
    pub eye: f64,
    pub body: crate::registry::CollisionBox,
}

/// The player loop resolves equipment, cooldown and plugin events on delivery.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strike {
    pub kind: Kind,
    /// Snapshot the bounding box dimensions on the attacking entity's tick.
    pub dimensions: [f64; 2],
    /// Captured on the attacking mob's tick, before player difficulty scaling.
    pub damage: f32,
    pub target: i32,
    pub source: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub health: f32,
    pub burning: bool,
    pub armed: bool,
    pub trial_knockback: bool,
    pub baby_zombie: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CriterionHit {
    pub attacker: i32,
    pub cause: &'static str,
    pub dealt: f32,
    pub taken: f32,
    pub direct: Option<DamageActor>,
}

/// A projectile can be discarded before the death table runs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DamageActor {
    pub id: i32,
    pub kind: &'static str,
    pub pos: [f64; 3],
}
