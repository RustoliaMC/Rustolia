//! `org.bukkit.loot` loot-table contracts.
//!
//! [`LootTables`] enumerates the built-in loot tables keyed to the
//! `minecraft:loot_table` registry. [`LootTable`] carries an opaque id,
//! [`LootContext`] is the immutable builder-built query context, and
//! [`Lootable`] is the container-interface for block/entity loot holders.

/// The loot tables registered as enum constants on Paper's `LootTables`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LootTables {
    AbandonedMineshaft,
    BuriedTreasure,
    DesertPyramid,
    EndCityTreasure,
    IglooChest,
    JungleTemple,
    JungleTempleDispenser,
    NetherBridge,
    PillagerOutpost,
    BastionTreasure,
    BastionOther,
    BastionBridge,
    BastionHoglinStable,
    AncientCity,
    AncientCityIceBox,
    RuinedPortal,
    TrialChambersReward,
    TrialChambersRewardCommon,
    TrialChambersRewardRare,
    TrialChambersRewardUnique,
    TrialChambersRewardOminous,
    TrialChambersRewardOminousCommon,
    TrialChambersRewardOminousRare,
    TrialChambersRewardOminousUnique,
    TrialChambersSupply,
    TrialChambersCorridor,
    TrialChambersIntersection,
    TrialChambersIntersectionBarrel,
    TrialChambersEntrance,
    TrialChambersCorridorDispenser,
    TrialChambersChamberDispenser,
    TrialChambersWaterDispenser,
    TrialChambersCorridorPot,
    EquipmentTrialChamber,
    EquipmentTrialChamberRanged,
    EquipmentTrialChamberMelee,
    ShipwreckMap,
    ShipwreckSupply,
    ShipwreckTreasure,
    SimpleDungeon,
    SpawnBonusChest,
    StrongholdCorridor,
    StrongholdCrossing,
    StrongholdLibrary,
    UnderwaterRuinBig,
    UnderwaterRuinSmall,
    VillageArmorer,
    VillageButcher,
    VillageCartographer,
    VillageDesertHouse,
    VillageFisher,
    VillageFletcher,
    VillageMason,
    VillagePlainsHouse,
    VillageSavannaHouse,
    VillageShepherd,
    VillageSnowyHouse,
    VillageTaigaHouse,
    VillageTannery,
    VillageTemple,
    VillageToolsmith,
    VillageWeaponsmith,
    WoodlandMansion,
    AbandonedCampCommonChest,
    AbandonedCampSecretChest,
    AbandonedCampBarrel,
    ArmorStand,
    Axolotl,
    Bat,
    Bee,
    Blaze,
    Cat,
    CaveSpider,
    Chicken,
    Cod,
    Cow,
    Creeper,
    Dolphin,
    Donkey,
    Drowned,
    ElderGuardian,
    EnderDragon,
    Enderman,
    Endermite,
    Evoker,
    Fox,
    Ghast,
    Giant,
    GlowSquid,
    Goat,
    Guardian,
    Hoglin,
    Horse,
    Husk,
    Illusioner,
    IronGolem,
    Llama,
    MagmaCube,
    Mooshroom,
    Mule,
    Ocelot,
    Panda,
    Parrot,
    Phantom,
    Pig,
    Piglin,
    PiglinBrute,
    Pillager,
    Player,
    PolarBear,
    Pufferfish,
    Rabbit,
    Ravager,
    Salmon,
    Shulker,
    Silverfish,
    Skeleton,
    SkeletonHorse,
    Slime,
    SnowGolem,
    Spider,
    Squid,
    Stray,
    Strider,
    TraderLlama,
    TropicalFish,
    Turtle,
    Vex,
    Villager,
    Vindicator,
    WanderingTrader,
    Witch,
    Wither,
    WitherSkeleton,
    Wolf,
    Zoglin,
    Zombie,
    ZombieHorse,
    ZombieVillager,
    ZombifiedPiglin,
    ChargedCreeper,
    ChargedCreeperPiglin,
    ChargedCreeperCreeper,
    ChargedCreeperSkeleton,
    ChargedCreeperWitherSkeleton,
    ChargedCreeperZombie,
    ArmorerGift,
    ButcherGift,
    CartographerGift,
    CatMorningGift,
    ClericGift,
    FarmerGift,
    FishermanGift,
    Fishing,
    FishingFish,
    FishingJunk,
    FishingTreasure,
    FletcherGift,
    LeatherworkerGift,
    LibrarianGift,
    MasonGift,
    ShepherdGift,
    ToolsmithGift,
    WeaponsmithGift,
    UnemployedGift,
    BabyVillagerGift,
    SnifferDigging,
    TurtleGrow,
    PandaSneeze,
    ChickenLay,
    ArmadilloShed,
    PiglinBartering,
    TrialChamberKey,
    TrialChamberConsumables,
    OminousTrialChamberKey,
    OminousTrialChamberConsumables,
    TrialChamberItemsToDropWhenOminous,
    ShearingBogged,
    ShearingMooshroom,
    ShearingMooshroomRed,
    ShearingMooshroomBrown,
    ShearingSnowGolem,
    ShearingSheep,
    ShearingSheepBlack,
    ShearingSheepBlue,
    ShearingSheepBrown,
    ShearingSheepCyan,
    ShearingSheepGray,
    ShearingSheepGreen,
    ShearingSheepLightBlue,
    ShearingSheepLightGray,
    ShearingSheepLime,
    ShearingSheepMagenta,
    ShearingSheepOrange,
    ShearingSheepPink,
    ShearingSheepPurple,
    ShearingSheepRed,
    ShearingSheepWhite,
    ShearingSheepYellow,
    TillRootedDirt,
    CarvePumpkin,
    HarvestCaveVine,
    HarvestSweetBerryBush,
    HarvestBeehive,
    BrushArmadillo,
    DesertWellArchaeology,
    DesertPyramidArchaeology,
    TrailRuinsArchaeologyCommon,
    TrailRuinsArchaeologyRare,
    OceanRuinWarmArchaeology,
    OceanRuinColdArchaeology,
    Sheep,
    SheepBlack,
    SheepBlue,
    SheepBrown,
    SheepCyan,
    SheepGray,
    SheepGreen,
    SheepLightBlue,
    SheepLightGray,
    SheepLime,
    SheepMagenta,
    SheepOrange,
    SheepPink,
    SheepPurple,
    SheepRed,
    SheepWhite,
    SheepYellow,
}

