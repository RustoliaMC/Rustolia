// Java declarations from the pinned Paper API and Canvas inventory.
use super::catalog::*;

events! {
    TNTPrimeEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.block.TNTPrimeEvent"),
        "com.destroystokyo.paper.event.block.TNTPrimeEvent", ["org.bukkit.event.block.BlockEvent", "org.bukkit.event.Event"];
    AsyncPlayerSendCommandsEvent: Concrete, OffPrimaryThread, None, Some("com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent"),
        "com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    AsyncPlayerSendSuggestionsEvent: Concrete, OffPrimaryThread, Flag, Some("com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent"),
        "com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    CommandRegisteredEvent: Concrete, OffPrimaryThread, Flag, Some("com.destroystokyo.paper.event.brigadier.CommandRegisteredEvent"),
        "com.destroystokyo.paper.event.brigadier.CommandRegisteredEvent", ["org.bukkit.event.server.ServerEvent", "org.bukkit.event.Event"];
    EnderDragonFireballHitEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.EnderDragonFireballHitEvent"),
        "com.destroystokyo.paper.event.entity.EnderDragonFireballHitEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EnderDragonFlameEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.EnderDragonFlameEvent"),
        "com.destroystokyo.paper.event.entity.EnderDragonFlameEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EnderDragonShootFireballEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.EnderDragonShootFireballEvent"),
        "com.destroystokyo.paper.event.entity.EnderDragonShootFireballEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityAddToWorldEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.entity.EntityAddToWorldEvent"),
        "com.destroystokyo.paper.event.entity.EntityAddToWorldEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityJumpEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.EntityJumpEvent"),
        "com.destroystokyo.paper.event.entity.EntityJumpEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityKnockbackByEntityEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityKnockbackEvent"),
        "com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent", ["io.papermc.paper.event.entity.EntityPushedByEntityAttackEvent", "io.papermc.paper.event.entity.EntityKnockbackEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityPathfindEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.EntityPathfindEvent"),
        "com.destroystokyo.paper.event.entity.EntityPathfindEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityRemoveFromWorldEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent"),
        "com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityTeleportEndGatewayEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.entity.EntityTeleportEvent"),
        "com.destroystokyo.paper.event.entity.EntityTeleportEndGatewayEvent", ["org.bukkit.event.entity.EntityTeleportEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityZapEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.EntityZapEvent"),
        "com.destroystokyo.paper.event.entity.EntityZapEvent", ["org.bukkit.event.entity.EntityTransformEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    ExperienceOrbMergeEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent"),
        "com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    PlayerNaturallySpawnCreaturesEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent"),
        "com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PreSpawnerSpawnEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent"),
        "com.destroystokyo.paper.event.entity.PreSpawnerSpawnEvent", ["com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent", "org.bukkit.event.Event"];
    SlimeChangeDirectionEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.SlimePathfindEvent"),
        "com.destroystokyo.paper.event.entity.SlimeChangeDirectionEvent", ["com.destroystokyo.paper.event.entity.SlimePathfindEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    SlimePathfindEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.SlimePathfindEvent"),
        "com.destroystokyo.paper.event.entity.SlimePathfindEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    SlimeSwimEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.SlimePathfindEvent"),
        "com.destroystokyo.paper.event.entity.SlimeSwimEvent", ["com.destroystokyo.paper.event.entity.SlimeWanderEvent", "com.destroystokyo.paper.event.entity.SlimePathfindEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    SlimeTargetLivingEntityEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.SlimePathfindEvent"),
        "com.destroystokyo.paper.event.entity.SlimeTargetLivingEntityEvent", ["com.destroystokyo.paper.event.entity.SlimePathfindEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    SlimeWanderEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.SlimePathfindEvent"),
        "com.destroystokyo.paper.event.entity.SlimeWanderEvent", ["com.destroystokyo.paper.event.entity.SlimePathfindEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    PrepareGrindstoneEvent: Concrete, Synchronous, None, Some("org.bukkit.event.inventory.PrepareInventoryResultEvent"),
        "com.destroystokyo.paper.event.inventory.PrepareGrindstoneEvent", ["com.destroystokyo.paper.event.inventory.PrepareResultEvent", "org.bukkit.event.inventory.PrepareInventoryResultEvent", "org.bukkit.event.inventory.InventoryEvent", "org.bukkit.event.Event"];
    PrepareResultEvent: Concrete, Synchronous, None, Some("org.bukkit.event.inventory.PrepareInventoryResultEvent"),
        "com.destroystokyo.paper.event.inventory.PrepareResultEvent", ["org.bukkit.event.inventory.PrepareInventoryResultEvent", "org.bukkit.event.inventory.InventoryEvent", "org.bukkit.event.Event"];
    IllegalPacketEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.player.IllegalPacketEvent"),
        "com.destroystokyo.paper.event.player.IllegalPacketEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerArmorChangeEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.player.PlayerArmorChangeEvent"),
        "com.destroystokyo.paper.event.player.PlayerArmorChangeEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerClientOptionsChangeEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.player.PlayerClientOptionsChangeEvent"),
        "com.destroystokyo.paper.event.player.PlayerClientOptionsChangeEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerConnectionCloseEvent: Concrete, Explicit, None, Some("com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent"),
        "com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent", ["org.bukkit.event.Event"];
    PlayerHandshakeEvent: Concrete, Asynchronous, Flag, Some("com.destroystokyo.paper.event.player.PlayerHandshakeEvent"),
        "com.destroystokyo.paper.event.player.PlayerHandshakeEvent", ["org.bukkit.event.Event"];
    PlayerJumpEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.player.PlayerJumpEvent"),
        "com.destroystokyo.paper.event.player.PlayerJumpEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerPostRespawnEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.player.PlayerPostRespawnEvent"),
        "com.destroystokyo.paper.event.player.PlayerPostRespawnEvent", ["io.papermc.paper.event.player.AbstractRespawnEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerReadyArrowEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.player.PlayerReadyArrowEvent"),
        "com.destroystokyo.paper.event.player.PlayerReadyArrowEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerTeleportEndGatewayEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.player.PlayerTeleportEvent"),
        "com.destroystokyo.paper.event.player.PlayerTeleportEndGatewayEvent", ["org.bukkit.event.player.PlayerTeleportEvent", "org.bukkit.event.player.PlayerMoveEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerUseUnknownEntityEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent"),
        "com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    FillProfileEvent: Concrete, OffPrimaryThread, None, Some("com.destroystokyo.paper.event.profile.FillProfileEvent"),
        "com.destroystokyo.paper.event.profile.FillProfileEvent", ["org.bukkit.event.Event"];
    LookupProfileEvent: Concrete, OffPrimaryThread, None, Some("com.destroystokyo.paper.event.profile.LookupProfileEvent"),
        "com.destroystokyo.paper.event.profile.LookupProfileEvent", ["org.bukkit.event.Event"];
    PreFillProfileEvent: Concrete, OffPrimaryThread, None, Some("com.destroystokyo.paper.event.profile.PreFillProfileEvent"),
        "com.destroystokyo.paper.event.profile.PreFillProfileEvent", ["org.bukkit.event.Event"];
    PreLookupProfileEvent: Concrete, OffPrimaryThread, None, Some("com.destroystokyo.paper.event.profile.PreLookupProfileEvent"),
        "com.destroystokyo.paper.event.profile.PreLookupProfileEvent", ["org.bukkit.event.Event"];
    ProfileWhitelistVerifyEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.profile.ProfileWhitelistVerifyEvent"),
        "com.destroystokyo.paper.event.profile.ProfileWhitelistVerifyEvent", ["org.bukkit.event.Event"];
    AsyncTabCompleteEvent: Concrete, Asynchronous, Flag, Some("com.destroystokyo.paper.event.server.AsyncTabCompleteEvent"),
        "com.destroystokyo.paper.event.server.AsyncTabCompleteEvent", ["org.bukkit.event.Event"];
    GS4QueryEvent: Concrete, Asynchronous, None, Some("com.destroystokyo.paper.event.server.GS4QueryEvent"),
        "com.destroystokyo.paper.event.server.GS4QueryEvent", ["org.bukkit.event.Event"];
    PaperServerListPingEvent: Concrete, Asynchronous, Flag, Some("org.bukkit.event.server.ServerListPingEvent"),
        "com.destroystokyo.paper.event.server.PaperServerListPingEvent", ["org.bukkit.event.server.ServerListPingEvent", "org.bukkit.event.server.ServerEvent", "org.bukkit.event.Event"];
    ServerExceptionEvent: Concrete, OffPrimaryThread, None, Some("com.destroystokyo.paper.event.server.ServerExceptionEvent"),
        "com.destroystokyo.paper.event.server.ServerExceptionEvent", ["org.bukkit.event.Event"];
    ServerTickEndEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.server.ServerTickEndEvent"),
        "com.destroystokyo.paper.event.server.ServerTickEndEvent", ["org.bukkit.event.Event"];
    ServerTickStartEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.server.ServerTickStartEvent"),
        "com.destroystokyo.paper.event.server.ServerTickStartEvent", ["org.bukkit.event.Event"];
    WhitelistToggleEvent: Concrete, Synchronous, None, Some("com.destroystokyo.paper.event.server.WhitelistToggleEvent"),
        "com.destroystokyo.paper.event.server.WhitelistToggleEvent", ["org.bukkit.event.Event"];
    BellRevealRaiderEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.block.BellRevealRaiderEvent"),
        "io.papermc.paper.event.block.BellRevealRaiderEvent", ["org.bukkit.event.block.BlockEvent", "org.bukkit.event.Event"];
    BlockBreakProgressUpdateEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.block.BlockBreakProgressUpdateEvent"),
        "io.papermc.paper.event.block.BlockBreakProgressUpdateEvent", ["org.bukkit.event.block.BlockEvent", "org.bukkit.event.Event"];
    BlockLockCheckEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.block.BlockLockCheckEvent"),
        "io.papermc.paper.event.block.BlockLockCheckEvent", ["org.bukkit.event.block.BlockEvent", "org.bukkit.event.Event"];
    PlayerConnectionValidateLoginEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent"),
        "io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent", ["org.bukkit.event.Event"];
    AsyncPlayerConnectionConfigureEvent: Concrete, Asynchronous, None, Some("io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent"),
        "io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent", ["org.bukkit.event.Event"];
    PlayerCodeOfConductSendEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.connection.configuration.PlayerCodeOfConductSendEvent"),
        "io.papermc.paper.event.connection.configuration.PlayerCodeOfConductSendEvent", ["org.bukkit.event.Event"];
    PlayerConnectionReconfigureEvent: Concrete, OffPrimaryThread, None, Some("io.papermc.paper.event.connection.configuration.PlayerConnectionReconfigureEvent"),
        "io.papermc.paper.event.connection.configuration.PlayerConnectionReconfigureEvent", ["org.bukkit.event.Event"];
    EntityAttemptSmashAttackEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent"),
        "io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityDamageItemEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityDamageItemEvent"),
        "io.papermc.paper.event.entity.EntityDamageItemEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityEquipmentChangedEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.entity.EntityEquipmentChangedEvent"),
        "io.papermc.paper.event.entity.EntityEquipmentChangedEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityKnockbackEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityKnockbackEvent"),
        "io.papermc.paper.event.entity.EntityKnockbackEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityLandEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityLandEvent"),
        "io.papermc.paper.event.entity.EntityLandEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityLoadCrossbowEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityLoadCrossbowEvent"),
        "io.papermc.paper.event.entity.EntityLoadCrossbowEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityLungeEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityLungeEvent"),
        "io.papermc.paper.event.entity.EntityLungeEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityMoveEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityMoveEvent"),
        "io.papermc.paper.event.entity.EntityMoveEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityPortalReadyEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityPortalReadyEvent"),
        "io.papermc.paper.event.entity.EntityPortalReadyEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    EntityPushedByEntityAttackEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityKnockbackEvent"),
        "io.papermc.paper.event.entity.EntityPushedByEntityAttackEvent", ["io.papermc.paper.event.entity.EntityKnockbackEvent", "org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    FishHookStateChangeEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.entity.FishHookStateChangeEvent"),
        "io.papermc.paper.event.entity.FishHookStateChangeEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    SulfurCubeSwallowItemEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.SulfurCubeSwallowItemEvent"),
        "io.papermc.paper.event.entity.SulfurCubeSwallowItemEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    TameableDeathMessageEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.TameableDeathMessageEvent"),
        "io.papermc.paper.event.entity.TameableDeathMessageEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    ItemCraftedEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.inventory.ItemCraftedEvent"),
        "io.papermc.paper.event.inventory.ItemCraftedEvent", ["org.bukkit.event.Event"];
    ClientTickEndEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.packet.ClientTickEndEvent"),
        "io.papermc.paper.event.packet.ClientTickEndEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerChunkLoadEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.packet.PlayerChunkLoadEvent"),
        "io.papermc.paper.event.packet.PlayerChunkLoadEvent", ["org.bukkit.event.world.ChunkEvent", "org.bukkit.event.world.WorldEvent", "org.bukkit.event.Event"];
    PlayerChunkUnloadEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.packet.PlayerChunkUnloadEvent"),
        "io.papermc.paper.event.packet.PlayerChunkUnloadEvent", ["org.bukkit.event.world.ChunkEvent", "org.bukkit.event.world.WorldEvent", "org.bukkit.event.Event"];
    AbstractChatEvent: Abstract, Explicit, Flag, None,
        "io.papermc.paper.event.player.AbstractChatEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    AbstractRespawnEvent: Abstract, Synchronous, None, None,
        "io.papermc.paper.event.player.AbstractRespawnEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    AsyncChatCommandDecorateEvent: Concrete, Asynchronous, Flag, Some("io.papermc.paper.event.player.AsyncChatCommandDecorateEvent"),
        "io.papermc.paper.event.player.AsyncChatCommandDecorateEvent", ["io.papermc.paper.event.player.AsyncChatDecorateEvent", "org.bukkit.event.server.ServerEvent", "org.bukkit.event.Event"];
    AsyncPlayerSpawnLocationEvent: Concrete, Asynchronous, None, Some("io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent"),
        "io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent", ["org.bukkit.event.Event"];
    CartographyItemEvent: Concrete, Synchronous, Result, Some("org.bukkit.event.inventory.InventoryClickEvent"),
        "io.papermc.paper.event.player.CartographyItemEvent", ["org.bukkit.event.inventory.InventoryClickEvent", "org.bukkit.event.inventory.InventoryInteractEvent", "org.bukkit.event.inventory.InventoryEvent", "org.bukkit.event.Event"];
    ChatEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.ChatEvent"),
        "io.papermc.paper.event.player.ChatEvent", ["io.papermc.paper.event.player.AbstractChatEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerAdvancementCriterionRevokeEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerAdvancementCriterionRevokeEvent"),
        "io.papermc.paper.event.player.PlayerAdvancementCriterionRevokeEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerAdvancementRevokeEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerAdvancementRevokeEvent"),
        "io.papermc.paper.event.player.PlayerAdvancementRevokeEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerArmSwingEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.player.PlayerAnimationEvent"),
        "io.papermc.paper.event.player.PlayerArmSwingEvent", ["org.bukkit.event.player.PlayerAnimationEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerCustomClickEvent: Abstract, Synchronous, None, Some("io.papermc.paper.event.player.PlayerCustomClickEvent"),
        "io.papermc.paper.event.player.PlayerCustomClickEvent", ["org.bukkit.event.Event"];
    PlayerFailMoveEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerFailMoveEvent"),
        "io.papermc.paper.event.player.PlayerFailMoveEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerItemGroupCooldownEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerItemGroupCooldownEvent"),
        "io.papermc.paper.event.player.PlayerItemGroupCooldownEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerLoomPatternSelectEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerLoomPatternSelectEvent"),
        "io.papermc.paper.event.player.PlayerLoomPatternSelectEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerOpenSignEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerOpenSignEvent"),
        "io.papermc.paper.event.player.PlayerOpenSignEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerPurchaseEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerPurchaseEvent"),
        "io.papermc.paper.event.player.PlayerPurchaseEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerServerFullCheckEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerServerFullCheckEvent"),
        "io.papermc.paper.event.player.PlayerServerFullCheckEvent", ["org.bukkit.event.Event"];
    PlayerSignCommandPreprocessEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.player.PlayerCommandPreprocessEvent"),
        "io.papermc.paper.event.player.PlayerSignCommandPreprocessEvent", ["org.bukkit.event.player.PlayerCommandPreprocessEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerStonecutterRecipeSelectEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent"),
        "io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerToggleEntityAgeLockEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerToggleEntityAgeLockEvent"),
        "io.papermc.paper.event.player.PlayerToggleEntityAgeLockEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerTrackEntityEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerTrackEntityEvent"),
        "io.papermc.paper.event.player.PlayerTrackEntityEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerUntrackEntityEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerUntrackEntityEvent"),
        "io.papermc.paper.event.player.PlayerUntrackEntityEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    AsyncServerDataFixerRemoveBlockEntityEvent: Concrete, OffPrimaryThread, None, Some("io.papermc.paper.event.server.AsyncServerDataFixerRemoveBlockEntityEvent"),
        "io.papermc.paper.event.server.AsyncServerDataFixerRemoveBlockEntityEvent", ["org.bukkit.event.Event"];
    ServerResourcesReloadedEvent: Concrete, OffPrimaryThread, None, Some("io.papermc.paper.event.server.ServerResourcesReloadedEvent"),
        "io.papermc.paper.event.server.ServerResourcesReloadedEvent", ["org.bukkit.event.server.ServerEvent", "org.bukkit.event.Event"];
    WhitelistStateUpdateEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.server.WhitelistStateUpdateEvent"),
        "io.papermc.paper.event.server.WhitelistStateUpdateEvent", ["org.bukkit.event.Event"];
    WorldGameRuleChangeEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.world.WorldGameRuleChangeEvent"),
        "io.papermc.paper.event.world.WorldGameRuleChangeEvent", ["org.bukkit.event.world.WorldEvent", "org.bukkit.event.Event"];
    AsyncChatEvent: Concrete, Explicit, Flag, Some("io.papermc.paper.event.player.AsyncChatEvent"),
        "io.papermc.paper.event.player.AsyncChatEvent", ["io.papermc.paper.event.player.AbstractChatEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    AsyncChatDecorateEvent: Concrete, Asynchronous, Flag, Some("io.papermc.paper.event.player.AsyncChatDecorateEvent"),
        "io.papermc.paper.event.player.AsyncChatDecorateEvent", ["org.bukkit.event.server.ServerEvent", "org.bukkit.event.Event"];
    PlayerInventorySlotChangeEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerInventorySlotChangeEvent"),
        "io.papermc.paper.event.player.PlayerInventorySlotChangeEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerDeepSleepEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerDeepSleepEvent"),
        "io.papermc.paper.event.player.PlayerDeepSleepEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerStopUsingItemEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerStopUsingItemEvent"),
        "io.papermc.paper.event.player.PlayerStopUsingItemEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerPickItemEvent: Abstract, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerPickItemEvent"),
        "io.papermc.paper.event.player.PlayerPickItemEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerNameEntityEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerNameEntityEvent"),
        "io.papermc.paper.event.player.PlayerNameEntityEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    EntityInsideBlockEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.entity.EntityInsideBlockEvent"),
        "io.papermc.paper.event.entity.EntityInsideBlockEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    PreCreatureSpawnEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent"),
        "com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent", ["org.bukkit.event.Event"];
    PhantomPreSpawnEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent"),
        "com.destroystokyo.paper.event.entity.PhantomPreSpawnEvent", ["com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent", "org.bukkit.event.Event"];
    BlockPreDispenseEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.block.BlockPreDispenseEvent"),
        "io.papermc.paper.event.block.BlockPreDispenseEvent", ["org.bukkit.event.block.BlockEvent", "org.bukkit.event.Event"];
    BeaconActivatedEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.block.BeaconActivatedEvent"),
        "io.papermc.paper.event.block.BeaconActivatedEvent", ["org.bukkit.event.block.BlockEvent", "org.bukkit.event.Event"];
    PlayerPickupExperienceEvent: Concrete, Synchronous, Flag, Some("com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent"),
        "com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerPickBlockEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerPickItemEvent"),
        "io.papermc.paper.event.player.PlayerPickBlockEvent", ["io.papermc.paper.event.player.PlayerPickItemEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerPickEntityEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerPickItemEvent"),
        "io.papermc.paper.event.player.PlayerPickEntityEvent", ["io.papermc.paper.event.player.PlayerPickItemEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerItemCooldownEvent: Concrete, Synchronous, Flag, Some("io.papermc.paper.event.player.PlayerItemGroupCooldownEvent"),
        "io.papermc.paper.event.player.PlayerItemCooldownEvent", ["io.papermc.paper.event.player.PlayerItemGroupCooldownEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    EntityTeleportEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.entity.EntityTeleportEvent"),
        "org.bukkit.event.entity.EntityTeleportEvent", ["org.bukkit.event.entity.EntityEvent", "org.bukkit.event.Event"];
    PlayerTeleportEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.player.PlayerTeleportEvent"),
        "org.bukkit.event.player.PlayerTeleportEvent", ["org.bukkit.event.player.PlayerMoveEvent", "org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerAnimationEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.player.PlayerAnimationEvent"),
        "org.bukkit.event.player.PlayerAnimationEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    PlayerCommandPreprocessEvent: Concrete, Synchronous, Flag, Some("org.bukkit.event.player.PlayerCommandPreprocessEvent"),
        "org.bukkit.event.player.PlayerCommandPreprocessEvent", ["org.bukkit.event.player.PlayerEvent", "org.bukkit.event.Event"];
    InventoryClickEvent: Concrete, Synchronous, Result, Some("org.bukkit.event.inventory.InventoryClickEvent"),
        "org.bukkit.event.inventory.InventoryClickEvent", ["org.bukkit.event.inventory.InventoryInteractEvent", "org.bukkit.event.inventory.InventoryEvent", "org.bukkit.event.Event"];
    PrepareInventoryResultEvent: Concrete, Synchronous, None, Some("org.bukkit.event.inventory.PrepareInventoryResultEvent"),
        "org.bukkit.event.inventory.PrepareInventoryResultEvent", ["org.bukkit.event.inventory.InventoryEvent", "org.bukkit.event.Event"];
    ServerListPingEvent: Concrete, Asynchronous, None, Some("org.bukkit.event.server.ServerListPingEvent"),
        "org.bukkit.event.server.ServerListPingEvent", ["org.bukkit.event.server.ServerEvent", "org.bukkit.event.Event"];
    PaperPlayerCustomClickEvent: Concrete, Synchronous, None, Some("io.papermc.paper.event.player.PlayerCustomClickEvent"),
        "io.papermc.paper.event.player.PaperPlayerCustomClickEvent", ["io.papermc.paper.event.player.PlayerCustomClickEvent", "org.bukkit.event.Event"];
}

