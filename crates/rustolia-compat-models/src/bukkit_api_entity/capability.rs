// Declarations from the pinned Bukkit entity package.

macro_rules! capabilities {
    ($($name:ident => $java:literal [$($parent:ident),*];)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Capability { $($name),+ }

        impl Capability {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];

            /// Java name, with nested classes separated by dots.
            pub const fn java_name(self) -> &'static str {
                match self { $(Self::$name => $java),+ }
            }

            pub fn from_java_name(name: &str) -> Option<Self> {
                match name { $($java => Some(Self::$name),)+ _ => None }
            }

            pub const fn direct_parents(self) -> &'static [Self] {
                match self { $(Self::$name => &[$(Self::$parent),*]),+ }
            }

            /// Instance methods declared by this interface, including overloads and overrides.
            pub const fn declared_operations(self) -> &'static [super::Operation] {
                match self {
                    $(Self::$name => <dyn super::$name as super::Interface>::OPERATIONS),+
                }
            }

            pub fn is_a(self, parent: Self) -> bool {
                self == parent || self.direct_parents().iter().any(|kind| kind.is_a(parent))
            }
        }
    };
}

capabilities! {
    AbstractArrow => "org.bukkit.entity.AbstractArrow" [Projectile];
    AbstractCow => "org.bukkit.entity.AbstractCow" [Animals];
    AbstractCubeMob => "org.bukkit.entity.AbstractCubeMob" [Creature];
    AbstractHorse => "org.bukkit.entity.AbstractHorse" [Vehicle, InventoryHolder, Tameable];
    AbstractNautilus => "org.bukkit.entity.AbstractNautilus" [Tameable, InventoryHolder, Vehicle];
    AbstractSkeleton => "org.bukkit.entity.AbstractSkeleton" [Monster, RangedEntity];
    AbstractVillager => "org.bukkit.entity.AbstractVillager" [Breedable, Npc, InventoryHolder, Merchant];
    AbstractWindCharge => "org.bukkit.entity.AbstractWindCharge" [Fireball];
    AcaciaBoat => "org.bukkit.entity.boat.AcaciaBoat" [Boat];
    AcaciaChestBoat => "org.bukkit.entity.boat.AcaciaChestBoat" [ChestBoat];
    Ageable => "org.bukkit.entity.Ageable" [Creature];
    Allay => "org.bukkit.entity.Allay" [Creature, InventoryHolder];
    Ambient => "org.bukkit.entity.Ambient" [Mob];
    AnimalTamer => "org.bukkit.entity.AnimalTamer" [];
    Animals => "org.bukkit.entity.Animals" [Breedable];
    AreaEffectCloud => "org.bukkit.entity.AreaEffectCloud" [Entity];
    Armadillo => "org.bukkit.entity.Armadillo" [Animals];
    ArmorStand => "org.bukkit.entity.ArmorStand" [LivingEntity];
    Arrow => "org.bukkit.entity.Arrow" [AbstractArrow];
    Attachable => "org.bukkit.material.Attachable" [];
    Attributable => "org.bukkit.attribute.Attributable" [];
    Axolotl => "org.bukkit.entity.Axolotl" [Animals, Bucketable];
    BambooChestRaft => "org.bukkit.entity.boat.BambooChestRaft" [ChestBoat];
    BambooRaft => "org.bukkit.entity.boat.BambooRaft" [Boat];
    Bat => "org.bukkit.entity.Bat" [Ambient];
    Bee => "org.bukkit.entity.Bee" [Animals];
    BirchBoat => "org.bukkit.entity.boat.BirchBoat" [Boat];
    BirchChestBoat => "org.bukkit.entity.boat.BirchChestBoat" [ChestBoat];
    Blaze => "org.bukkit.entity.Blaze" [Monster];
    BlockDisplay => "org.bukkit.entity.BlockDisplay" [Display];
    Boat => "org.bukkit.entity.Boat" [Vehicle, Leashable];
    Bogged => "org.bukkit.entity.Bogged" [AbstractSkeleton, Shearable, PaperShearable];
    Boss => "org.bukkit.entity.Boss" [Entity];
    BossBarViewer => "net.kyori.adventure.bossbar.BossBarViewer" [];
    Breedable => "org.bukkit.entity.Breedable" [Ageable];
    Breeze => "org.bukkit.entity.Breeze" [Monster];
    BreezeWindCharge => "org.bukkit.entity.BreezeWindCharge" [AbstractWindCharge];
    Bucketable => "io.papermc.paper.entity.Bucketable" [Entity];
    Camel => "org.bukkit.entity.Camel" [AbstractHorse, Sittable];
    CamelHusk => "org.bukkit.entity.CamelHusk" [Camel];
    Cat => "org.bukkit.entity.Cat" [Tameable, Sittable, CollarColorable];
    CaveSpider => "org.bukkit.entity.CaveSpider" [Spider];
    CherryBoat => "org.bukkit.entity.boat.CherryBoat" [Boat];
    CherryChestBoat => "org.bukkit.entity.boat.CherryChestBoat" [ChestBoat];
    ChestBoat => "org.bukkit.entity.ChestBoat" [Boat, InventoryHolder, LootableEntityInventory];
    ChestedHorse => "org.bukkit.entity.ChestedHorse" [AbstractHorse];
    Chicken => "org.bukkit.entity.Chicken" [Animals];
    Cod => "org.bukkit.entity.Cod" [SchoolableFish];
    CollarColorable => "io.papermc.paper.entity.CollarColorable" [LivingEntity];
    Colorable => "org.bukkit.material.Colorable" [];
    CommandBlockHolder => "io.papermc.paper.command.CommandBlockHolder" [];
    CommandMinecart => "org.bukkit.entity.minecart.CommandMinecart" [Minecart, CommandBlockHolder];
    CommandSender => "org.bukkit.command.CommandSender" [];
    CommandSenderSpigot => "org.bukkit.command.CommandSender.Spigot" [];
    ComplexEntityPart => "org.bukkit.entity.ComplexEntityPart" [Entity];
    ComplexLivingEntity => "org.bukkit.entity.ComplexLivingEntity" [LivingEntity];
    Conversable => "org.bukkit.conversations.Conversable" [];
    CopperGolem => "org.bukkit.entity.CopperGolem" [Golem, PaperShearable];
    Cow => "org.bukkit.entity.Cow" [AbstractCow];
    Creaking => "org.bukkit.entity.Creaking" [Monster];
    Creature => "org.bukkit.entity.Creature" [Mob];
    Creeper => "org.bukkit.entity.Creeper" [Monster];
    Cushion => "org.bukkit.entity.Cushion" [Colorable, Entity];
    Damageable => "org.bukkit.entity.Damageable" [Entity];
    DarkOakBoat => "org.bukkit.entity.boat.DarkOakBoat" [Boat];
    DarkOakChestBoat => "org.bukkit.entity.boat.DarkOakChestBoat" [ChestBoat];
    DataComponentView => "io.papermc.paper.datacomponent.DataComponentView" [];
    Display => "org.bukkit.entity.Display" [Entity];
    Dolphin => "org.bukkit.entity.Dolphin" [Ageable, WaterMob];
    Donkey => "org.bukkit.entity.Donkey" [ChestedHorse];
    DragonFireball => "org.bukkit.entity.DragonFireball" [Fireball];
    Drowned => "org.bukkit.entity.Drowned" [Zombie, RangedEntity];
    Egg => "org.bukkit.entity.Egg" [ThrowableProjectile];
    ElderGuardian => "org.bukkit.entity.ElderGuardian" [Guardian];
    EnderCrystal => "org.bukkit.entity.EnderCrystal" [Entity];
    EnderDragon => "org.bukkit.entity.EnderDragon" [ComplexLivingEntity, Boss, Mob, Enemy];
    EnderDragonPart => "org.bukkit.entity.EnderDragonPart" [ComplexEntityPart, Damageable];
    EnderPearl => "org.bukkit.entity.EnderPearl" [ThrowableProjectile];
    EnderSignal => "org.bukkit.entity.EnderSignal" [Entity];
    Enderman => "org.bukkit.entity.Enderman" [Monster];
    Endermite => "org.bukkit.entity.Endermite" [Monster];
    Enemy => "org.bukkit.entity.Enemy" [LivingEntity];
    Entity => "org.bukkit.entity.Entity" [Metadatable, CommandSender, Nameable, PersistentDataHolder, HoverEventSource, SoundEmitter, SoundSourceProvider, DataComponentView];
    EntityFactory => "org.bukkit.entity.EntityFactory" [];
    EntitySnapshot => "org.bukkit.entity.EntitySnapshot" [];
    EntitySpigot => "org.bukkit.entity.Entity.Spigot" [CommandSenderSpigot];
    Evoker => "org.bukkit.entity.Evoker" [Spellcaster];
    EvokerFangs => "org.bukkit.entity.EvokerFangs" [Entity];
    ExperienceOrb => "org.bukkit.entity.ExperienceOrb" [Entity];
    Explosive => "org.bukkit.entity.Explosive" [Entity];
    ExplosiveMinecart => "org.bukkit.entity.minecart.ExplosiveMinecart" [Minecart, Explosive];
    FallingBlock => "org.bukkit.entity.FallingBlock" [Entity];
    Fireball => "org.bukkit.entity.Fireball" [Projectile, Explosive];
    Firework => "org.bukkit.entity.Firework" [Projectile];
    Fish => "org.bukkit.entity.Fish" [WaterMob, Bucketable];
    FishHook => "org.bukkit.entity.FishHook" [Projectile];
    Flying => "org.bukkit.entity.Flying" [Mob];
    Fox => "org.bukkit.entity.Fox" [Animals, Sittable];
    Frictional => "io.papermc.paper.entity.Frictional" [];
    Frog => "org.bukkit.entity.Frog" [Animals];
    Ghast => "org.bukkit.entity.Ghast" [Flying, Enemy];
    Giant => "org.bukkit.entity.Giant" [Monster];
    GlowItemFrame => "org.bukkit.entity.GlowItemFrame" [ItemFrame];
    GlowSquid => "org.bukkit.entity.GlowSquid" [Squid];
    Goat => "org.bukkit.entity.Goat" [Animals];
    Golem => "org.bukkit.entity.Golem" [Creature];
    Guardian => "org.bukkit.entity.Guardian" [Monster];
    Hanging => "org.bukkit.entity.Hanging" [Entity, Attachable];
    HappyGhast => "org.bukkit.entity.HappyGhast" [Vehicle, Animals];
    Hoglin => "org.bukkit.entity.Hoglin" [Animals, Enemy];
    HopperMinecart => "org.bukkit.entity.minecart.HopperMinecart" [Minecart, InventoryHolder, LootableEntityInventory];
    Horse => "org.bukkit.entity.Horse" [AbstractHorse];
    HoverEventSource => "net.kyori.adventure.text.event.HoverEventSource" [];
    HumanEntity => "org.bukkit.entity.HumanEntity" [LivingEntity, AnimalTamer, InventoryHolder];
    Husk => "org.bukkit.entity.Husk" [Zombie];
    Identified => "net.kyori.adventure.identity.Identified" [];
    Illager => "org.bukkit.entity.Illager" [Raider];
    Illusioner => "org.bukkit.entity.Illusioner" [Spellcaster, RangedEntity];
    Interaction => "org.bukkit.entity.Interaction" [Entity];
    InteractionPreviousInteraction => "org.bukkit.entity.Interaction.PreviousInteraction" [];
    InventoryHolder => "org.bukkit.inventory.InventoryHolder" [];
    IronGolem => "org.bukkit.entity.IronGolem" [Golem];
    Item => "org.bukkit.entity.Item" [Entity, Frictional];
    ItemDisplay => "org.bukkit.entity.ItemDisplay" [Display];
    ItemFrame => "org.bukkit.entity.ItemFrame" [Hanging];
    JungleBoat => "org.bukkit.entity.boat.JungleBoat" [Boat];
    JungleChestBoat => "org.bukkit.entity.boat.JungleChestBoat" [ChestBoat];
    LargeFireball => "org.bukkit.entity.LargeFireball" [SizedFireball];
    LeashHitch => "org.bukkit.entity.LeashHitch" [Hanging];
    Leashable => "io.papermc.paper.entity.Leashable" [Entity];
    LightningStrike => "org.bukkit.entity.LightningStrike" [Entity];
    LightningStrikeSpigot => "org.bukkit.entity.LightningStrike.Spigot" [EntitySpigot];
    LingeringPotion => "org.bukkit.entity.LingeringPotion" [ThrownPotion];
    LivingEntity => "org.bukkit.entity.LivingEntity" [Attributable, Damageable, ProjectileSource, Frictional];
    Llama => "org.bukkit.entity.Llama" [ChestedHorse, RangedEntity];
    LlamaSpit => "org.bukkit.entity.LlamaSpit" [Projectile];
    Lootable => "org.bukkit.loot.Lootable" [];
    LootableEntityInventory => "com.destroystokyo.paper.loottable.LootableEntityInventory" [];
    MagmaCube => "org.bukkit.entity.MagmaCube" [AbstractCubeMob, Enemy];
    MangroveBoat => "org.bukkit.entity.boat.MangroveBoat" [Boat];
    MangroveChestBoat => "org.bukkit.entity.boat.MangroveChestBoat" [ChestBoat];
    Mannequin => "org.bukkit.entity.Mannequin" [LivingEntity];
    Marker => "org.bukkit.entity.Marker" [Entity];
    Merchant => "org.bukkit.inventory.Merchant" [];
    Metadatable => "org.bukkit.metadata.Metadatable" [];
    Minecart => "org.bukkit.entity.Minecart" [Vehicle, Frictional];
    Mob => "org.bukkit.entity.Mob" [LivingEntity, Lootable, Leashable];
    Monster => "org.bukkit.entity.Monster" [Creature, Enemy];
    Mule => "org.bukkit.entity.Mule" [ChestedHorse];
    MushroomCow => "org.bukkit.entity.MushroomCow" [AbstractCow, PaperShearable];
    Nameable => "org.bukkit.Nameable" [];
    Nautilus => "org.bukkit.entity.Nautilus" [AbstractNautilus];
    NetworkClient => "com.destroystokyo.paper.network.NetworkClient" [];
    Npc => "org.bukkit.entity.NPC" [Creature];
    OakBoat => "org.bukkit.entity.boat.OakBoat" [Boat];
    OakChestBoat => "org.bukkit.entity.boat.OakChestBoat" [ChestBoat];
    ObjectContentsLike => "net.kyori.adventure.text.object.ObjectContentsLike" [];
    Ocelot => "org.bukkit.entity.Ocelot" [Animals];
    OfflinePlayer => "org.bukkit.OfflinePlayer" [AnimalTamer];
    OminousItemSpawner => "org.bukkit.entity.OminousItemSpawner" [Entity];
    Painting => "org.bukkit.entity.Painting" [Hanging];
    PaleOakBoat => "org.bukkit.entity.boat.PaleOakBoat" [Boat];
    PaleOakChestBoat => "org.bukkit.entity.boat.PaleOakChestBoat" [ChestBoat];
    Panda => "org.bukkit.entity.Panda" [Animals, Sittable];
    PaperShearable => "io.papermc.paper.entity.Shearable" [Entity];
    Parched => "org.bukkit.entity.Parched" [AbstractSkeleton];
    Parrot => "org.bukkit.entity.Parrot" [Tameable, Sittable];
    PersistentDataHolder => "org.bukkit.persistence.PersistentDataHolder" [];
    Phantom => "org.bukkit.entity.Phantom" [Flying, Enemy];
    Pig => "org.bukkit.entity.Pig" [Steerable, Vehicle];
    PigZombie => "org.bukkit.entity.PigZombie" [Zombie];
    Piglin => "org.bukkit.entity.Piglin" [PiglinAbstract, InventoryHolder, RangedEntity];
    PiglinAbstract => "org.bukkit.entity.PiglinAbstract" [Monster, Ageable];
    PiglinBrute => "org.bukkit.entity.PiglinBrute" [PiglinAbstract];
    Pillager => "org.bukkit.entity.Pillager" [Illager, InventoryHolder, RangedEntity];
    Player => "org.bukkit.entity.Player" [HumanEntity, Conversable, OfflinePlayer, PluginMessageRecipient, Identified, BossBarViewer, NetworkClient, ObjectContentsLike];
    PlayerSpigot => "org.bukkit.entity.Player.Spigot" [EntitySpigot];
    PluginMessageRecipient => "org.bukkit.plugin.messaging.PluginMessageRecipient" [];
    PolarBear => "org.bukkit.entity.PolarBear" [Animals];
    PoplarBoat => "org.bukkit.entity.boat.PoplarBoat" [Boat];
    PoplarChestBoat => "org.bukkit.entity.boat.PoplarChestBoat" [ChestBoat];
    PoweredMinecart => "org.bukkit.entity.minecart.PoweredMinecart" [Minecart];
    Projectile => "org.bukkit.entity.Projectile" [Entity];
    ProjectileSource => "org.bukkit.projectiles.ProjectileSource" [];
    PufferFish => "org.bukkit.entity.PufferFish" [Fish];
    Rabbit => "org.bukkit.entity.Rabbit" [Animals];
    Raider => "org.bukkit.entity.Raider" [Monster];
    RangedEntity => "com.destroystokyo.paper.entity.RangedEntity" [Mob];
    Ravager => "org.bukkit.entity.Ravager" [Raider];
    RideableMinecart => "org.bukkit.entity.minecart.RideableMinecart" [Minecart];
    Salmon => "org.bukkit.entity.Salmon" [SchoolableFish];
    SchoolableFish => "io.papermc.paper.entity.SchoolableFish" [Fish];
    Shearable => "org.bukkit.entity.Shearable" [];
    Sheep => "org.bukkit.entity.Sheep" [Animals, Colorable, Shearable, PaperShearable];
    Shulker => "org.bukkit.entity.Shulker" [Golem, Colorable, Enemy];
    ShulkerBullet => "org.bukkit.entity.ShulkerBullet" [Projectile];
    Silverfish => "org.bukkit.entity.Silverfish" [Monster];
    Sittable => "org.bukkit.entity.Sittable" [Entity];
    SizedFireball => "org.bukkit.entity.SizedFireball" [Fireball];
    Skeleton => "org.bukkit.entity.Skeleton" [AbstractSkeleton];
    SkeletonHorse => "org.bukkit.entity.SkeletonHorse" [AbstractHorse];
    Slime => "org.bukkit.entity.Slime" [AbstractCubeMob, Enemy];
    SmallFireball => "org.bukkit.entity.SmallFireball" [SizedFireball];
    Sniffer => "org.bukkit.entity.Sniffer" [Animals];
    Snowball => "org.bukkit.entity.Snowball" [ThrowableProjectile];
    Snowman => "org.bukkit.entity.Snowman" [Golem, RangedEntity, PaperShearable];
    SoundEmitter => "net.kyori.adventure.sound.Sound.Emitter" [];
    SoundSourceProvider => "net.kyori.adventure.sound.Sound.Source.Provider" [];
    Spawner => "org.bukkit.spawner.Spawner" [];
    SpawnerMinecart => "org.bukkit.entity.minecart.SpawnerMinecart" [Minecart, Spawner];
    SpectralArrow => "org.bukkit.entity.SpectralArrow" [AbstractArrow];
    Spellcaster => "org.bukkit.entity.Spellcaster" [Illager];
    Spider => "org.bukkit.entity.Spider" [Monster];
    SplashPotion => "org.bukkit.entity.SplashPotion" [ThrownPotion];
    SpruceBoat => "org.bukkit.entity.boat.SpruceBoat" [Boat];
    SpruceChestBoat => "org.bukkit.entity.boat.SpruceChestBoat" [ChestBoat];
    Squid => "org.bukkit.entity.Squid" [Ageable, WaterMob];
    Steerable => "org.bukkit.entity.Steerable" [Animals];
    StorageMinecart => "org.bukkit.entity.minecart.StorageMinecart" [Minecart, InventoryHolder, LootableEntityInventory];
    Stray => "org.bukkit.entity.Stray" [AbstractSkeleton];
    Strider => "org.bukkit.entity.Strider" [Steerable, Vehicle];
    SulfurCube => "org.bukkit.entity.SulfurCube" [AbstractCubeMob, PaperShearable, Bucketable, Ageable];
    TNTPrimed => "org.bukkit.entity.TNTPrimed" [Explosive];
    Tadpole => "org.bukkit.entity.Tadpole" [Fish];
    Tameable => "org.bukkit.entity.Tameable" [Animals];
    TextDisplay => "org.bukkit.entity.TextDisplay" [Display];
    ThrowableProjectile => "org.bukkit.entity.ThrowableProjectile" [Projectile];
    ThrownExpBottle => "org.bukkit.entity.ThrownExpBottle" [ThrowableProjectile];
    ThrownPotion => "org.bukkit.entity.ThrownPotion" [ThrowableProjectile];
    TippedArrow => "org.bukkit.entity.TippedArrow" [Arrow];
    TraderLlama => "org.bukkit.entity.TraderLlama" [Llama];
    Trident => "org.bukkit.entity.Trident" [AbstractArrow, ThrowableProjectile];
    TropicalFish => "org.bukkit.entity.TropicalFish" [SchoolableFish];
    Turtle => "org.bukkit.entity.Turtle" [Animals];
    Vehicle => "org.bukkit.entity.Vehicle" [Entity];
    Vex => "org.bukkit.entity.Vex" [Monster];
    Villager => "org.bukkit.entity.Villager" [AbstractVillager];
    Vindicator => "org.bukkit.entity.Vindicator" [Illager];
    WanderingTrader => "org.bukkit.entity.WanderingTrader" [AbstractVillager];
    Warden => "org.bukkit.entity.Warden" [Monster];
    WaterMob => "org.bukkit.entity.WaterMob" [Creature];
    WindCharge => "org.bukkit.entity.WindCharge" [AbstractWindCharge];
    Witch => "org.bukkit.entity.Witch" [Raider, RangedEntity];
    Wither => "org.bukkit.entity.Wither" [Monster, Boss, RangedEntity];
    WitherSkeleton => "org.bukkit.entity.WitherSkeleton" [AbstractSkeleton];
    WitherSkull => "org.bukkit.entity.WitherSkull" [Fireball];
    Wolf => "org.bukkit.entity.Wolf" [Tameable, Sittable, CollarColorable];
    Zoglin => "org.bukkit.entity.Zoglin" [Monster, Ageable];
    Zombie => "org.bukkit.entity.Zombie" [Monster, Ageable];
    ZombieHorse => "org.bukkit.entity.ZombieHorse" [AbstractHorse];
    ZombieNautilus => "org.bukkit.entity.ZombieNautilus" [AbstractNautilus];
    ZombieVillager => "org.bukkit.entity.ZombieVillager" [Zombie];
}
