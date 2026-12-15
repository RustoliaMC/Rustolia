//! The Paper type registrations and Craft view inheritance hierarchy.
use super::{CraftEntity, EntityError, EntityHandle, EntityHost, EntityResult, Location, WorldId};

macro_rules! descriptors {
    ($($kind:ident => ($parent:expr, [$($interface:literal),*])),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum ViewKind { $($kind),* }

        impl ViewKind {
            pub const fn java_class(self) -> &'static str {
                match self { $(Self::$kind => stringify!($kind)),* }
            }

            pub const fn parent(self) -> Option<Self> {
                match self { $(Self::$kind => $parent),* }
            }

            pub const fn interfaces(self) -> &'static [&'static str] {
                match self { $(Self::$kind => &[$($interface),*]),* }
            }

            pub fn is_a(self, requested: Self) -> bool {
                let mut kind = Some(self);
                while let Some(current) = kind {
                    if current == requested || requested == Self::CraftEnemy && current.interfaces().contains(&"CraftEnemy") {
                        return true;
                    }
                    kind = current.parent();
                }
                false
            }

            pub fn implements(self, interface: &str) -> bool {
                let mut kind = Some(self);
                while let Some(current) = kind {
                    if current.interfaces().contains(&interface)
                        || interface == "Enemy" && current.interfaces().contains(&"CraftEnemy")
                    {
                        return true;
                    }
                    kind = current.parent();
                }
                false
            }
        }
    };
}