impl LootTables {
    /// The registry key for this loot table.
    pub const fn key(self) -> &'static str {
        match self {
            LootTables::AbandonedMineshaft => "chests/abandoned_mineshaft",
            LootTables::BuriedTreasure => "chests/buried_treasure",
            LootTables::DesertPyramid => "chests/desert_pyramid",
            LootTables::EndCityTreasure => "chests/end_city_treasure",
            LootTables::IglooChest => "chests/igloo_chest",
            LootTables::JungleTemple => "chests/jungle_temple",
            LootTables::JungleTempleDispenser => "chests/jungle_temple_dispenser",
            LootTables::NetherBridge => "chests/nether_bridge",
            LootTables::PillagerOutpost => "chests/pillager_outpost",
            LootTables::BastionTreasure => "chests/bastion_treasure",
            LootTables::BastionOther => "chests/bastion_other",
            LootTables::BastionBridge => "chests/bastion_bridge",
            LootTables::BastionHoglinStable => "chests/bastion_hoglin_stable",
            LootTables::AncientCity => "chests/ancient_city",
            LootTables::AncientCityIceBox => "chests/ancient_city_ice_box",
            LootTables::RuinedPortal => "chests/ruined_portal",
            LootTables::TrialChambersReward => "chests/trial_chambers/reward",
            LootTables::TrialChambersRewardCommon => "chests/trial_chambers/reward_common",
            LootTables::TrialChambersRewardRare => "chests/trial_chambers/reward_rare",
            LootTables::TrialChambersRewardUnique => "chests/trial_chambers/reward_unique",
            LootTables::TrialChambersRewardOminous => "chests/trial_chambers/reward_ominous",
            LootTables::TrialChambersRewardOminousCommon => {
                "chests/trial_chambers/reward_ominous_common"
            }
            LootTables::TrialChambersRewardOminousRare => {
                "chests/trial_chambers/reward_ominous_rare"
            }
            LootTables::TrialChambersRewardOminousUnique => {
                "chests/trial_chambers/reward_ominous_unique"
            }
            LootTables::TrialChambersSupply => "chests/trial_chambers/supply",
            LootTables::TrialChambersCorridor => "chests/trial_chambers/corridor",
            LootTables::TrialChambersIntersection => "chests/trial_chambers/intersection",
            LootTables::TrialChambersIntersectionBarrel => {
                "chests/trial_chambers/intersection_barrel"
            }
            LootTables::TrialChambersEntrance => "chests/trial_chambers/entrance",
            LootTables::TrialChambersCorridorDispenser => "dispensers/trial_chambers/corridor",
            LootTables::TrialChambersChamberDispenser => "dispensers/trial_chambers/chamber",
            LootTables::TrialChambersWaterDispenser => "dispensers/trial_chambers/water",
            LootTables::TrialChambersCorridorPot => "pots/trial_chambers/corridor",
            LootTables::EquipmentTrialChamber => "equipment/trial_chamber",
            LootTables::EquipmentTrialChamberRanged => "equipment/trial_chamber_ranged",
            LootTables::EquipmentTrialChamberMelee => "equipment/trial_chamber_melee",
            LootTables::ShipwreckMap => "chests/shipwreck_map",
            LootTables::ShipwreckSupply => "chests/shipwreck_supply",
            LootTables::ShipwreckTreasure => "chests/shipwreck_treasure",
            LootTables::SimpleDungeon => "chests/simple_dungeon",
            LootTables::SpawnBonusChest => "chests/spawn_bonus_chest",
            LootTables::StrongholdCorridor => "chests/stronghold_corridor",
            LootTables::StrongholdCrossing => "chests/stronghold_crossing",
            LootTables::StrongholdLibrary => "chests/stronghold_library",
            LootTables::UnderwaterRuinBig => "chests/underwater_ruin_big",
            LootTables::UnderwaterRuinSmall => "chests/underwater_ruin_small",
            LootTables::VillageArmorer => "chests/village/village_armorer",
            LootTables::VillageButcher => "chests/village/village_butcher",
            LootTables::VillageCartographer => "chests/village/village_cartographer",
            LootTables::VillageDesertHouse => "chests/village/village_desert_house",
            LootTables::VillageFisher => "chests/village/village_fisher",
            LootTables::VillageFletcher => "chests/village/village_fletcher",
            LootTables::VillageMason => "chests/village/village_mason",
            LootTables::VillagePlainsHouse => "chests/village/village_plains_house",
            LootTables::VillageSavannaHouse => "chests/village/village_savanna_house",
            LootTables::VillageShepherd => "chests/village/village_shepherd",
            LootTables::VillageSnowyHouse => "chests/village/village_snowy_house",
            LootTables::VillageTaigaHouse => "chests/village/village_taiga_house",
            LootTables::VillageTannery => "chests/village/village_tannery",
            LootTables::VillageTemple => "chests/village/village_temple",
            LootTables::VillageToolsmith => "chests/village/village_toolsmith",
            LootTables::VillageWeaponsmith => "chests/village/village_weaponsmith",
            LootTables::WoodlandMansion => "chests/woodland_mansion",
            LootTables::AbandonedCampCommonChest => "chests/abandoned_camp_common_chest",
            LootTables::AbandonedCampSecretChest => "chests/abandoned_camp_secret_chest",
            LootTables::AbandonedCampBarrel => "barrels/abandoned_camp_barrel",
            LootTables::ArmorStand => "entities/armor_stand",
            LootTables::Axolotl => "entities/axolotl",
            LootTables::Bat => "entities/bat",
            LootTables::Bee => "entities/bee",
            LootTables::Blaze => "entities/blaze",
            LootTables::Cat => "entities/cat",
            LootTables::CaveSpider => "entities/cave_spider",
            LootTables::Chicken => "entities/chicken",
            LootTables::Cod => "entities/cod",
            LootTables::Cow => "entities/cow",
            LootTables::Creeper => "entities/creeper",
            LootTables::Dolphin => "entities/dolphin",
            LootTables::Donkey => "entities/donkey",
            LootTables::Drowned => "entities/drowned",
            LootTables::ElderGuardian => "entities/elder_guardian",
            LootTables::EnderDragon => "entities/ender_dragon",
            LootTables::Enderman => "entities/enderman",
            LootTables::Endermite => "entities/endermite",
            LootTables::Evoker => "entities/evoker",
            LootTables::Fox => "entities/fox",
            LootTables::Ghast => "entities/ghast",
            LootTables::Giant => "entities/giant",
            LootTables::GlowSquid => "entities/glow_squid",
            LootTables::Goat => "entities/goat",
            LootTables::Guardian => "entities/guardian",
            LootTables::Hoglin => "entities/hoglin",
            LootTables::Horse => "entities/horse",
            LootTables::Husk => "entities/husk",
            LootTables::Illusioner => "entities/illusioner",
            LootTables::IronGolem => "entities/iron_golem",
            LootTables::Llama => "entities/llama",
            LootTables::MagmaCube => "entities/magma_cube",
            LootTables::Mooshroom => "entities/mooshroom",
            LootTables::Mule => "entities/mule",
            LootTables::Ocelot => "entities/ocelot",
            LootTables::Panda => "entities/panda",
            LootTables::Parrot => "entities/parrot",
            LootTables::Phantom => "entities/phantom",
            LootTables::Pig => "entities/pig",
            LootTables::Piglin => "entities/piglin",
            LootTables::PiglinBrute => "entities/piglin_brute",
            LootTables::Pillager => "entities/pillager",
            LootTables::Player => "entities/player",
            LootTables::PolarBear => "entities/polar_bear",
            LootTables::Pufferfish => "entities/pufferfish",
            LootTables::Rabbit => "entities/rabbit",
            LootTables::Ravager => "entities/ravager",
            LootTables::Salmon => "entities/salmon",
            LootTables::Shulker => "entities/shulker",
            LootTables::Silverfish => "entities/silverfish",
            LootTables::Skeleton => "entities/skeleton",
            LootTables::SkeletonHorse => "entities/skeleton_horse",
            LootTables::Slime => "entities/slime",
            LootTables::SnowGolem => "entities/snow_golem",
            LootTables::Spider => "entities/spider",
            LootTables::Squid => "entities/squid",
            LootTables::Stray => "entities/stray",
            LootTables::Strider => "entities/strider",
            LootTables::TraderLlama => "entities/trader_llama",
            LootTables::TropicalFish => "entities/tropical_fish",
            LootTables::Turtle => "entities/turtle",
            LootTables::Vex => "entities/vex",
            LootTables::Villager => "entities/villager",
            LootTables::Vindicator => "entities/vindicator",
            LootTables::WanderingTrader => "entities/wandering_trader",
            LootTables::Witch => "entities/witch",
            LootTables::Wither => "entities/wither",
            LootTables::WitherSkeleton => "entities/wither_skeleton",
            LootTables::Wolf => "entities/wolf",
            LootTables::Zoglin => "entities/zoglin",
            LootTables::Zombie => "entities/zombie",
            LootTables::ZombieHorse => "entities/zombie_horse",
            LootTables::ZombieVillager => "entities/zombie_villager",
            LootTables::ZombifiedPiglin => "entities/zombified_piglin",
            LootTables::ChargedCreeper => "charged_creeper/root",
            LootTables::ChargedCreeperPiglin => "charged_creeper/piglin",
            LootTables::ChargedCreeperCreeper => "charged_creeper/creeper",
            LootTables::ChargedCreeperSkeleton => "charged_creeper/skeleton",
            LootTables::ChargedCreeperWitherSkeleton => "charged_creeper/wither_skeleton",
            LootTables::ChargedCreeperZombie => "charged_creeper/zombie",
            LootTables::ArmorerGift => "gameplay/hero_of_the_village/armorer_gift",
            LootTables::ButcherGift => "gameplay/hero_of_the_village/butcher_gift",
            LootTables::CartographerGift => "gameplay/hero_of_the_village/cartographer_gift",
            LootTables::CatMorningGift => "gameplay/cat_morning_gift",
            LootTables::ClericGift => "gameplay/hero_of_the_village/cleric_gift",
            LootTables::FarmerGift => "gameplay/hero_of_the_village/farmer_gift",
            LootTables::FishermanGift => "gameplay/hero_of_the_village/fisherman_gift",
            LootTables::Fishing => "gameplay/fishing",
            LootTables::FishingFish => "gameplay/fishing/fish",
            LootTables::FishingJunk => "gameplay/fishing/junk",
            LootTables::FishingTreasure => "gameplay/fishing/treasure",
            LootTables::FletcherGift => "gameplay/hero_of_the_village/fletcher_gift",
            LootTables::LeatherworkerGift => "gameplay/hero_of_the_village/leatherworker_gift",
            LootTables::LibrarianGift => "gameplay/hero_of_the_village/librarian_gift",
            LootTables::MasonGift => "gameplay/hero_of_the_village/mason_gift",
            LootTables::ShepherdGift => "gameplay/hero_of_the_village/shepherd_gift",
            LootTables::ToolsmithGift => "gameplay/hero_of_the_village/toolsmith_gift",
            LootTables::WeaponsmithGift => "gameplay/hero_of_the_village/weaponsmith_gift",
            LootTables::UnemployedGift => "gameplay/hero_of_the_village/unemployed_gift",
            LootTables::BabyVillagerGift => "gameplay/hero_of_the_village/baby_gift",
            LootTables::SnifferDigging => "gameplay/sniffer_digging",
            LootTables::TurtleGrow => "gameplay/turtle_grow",
            LootTables::PandaSneeze => "gameplay/panda_sneeze",
            LootTables::ChickenLay => "gameplay/chicken_lay",
            LootTables::ArmadilloShed => "gameplay/armadillo_shed",
            LootTables::PiglinBartering => "gameplay/piglin_bartering",
            LootTables::TrialChamberKey => "spawners/trial_chamber/key",
            LootTables::TrialChamberConsumables => "spawners/trial_chamber/consumables",
            LootTables::OminousTrialChamberKey => "spawners/ominous/trial_chamber/key",
            LootTables::OminousTrialChamberConsumables => {
                "spawners/ominous/trial_chamber/consumables"
            }
            LootTables::TrialChamberItemsToDropWhenOminous => {
                "spawners/trial_chamber/items_to_drop_when_ominous"
            }
            LootTables::ShearingBogged => "shearing/bogged",
            LootTables::ShearingMooshroom => "shearing/mooshroom",
            LootTables::ShearingMooshroomRed => "shearing/mooshroom/red",
            LootTables::ShearingMooshroomBrown => "shearing/mooshroom/brown",
            LootTables::ShearingSnowGolem => "shearing/snow_golem",
            LootTables::ShearingSheep => "shearing/sheep",
            LootTables::ShearingSheepBlack => "shearing/sheep/black",
            LootTables::ShearingSheepBlue => "shearing/sheep/blue",
            LootTables::ShearingSheepBrown => "shearing/sheep/brown",
            LootTables::ShearingSheepCyan => "shearing/sheep/cyan",
            LootTables::ShearingSheepGray => "shearing/sheep/gray",
            LootTables::ShearingSheepGreen => "shearing/sheep/green",
            LootTables::ShearingSheepLightBlue => "shearing/sheep/light_blue",
            LootTables::ShearingSheepLightGray => "shearing/sheep/light_gray",
            LootTables::ShearingSheepLime => "shearing/sheep/lime",
            LootTables::ShearingSheepMagenta => "shearing/sheep/magenta",
            LootTables::ShearingSheepOrange => "shearing/sheep/orange",
            LootTables::ShearingSheepPink => "shearing/sheep/pink",
            LootTables::ShearingSheepPurple => "shearing/sheep/purple",
            LootTables::ShearingSheepRed => "shearing/sheep/red",
            LootTables::ShearingSheepWhite => "shearing/sheep/white",
            LootTables::ShearingSheepYellow => "shearing/sheep/yellow",
            LootTables::TillRootedDirt => "till/rooted_dirt",
            LootTables::CarvePumpkin => "carve/pumpkin",
            LootTables::HarvestCaveVine => "harvest/cave_vine",
            LootTables::HarvestSweetBerryBush => "harvest/sweet_berry_bush",
            LootTables::HarvestBeehive => "harvest/beehive",
            LootTables::BrushArmadillo => "brush/armadillo",
            LootTables::DesertWellArchaeology => "archaeology/desert_well",
            LootTables::DesertPyramidArchaeology => "archaeology/desert_pyramid",
            LootTables::TrailRuinsArchaeologyCommon => "archaeology/trail_ruins_common",
            LootTables::TrailRuinsArchaeologyRare => "archaeology/trail_ruins_rare",
            LootTables::OceanRuinWarmArchaeology => "archaeology/ocean_ruin_warm",
            LootTables::OceanRuinColdArchaeology => "archaeology/ocean_ruin_cold",
            LootTables::Sheep => "entities/sheep",
            LootTables::SheepBlack => "entities/sheep/black",
            LootTables::SheepBlue => "entities/sheep/blue",
            LootTables::SheepBrown => "entities/sheep/brown",
            LootTables::SheepCyan => "entities/sheep/cyan",
            LootTables::SheepGray => "entities/sheep/gray",
            LootTables::SheepGreen => "entities/sheep/green",
            LootTables::SheepLightBlue => "entities/sheep/light_blue",
            LootTables::SheepLightGray => "entities/sheep/light_gray",
            LootTables::SheepLime => "entities/sheep/lime",
            LootTables::SheepMagenta => "entities/sheep/magenta",
            LootTables::SheepOrange => "entities/sheep/orange",
            LootTables::SheepPink => "entities/sheep/pink",
            LootTables::SheepPurple => "entities/sheep/purple",
            LootTables::SheepRed => "entities/sheep/red",
            LootTables::SheepWhite => "entities/sheep/white",
            LootTables::SheepYellow => "entities/sheep/yellow",
        }
    }
}

