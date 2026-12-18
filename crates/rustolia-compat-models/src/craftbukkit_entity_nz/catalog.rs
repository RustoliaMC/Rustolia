use super::{Method, TypedView, ViewClass};

pub const CANVAS_COMMIT: &str = "0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f";
pub const PAPER_COMMIT: &str = "1f0289c0fb4ee09305f07053638e58b2a015975c";
pub const SOURCE_ROOT: &str = "paper-server/src/main/java/org/bukkit/craftbukkit/entity/";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Coverage {
    Unmapped,
    Partial,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Descriptor {
    pub class: EntityClass,
    pub source: &'static str,
    pub coverage: Coverage,
    pub entity_type: Option<&'static str>,
    pub spawnable: bool,
    pub parent: &'static str,
    pub ancestors: &'static [&'static str],
    pub interfaces: &'static [&'static str],
    pub boat_wood: Option<&'static str>,
}

macro_rules! classes {
    ($($class:ident, $marker:ident, $path:literal, $coverage:ident, $key:expr, $spawn:literal,
       $parent:literal, $ancestors:expr, $interfaces:expr, $wood:expr, &[$($base:ident),*];)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum EntityClass { $($class,)* }

        impl EntityClass {
            pub const ALL: &'static [Self] = &[$(Self::$class,)*];

            pub const fn descriptor(self) -> &'static Descriptor {
                match self {
                    $(Self::$class => &Descriptor {
                        class: Self::$class, source: $path, coverage: Coverage::$coverage,
                        entity_type: $key, spawnable: $spawn, parent: $parent, ancestors: $ancestors,
                        interfaces: $interfaces, boat_wood: $wood,
                    },)*
                }
            }

            fn local_ancestors(self) -> &'static [Self] {
                match self { $(Self::$class => &[$(Self::$base),*],)* }
            }
        }

        $(
            #[derive(Debug, Eq, PartialEq)]
            pub enum $marker {}
            impl ViewClass for $marker { const CLASS: EntityClass = EntityClass::$class; }
            pub type $class = TypedView<$marker>;
        )*
    };
}

