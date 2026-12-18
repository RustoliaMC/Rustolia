// Declarations from the pinned Bukkit entity package.

/// Java `org.bukkit.inventory.AbstractHorseInventory`.
pub type AbstractHorseInventory = Foreign<AbstractHorseInventoryTag>;
pub enum AbstractHorseInventoryTag {}

/// Java `org.bukkit.advancement.Advancement`.
pub type Advancement = Foreign<AdvancementTag>;
pub enum AdvancementTag {}

/// Java `org.bukkit.advancement.AdvancementProgress`.
pub type AdvancementProgress = Foreign<AdvancementProgressTag>;
pub enum AdvancementProgressTag {}

/// Java `net.kyori.adventure.bossbar.BossBar`.
pub type AdventureBossBar = Foreign<AdventureBossBarTag>;
pub enum AdventureBossBarTag {}

/// Java `net.kyori.adventure.key.Key`.
pub type AdventureKey = Foreign<AdventureKeyTag>;
pub enum AdventureKeyTag {}

/// Java `net.kyori.adventure.sound.Sound`.
pub type AdventureSound = Foreign<AdventureSoundTag>;
pub enum AdventureSoundTag {}

/// Java `net.kyori.adventure.sound.Sound.Source`.
pub type AdventureSoundSource = Foreign<AdventureSoundSourceTag>;
pub enum AdventureSoundSourceTag {}

/// Java `io.papermc.paper.math.Angle`.
pub type Angle = Foreign<AngleTag>;
pub enum AngleTag {}

/// Java `org.bukkit.inventory.ArmoredSaddledMountInventory`.
pub type ArmoredSaddledMountInventory = Foreign<ArmoredSaddledMountInventoryTag>;
pub enum ArmoredSaddledMountInventoryTag {}

/// Java `org.bukkit.Art`.
pub type Art = Foreign<ArtTag>;
pub enum ArtTag {}

/// Java `org.bukkit.BanEntry`.
pub type BanEntry<T = ()> = Foreign<BanEntryTag<T>>;
pub struct BanEntryTag<T>(PhantomData<fn() -> T>);

/// Java `net.md_5.bungee.api.chat.BaseComponent`.
pub type BaseComponent = Foreign<BaseComponentTag>;
pub enum BaseComponentTag {}

/// Java `org.bukkit.block.Block`.
pub type Block = Foreign<BlockTag>;
pub enum BlockTag {}

/// Java `org.bukkit.block.data.BlockData`.
pub type BlockData = Foreign<BlockDataTag>;
pub enum BlockDataTag {}

/// Java `org.bukkit.block.BlockFace`.
pub type BlockFace = Foreign<BlockFaceTag>;
pub enum BlockFaceTag {}

/// Java `org.bukkit.block.BlockState`.
pub type BlockState = Foreign<BlockStateTag>;
pub enum BlockStateTag {}

/// Java `org.bukkit.boss.BossBar`.
pub type BossBar = Foreign<BossBarTag>;
pub enum BossBarTag {}

/// Java `org.bukkit.util.BoundingBox`.
pub type BoundingBox = Foreign<BoundingBoxTag>;
pub enum BoundingBoxTag {}

/// Java `net.kyori.adventure.text.object.PlayerHeadObjectContents.Builder`.
pub type Builder = Foreign<BuilderTag>;
pub enum BuilderTag {}

/// Java `net.md_5.bungee.api.ChatMessageType`.
pub type ChatMessageType = Foreign<ChatMessageTypeTag>;
pub enum ChatMessageTypeTag {}

/// Java `org.bukkit.Chunk`.
pub type Chunk = Foreign<ChunkTag>;
pub enum ChunkTag {}

/// Java `com.destroystokyo.paper.ClientOption`.
pub type ClientOption<T = ()> = Foreign<ClientOptionTag<T>>;
pub struct ClientOptionTag<T>(PhantomData<fn() -> T>);

