//! Built-in spawn placements and their mob rule entry points.

use super::{EntityTypeIds as Id, Heightmap, SpawnPlacementTypes as Placement, SpawnRegistration};

macro_rules! spawn_registrations {
    ($($id:ident => $placement:ident, $heightmap:ident, $predicate:literal;)+) => {
        pub const SPAWN_REGISTRATIONS: &[(Id, SpawnRegistration)] = &[
            $((Id::$id, SpawnRegistration {
                placement: Placement::$placement,
                heightmap: Heightmap::$heightmap,
                predicate: $predicate,
            }),)+
        ];
    };
}

spawn_registrations! {
    AXOLOTL => InWater, MotionBlockingNoLeaves, "Axolotl::checkAxolotlSpawnRules";
    COD => InWater, MotionBlockingNoLeaves, "WaterAnimal::checkSurfaceWaterAnimalSpawnRules";
    DOLPHIN => InWater, MotionBlockingNoLeaves, "AgeableWaterCreature::checkSurfaceAgeableWaterCreatureSpawnRules";
    DROWNED => InWater, MotionBlockingNoLeaves, "Drowned::checkDrownedSpawnRules";
    GUARDIAN => InWater, MotionBlockingNoLeaves, "Guardian::checkGuardianSpawnRules";
    PUFFERFISH => InWater, MotionBlockingNoLeaves, "WaterAnimal::checkSurfaceWaterAnimalSpawnRules";
    SALMON => InWater, MotionBlockingNoLeaves, "WaterAnimal::checkSurfaceWaterAnimalSpawnRules";
    SQUID => InWater, MotionBlockingNoLeaves, "AgeableWaterCreature::checkSurfaceAgeableWaterCreatureSpawnRules";
    TROPICAL_FISH => InWater, MotionBlockingNoLeaves, "TropicalFish::checkTropicalFishSpawnRules";
    ARMADILLO => OnGround, MotionBlockingNoLeaves, "Armadillo::checkArmadilloSpawnRules";
    BAT => OnGround, MotionBlockingNoLeaves, "Bat::checkBatSpawnRules";
    BLAZE => OnGround, MotionBlockingNoLeaves, "Monster::checkAnyLightMonsterSpawnRules";
    BOGGED => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    BREEZE => OnGround, MotionBlockingNoLeaves, "Monster::checkAnyLightMonsterSpawnRules";
    CAMEL => OnGround, MotionBlockingNoLeaves, "Camel::checkCamelSpawnRules";
    CAMEL_HUSK => OnGround, MotionBlockingNoLeaves, "Monster::checkSurfaceMonstersSpawnRules";
    CAVE_SPIDER => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    CHICKEN => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    COW => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    CREEPER => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    DONKEY => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    ENDERMAN => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    ENDERMITE => OnGround, MotionBlockingNoLeaves, "Endermite::checkEndermiteSpawnRules";
    ENDER_DRAGON => OnGround, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    FROG => OnGround, MotionBlockingNoLeaves, "Frog::checkFrogSpawnRules";
    GHAST => OnGround, MotionBlockingNoLeaves, "Ghast::checkGhastSpawnRules";
    HAPPY_GHAST => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    GIANT => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    GLOW_SQUID => InWater, MotionBlockingNoLeaves, "GlowSquid::checkGlowSquidSpawnRules";
    GOAT => OnGround, MotionBlockingNoLeaves, "Goat::checkGoatSpawnRules";
    HORSE => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    HUSK => OnGround, MotionBlockingNoLeaves, "Monster::checkSurfaceMonstersSpawnRules";
    IRON_GOLEM => OnGround, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    LLAMA => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    MAGMA_CUBE => OnGround, MotionBlockingNoLeaves, "MagmaCube::checkMagmaCubeSpawnRules";
    SULFUR_CUBE => OnGround, MotionBlockingNoLeaves, "SulfurCube::checkSulfurCubeSpawnRules";
    MOOSHROOM => OnGround, MotionBlockingNoLeaves, "MushroomCow::checkMushroomSpawnRules";
    MULE => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    NAUTILUS => InWater, MotionBlockingNoLeaves, "AbstractNautilus::checkNautilusSpawnRules";
    OCELOT => OnGround, MotionBlocking, "Ocelot::checkOcelotSpawnRules";
    PARROT => OnGround, MotionBlocking, "Parrot::checkParrotSpawnRules";
    PIG => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    HOGLIN => OnGround, MotionBlockingNoLeaves, "Hoglin::checkHoglinSpawnRules";
    PIGLIN => OnGround, MotionBlockingNoLeaves, "Piglin::checkPiglinSpawnRules";
    PILLAGER => OnGround, MotionBlockingNoLeaves, "PatrollingMonster::checkPatrollingMonsterSpawnRules";
    POLAR_BEAR => OnGround, MotionBlockingNoLeaves, "PolarBear::checkPolarBearSpawnRules";
    RABBIT => OnGround, MotionBlockingNoLeaves, "Rabbit::checkRabbitSpawnRules";
    SHEEP => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    SILVERFISH => OnGround, MotionBlockingNoLeaves, "Silverfish::checkSilverfishSpawnRules";
    SKELETON => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    SKELETON_HORSE => OnGround, MotionBlockingNoLeaves, "SkeletonHorse::checkSkeletonHorseSpawnRules";
    SLIME => OnGround, MotionBlockingNoLeaves, "Slime::checkSlimeSpawnRules";
    SNOW_GOLEM => OnGround, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    SPIDER => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    STRAY => OnGround, MotionBlockingNoLeaves, "Stray::checkStraySpawnRules";
    PARCHED => OnGround, MotionBlockingNoLeaves, "Monster::checkSurfaceMonstersSpawnRules";
    STRIDER => InLava, MotionBlockingNoLeaves, "Strider::checkStriderSpawnRules";
    TURTLE => OnGround, MotionBlockingNoLeaves, "Turtle::checkTurtleSpawnRules";
    VILLAGER => OnGround, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    WITCH => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    WITHER => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    WITHER_SKELETON => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    WOLF => OnGround, MotionBlockingNoLeaves, "Wolf::checkWolfSpawnRules";
    ZOGLIN => OnGround, MotionBlockingNoLeaves, "Monster::checkAnyLightMonsterSpawnRules";
    CREAKING => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    ZOMBIE => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    ZOMBIE_HORSE => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    ZOMBIFIED_PIGLIN => OnGround, MotionBlockingNoLeaves, "ZombifiedPiglin::checkZombifiedPiglinSpawnRules";
    ZOMBIE_VILLAGER => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    CAT => OnGround, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    ELDER_GUARDIAN => InWater, MotionBlockingNoLeaves, "Guardian::checkGuardianSpawnRules";
    EVOKER => NoRestrictions, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    FOX => NoRestrictions, MotionBlockingNoLeaves, "Fox::checkFoxSpawnRules";
    ILLUSIONER => NoRestrictions, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    PANDA => NoRestrictions, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    PHANTOM => NoRestrictions, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    RAVAGER => OnGround, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    SHULKER => NoRestrictions, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    TRADER_LLAMA => NoRestrictions, MotionBlockingNoLeaves, "Animal::checkAnimalSpawnRules";
    VEX => NoRestrictions, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    VINDICATOR => NoRestrictions, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
    WANDERING_TRADER => OnGround, MotionBlockingNoLeaves, "Mob::checkMobSpawnRules";
    WARDEN => NoRestrictions, MotionBlockingNoLeaves, "Monster::checkMonsterSpawnRules";
}