classes! {
    CraftMule, MuleClass, "CraftMule.java", Unmapped, Some("minecraft:mule"), true, "CraftChestedHorse", &["CraftChestedHorse", "CraftAbstractHorse", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Mule", "ChestedHorse", "AbstractHorse", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftMushroomCow, MushroomCowClass, "CraftMushroomCow.java", Unmapped, Some("minecraft:mooshroom"), true, "CraftAbstractCow", &["CraftAbstractCow", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["MushroomCow", "io.papermc.paper.entity.PaperShearable", "AbstractCow", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftNautilus, NautilusClass, "CraftNautilus.java", Partial, Some("minecraft:nautilus"), true, "CraftAbstractNautilus", &["CraftAbstractNautilus", "CraftTameableAnimal", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["org.bukkit.entity.Nautilus", "org.bukkit.entity.AbstractNautilus", "Tameable", "Creature", "Animals", "Ageable", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftTameableAnimal];
    CraftOcelot, OcelotClass, "CraftOcelot.java", Unmapped, Some("minecraft:ocelot"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Ocelot", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftOminousItemSpawner, OminousItemSpawnerClass, "CraftOminousItemSpawner.java", Unmapped, Some("minecraft:ominous_item_spawner"), true, "CraftEntity", &["CraftEntity"], &["OminousItemSpawner", "org.bukkit.entity.Entity"], None, &[];
    CraftPainting, PaintingClass, "CraftPainting.java", Unmapped, Some("minecraft:painting"), true, "CraftHanging", &["CraftHanging", "CraftBlockAttachedEntity", "CraftEntity"], &["Painting", "Hanging", "org.bukkit.entity.Entity"], None, &[];
    CraftPanda, PandaClass, "CraftPanda.java", Unmapped, Some("minecraft:panda"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Panda", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftParched, ParchedClass, "CraftParched.java", Partial, Some("minecraft:parched"), true, "CraftAbstractSkeleton", &["CraftAbstractSkeleton", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["org.bukkit.entity.Parched", "AbstractSkeleton", "com.destroystokyo.paper.entity.CraftRangedEntity", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftParrot, ParrotClass, "CraftParrot.java", Unmapped, Some("minecraft:parrot"), true, "CraftTameableAnimal", &["CraftTameableAnimal", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Parrot", "Tameable", "Creature", "Animals", "Ageable", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftTameableAnimal];
    CraftPhantom, PhantomClass, "CraftPhantom.java", Unmapped, Some("minecraft:phantom"), true, "CraftMob", &["CraftMob", "CraftLivingEntity", "CraftEntity"], &["Phantom", "CraftEnemy", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftPig, PigClass, "CraftPig.java", Partial, Some("minecraft:pig"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Pig", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftPigZombie, PigZombieClass, "CraftPigZombie.java", Unmapped, Some("minecraft:zombified_piglin"), true, "CraftZombie", &["CraftZombie", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["PigZombie", "Zombie", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftZombie];
    CraftPiglin, PiglinClass, "CraftPiglin.java", Partial, Some("minecraft:piglin"), true, "CraftPiglinAbstract", &["CraftPiglinAbstract", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Piglin", "com.destroystokyo.paper.entity.CraftRangedEntity", "PiglinAbstract", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftPiglinAbstract];
    CraftPiglinAbstract, PiglinAbstractClass, "CraftPiglinAbstract.java", Unmapped, None, false, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["PiglinAbstract", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftPiglinBrute, PiglinBruteClass, "CraftPiglinBrute.java", Unmapped, Some("minecraft:piglin_brute"), true, "CraftPiglinAbstract", &["CraftPiglinAbstract", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["PiglinBrute", "PiglinAbstract", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftPiglinAbstract];
    CraftPillager, PillagerClass, "CraftPillager.java", Partial, Some("minecraft:pillager"), true, "CraftIllager", &["CraftIllager", "CraftRaider", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Pillager", "com.destroystokyo.paper.entity.CraftRangedEntity", "Illager", "Raider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftRaider];
    CraftPlayer, PlayerClass, "CraftPlayer.java", Partial, Some("minecraft:player"), false, "CraftHumanEntity", &["CraftHumanEntity", "CraftLivingEntity", "CraftEntity"], &["Player", "PluginMessageBridgeImpl", "HumanEntity", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftPolarBear, PolarBearClass, "CraftPolarBear.java", Unmapped, Some("minecraft:polar_bear"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["PolarBear", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftProjectile, ProjectileClass, "CraftProjectile.java", Unmapped, None, false, "AbstractProjectile", &["AbstractProjectile", "CraftEntity"], &["Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftPufferFish, PufferFishClass, "CraftPufferFish.java", Partial, Some("minecraft:pufferfish"), true, "CraftFish", &["CraftFish", "CraftWaterMob", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["PufferFish", "Fish", "io.papermc.paper.entity.PaperBucketable", "WaterMob", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftWaterMob];
    CraftRabbit, RabbitClass, "CraftRabbit.java", Unmapped, Some("minecraft:rabbit"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Rabbit", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftRaider, RaiderClass, "CraftRaider.java", Unmapped, None, false, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Raider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftRavager, RavagerClass, "CraftRavager.java", Unmapped, Some("minecraft:ravager"), true, "CraftRaider", &["CraftRaider", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Ravager", "Raider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftRaider];
    CraftSalmon, SalmonClass, "CraftSalmon.java", Unmapped, Some("minecraft:salmon"), true, "io.papermc.paper.entity.PaperSchoolableFish", &["io.papermc.paper.entity.PaperSchoolableFish", "CraftFish", "CraftWaterMob", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Salmon", "io.papermc.paper.entity.SchoolableFish", "Fish", "io.papermc.paper.entity.PaperBucketable", "WaterMob", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftWaterMob];
    CraftSheep, SheepClass, "CraftSheep.java", Unmapped, Some("minecraft:sheep"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Sheep", "io.papermc.paper.entity.PaperShearable", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftShulker, ShulkerClass, "CraftShulker.java", Unmapped, Some("minecraft:shulker"), true, "CraftGolem", &["CraftGolem", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Shulker", "CraftEnemy", "Golem", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftShulkerBullet, ShulkerBulletClass, "CraftShulkerBullet.java", Unmapped, Some("minecraft:shulker_bullet"), true, "AbstractProjectile", &["AbstractProjectile", "CraftEntity"], &["ShulkerBullet", "Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftSilverfish, SilverfishClass, "CraftSilverfish.java", Unmapped, Some("minecraft:silverfish"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Silverfish", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSizedFireball, SizedFireballClass, "CraftSizedFireball.java", Partial, None, false, "CraftFireball", &["CraftFireball", "AbstractProjectile", "CraftEntity"], &["SizedFireball", "Fireball", "Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftSkeleton, SkeletonClass, "CraftSkeleton.java", Partial, Some("minecraft:skeleton"), true, "CraftAbstractSkeleton", &["CraftAbstractSkeleton", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Skeleton", "AbstractSkeleton", "com.destroystokyo.paper.entity.CraftRangedEntity", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSkeletonHorse, SkeletonHorseClass, "CraftSkeletonHorse.java", Unmapped, Some("minecraft:skeleton_horse"), true, "CraftAbstractHorse", &["CraftAbstractHorse", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["SkeletonHorse", "AbstractHorse", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSlime, SlimeClass, "CraftSlime.java", Unmapped, Some("minecraft:slime"), true, "CraftAbstractCubeMob", &["CraftAbstractCubeMob", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Slime", "CraftEnemy", "AbstractCubeMob", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSmallFireball, SmallFireballClass, "CraftSmallFireball.java", Partial, Some("minecraft:small_fireball"), true, "CraftSizedFireball", &["CraftSizedFireball", "CraftFireball", "AbstractProjectile", "CraftEntity"], &["SmallFireball", "SizedFireball", "Fireball", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftSizedFireball];
    CraftSniffer, SnifferClass, "CraftSniffer.java", Unmapped, Some("minecraft:sniffer"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Sniffer", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSnowball, SnowballClass, "CraftSnowball.java", Unmapped, Some("minecraft:snowball"), true, "CraftThrowableProjectile", &["CraftThrowableProjectile", "CraftProjectile", "AbstractProjectile", "CraftEntity"], &["Snowball", "ThrowableProjectile", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftThrowableProjectile, CraftProjectile];
    CraftSnowman, SnowmanClass, "CraftSnowman.java", Unmapped, Some("minecraft:snow_golem"), true, "CraftGolem", &["CraftGolem", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Snowman", "com.destroystokyo.paper.entity.CraftRangedEntity", "io.papermc.paper.entity.PaperShearable", "Golem", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSpectralArrow, SpectralArrowClass, "CraftSpectralArrow.java", Partial, Some("minecraft:spectral_arrow"), true, "CraftAbstractArrow", &["CraftAbstractArrow", "AbstractProjectile", "CraftEntity"], &["SpectralArrow", "AbstractArrow", "Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftSpellcaster, SpellcasterClass, "CraftSpellcaster.java", Unmapped, None, false, "CraftIllager", &["CraftIllager", "CraftRaider", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Spellcaster", "Illager", "Raider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftRaider];
    CraftSpider, SpiderClass, "CraftSpider.java", Unmapped, Some("minecraft:spider"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Spider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSquid, SquidClass, "CraftSquid.java", Unmapped, Some("minecraft:squid"), true, "CraftAgeable", &["CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Squid", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftStray, StrayClass, "CraftStray.java", Partial, Some("minecraft:stray"), true, "CraftAbstractSkeleton", &["CraftAbstractSkeleton", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Stray", "AbstractSkeleton", "com.destroystokyo.paper.entity.CraftRangedEntity", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftStrider, StriderClass, "CraftStrider.java", Unmapped, Some("minecraft:strider"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Strider", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftSulfurCube, SulfurCubeClass, "CraftSulfurCube.java", Unmapped, Some("minecraft:sulfur_cube"), true, "CraftAbstractCubeMob", &["CraftAbstractCubeMob", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["SulfurCube", "PaperShearable", "PaperBucketable", "AbstractCubeMob", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftTNTPrimed, TNTPrimedClass, "CraftTNTPrimed.java", Partial, Some("minecraft:tnt"), true, "CraftEntity", &["CraftEntity"], &["TNTPrimed", "org.bukkit.entity.Entity"], None, &[];
    CraftTadpole, TadpoleClass, "CraftTadpole.java", Unmapped, Some("minecraft:tadpole"), true, "CraftFish", &["CraftFish", "CraftWaterMob", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["org.bukkit.entity.Tadpole", "Fish", "io.papermc.paper.entity.PaperBucketable", "WaterMob", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftWaterMob];
    CraftTameableAnimal, TameableAnimalClass, "CraftTameableAnimal.java", Unmapped, None, false, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Tameable", "Creature", "Animals", "Ageable", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftTextDisplay, TextDisplayClass, "CraftTextDisplay.java", Unmapped, Some("minecraft:text_display"), true, "CraftDisplay", &["CraftDisplay", "CraftEntity"], &["TextDisplay", "Display", "org.bukkit.entity.Entity"], None, &[];
    CraftThrowableProjectile, ThrowableProjectileClass, "CraftThrowableProjectile.java", Unmapped, None, false, "CraftProjectile", &["CraftProjectile", "AbstractProjectile", "CraftEntity"], &["ThrowableProjectile", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftProjectile];
    CraftThrownExpBottle, ThrownExpBottleClass, "CraftThrownExpBottle.java", Unmapped, Some("minecraft:experience_bottle"), true, "CraftThrowableProjectile", &["CraftThrowableProjectile", "CraftProjectile", "AbstractProjectile", "CraftEntity"], &["ThrownExpBottle", "ThrowableProjectile", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftThrowableProjectile, CraftProjectile];
    CraftThrownLingeringPotion, ThrownLingeringPotionClass, "CraftThrownLingeringPotion.java", Unmapped, Some("minecraft:lingering_potion"), true, "CraftThrownPotion", &["CraftThrownPotion", "CraftThrowableProjectile", "CraftProjectile", "AbstractProjectile", "CraftEntity"], &["LingeringPotion", "ThrownPotion", "ThrowableProjectile", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftThrownPotion, CraftThrowableProjectile, CraftProjectile];
    CraftThrownPotion, ThrownPotionClass, "CraftThrownPotion.java", Unmapped, None, false, "CraftThrowableProjectile", &["CraftThrowableProjectile", "CraftProjectile", "AbstractProjectile", "CraftEntity"], &["ThrownPotion", "ThrowableProjectile", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftThrowableProjectile, CraftProjectile];
    CraftThrownSplashPotion, ThrownSplashPotionClass, "CraftThrownSplashPotion.java", Unmapped, Some("minecraft:splash_potion"), true, "CraftThrownPotion", &["CraftThrownPotion", "CraftThrowableProjectile", "CraftProjectile", "AbstractProjectile", "CraftEntity"], &["SplashPotion", "ThrownPotion", "ThrowableProjectile", "Projectile", "org.bukkit.entity.Entity"], None, &[CraftThrownPotion, CraftThrowableProjectile, CraftProjectile];
    CraftTraderLlama, TraderLlamaClass, "CraftTraderLlama.java", Partial, Some("minecraft:trader_llama"), true, "CraftLlama", &["CraftLlama", "CraftChestedHorse", "CraftAbstractHorse", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["TraderLlama", "Llama", "com.destroystokyo.paper.entity.CraftRangedEntity", "ChestedHorse", "AbstractHorse", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftTrident, TridentClass, "CraftTrident.java", Partial, Some("minecraft:trident"), true, "CraftAbstractArrow", &["CraftAbstractArrow", "AbstractProjectile", "CraftEntity"], &["Trident", "AbstractArrow", "Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftTropicalFish, TropicalFishClass, "CraftTropicalFish.java", Partial, Some("minecraft:tropical_fish"), true, "io.papermc.paper.entity.PaperSchoolableFish", &["io.papermc.paper.entity.PaperSchoolableFish", "CraftFish", "CraftWaterMob", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["TropicalFish", "io.papermc.paper.entity.SchoolableFish", "Fish", "io.papermc.paper.entity.PaperBucketable", "WaterMob", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftWaterMob];
    CraftTurtle, TurtleClass, "CraftTurtle.java", Unmapped, Some("minecraft:turtle"), true, "CraftAnimals", &["CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Turtle", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftVehicle, VehicleClass, "CraftVehicle.java", Unmapped, None, false, "CraftEntity", &["CraftEntity"], &["Vehicle", "org.bukkit.entity.Entity"], None, &[];
    CraftVex, VexClass, "CraftVex.java", Unmapped, Some("minecraft:vex"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Vex", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftVillager, VillagerClass, "CraftVillager.java", Partial, Some("minecraft:villager"), true, "CraftAbstractVillager", &["CraftAbstractVillager", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Villager", "CraftMerchant", "AbstractVillager", "InventoryHolder", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftVillagerZombie, VillagerZombieClass, "CraftVillagerZombie.java", Unmapped, Some("minecraft:zombie_villager"), true, "CraftZombie", &["CraftZombie", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["ZombieVillager", "Zombie", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftZombie];
    CraftVindicator, VindicatorClass, "CraftVindicator.java", Unmapped, Some("minecraft:vindicator"), true, "CraftIllager", &["CraftIllager", "CraftRaider", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Vindicator", "Illager", "Raider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftRaider];
    CraftWanderingTrader, WanderingTraderClass, "CraftWanderingTrader.java", Unmapped, Some("minecraft:wandering_trader"), true, "CraftAbstractVillager", &["CraftAbstractVillager", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["WanderingTrader", "CraftMerchant", "AbstractVillager", "InventoryHolder", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftWarden, WardenClass, "CraftWarden.java", Partial, Some("minecraft:warden"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["org.bukkit.entity.Warden", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftWaterMob, WaterMobClass, "CraftWaterMob.java", Unmapped, None, false, "CraftCreature", &["CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["WaterMob", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftWindCharge, WindChargeClass, "CraftWindCharge.java", Partial, Some("minecraft:wind_charge"), true, "CraftAbstractWindCharge", &["CraftAbstractWindCharge", "CraftFireball", "AbstractProjectile", "CraftEntity"], &["WindCharge", "AbstractWindCharge", "Fireball", "Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftWitch, WitchClass, "CraftWitch.java", Unmapped, Some("minecraft:witch"), true, "CraftRaider", &["CraftRaider", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Witch", "com.destroystokyo.paper.entity.CraftRangedEntity", "Raider", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftRaider];
    CraftWither, WitherClass, "CraftWither.java", Partial, Some("minecraft:wither"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Wither", "com.destroystokyo.paper.entity.CraftRangedEntity", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftWitherSkeleton, WitherSkeletonClass, "CraftWitherSkeleton.java", Unmapped, Some("minecraft:wither_skeleton"), true, "CraftAbstractSkeleton", &["CraftAbstractSkeleton", "CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["WitherSkeleton", "AbstractSkeleton", "com.destroystokyo.paper.entity.CraftRangedEntity", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftWitherSkull, WitherSkullClass, "CraftWitherSkull.java", Partial, Some("minecraft:wither_skull"), true, "CraftFireball", &["CraftFireball", "AbstractProjectile", "CraftEntity"], &["WitherSkull", "Fireball", "Projectile", "org.bukkit.entity.Entity"], None, &[];
    CraftWolf, WolfClass, "CraftWolf.java", Unmapped, Some("minecraft:wolf"), true, "CraftTameableAnimal", &["CraftTameableAnimal", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Wolf", "Tameable", "Creature", "Animals", "Ageable", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftTameableAnimal];
    CraftZoglin, ZoglinClass, "CraftZoglin.java", Unmapped, Some("minecraft:zoglin"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Zoglin", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftZombie, ZombieClass, "CraftZombie.java", Partial, Some("minecraft:zombie"), true, "CraftMonster", &["CraftMonster", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["Zombie", "Monster", "CraftEnemy", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftZombieHorse, ZombieHorseClass, "CraftZombieHorse.java", Unmapped, Some("minecraft:zombie_horse"), true, "CraftAbstractHorse", &["CraftAbstractHorse", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["ZombieHorse", "AbstractHorse", "Animals", "Ageable", "Creature", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[];
    CraftZombieNautilus, ZombieNautilusClass, "CraftZombieNautilus.java", Partial, Some("minecraft:zombie_nautilus"), true, "CraftAbstractNautilus", &["CraftAbstractNautilus", "CraftTameableAnimal", "CraftAnimals", "CraftAgeable", "CraftCreature", "CraftMob", "CraftLivingEntity", "CraftEntity"], &["org.bukkit.entity.ZombieNautilus", "org.bukkit.entity.AbstractNautilus", "Tameable", "Creature", "Animals", "Ageable", "Mob", "io.papermc.paper.entity.PaperLeashable", "LivingEntity", "org.bukkit.entity.Entity"], None, &[CraftTameableAnimal];
    CraftAcaciaBoat, AcaciaBoatClass, "boat/CraftAcaciaBoat.java", Unmapped, Some("minecraft:acacia_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["AcaciaBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("acacia"), &[CraftVehicle];
    CraftAcaciaChestBoat, AcaciaChestBoatClass, "boat/CraftAcaciaChestBoat.java", Unmapped, Some("minecraft:acacia_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["AcaciaChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("acacia"), &[CraftVehicle];
    CraftBambooChestRaft, BambooChestRaftClass, "boat/CraftBambooChestRaft.java", Unmapped, Some("minecraft:bamboo_chest_raft"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["BambooChestRaft", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("bamboo"), &[CraftVehicle];
    CraftBambooRaft, BambooRaftClass, "boat/CraftBambooRaft.java", Unmapped, Some("minecraft:bamboo_raft"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["BambooRaft", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("bamboo"), &[CraftVehicle];
    CraftBirchBoat, BirchBoatClass, "boat/CraftBirchBoat.java", Unmapped, Some("minecraft:birch_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["BirchBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("birch"), &[CraftVehicle];
    CraftBirchChestBoat, BirchChestBoatClass, "boat/CraftBirchChestBoat.java", Unmapped, Some("minecraft:birch_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["BirchChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("birch"), &[CraftVehicle];
    CraftCherryBoat, CherryBoatClass, "boat/CraftCherryBoat.java", Unmapped, Some("minecraft:cherry_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["CherryBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("cherry"), &[CraftVehicle];
    CraftCherryChestBoat, CherryChestBoatClass, "boat/CraftCherryChestBoat.java", Unmapped, Some("minecraft:cherry_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["CherryChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("cherry"), &[CraftVehicle];
    CraftDarkOakBoat, DarkOakBoatClass, "boat/CraftDarkOakBoat.java", Unmapped, Some("minecraft:dark_oak_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["DarkOakBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("dark_oak"), &[CraftVehicle];
    CraftDarkOakChestBoat, DarkOakChestBoatClass, "boat/CraftDarkOakChestBoat.java", Unmapped, Some("minecraft:dark_oak_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["DarkOakChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("dark_oak"), &[CraftVehicle];
    CraftJungleBoat, JungleBoatClass, "boat/CraftJungleBoat.java", Unmapped, Some("minecraft:jungle_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["JungleBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("jungle"), &[CraftVehicle];
    CraftJungleChestBoat, JungleChestBoatClass, "boat/CraftJungleChestBoat.java", Unmapped, Some("minecraft:jungle_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["JungleChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("jungle"), &[CraftVehicle];
    CraftMangroveBoat, MangroveBoatClass, "boat/CraftMangroveBoat.java", Unmapped, Some("minecraft:mangrove_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["MangroveBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("mangrove"), &[CraftVehicle];
    CraftMangroveChestBoat, MangroveChestBoatClass, "boat/CraftMangroveChestBoat.java", Unmapped, Some("minecraft:mangrove_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["MangroveChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("mangrove"), &[CraftVehicle];
    CraftOakBoat, OakBoatClass, "boat/CraftOakBoat.java", Unmapped, Some("minecraft:oak_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["OakBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("oak"), &[CraftVehicle];
    CraftOakChestBoat, OakChestBoatClass, "boat/CraftOakChestBoat.java", Unmapped, Some("minecraft:oak_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["OakChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("oak"), &[CraftVehicle];
    CraftPaleOakBoat, PaleOakBoatClass, "boat/CraftPaleOakBoat.java", Unmapped, Some("minecraft:pale_oak_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["PaleOakBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("pale_oak"), &[CraftVehicle];
    CraftPaleOakChestBoat, PaleOakChestBoatClass, "boat/CraftPaleOakChestBoat.java", Unmapped, Some("minecraft:pale_oak_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["PaleOakChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("pale_oak"), &[CraftVehicle];
    CraftPoplarBoat, PoplarBoatClass, "boat/CraftPoplarBoat.java", Unmapped, Some("minecraft:poplar_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["PoplarBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("poplar"), &[CraftVehicle];
    CraftPoplarChestBoat, PoplarChestBoatClass, "boat/CraftPoplarChestBoat.java", Unmapped, Some("minecraft:poplar_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["PoplarChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("poplar"), &[CraftVehicle];
    CraftSpruceBoat, SpruceBoatClass, "boat/CraftSpruceBoat.java", Unmapped, Some("minecraft:spruce_boat"), true, "CraftBoat", &["CraftBoat", "CraftVehicle", "CraftEntity"], &["SpruceBoat", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("spruce"), &[CraftVehicle];
    CraftSpruceChestBoat, SpruceChestBoatClass, "boat/CraftSpruceChestBoat.java", Unmapped, Some("minecraft:spruce_chest_boat"), true, "CraftChestBoat", &["CraftChestBoat", "CraftBoat", "CraftVehicle", "CraftEntity"], &["SpruceChestBoat", "org.bukkit.entity.ChestBoat", "com.destroystokyo.paper.loottable.PaperLootableEntityInventory", "Boat", "io.papermc.paper.entity.PaperLeashable", "Vehicle", "org.bukkit.entity.Entity"], Some("spruce"), &[CraftVehicle];
}

impl EntityClass {
    pub fn by_entity_type(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|class| class.descriptor().entity_type == Some(key))
    }

    pub fn is_a(self, class: Self) -> bool {
        self == class || self.local_ancestors().contains(&class)
    }

    pub fn declared_methods(self) -> impl Iterator<Item = &'static Method> {
        Method::ALL
            .iter()
            .filter(move |method| method.class == self)
    }

    pub fn method(self, name: &str, signature: &[&str]) -> Option<&'static Method> {
        let matches = |method: &&Method| {
            method.name == name
                && method
                    .parameters
                    .iter()
                    .map(|p| p.java_type)
                    .eq(signature.iter().copied())
        };
        std::iter::once(&self)
            .chain(self.local_ancestors())
            .find_map(|class| class.declared_methods().find(matches))
            .or_else(|| {
                Method::INHERITED
                    .iter()
                    .filter(|method| method.class == self)
                    .find(matches)
            })
    }
}

/// Inventory rows owned by task 0069, in path order.
pub const UNMAPPED_SOURCES: &[&str] = &[
    "CraftMule.java",
    "CraftMushroomCow.java",
    "CraftOcelot.java",
    "CraftOminousItemSpawner.java",
    "CraftPainting.java",
    "CraftPanda.java",
    "CraftParrot.java",
    "CraftPhantom.java",
    "CraftPigZombie.java",
    "CraftPiglinAbstract.java",
    "CraftPiglinBrute.java",
    "CraftPolarBear.java",
    "CraftProjectile.java",
    "CraftRabbit.java",
    "CraftRaider.java",
    "CraftRavager.java",
    "CraftSalmon.java",
    "CraftSheep.java",
    "CraftShulker.java",
    "CraftShulkerBullet.java",
    "CraftSilverfish.java",
    "CraftSkeletonHorse.java",
    "CraftSlime.java",
    "CraftSniffer.java",
    "CraftSnowball.java",
    "CraftSnowman.java",
    "CraftSpellcaster.java",
    "CraftSpider.java",
    "CraftSquid.java",
    "CraftStrider.java",
    "CraftSulfurCube.java",
    "CraftTadpole.java",
    "CraftTameableAnimal.java",
    "CraftTextDisplay.java",
    "CraftThrowableProjectile.java",
    "CraftThrownExpBottle.java",
    "CraftThrownLingeringPotion.java",
    "CraftThrownPotion.java",
    "CraftThrownSplashPotion.java",
    "CraftTurtle.java",
    "CraftVehicle.java",
    "CraftVex.java",
    "CraftVillagerZombie.java",
    "CraftVindicator.java",
    "CraftWanderingTrader.java",
    "CraftWaterMob.java",
    "CraftWitch.java",
    "CraftWitherSkeleton.java",
    "CraftWolf.java",
    "CraftZoglin.java",
    "CraftZombieHorse.java",
    "boat/CraftAcaciaBoat.java",
    "boat/CraftAcaciaChestBoat.java",
    "boat/CraftBambooChestRaft.java",
    "boat/CraftBambooRaft.java",
    "boat/CraftBirchBoat.java",
    "boat/CraftBirchChestBoat.java",
    "boat/CraftCherryBoat.java",
    "boat/CraftCherryChestBoat.java",
    "boat/CraftDarkOakBoat.java",
    "boat/CraftDarkOakChestBoat.java",
    "boat/CraftJungleBoat.java",
    "boat/CraftJungleChestBoat.java",
    "boat/CraftMangroveBoat.java",
    "boat/CraftMangroveChestBoat.java",
    "boat/CraftOakBoat.java",
    "boat/CraftOakChestBoat.java",
    "boat/CraftPaleOakBoat.java",
    "boat/CraftPaleOakChestBoat.java",
    "boat/CraftPoplarBoat.java",
    "boat/CraftPoplarChestBoat.java",
    "boat/CraftSpruceBoat.java",
    "boat/CraftSpruceChestBoat.java",
    "memory/CraftMemoryKey.java",
    "memory/CraftMemoryMapper.java",
];