/// Java `org.bukkit.Color`.
pub type Color = Foreign<ColorTag>;
pub enum ColorTag {}

/// Java `io.papermc.paper.world.damagesource.CombatTracker`.
pub type CombatTracker = Foreign<CombatTrackerTag>;
pub enum CombatTrackerTag {}

/// Java `net.kyori.adventure.text.Component`.
pub type Component = Foreign<ComponentTag>;
pub enum ComponentTag {}

/// Java `org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason`.
pub type CreatureSpawnReason = Foreign<CreatureSpawnReasonTag>;
pub enum CreatureSpawnReasonTag {}

/// Java `org.bukkit.damage.DamageSource`.
pub type DamageSource = Foreign<DamageSourceTag>;
pub enum DamageSourceTag {}

/// Java `java.util.Date`.
pub type Date = Foreign<DateTag>;
pub enum DateTag {}

/// Java `org.bukkit.boss.DragonBattle`.
pub type DragonBattle = Foreign<DragonBattleTag>;
pub enum DragonBattleTag {}

/// Java `java.time.Duration`.
pub type Duration = Foreign<DurationTag>;
pub enum DurationTag {}

/// Java `org.bukkit.DyeColor`.
pub type DyeColor = Foreign<DyeColorTag>;
pub enum DyeColorTag {}

/// Java `org.bukkit.Effect`.
pub type Effect = Foreign<EffectTag>;
pub enum EffectTag {}

/// Java `org.bukkit.event.entity.EntityDamageEvent`.
pub type EntityDamageEvent = Foreign<EntityDamageEventTag>;
pub enum EntityDamageEventTag {}

/// Java `org.bukkit.EntityEffect`.
pub type EntityEffect = Foreign<EntityEffectTag>;
pub enum EntityEffectTag {}

/// Java `org.bukkit.inventory.EntityEquipment`.
pub type EntityEquipment = Foreign<EntityEquipmentTag>;
pub enum EntityEquipmentTag {}

/// Java `org.bukkit.event.entity.EntityRemoveEvent.Cause`.
pub type EntityRemoveCause = Foreign<EntityRemoveCauseTag>;
pub enum EntityRemoveCauseTag {}

/// Java `io.papermc.paper.threadedregions.scheduler.EntityScheduler`.
pub type EntityScheduler = Foreign<EntitySchedulerTag>;
pub enum EntitySchedulerTag {}

/// Java `org.bukkit.inventory.EquipmentSlot`.
pub type EquipmentSlot = Foreign<EquipmentSlotTag>;
pub enum EquipmentSlotTag {}

/// Java `org.bukkit.util.EulerAngle`.
pub type EulerAngle = Foreign<EulerAngleTag>;
pub enum EulerAngleTag {}

/// Java `org.bukkit.inventory.meta.FireworkMeta`.
pub type FireworkMeta = Foreign<FireworkMetaTag>;
pub enum FireworkMetaTag {}

/// Java `org.bukkit.FluidCollisionMode`.
pub type FluidCollisionMode = Foreign<FluidCollisionModeTag>;
pub enum FluidCollisionModeTag {}

/// Java `com.destroystokyo.paper.block.TargetBlockInfo.FluidMode`.
pub type FluidMode = Foreign<FluidModeTag>;
pub enum FluidModeTag {}

/// Java `org.bukkit.GameMode`.
pub type GameMode = Foreign<GameModeTag>;
pub enum GameModeTag {}

/// Java `org.bukkit.inventory.HorseInventory`.
pub type HorseInventory = Foreign<HorseInventoryTag>;
pub enum HorseInventoryTag {}

/// Java `net.kyori.adventure.text.event.HoverEvent`.
pub type HoverEvent<T = ()> = Foreign<HoverEventTag<T>>;
pub struct HoverEventTag<T>(PhantomData<fn() -> T>);

/// Java `net.kyori.adventure.text.event.HoverEvent.ShowEntity`.
pub type HoverShowEntity = Foreign<HoverShowEntityTag>;
pub enum HoverShowEntityTag {}