pub static SOURCES: &[SourceDescriptor] = &[
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/block/TNTPrimeEvent.java",
        Event(EventKind::TNTPrimeEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/brigadier/AsyncPlayerSendCommandsEvent.java",
        Event(EventKind::AsyncPlayerSendCommandsEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/brigadier/AsyncPlayerSendSuggestionsEvent.java",
        Event(EventKind::AsyncPlayerSendSuggestionsEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/brigadier/CommandRegisteredEvent.java",
        Event(EventKind::CommandRegisteredEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/brigadier/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EnderDragonFireballHitEvent.java",
        Event(EventKind::EnderDragonFireballHitEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EnderDragonFlameEvent.java",
        Event(EventKind::EnderDragonFlameEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EnderDragonShootFireballEvent.java",
        Event(EventKind::EnderDragonShootFireballEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityAddToWorldEvent.java",
        Event(EventKind::EntityAddToWorldEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityJumpEvent.java",
        Event(EventKind::EntityJumpEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityKnockbackByEntityEvent.java",
        Event(EventKind::EntityKnockbackByEntityEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityPathfindEvent.java",
        Event(EventKind::EntityPathfindEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityRemoveFromWorldEvent.java",
        Event(EventKind::EntityRemoveFromWorldEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityTeleportEndGatewayEvent.java",
        Event(EventKind::EntityTeleportEndGatewayEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/EntityZapEvent.java",
        Event(EventKind::EntityZapEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/ExperienceOrbMergeEvent.java",
        Event(EventKind::ExperienceOrbMergeEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/PlayerNaturallySpawnCreaturesEvent.java",
        Event(EventKind::PlayerNaturallySpawnCreaturesEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/PreSpawnerSpawnEvent.java",
        Event(EventKind::PreSpawnerSpawnEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/SlimeChangeDirectionEvent.java",
        Event(EventKind::SlimeChangeDirectionEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/SlimePathfindEvent.java",
        Event(EventKind::SlimePathfindEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/SlimeSwimEvent.java",
        Event(EventKind::SlimeSwimEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/SlimeTargetLivingEntityEvent.java",
        Event(EventKind::SlimeTargetLivingEntityEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/entity/SlimeWanderEvent.java",
        Event(EventKind::SlimeWanderEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/inventory/PrepareGrindstoneEvent.java",
        Event(EventKind::PrepareGrindstoneEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/inventory/PrepareResultEvent.java",
        Event(EventKind::PrepareResultEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/inventory/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/IllegalPacketEvent.java",
        Event(EventKind::IllegalPacketEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerArmorChangeEvent.java",
        Event(EventKind::PlayerArmorChangeEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerClientOptionsChangeEvent.java",
        Event(EventKind::PlayerClientOptionsChangeEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerConnectionCloseEvent.java",
        Event(EventKind::PlayerConnectionCloseEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerHandshakeEvent.java",
        Event(EventKind::PlayerHandshakeEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerJumpEvent.java",
        Event(EventKind::PlayerJumpEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerPostRespawnEvent.java",
        Event(EventKind::PlayerPostRespawnEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerReadyArrowEvent.java",
        Event(EventKind::PlayerReadyArrowEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerTeleportEndGatewayEvent.java",
        Event(EventKind::PlayerTeleportEndGatewayEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/player/PlayerUseUnknownEntityEvent.java",
        Event(EventKind::PlayerUseUnknownEntityEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/profile/FillProfileEvent.java",
        Event(EventKind::FillProfileEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/profile/LookupProfileEvent.java",
        Event(EventKind::LookupProfileEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/profile/PreFillProfileEvent.java",
        Event(EventKind::PreFillProfileEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/profile/PreLookupProfileEvent.java",
        Event(EventKind::PreLookupProfileEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/profile/ProfileWhitelistVerifyEvent.java",
        Event(EventKind::ProfileWhitelistVerifyEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/AsyncTabCompleteEvent.java",
        Event(EventKind::AsyncTabCompleteEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/GS4QueryEvent.java",
        Event(EventKind::GS4QueryEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/PaperServerListPingEvent.java",
        Event(EventKind::PaperServerListPingEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/ServerExceptionEvent.java",
        Event(EventKind::ServerExceptionEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/ServerTickEndEvent.java",
        Event(EventKind::ServerTickEndEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/ServerTickStartEvent.java",
        Event(EventKind::ServerTickStartEvent)
    ),
    source!(
        "paper-api/src/main/java/com/destroystokyo/paper/event/server/WhitelistToggleEvent.java",
        Event(EventKind::WhitelistToggleEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/block/BellRevealRaiderEvent.java",
        Event(EventKind::BellRevealRaiderEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/block/BlockBreakProgressUpdateEvent.java",
        Event(EventKind::BlockBreakProgressUpdateEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/block/BlockLockCheckEvent.java",
        Event(EventKind::BlockLockCheckEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/connection/PlayerConnectionValidateLoginEvent.java",
        Event(EventKind::PlayerConnectionValidateLoginEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/connection/configuration/AsyncPlayerConnectionConfigureEvent.java",
        Event(EventKind::AsyncPlayerConnectionConfigureEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/connection/configuration/PlayerCodeOfConductSendEvent.java",
        Event(EventKind::PlayerCodeOfConductSendEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/connection/configuration/PlayerConnectionReconfigureEvent.java",
        Event(EventKind::PlayerConnectionReconfigureEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/connection/configuration/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/connection/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityAttemptSmashAttackEvent.java",
        Event(EventKind::EntityAttemptSmashAttackEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityDamageItemEvent.java",
        Event(EventKind::EntityDamageItemEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityEquipmentChangedEvent.java",
        Event(EventKind::EntityEquipmentChangedEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityKnockbackEvent.java",
        Event(EventKind::EntityKnockbackEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityLandEvent.java",
        Event(EventKind::EntityLandEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityLoadCrossbowEvent.java",
        Event(EventKind::EntityLoadCrossbowEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityLungeEvent.java",
        Event(EventKind::EntityLungeEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityMoveEvent.java",
        Event(EventKind::EntityMoveEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityPortalReadyEvent.java",
        Event(EventKind::EntityPortalReadyEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/EntityPushedByEntityAttackEvent.java",
        Event(EventKind::EntityPushedByEntityAttackEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/FishHookStateChangeEvent.java",
        Event(EventKind::FishHookStateChangeEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/SulfurCubeSwallowItemEvent.java",
        Event(EventKind::SulfurCubeSwallowItemEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/entity/TameableDeathMessageEvent.java",
        Event(EventKind::TameableDeathMessageEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/executor/EventExecutorFactory.java",
        Executor
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/executor/MethodHandleEventExecutorTemplate.java",
        Executor
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/executor/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/inventory/ItemCraftedEvent.java",
        Event(EventKind::ItemCraftedEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/inventory/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/packet/ClientTickEndEvent.java",
        Event(EventKind::ClientTickEndEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/packet/PlayerChunkLoadEvent.java",
        Event(EventKind::PlayerChunkLoadEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/packet/PlayerChunkUnloadEvent.java",
        Event(EventKind::PlayerChunkUnloadEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/AbstractChatEvent.java",
        Event(EventKind::AbstractChatEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/AbstractRespawnEvent.java",
        Event(EventKind::AbstractRespawnEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/AsyncChatCommandDecorateEvent.java",
        Event(EventKind::AsyncChatCommandDecorateEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/AsyncPlayerSpawnLocationEvent.java",
        Event(EventKind::AsyncPlayerSpawnLocationEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/CartographyItemEvent.java",
        Event(EventKind::CartographyItemEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/ChatEvent.java",
        Event(EventKind::ChatEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerAdvancementCriterionRevokeEvent.java",
        Event(EventKind::PlayerAdvancementCriterionRevokeEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerAdvancementRevokeEvent.java",
        Event(EventKind::PlayerAdvancementRevokeEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerArmSwingEvent.java",
        Event(EventKind::PlayerArmSwingEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerCustomClickEvent.java",
        Event(EventKind::PlayerCustomClickEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerFailMoveEvent.java",
        Event(EventKind::PlayerFailMoveEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerItemGroupCooldownEvent.java",
        Event(EventKind::PlayerItemGroupCooldownEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerLoomPatternSelectEvent.java",
        Event(EventKind::PlayerLoomPatternSelectEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerOpenSignEvent.java",
        Event(EventKind::PlayerOpenSignEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerPurchaseEvent.java",
        Event(EventKind::PlayerPurchaseEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerServerFullCheckEvent.java",
        Event(EventKind::PlayerServerFullCheckEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerSignCommandPreprocessEvent.java",
        Event(EventKind::PlayerSignCommandPreprocessEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerStonecutterRecipeSelectEvent.java",
        Event(EventKind::PlayerStonecutterRecipeSelectEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerToggleEntityAgeLockEvent.java",
        Event(EventKind::PlayerToggleEntityAgeLockEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerTrackEntityEvent.java",
        Event(EventKind::PlayerTrackEntityEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/player/PlayerUntrackEntityEvent.java",
        Event(EventKind::PlayerUntrackEntityEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/server/AsyncServerDataFixerRemoveBlockEntityEvent.java",
        Event(EventKind::AsyncServerDataFixerRemoveBlockEntityEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/server/ServerResourcesReloadedEvent.java",
        Event(EventKind::ServerResourcesReloadedEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/server/WhitelistStateUpdateEvent.java",
        Event(EventKind::WhitelistStateUpdateEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/server/package-info.java",
        Package
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/world/WorldGameRuleChangeEvent.java",
        Event(EventKind::WorldGameRuleChangeEvent)
    ),
    source!(
        "paper-api/src/main/java/io/papermc/paper/event/world/package-info.java",
        Package
    ),
];