descriptors! {
    AbstractProjectile => (Some(Self::CraftEntity), ["Projectile"]),
    CraftAbstractArrow => (Some(Self::AbstractProjectile), ["AbstractArrow"]),
    CraftAbstractCow => (Some(Self::CraftAnimals), ["AbstractCow"]),
    CraftAbstractCubeMob => (Some(Self::CraftMob), ["AbstractCubeMob"]),
    CraftAbstractHorse => (Some(Self::CraftAnimals), ["AbstractHorse"]),
    CraftAbstractNautilus => (Some(Self::CraftTameableAnimal), ["AbstractNautilus"]),
    CraftAbstractSkeleton => (Some(Self::CraftMonster), ["AbstractSkeleton", "CraftRangedEntity"]),
    CraftAbstractVillager => (Some(Self::CraftAgeable), ["CraftMerchant", "AbstractVillager", "InventoryHolder"]),
    CraftAbstractWindCharge => (Some(Self::CraftFireball), ["AbstractWindCharge"]),
    CraftAcaciaBoat => (Some(Self::CraftBoat), ["AcaciaBoat"]),
    CraftAcaciaChestBoat => (Some(Self::CraftChestBoat), ["AcaciaChestBoat"]),
    CraftAgeable => (Some(Self::CraftCreature), ["Ageable"]),
    CraftAllay => (Some(Self::CraftCreature), ["Allay"]),
    CraftAmbient => (Some(Self::CraftMob), ["Ambient"]),
    CraftAnimals => (Some(Self::CraftAgeable), ["Animals"]),
    CraftAreaEffectCloud => (Some(Self::CraftEntity), ["AreaEffectCloud"]),
    CraftArmadillo => (Some(Self::CraftAnimals), ["Armadillo"]),
    CraftArmorStand => (Some(Self::CraftLivingEntity), ["ArmorStand"]),
    CraftArrow => (Some(Self::CraftAbstractArrow), ["Arrow"]),
    CraftAxolotl => (Some(Self::CraftAnimals), ["Axolotl", "PaperBucketable"]),
    CraftBambooChestRaft => (Some(Self::CraftChestBoat), ["BambooChestRaft"]),
    CraftBambooRaft => (Some(Self::CraftBoat), ["BambooRaft"]),
    CraftBat => (Some(Self::CraftAmbient), ["Bat"]),
    CraftBee => (Some(Self::CraftAnimals), ["Bee"]),
    CraftBirchBoat => (Some(Self::CraftBoat), ["BirchBoat"]),
    CraftBirchChestBoat => (Some(Self::CraftChestBoat), ["BirchChestBoat"]),
    CraftBlaze => (Some(Self::CraftMonster), ["Blaze"]),
    CraftBlockAttachedEntity => (Some(Self::CraftEntity), []),
    CraftBlockDisplay => (Some(Self::CraftDisplay), ["BlockDisplay"]),
    CraftBoat => (Some(Self::CraftVehicle), ["Boat", "PaperLeashable"]),
    CraftBogged => (Some(Self::CraftAbstractSkeleton), ["Bogged", "PaperShearable"]),
    CraftBreeze => (Some(Self::CraftMonster), ["Breeze"]),
    CraftBreezeWindCharge => (Some(Self::CraftAbstractWindCharge), ["BreezeWindCharge"]),
    CraftCamel => (Some(Self::CraftAbstractHorse), ["Camel"]),
    CraftCamelHusk => (Some(Self::CraftCamel), ["CamelHusk"]),
    CraftCat => (Some(Self::CraftTameableAnimal), ["Cat"]),
    CraftCaveSpider => (Some(Self::CraftSpider), ["CaveSpider"]),
    CraftCherryBoat => (Some(Self::CraftBoat), ["CherryBoat"]),
    CraftCherryChestBoat => (Some(Self::CraftChestBoat), ["CherryChestBoat"]),
    CraftChestBoat => (Some(Self::CraftBoat), ["ChestBoat", "PaperLootableEntityInventory"]),
    CraftChestedHorse => (Some(Self::CraftAbstractHorse), ["ChestedHorse"]),
    CraftChicken => (Some(Self::CraftAnimals), ["Chicken"]),
    CraftCod => (Some(Self::PaperSchoolableFish), ["Cod"]),
    CraftComplexPart => (Some(Self::CraftEntity), ["ComplexEntityPart"]),
    CraftCopperGolem => (Some(Self::CraftGolem), ["CopperGolem", "PaperShearable"]),
    CraftCow => (Some(Self::CraftAbstractCow), ["Cow"]),
    CraftCreaking => (Some(Self::CraftMonster), ["Creaking"]),
    CraftCreature => (Some(Self::CraftMob), ["Creature"]),
    CraftCreeper => (Some(Self::CraftMonster), ["Creeper"]),
    CraftCushion => (Some(Self::CraftBlockAttachedEntity), ["Cushion"]),
    CraftDarkOakBoat => (Some(Self::CraftBoat), ["DarkOakBoat"]),
    CraftDarkOakChestBoat => (Some(Self::CraftChestBoat), ["DarkOakChestBoat"]),
    CraftDisplay => (Some(Self::CraftEntity), ["Display"]),
    CraftDolphin => (Some(Self::CraftAgeable), ["Dolphin"]),
    CraftDonkey => (Some(Self::CraftChestedHorse), ["Donkey"]),
    CraftDragonFireball => (Some(Self::CraftFireball), ["DragonFireball"]),
    CraftDrowned => (Some(Self::CraftZombie), ["Drowned", "CraftRangedEntity"]),
    CraftEgg => (Some(Self::CraftThrowableProjectile), ["Egg"]),
    CraftElderGuardian => (Some(Self::CraftGuardian), ["ElderGuardian"]),
    CraftEnderCrystal => (Some(Self::CraftEntity), ["EnderCrystal"]),
    CraftEnderDragon => (Some(Self::CraftMob), ["EnderDragon", "CraftEnemy"]),
    CraftEnderDragonPart => (Some(Self::CraftComplexPart), ["EnderDragonPart"]),
    CraftEnderPearl => (Some(Self::CraftThrowableProjectile), ["EnderPearl"]),
    CraftEnderSignal => (Some(Self::CraftEntity), ["EnderSignal"]),
    CraftEnderman => (Some(Self::CraftMonster), ["Enderman"]),
    CraftEndermite => (Some(Self::CraftMonster), ["Endermite"]),
    CraftEnemy => (None, ["Enemy"]),
    CraftEntity => (None, ["Entity"]),
    CraftEntityFactory => (None, ["EntityFactory"]),
    CraftEntitySnapshot => (None, ["EntitySnapshot"]),
    CraftEntityTypes => (None, []),
    CraftEvoker => (Some(Self::CraftSpellcaster), ["Evoker"]),
    CraftEvokerFangs => (Some(Self::CraftEntity), ["EvokerFangs"]),
    CraftExperienceOrb => (Some(Self::CraftEntity), ["ExperienceOrb"]),
    CraftFallingBlock => (Some(Self::CraftEntity), ["FallingBlock"]),
    CraftFireball => (Some(Self::AbstractProjectile), ["Fireball"]),
    CraftFirework => (Some(Self::CraftProjectile), ["Firework"]),
    CraftFish => (Some(Self::CraftWaterMob), ["Fish", "PaperBucketable"]),
    CraftFishHook => (Some(Self::CraftProjectile), ["FishHook"]),
    CraftFox => (Some(Self::CraftAnimals), ["Fox"]),
    CraftFrog => (Some(Self::CraftAnimals), ["Frog"]),
    CraftGhast => (Some(Self::CraftMob), ["Ghast", "CraftEnemy"]),
    CraftGiant => (Some(Self::CraftMonster), ["Giant"]),
    CraftGlowItemFrame => (Some(Self::CraftItemFrame), ["GlowItemFrame"]),
    CraftGlowSquid => (Some(Self::CraftSquid), ["GlowSquid"]),
    CraftGoat => (Some(Self::CraftAnimals), ["Goat"]),
    CraftGolem => (Some(Self::CraftCreature), ["Golem"]),
    CraftGuardian => (Some(Self::CraftMonster), ["Guardian"]),
    CraftHanging => (Some(Self::CraftBlockAttachedEntity), ["Hanging"]),
    CraftHappyGhast => (Some(Self::CraftAnimals), ["HappyGhast"]),
    CraftHoglin => (Some(Self::CraftAnimals), ["Hoglin", "CraftEnemy"]),
    CraftHorse => (Some(Self::CraftAbstractHorse), ["Horse"]),
    CraftHumanEntity => (Some(Self::CraftLivingEntity), ["HumanEntity"]),
    CraftHusk => (Some(Self::CraftZombie), ["Husk"]),
    CraftIllager => (Some(Self::CraftRaider), ["Illager"]),
    CraftIllusioner => (Some(Self::CraftSpellcaster), ["Illusioner", "CraftRangedEntity"]),
    CraftInteraction => (Some(Self::CraftEntity), ["Interaction"]),
    CraftIronGolem => (Some(Self::CraftGolem), ["IronGolem"]),
    CraftItem => (Some(Self::CraftEntity), ["Item"]),
    CraftItemDisplay => (Some(Self::CraftDisplay), ["ItemDisplay"]),
    CraftItemFrame => (Some(Self::CraftHanging), ["ItemFrame"]),
    CraftJungleBoat => (Some(Self::CraftBoat), ["JungleBoat"]),
    CraftJungleChestBoat => (Some(Self::CraftChestBoat), ["JungleChestBoat"]),
    CraftLargeFireball => (Some(Self::CraftSizedFireball), ["LargeFireball"]),
    CraftLeash => (Some(Self::CraftBlockAttachedEntity), ["LeashHitch"]),
    CraftLightningStrike => (Some(Self::CraftEntity), ["LightningStrike"]),
    CraftLivingEntity => (Some(Self::CraftEntity), ["LivingEntity"]),
    CraftLlama => (Some(Self::CraftChestedHorse), ["Llama", "CraftRangedEntity"]),
    CraftLlamaSpit => (Some(Self::AbstractProjectile), ["LlamaSpit"]),
    CraftMagmaCube => (Some(Self::CraftAbstractCubeMob), ["MagmaCube", "CraftEnemy"]),
    CraftMangroveBoat => (Some(Self::CraftBoat), ["MangroveBoat"]),
    CraftMangroveChestBoat => (Some(Self::CraftChestBoat), ["MangroveChestBoat"]),
    CraftMannequin => (Some(Self::CraftLivingEntity), ["Mannequin"]),
    CraftMarker => (Some(Self::CraftEntity), ["Marker"]),
    CraftMinecart => (Some(Self::CraftVehicle), ["Minecart"]),
    CraftMinecartChest => (Some(Self::CraftMinecartContainer), ["StorageMinecart", "PaperLootableEntityInventory"]),
    CraftMinecartCommand => (Some(Self::CraftMinecart), ["CommandMinecart", "PaperCommandBlockHolder"]),
    CraftMinecartContainer => (Some(Self::CraftMinecart), ["PaperLootableEntityInventory"]),
    CraftMinecartFurnace => (Some(Self::CraftMinecart), ["PoweredMinecart"]),
    CraftMinecartHopper => (Some(Self::CraftMinecartContainer), ["HopperMinecart", "PaperLootableEntityInventory"]),
    CraftMinecartMobSpawner => (Some(Self::CraftMinecart), ["SpawnerMinecart", "PaperSharedSpawnerLogic"]),
    CraftMinecartRideable => (Some(Self::CraftMinecart), ["RideableMinecart"]),
    CraftMinecartTNT => (Some(Self::CraftMinecart), ["ExplosiveMinecart"]),
    CraftMob => (Some(Self::CraftLivingEntity), ["Mob", "PaperLeashable"]),
    CraftMonster => (Some(Self::CraftCreature), ["Monster", "CraftEnemy"]),
    CraftMule => (Some(Self::CraftChestedHorse), ["Mule"]),
    CraftMushroomCow => (Some(Self::CraftAbstractCow), ["MushroomCow", "PaperShearable"]),
    CraftNautilus => (Some(Self::CraftAbstractNautilus), ["Nautilus"]),
    CraftOakBoat => (Some(Self::CraftBoat), ["OakBoat"]),
    CraftOakChestBoat => (Some(Self::CraftChestBoat), ["OakChestBoat"]),
    CraftOcelot => (Some(Self::CraftAnimals), ["Ocelot"]),
    CraftOminousItemSpawner => (Some(Self::CraftEntity), ["OminousItemSpawner"]),
    CraftPainting => (Some(Self::CraftHanging), ["Painting"]),
    CraftPaleOakBoat => (Some(Self::CraftBoat), ["PaleOakBoat"]),
    CraftPaleOakChestBoat => (Some(Self::CraftChestBoat), ["PaleOakChestBoat"]),
    CraftPanda => (Some(Self::CraftAnimals), ["Panda"]),
    CraftParched => (Some(Self::CraftAbstractSkeleton), ["Parched"]),
    CraftParrot => (Some(Self::CraftTameableAnimal), ["Parrot"]),
    CraftPhantom => (Some(Self::CraftMob), ["Phantom", "CraftEnemy"]),
    CraftPig => (Some(Self::CraftAnimals), ["Pig"]),
    CraftPigZombie => (Some(Self::CraftZombie), ["PigZombie"]),
    CraftPiglin => (Some(Self::CraftPiglinAbstract), ["Piglin", "CraftRangedEntity"]),
    CraftPiglinAbstract => (Some(Self::CraftMonster), ["PiglinAbstract"]),
    CraftPiglinBrute => (Some(Self::CraftPiglinAbstract), ["PiglinBrute"]),
    CraftPillager => (Some(Self::CraftIllager), ["Pillager", "CraftRangedEntity"]),
    CraftPlayer => (Some(Self::CraftHumanEntity), ["Player", "PluginMessageBridgeImpl"]),
    CraftPolarBear => (Some(Self::CraftAnimals), ["PolarBear"]),
    CraftPoplarBoat => (Some(Self::CraftBoat), ["PoplarBoat"]),
    CraftPoplarChestBoat => (Some(Self::CraftChestBoat), ["PoplarChestBoat"]),
    CraftProjectile => (Some(Self::AbstractProjectile), ["Projectile"]),
    CraftPufferFish => (Some(Self::CraftFish), ["PufferFish"]),
    CraftRabbit => (Some(Self::CraftAnimals), ["Rabbit"]),
    CraftRaider => (Some(Self::CraftMonster), ["Raider"]),
    CraftRavager => (Some(Self::CraftRaider), ["Ravager"]),
    CraftSalmon => (Some(Self::PaperSchoolableFish), ["Salmon"]),
    CraftSheep => (Some(Self::CraftAnimals), ["Sheep", "PaperShearable"]),
    CraftShulker => (Some(Self::CraftGolem), ["Shulker", "CraftEnemy"]),
    CraftShulkerBullet => (Some(Self::AbstractProjectile), ["ShulkerBullet"]),
    CraftSilverfish => (Some(Self::CraftMonster), ["Silverfish"]),
    CraftSizedFireball => (Some(Self::CraftFireball), ["SizedFireball"]),
    CraftSkeleton => (Some(Self::CraftAbstractSkeleton), ["Skeleton"]),
    CraftSkeletonHorse => (Some(Self::CraftAbstractHorse), ["SkeletonHorse"]),
    CraftSlime => (Some(Self::CraftAbstractCubeMob), ["Slime", "CraftEnemy"]),
    CraftSmallFireball => (Some(Self::CraftSizedFireball), ["SmallFireball"]),
    CraftSniffer => (Some(Self::CraftAnimals), ["Sniffer"]),
    CraftSnowball => (Some(Self::CraftThrowableProjectile), ["Snowball"]),
    CraftSnowman => (Some(Self::CraftGolem), ["Snowman", "CraftRangedEntity", "PaperShearable"]),
    CraftSpectralArrow => (Some(Self::CraftAbstractArrow), ["SpectralArrow"]),
    CraftSpellcaster => (Some(Self::CraftIllager), ["Spellcaster"]),
    CraftSpider => (Some(Self::CraftMonster), ["Spider"]),
    CraftSpruceBoat => (Some(Self::CraftBoat), ["SpruceBoat"]),
    CraftSpruceChestBoat => (Some(Self::CraftChestBoat), ["SpruceChestBoat"]),
    CraftSquid => (Some(Self::CraftAgeable), ["Squid"]),
    CraftStray => (Some(Self::CraftAbstractSkeleton), ["Stray"]),
    CraftStrider => (Some(Self::CraftAnimals), ["Strider"]),
    CraftSulfurCube => (Some(Self::CraftAbstractCubeMob), ["SulfurCube", "PaperShearable", "PaperBucketable"]),
    CraftTNTPrimed => (Some(Self::CraftEntity), ["TNTPrimed"]),
    CraftTadpole => (Some(Self::CraftFish), ["Tadpole"]),
    CraftTameableAnimal => (Some(Self::CraftAnimals), ["Tameable", "Creature"]),
    CraftTextDisplay => (Some(Self::CraftDisplay), ["TextDisplay"]),
    CraftThrowableProjectile => (Some(Self::CraftProjectile), ["ThrowableProjectile"]),
    CraftThrownExpBottle => (Some(Self::CraftThrowableProjectile), ["ThrownExpBottle"]),
    CraftThrownLingeringPotion => (Some(Self::CraftThrownPotion), ["LingeringPotion"]),
    CraftThrownPotion => (Some(Self::CraftThrowableProjectile), ["ThrownPotion"]),
    CraftThrownSplashPotion => (Some(Self::CraftThrownPotion), ["SplashPotion"]),
    CraftTraderLlama => (Some(Self::CraftLlama), ["TraderLlama"]),
    CraftTrident => (Some(Self::CraftAbstractArrow), ["Trident"]),
    CraftTropicalFish => (Some(Self::PaperSchoolableFish), ["TropicalFish"]),
    CraftTurtle => (Some(Self::CraftAnimals), ["Turtle"]),
    CraftVehicle => (Some(Self::CraftEntity), ["Vehicle"]),
    CraftVex => (Some(Self::CraftMonster), ["Vex"]),
    CraftVillager => (Some(Self::CraftAbstractVillager), ["Villager"]),
    CraftVillagerZombie => (Some(Self::CraftZombie), ["ZombieVillager"]),
    CraftVindicator => (Some(Self::CraftIllager), ["Vindicator"]),
    CraftWanderingTrader => (Some(Self::CraftAbstractVillager), ["WanderingTrader"]),
    CraftWarden => (Some(Self::CraftMonster), ["Warden"]),
    CraftWaterMob => (Some(Self::CraftCreature), ["WaterMob"]),
    CraftWindCharge => (Some(Self::CraftAbstractWindCharge), ["WindCharge"]),
    CraftWitch => (Some(Self::CraftRaider), ["Witch", "CraftRangedEntity"]),
    CraftWither => (Some(Self::CraftMonster), ["Wither", "CraftRangedEntity"]),
    CraftWitherSkeleton => (Some(Self::CraftAbstractSkeleton), ["WitherSkeleton"]),
    CraftWitherSkull => (Some(Self::CraftFireball), ["WitherSkull"]),
    CraftWolf => (Some(Self::CraftTameableAnimal), ["Wolf"]),
    CraftZoglin => (Some(Self::CraftMonster), ["Zoglin"]),
    CraftZombie => (Some(Self::CraftMonster), ["Zombie"]),
    CraftZombieHorse => (Some(Self::CraftAbstractHorse), ["ZombieHorse"]),
    CraftZombieNautilus => (Some(Self::CraftAbstractNautilus), ["ZombieNautilus"]),
    PaperSchoolableFish => (Some(Self::CraftFish), ["SchoolableFish"]),
}