/// Java `net.kyori.adventure.identity.Identity`.
pub type Identity = Foreign<IdentityTag>;
pub enum IdentityTag {}

/// Java `java.net.InetAddress`.
pub type InetAddress = Foreign<InetAddressTag>;
pub enum InetAddressTag {}

/// Java `java.net.InetSocketAddress`.
pub type InetSocketAddress = Foreign<InetSocketAddressTag>;
pub enum InetSocketAddressTag {}

/// Java `org.bukkit.Input`.
pub type Input = Foreign<InputTag>;
pub enum InputTag {}

/// Java `java.time.Instant`.
pub type Instant = Foreign<InstantTag>;
pub enum InstantTag {}

/// Java `org.bukkit.Instrument`.
pub type Instrument = Foreign<InstrumentTag>;
pub enum InstrumentTag {}

/// Java `org.bukkit.inventory.Inventory`.
pub type Inventory = Foreign<InventoryTag>;
pub enum InventoryTag {}

/// Java `org.bukkit.event.inventory.InventoryCloseEvent.Reason`.
pub type InventoryCloseReason = Foreign<InventoryCloseReasonTag>;
pub enum InventoryCloseReasonTag {}

/// Java `org.bukkit.inventory.InventoryView`.
pub type InventoryView = Foreign<InventoryViewTag>;
pub enum InventoryViewTag {}

/// Java `org.bukkit.inventory.ItemStack`.
pub type ItemStack = Foreign<ItemStackTag>;
pub enum ItemStackTag {}

/// Java `org.bukkit.inventory.LlamaInventory`.
pub type LlamaInventory = Foreign<LlamaInventoryTag>;
pub enum LlamaInventoryTag {}

/// Java `java.util.Locale`.
pub type Locale = Foreign<LocaleTag>;
pub enum LocaleTag {}

/// Java `io.papermc.paper.entity.LookAnchor`.
pub type LookAnchor = Foreign<LookAnchorTag>;
pub enum LookAnchorTag {}

/// Java `org.bukkit.loot.LootTable`.
pub type LootTable = Foreign<LootTableTag>;
pub enum LootTableTag {}

/// Java `org.bukkit.inventory.MainHand`.
pub type MainHand = Foreign<MainHandTag>;
pub enum MainHandTag {}

/// Java `org.bukkit.map.MapView`.
pub type MapView = Foreign<MapViewTag>;
pub enum MapViewTag {}

/// Java `org.bukkit.Material`.
pub type Material = Foreign<MaterialTag>;
pub enum MaterialTag {}

/// Java `org.bukkit.material.MaterialData`.
pub type MaterialData = Foreign<MaterialDataTag>;
pub enum MaterialDataTag {}

/// Java `org.joml.Matrix4f`.
pub type Matrix4f = Foreign<Matrix4fTag>;
pub enum Matrix4fTag {}

/// Java `com.destroystokyo.paper.SkinParts.Mutable`.
pub type MutableSkinParts = Foreign<MutableSkinPartsTag>;
pub enum MutableSkinPartsTag {}

/// Java `net.kyori.adventure.key.Namespaced`.
pub type Namespaced = Foreign<NamespacedTag>;
pub enum NamespacedTag {}

/// Java `org.bukkit.Note`.
pub type Note = Foreign<NoteTag>;
pub enum NoteTag {}

/// Java `net.kyori.adventure.text.object.ObjectContents`.
pub type ObjectContents = Foreign<ObjectContentsTag>;
pub enum ObjectContentsTag {}

/// Java `com.destroystokyo.paper.profile.PlayerProfile`.
pub type PaperPlayerProfile = Foreign<PaperPlayerProfileTag>;
pub enum PaperPlayerProfileTag {}

/// Java `org.bukkit.Particle`.
pub type Particle = Foreign<ParticleTag>;
pub enum ParticleTag {}