/// An opaque loot-table reference (`org.bukkit.loot.LootTable`). The random
/// item generation itself is host/registry behaviour, so the table identity is
/// modelled as a key string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LootTable {
    key: String,
}

impl LootTable {
    /// Build a loot-table reference from its key.
    pub fn new(key: &str) -> Self {
        LootTable {
            key: key.to_string(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

/// `LootContext.DEFAULT_LOOT_MODIFIER`: the sentinel for "no looting modifier".
pub const DEFAULT_LOOT_MODIFIER: i32 = -1;

/// A loot query context (`org.bukkit.loot.LootContext`). Constructed via the
/// [`LootContextBuilder`]; the location stands in for the Bukkit `Location` as
/// `(world, x, y, z)`.
#[derive(Clone, Debug, PartialEq)]
pub struct LootContext {
    location: (String, f64, f64, f64),
    luck: f32,
    looting_modifier: i32,
    looted_entity: Option<String>,
    killer: Option<String>,
}

impl LootContext {
    pub fn location(&self) -> &(String, f64, f64, f64) {
        &self.location
    }

    pub fn luck(&self) -> f32 {
        self.luck
    }

    pub fn looting_modifier(&self) -> i32 {
        self.looting_modifier
    }

    pub fn looted_entity(&self) -> Option<&str> {
        self.looted_entity.as_deref()
    }

    pub fn killer(&self) -> Option<&str> {
        self.killer.as_deref()
    }

    /// `LootContext.Builder`.
    pub fn builder(location: (String, f64, f64, f64)) -> LootContextBuilder {
        LootContextBuilder {
            location,
            luck: 0.0,
            looting_modifier: DEFAULT_LOOT_MODIFIER,
            looted_entity: None,
            killer: None,
        }
    }
}

/// `LootContext.Builder`: fluent builder for [`LootContext`].
#[derive(Clone, Debug)]
pub struct LootContextBuilder {
    location: (String, f64, f64, f64),
    luck: f32,
    looting_modifier: i32,
    looted_entity: Option<String>,
    killer: Option<String>,
}

impl LootContextBuilder {
    pub fn luck(mut self, luck: f32) -> Self {
        self.luck = luck;
        self
    }

    pub fn looting_modifier(mut self, modifier: i32) -> Self {
        self.looting_modifier = modifier;
        self
    }

    pub fn looted_entity(mut self, entity: Option<String>) -> Self {
        self.looted_entity = entity;
        self
    }

    pub fn killer(mut self, killer: Option<String>) -> Self {
        self.killer = killer;
        self
    }

    /// `build`: produce the immutable context.
    pub fn build(self) -> LootContext {
        LootContext {
            location: self.location,
            luck: self.luck,
            looting_modifier: self.looting_modifier,
            looted_entity: self.looted_entity,
            killer: self.killer,
        }
    }
}

/// `Lootable`: a block or entity that can hold a loot table and seed.
pub trait Lootable {
    fn loot_table(&self) -> Option<&LootTable>;
    fn set_loot_table(&mut self, table: Option<LootTable>);
    fn set_loot_table_with_seed(&mut self, table: Option<LootTable>, seed: i64);
    fn has_loot_table(&self) -> bool {
        self.loot_table().is_some()
    }
    fn clear_loot_table(&mut self) {
        self.set_loot_table(None);
    }
    fn seed(&self) -> i64;
    fn set_seed(&mut self, seed: i64);
}