/// Exact unmapped source inventory for this port.
pub const SOURCE_VIEWS: [ViewKind; 75] = [
    ViewKind::AbstractProjectile,
    ViewKind::CraftAbstractCow,
    ViewKind::CraftAbstractCubeMob,
    ViewKind::CraftAbstractHorse,
    ViewKind::CraftAbstractNautilus,
    ViewKind::CraftAbstractSkeleton,
    ViewKind::CraftAbstractVillager,
    ViewKind::CraftAbstractWindCharge,
    ViewKind::CraftAgeable,
    ViewKind::CraftAllay,
    ViewKind::CraftAmbient,
    ViewKind::CraftAnimals,
    ViewKind::CraftAreaEffectCloud,
    ViewKind::CraftArmadillo,
    ViewKind::CraftAxolotl,
    ViewKind::CraftBat,
    ViewKind::CraftBlockAttachedEntity,
    ViewKind::CraftBlockDisplay,
    ViewKind::CraftCamel,
    ViewKind::CraftCamelHusk,
    ViewKind::CraftCat,
    ViewKind::CraftCaveSpider,
    ViewKind::CraftChestBoat,
    ViewKind::CraftChestedHorse,
    ViewKind::CraftChicken,
    ViewKind::CraftCod,
    ViewKind::CraftComplexPart,
    ViewKind::CraftCopperGolem,
    ViewKind::CraftCow,
    ViewKind::CraftCreaking,
    ViewKind::CraftCreature,
    ViewKind::CraftCushion,
    ViewKind::CraftDisplay,
    ViewKind::CraftDolphin,
    ViewKind::CraftDonkey,
    ViewKind::CraftDragonFireball,
    ViewKind::CraftEgg,
    ViewKind::CraftEnderDragon,
    ViewKind::CraftEnderDragonPart,
    ViewKind::CraftEnderSignal,
    ViewKind::CraftEnderman,
    ViewKind::CraftEndermite,
    ViewKind::CraftEnemy,
    ViewKind::CraftEntityFactory,
    ViewKind::CraftEntitySnapshot,
    ViewKind::CraftEntityTypes,
    ViewKind::CraftFish,
    ViewKind::CraftFishHook,
    ViewKind::CraftFox,
    ViewKind::CraftFrog,
    ViewKind::CraftGiant,
    ViewKind::CraftGlowSquid,
    ViewKind::CraftGolem,
    ViewKind::CraftHanging,
    ViewKind::CraftHappyGhast,
    ViewKind::CraftHoglin,
    ViewKind::CraftHorse,
    ViewKind::CraftHumanEntity,
    ViewKind::CraftHusk,
    ViewKind::CraftIllager,
    ViewKind::CraftIllusioner,
    ViewKind::CraftInteraction,
    ViewKind::CraftIronGolem,
    ViewKind::CraftItemDisplay,
    ViewKind::CraftLeash,
    ViewKind::CraftMagmaCube,
    ViewKind::CraftMannequin,
    ViewKind::CraftMarker,
    ViewKind::CraftMinecartChest,
    ViewKind::CraftMinecartCommand,
    ViewKind::CraftMinecartContainer,
    ViewKind::CraftMinecartFurnace,
    ViewKind::CraftMinecartHopper,
    ViewKind::CraftMinecartMobSpawner,
    ViewKind::CraftMinecartRideable,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnRecipe {
    Unavailable,
    Living,
    Dragon,
    Minecart,
    Fireball,
    Hanging,
    Move,
    MoveWithoutRotation,
    Position,
    PositionAndRotation,
    /// Stone stack and the default pickup delay. Clear velocity if deterministic.
    Item,
    /// Zero value and custom spawn reason. Clear velocity and yaw if deterministic.
    ExperienceOrb,
    Egg,
    Snowball,
    EyeOfEnder,
    SplashPotion,
    LingeringPotion,
    /// Construct at the containing block, centered with no facing.
    LeashKnot,
    /// Clear velocity when randomization is disabled.
    PrimedTnt,
    /// Initialize from the block state at the requested coordinates.
    FallingBlock,
    /// Use the default rocket item. Fixed motion (0, 0.05, 0) and life 16 if deterministic.
    Firework,
    /// Initialize rotation in radians and warmup at zero.
    EvokerFangs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityTypeData {
    pub entity_type: EntityType,
    pub bukkit_class: &'static str,
    pub view: ViewKind,
    pub spawn: SpawnRecipe,
}

macro_rules! entity_types {
    ($($ty:ident => ($key:literal, $class:literal, $view:ident, $spawn:ident)),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum EntityType { $($ty,)* Unknown }

        impl EntityType {
            pub const fn key(self) -> Option<&'static str> {
                match self {
                    $(Self::$ty => Some(concat!("minecraft:", $key)),)*
                    Self::Unknown => None,
                }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                match key.strip_prefix("minecraft:").unwrap_or(key) {
                    $($key => Some(Self::$ty),)*
                    _ => None,
                }
            }
        }

        pub const ENTITY_TYPES: &[EntityTypeData] = &[
            $(EntityTypeData {
                entity_type: EntityType::$ty, bukkit_class: $class,
                view: ViewKind::$view, spawn: SpawnRecipe::$spawn,
            },)*
        ];
    };
}

entity_types! {
    ElderGuardian => ("elder_guardian", "ElderGuardian", CraftElderGuardian, Living),
    WitherSkeleton => ("wither_skeleton", "WitherSkeleton", CraftWitherSkeleton, Living),
    Stray => ("stray", "Stray", CraftStray, Living),
    Bogged => ("bogged", "Bogged", CraftBogged, Living),
    Husk => ("husk", "Husk", CraftHusk, Living),
    ZombieVillager => ("zombie_villager", "ZombieVillager", CraftVillagerZombie, Living),
    SkeletonHorse => ("skeleton_horse", "SkeletonHorse", CraftSkeletonHorse, Living),
    ZombieHorse => ("zombie_horse", "ZombieHorse", CraftZombieHorse, Living),
    ArmorStand => ("armor_stand", "ArmorStand", CraftArmorStand, Living),
    Donkey => ("donkey", "Donkey", CraftDonkey, Living),
    Mule => ("mule", "Mule", CraftMule, Living),
    Evoker => ("evoker", "Evoker", CraftEvoker, Living),
    Vex => ("vex", "Vex", CraftVex, Living),
    Vindicator => ("vindicator", "Vindicator", CraftVindicator, Living),
    Illusioner => ("illusioner", "Illusioner", CraftIllusioner, Living),
    Creeper => ("creeper", "Creeper", CraftCreeper, Living),
    Skeleton => ("skeleton", "Skeleton", CraftSkeleton, Living),
    Spider => ("spider", "Spider", CraftSpider, Living),
    Giant => ("giant", "Giant", CraftGiant, Living),
    Zombie => ("zombie", "Zombie", CraftZombie, Living),
    Slime => ("slime", "Slime", CraftSlime, Living),
    Ghast => ("ghast", "Ghast", CraftGhast, Living),
    ZombifiedPiglin => ("zombified_piglin", "PigZombie", CraftPigZombie, Living),
    Enderman => ("enderman", "Enderman", CraftEnderman, Living),
    CaveSpider => ("cave_spider", "CaveSpider", CraftCaveSpider, Living),
    Silverfish => ("silverfish", "Silverfish", CraftSilverfish, Living),
    Blaze => ("blaze", "Blaze", CraftBlaze, Living),
    MagmaCube => ("magma_cube", "MagmaCube", CraftMagmaCube, Living),
    Wither => ("wither", "Wither", CraftWither, Living),
    Bat => ("bat", "Bat", CraftBat, Living),
    Witch => ("witch", "Witch", CraftWitch, Living),
    Endermite => ("endermite", "Endermite", CraftEndermite, Living),
    Guardian => ("guardian", "Guardian", CraftGuardian, Living),
    Shulker => ("shulker", "Shulker", CraftShulker, Living),
    Pig => ("pig", "Pig", CraftPig, Living),
    Sheep => ("sheep", "Sheep", CraftSheep, Living),
    Cow => ("cow", "Cow", CraftCow, Living),
    Chicken => ("chicken", "Chicken", CraftChicken, Living),
    Squid => ("squid", "Squid", CraftSquid, Living),
    Wolf => ("wolf", "Wolf", CraftWolf, Living),
    Mooshroom => ("mooshroom", "MushroomCow", CraftMushroomCow, Living),
    SnowGolem => ("snow_golem", "Snowman", CraftSnowman, Living),
    Ocelot => ("ocelot", "Ocelot", CraftOcelot, Living),
    IronGolem => ("iron_golem", "IronGolem", CraftIronGolem, Living),
    Horse => ("horse", "Horse", CraftHorse, Living),
    Rabbit => ("rabbit", "Rabbit", CraftRabbit, Living),
    PolarBear => ("polar_bear", "PolarBear", CraftPolarBear, Living),
    Llama => ("llama", "Llama", CraftLlama, Living),
    Parrot => ("parrot", "Parrot", CraftParrot, Living),
    Villager => ("villager", "Villager", CraftVillager, Living),
    Turtle => ("turtle", "Turtle", CraftTurtle, Living),
    Phantom => ("phantom", "Phantom", CraftPhantom, Living),
    Cod => ("cod", "Cod", CraftCod, Living),
    Salmon => ("salmon", "Salmon", CraftSalmon, Living),
    Pufferfish => ("pufferfish", "PufferFish", CraftPufferFish, Living),
    TropicalFish => ("tropical_fish", "TropicalFish", CraftTropicalFish, Living),
    Drowned => ("drowned", "Drowned", CraftDrowned, Living),
    Dolphin => ("dolphin", "Dolphin", CraftDolphin, Living),
    Cat => ("cat", "Cat", CraftCat, Living),
    Panda => ("panda", "Panda", CraftPanda, Living),
    Pillager => ("pillager", "Pillager", CraftPillager, Living),
    Ravager => ("ravager", "Ravager", CraftRavager, Living),
    TraderLlama => ("trader_llama", "TraderLlama", CraftTraderLlama, Living),
    WanderingTrader => ("wandering_trader", "WanderingTrader", CraftWanderingTrader, Living),
    Fox => ("fox", "Fox", CraftFox, Living),
    Bee => ("bee", "Bee", CraftBee, Living),
    Hoglin => ("hoglin", "Hoglin", CraftHoglin, Living),
    Piglin => ("piglin", "Piglin", CraftPiglin, Living),
    Strider => ("strider", "Strider", CraftStrider, Living),
    Zoglin => ("zoglin", "Zoglin", CraftZoglin, Living),
    PiglinBrute => ("piglin_brute", "PiglinBrute", CraftPiglinBrute, Living),
    Axolotl => ("axolotl", "Axolotl", CraftAxolotl, Living),
    GlowSquid => ("glow_squid", "GlowSquid", CraftGlowSquid, Living),
    Goat => ("goat", "Goat", CraftGoat, Living),
    Allay => ("allay", "Allay", CraftAllay, Living),
    Frog => ("frog", "Frog", CraftFrog, Living),
    Tadpole => ("tadpole", "Tadpole", CraftTadpole, Living),
    Warden => ("warden", "Warden", CraftWarden, Living),
    Camel => ("camel", "Camel", CraftCamel, Living),
    Sniffer => ("sniffer", "Sniffer", CraftSniffer, Living),
    Breeze => ("breeze", "Breeze", CraftBreeze, Living),
    Armadillo => ("armadillo", "Armadillo", CraftArmadillo, Living),
    Creaking => ("creaking", "Creaking", CraftCreaking, Living),
    HappyGhast => ("happy_ghast", "HappyGhast", CraftHappyGhast, Living),
    CopperGolem => ("copper_golem", "CopperGolem", CraftCopperGolem, Living),
    Mannequin => ("mannequin", "Mannequin", CraftMannequin, Living),
    Nautilus => ("nautilus", "Nautilus", CraftNautilus, Living),
    ZombieNautilus => ("zombie_nautilus", "ZombieNautilus", CraftZombieNautilus, Living),
    CamelHusk => ("camel_husk", "CamelHusk", CraftCamelHusk, Living),
    Parched => ("parched", "Parched", CraftParched, Living),
    SulfurCube => ("sulfur_cube", "SulfurCube", CraftSulfurCube, Living),
    EnderDragon => ("ender_dragon", "EnderDragon", CraftEnderDragon, Dragon),
    Fireball => ("fireball", "LargeFireball", CraftLargeFireball, Fireball),
    SmallFireball => ("small_fireball", "SmallFireball", CraftSmallFireball, Fireball),
    WitherSkull => ("wither_skull", "WitherSkull", CraftWitherSkull, Fireball),
    DragonFireball => ("dragon_fireball", "DragonFireball", CraftDragonFireball, Fireball),
    WindCharge => ("wind_charge", "WindCharge", CraftWindCharge, Fireball),
    BreezeWindCharge => ("breeze_wind_charge", "BreezeWindCharge", CraftBreezeWindCharge, Fireball),
    Painting => ("painting", "Painting", CraftPainting, Hanging),
    ItemFrame => ("item_frame", "ItemFrame", CraftItemFrame, Hanging),
    GlowItemFrame => ("glow_item_frame", "GlowItemFrame", CraftGlowItemFrame, Hanging),
    Arrow => ("arrow", "Arrow", CraftArrow, MoveWithoutRotation),
    EnderPearl => ("ender_pearl", "EnderPearl", CraftEnderPearl, MoveWithoutRotation),
    ExperienceBottle => ("experience_bottle", "ThrownExpBottle", CraftThrownExpBottle, MoveWithoutRotation),
    SpectralArrow => ("spectral_arrow", "SpectralArrow", CraftSpectralArrow, MoveWithoutRotation),
    EndCrystal => ("end_crystal", "EnderCrystal", CraftEnderCrystal, MoveWithoutRotation),
    Trident => ("trident", "Trident", CraftTrident, MoveWithoutRotation),
    LightningBolt => ("lightning_bolt", "LightningStrike", CraftLightningStrike, MoveWithoutRotation),
    ShulkerBullet => ("shulker_bullet", "ShulkerBullet", CraftShulkerBullet, Move),
    LlamaSpit => ("llama_spit", "LlamaSpit", CraftLlamaSpit, Move),
    OminousItemSpawner => ("ominous_item_spawner", "OminousItemSpawner", CraftOminousItemSpawner, Move),
    AcaciaBoat => ("acacia_boat", "AcaciaBoat", CraftAcaciaBoat, Move),
    AcaciaChestBoat => ("acacia_chest_boat", "AcaciaChestBoat", CraftAcaciaChestBoat, Move),
    BambooRaft => ("bamboo_raft", "BambooRaft", CraftBambooRaft, Move),
    BambooChestRaft => ("bamboo_chest_raft", "BambooChestRaft", CraftBambooChestRaft, Move),
    BirchBoat => ("birch_boat", "BirchBoat", CraftBirchBoat, Move),
    BirchChestBoat => ("birch_chest_boat", "BirchChestBoat", CraftBirchChestBoat, Move),
    CherryBoat => ("cherry_boat", "CherryBoat", CraftCherryBoat, Move),
    CherryChestBoat => ("cherry_chest_boat", "CherryChestBoat", CraftCherryChestBoat, Move),
    DarkOakBoat => ("dark_oak_boat", "DarkOakBoat", CraftDarkOakBoat, Move),
    DarkOakChestBoat => ("dark_oak_chest_boat", "DarkOakChestBoat", CraftDarkOakChestBoat, Move),
    JungleBoat => ("jungle_boat", "JungleBoat", CraftJungleBoat, Move),
    JungleChestBoat => ("jungle_chest_boat", "JungleChestBoat", CraftJungleChestBoat, Move),
    MangroveBoat => ("mangrove_boat", "MangroveBoat", CraftMangroveBoat, Move),
    MangroveChestBoat => ("mangrove_chest_boat", "MangroveChestBoat", CraftMangroveChestBoat, Move),
    OakBoat => ("oak_boat", "OakBoat", CraftOakBoat, Move),
    OakChestBoat => ("oak_chest_boat", "OakChestBoat", CraftOakChestBoat, Move),
    PaleOakBoat => ("pale_oak_boat", "PaleOakBoat", CraftPaleOakBoat, Move),
    PaleOakChestBoat => ("pale_oak_chest_boat", "PaleOakChestBoat", CraftPaleOakChestBoat, Move),
    SpruceBoat => ("spruce_boat", "SpruceBoat", CraftSpruceBoat, Move),
    SpruceChestBoat => ("spruce_chest_boat", "SpruceChestBoat", CraftSpruceChestBoat, Move),
    PoplarBoat => ("poplar_boat", "PoplarBoat", CraftPoplarBoat, Move),
    PoplarChestBoat => ("poplar_chest_boat", "PoplarChestBoat", CraftPoplarChestBoat, Move),
    Marker => ("marker", "Marker", CraftMarker, Position),
    BlockDisplay => ("block_display", "BlockDisplay", CraftBlockDisplay, PositionAndRotation),
    Interaction => ("interaction", "Interaction", CraftInteraction, Position),
    ItemDisplay => ("item_display", "ItemDisplay", CraftItemDisplay, PositionAndRotation),
    TextDisplay => ("text_display", "TextDisplay", CraftTextDisplay, PositionAndRotation),
    Item => ("item", "Item", CraftItem, Item),
    Cushion => ("cushion", "Cushion", CraftCushion, MoveWithoutRotation),
    ExperienceOrb => ("experience_orb", "ExperienceOrb", CraftExperienceOrb, ExperienceOrb),
    AreaEffectCloud => ("area_effect_cloud", "AreaEffectCloud", CraftAreaEffectCloud, Move),
    Egg => ("egg", "Egg", CraftEgg, Egg),
    LeashKnot => ("leash_knot", "LeashHitch", CraftLeash, LeashKnot),
    Snowball => ("snowball", "Snowball", CraftSnowball, Snowball),
    EyeOfEnder => ("eye_of_ender", "EnderSignal", CraftEnderSignal, EyeOfEnder),
    SplashPotion => ("splash_potion", "SplashPotion", CraftThrownSplashPotion, SplashPotion),
    LingeringPotion => ("lingering_potion", "LingeringPotion", CraftThrownLingeringPotion, LingeringPotion),
    Tnt => ("tnt", "TNTPrimed", CraftTNTPrimed, PrimedTnt),
    FallingBlock => ("falling_block", "FallingBlock", CraftFallingBlock, FallingBlock),
    FireworkRocket => ("firework_rocket", "Firework", CraftFirework, Firework),
    EvokerFangs => ("evoker_fangs", "EvokerFangs", CraftEvokerFangs, EvokerFangs),
    CommandBlockMinecart => ("command_block_minecart", "CommandMinecart", CraftMinecartCommand, Minecart),
    Minecart => ("minecart", "RideableMinecart", CraftMinecartRideable, Minecart),
    ChestMinecart => ("chest_minecart", "StorageMinecart", CraftMinecartChest, Minecart),
    FurnaceMinecart => ("furnace_minecart", "PoweredMinecart", CraftMinecartFurnace, Minecart),
    TntMinecart => ("tnt_minecart", "ExplosiveMinecart", CraftMinecartTNT, Minecart),
    HopperMinecart => ("hopper_minecart", "HopperMinecart", CraftMinecartHopper, Minecart),
    SpawnerMinecart => ("spawner_minecart", "SpawnerMinecart", CraftMinecartMobSpawner, Minecart),
    FishingBobber => ("fishing_bobber", "FishHook", CraftFishHook, Unavailable),
    Player => ("player", "Player", CraftPlayer, Unavailable),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnData {
    pub world: WorldId,
    pub location: Location,
    pub randomize_data: bool,
    pub normal_world: bool,
}

/// The host applies the pinned recipe, including placement rules, randomization and
/// initial velocity. The returned handle identifies the created entity.
pub trait EntitySpawnHost: EntityHost {
    fn create_entity(
        &mut self,
        data: &EntityTypeData,
        spawn: SpawnData,
    ) -> EntityResult<EntityHandle>;
}

pub struct CraftEntityTypes;

impl CraftEntityTypes {
    pub fn by_type(entity_type: EntityType) -> Option<&'static EntityTypeData> {
        ENTITY_TYPES
            .iter()
            .find(|entry| entry.entity_type == entity_type)
    }

    pub fn by_bukkit_class(class: &str) -> Option<&'static EntityTypeData> {
        ENTITY_TYPES
            .iter()
            .find(|entry| entry.bukkit_class == class)
    }

    /// Dragon parts use their parent's entity type in the engine. The part
    /// discriminator takes precedence over the ordinary Bukkit type mapping.
    pub fn projection(entity_type: EntityType, part_of: Option<EntityType>) -> Option<ViewKind> {
        match part_of {
            Some(EntityType::EnderDragon) => Some(ViewKind::CraftEnderDragonPart),
            Some(_) => Some(ViewKind::CraftComplexPart),
            None => Self::by_type(entity_type).map(|entry| entry.view),
        }
    }

    pub fn create(
        host: &mut impl EntitySpawnHost,
        entity_type: EntityType,
        spawn: SpawnData,
    ) -> EntityResult<CraftEntity> {
        let entry = Self::by_type(entity_type)
            .filter(|entry| entry.spawn != SpawnRecipe::Unavailable)
            .ok_or(EntityError::IllegalArgument(
                "entity type cannot be spawned",
            ))?;
        if entry.spawn == SpawnRecipe::Dragon && !spawn.normal_world {
            return Err(EntityError::IllegalArgument(
                "Cannot spawn EnderDragon during world generation",
            ));
        }
        let handle = host.create_entity(entry, spawn)?;
        CraftEntity::attach(host, handle)
    }
}