/// Java `com.destroystokyo.paper.entity.Pathfinder`.
pub type Pathfinder = Foreign<PathfinderTag>;
pub enum PathfinderTag {}

/// Java `org.bukkit.block.PistonMoveReaction`.
pub type PistonMoveReaction = Foreign<PistonMoveReactionTag>;
pub enum PistonMoveReactionTag {}

/// Java `io.papermc.paper.connection.PlayerGameConnection`.
pub type PlayerGameConnection = Foreign<PlayerGameConnectionTag>;
pub enum PlayerGameConnectionTag {}

/// Java `io.papermc.paper.entity.PlayerGiveResult`.
pub type PlayerGiveResult = Foreign<PlayerGiveResultTag>;
pub enum PlayerGiveResultTag {}

/// Java `org.bukkit.inventory.PlayerInventory`.
pub type PlayerInventory = Foreign<PlayerInventoryTag>;
pub enum PlayerInventoryTag {}

/// Java `org.bukkit.event.player.PlayerKickEvent.Cause`.
pub type PlayerKickCause = Foreign<PlayerKickCauseTag>;
pub enum PlayerKickCauseTag {}

/// Java `io.papermc.paper.entity.PlayerPostEffects`.
pub type PlayerPostEffects = Foreign<PlayerPostEffectsTag>;
pub enum PlayerPostEffectsTag {}

/// Java `org.bukkit.plugin.Plugin`.
pub type Plugin = Foreign<PluginTag>;
pub enum PluginTag {}

/// Java `io.papermc.paper.math.Position`.
pub type Position = Foreign<PositionTag>;
pub enum PositionTag {}

/// Java `org.bukkit.potion.PotionData`.
pub type PotionData = Foreign<PotionDataTag>;
pub enum PotionDataTag {}

/// Java `org.bukkit.potion.PotionEffect`.
pub type PotionEffect = Foreign<PotionEffectTag>;
pub enum PotionEffectTag {}

/// Java `org.bukkit.potion.PotionEffectType`.
pub type PotionEffectType = Foreign<PotionEffectTypeTag>;
pub enum PotionEffectTypeTag {}

/// Java `org.bukkit.inventory.meta.PotionMeta`.
pub type PotionMeta = Foreign<PotionMetaTag>;
pub enum PotionMetaTag {}

/// Java `org.bukkit.potion.PotionType`.
pub type PotionType = Foreign<PotionTypeTag>;
pub enum PotionTypeTag {}

/// Java `org.bukkit.inventory.InventoryView.Property`.
pub type Property = Foreign<PropertyTag>;
pub enum PropertyTag {}

/// Java `org.bukkit.Raid`.
pub type Raid = Foreign<RaidTag>;
pub enum RaidTag {}

/// Java `org.bukkit.Particle.RandomizationType`.
pub type RandomizationType = Foreign<RandomizationTypeTag>;
pub enum RandomizationTypeTag {}

/// Java `org.bukkit.util.RayTraceResult`.
pub type RayTraceResult = Foreign<RayTraceResultTag>;
pub enum RayTraceResultTag {}

/// Java `org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason`.
pub type RegainReason = Foreign<RegainReasonTag>;
pub enum RegainReasonTag {}

/// Java `io.papermc.paper.entity.RemovalReason`.
pub type RemovalReason = Foreign<RemovalReasonTag>;
pub enum RemovalReasonTag {}

/// Java `com.destroystokyo.paper.entity.villager.Reputation`.
pub type Reputation = Foreign<ReputationTag>;
pub enum ReputationTag {}

/// Java `io.papermc.paper.datacomponent.item.ResolvableProfile`.
pub type ResolvableProfile = Foreign<ResolvableProfileTag>;
pub enum ResolvableProfileTag {}

/// Java `org.bukkit.event.player.PlayerResourcePackStatusEvent.Status`.
pub type ResourcePackStatus = Foreign<ResourcePackStatusTag>;
pub enum ResourcePackStatusTag {}

/// Java `org.bukkit.Rotation`.
pub type Rotation = Foreign<RotationTag>;
pub enum RotationTag {}

/// Java `io.papermc.paper.math.Rotations`.
pub type Rotations = Foreign<RotationsTag>;
pub enum RotationsTag {}

/// Java `org.bukkit.scoreboard.Scoreboard`.
pub type Scoreboard = Foreign<ScoreboardTag>;
pub enum ScoreboardTag {}

/// Java `org.bukkit.Server`.
pub type Server = Foreign<ServerTag>;
pub enum ServerTag {}

/// Java `org.bukkit.ServerLinks`.
pub type ServerLinks = Foreign<ServerLinksTag>;
pub enum ServerLinksTag {}

/// Java `org.bukkit.block.sign.Side`.
pub type Side = Foreign<SideTag>;
pub enum SideTag {}

/// Java `org.bukkit.block.Sign`.
pub type Sign = Foreign<SignTag>;
pub enum SignTag {}

/// Java `com.destroystokyo.paper.SkinParts`.
pub type SkinParts = Foreign<SkinPartsTag>;
pub enum SkinPartsTag {}

/// Java `java.net.SocketAddress`.
pub type SocketAddress = Foreign<SocketAddressTag>;
pub enum SocketAddressTag {}

/// Java `org.bukkit.Sound`.
pub type Sound = Foreign<SoundTag>;
pub enum SoundTag {}

/// Java `org.bukkit.SoundCategory`.
pub type SoundCategory = Foreign<SoundCategoryTag>;
pub enum SoundCategoryTag {}

/// Java `io.papermc.paper.potion.SuspiciousEffectEntry`.
pub type SuspiciousEffectEntry = Foreign<SuspiciousEffectEntryTag>;
pub enum SuspiciousEffectEntryTag {}

/// Java `io.papermc.paper.datacomponent.item.SwingAnimation`.
pub type SwingAnimation = Foreign<SwingAnimationTag>;
pub enum SwingAnimationTag {}

/// Java `com.destroystokyo.paper.block.TargetBlockInfo`.
pub type TargetBlockInfo = Foreign<TargetBlockInfoTag>;
pub enum TargetBlockInfoTag {}

/// Java `com.destroystokyo.paper.entity.TargetEntityInfo`.
pub type TargetEntityInfo = Foreign<TargetEntityInfoTag>;
pub enum TargetEntityInfoTag {}

/// Java `org.bukkit.event.player.PlayerTeleportEvent.TeleportCause`.
pub type TeleportCause = Foreign<TeleportCauseTag>;
pub enum TeleportCauseTag {}

/// Java `io.papermc.paper.entity.TeleportFlag`.
pub type TeleportFlag = Foreign<TeleportFlagTag>;
pub enum TeleportFlagTag {}

/// Java `org.bukkit.block.TileState`.
pub type TileState = Foreign<TileStateTag>;
pub enum TileStateTag {}

/// Java `com.destroystokyo.paper.Title`.
pub type Title = Foreign<TitleTag>;
pub enum TitleTag {}

/// Java `org.bukkit.util.Transformation`.
pub type Transformation = Foreign<TransformationTag>;
pub enum TransformationTag {}

/// Java `org.bukkit.TreeSpecies`.
pub type TreeSpecies = Foreign<TreeSpeciesTag>;
pub enum TreeSpeciesTag {}

/// Java `net.kyori.adventure.util.TriState`.
pub type TriState = Foreign<TriStateTag>;
pub enum TriStateTag {}

/// Java `org.bukkit.WeatherType`.
pub type WeatherType = Foreign<WeatherTypeTag>;
pub enum WeatherTypeTag {}

/// Java `org.bukkit.World`.
pub type World = Foreign<WorldTag>;
pub enum WorldTag {}

/// Java `org.bukkit.WorldBorder`.
pub type WorldBorder = Foreign<WorldBorderTag>;
pub enum WorldBorderTag {}
