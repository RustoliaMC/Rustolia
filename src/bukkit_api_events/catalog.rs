//! Source identities and handler-list ownership at the pinned revisions.

pub const CANVAS_REVISION: &str = "0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f";
pub const PAPER_REVISION: &str = "1f0289c0fb4ee09305f07053638e58b2a015975c";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cancellation {
    None,
    Flag,
    Result,
    Interaction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Asynchronous {
    Synchronous,
    Asynchronous,
    Explicit,
    ExplicitSyncDefault,
    ServerThreadDefault,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventDescriptor {
    pub kind: EventKind,
    pub name: &'static str,
    pub java_path: &'static str,
    pub parent: Option<EventKind>,
    pub handler_owner: Option<EventKind>,
    pub cancellation: Cancellation,
    pub asynchronous: Asynchronous,
    pub abstract_event: bool,
}

macro_rules! catalog {
    ($($kind:ident, $name:literal, $file:literal, $parent:expr, $owner:expr,
       $cancel:ident, $async:ident, $abstract:literal;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(usize)]
        pub enum EventKind { $($kind,)* }

        pub const EVENT_DESCRIPTORS: &[EventDescriptor] = &[
            $(EventDescriptor {
                kind: EventKind::$kind,
                name: $name,
                java_path: $file,
                parent: $parent,
                handler_owner: $owner,
                cancellation: Cancellation::$cancel,
                asynchronous: Asynchronous::$async,
                abstract_event: $abstract,
            },)*
        ];

        impl EventKind {
            pub const fn descriptor(self) -> &'static EventDescriptor {
                &EVENT_DESCRIPTORS[self as usize]
            }
        }
    };
}

catalog! {
    LegacyPrepareGrindstoneEvent, "PrepareGrindstoneEvent", "paper-api/src/main/java/com/destroystokyo/paper/event/inventory/PrepareGrindstoneEvent.java", Some(EventKind::PrepareResultEvent), Some(EventKind::PrepareInventoryResultEvent), None, Synchronous, false;
    PrepareResultEvent, "PrepareResultEvent", "paper-api/src/main/java/com/destroystokyo/paper/event/inventory/PrepareResultEvent.java", Some(EventKind::PrepareInventoryResultEvent), Some(EventKind::PrepareInventoryResultEvent), None, Synchronous, false;
    EntityDyeEvent, "EntityDyeEvent", "paper-api/src/main/java/io/papermc/paper/event/entity/EntityDyeEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityDyeEvent), Flag, Synchronous, false;
    AbstractRespawnEvent, "AbstractRespawnEvent", "paper-api/src/main/java/io/papermc/paper/event/player/AbstractRespawnEvent.java", Some(EventKind::PlayerEvent), None, None, Synchronous, true;
    Event, "Event", "paper-api/src/main/java/org/bukkit/event/Event.java", None, None, None, ExplicitSyncDefault, true;
    BellResonateEvent, "BellResonateEvent", "paper-api/src/main/java/org/bukkit/event/block/BellResonateEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BellResonateEvent), None, Synchronous, false;
    BellRingEvent, "BellRingEvent", "paper-api/src/main/java/org/bukkit/event/block/BellRingEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BellRingEvent), Flag, Synchronous, false;
    BlockBreakEvent, "BlockBreakEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockBreakEvent.java", Some(EventKind::BlockExpEvent), Some(EventKind::BlockExpEvent), Flag, Synchronous, false;
    BlockCookEvent, "BlockCookEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockCookEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockCookEvent), Flag, Synchronous, false;
    BlockDamageAbortEvent, "BlockDamageAbortEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockDamageAbortEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockDamageAbortEvent), None, Synchronous, false;
    BlockDamageEvent, "BlockDamageEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockDamageEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockDamageEvent), Flag, Synchronous, false;
    BlockEvent, "BlockEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockEvent.java", Some(EventKind::Event), None, None, Synchronous, true;
    BlockExpEvent, "BlockExpEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockExpEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockExpEvent), None, Synchronous, false;
    BlockFormEvent, "BlockFormEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockFormEvent.java", Some(EventKind::BlockGrowEvent), Some(EventKind::BlockFormEvent), Flag, Synchronous, false;
    BlockFromToEvent, "BlockFromToEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockFromToEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockFromToEvent), Flag, Synchronous, false;
    BlockGrowEvent, "BlockGrowEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockGrowEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockGrowEvent), Flag, Synchronous, false;
    BlockIgniteEvent, "BlockIgniteEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockIgniteEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockIgniteEvent), Flag, Synchronous, false;
    BlockPhysicsEvent, "BlockPhysicsEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockPhysicsEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockPhysicsEvent), Flag, Synchronous, false;
    BlockPlaceEvent, "BlockPlaceEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockPlaceEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockPlaceEvent), Flag, Synchronous, false;
    BlockRedstoneEvent, "BlockRedstoneEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockRedstoneEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockRedstoneEvent), None, Synchronous, false;
    BlockShearEntityEvent, "BlockShearEntityEvent", "paper-api/src/main/java/org/bukkit/event/block/BlockShearEntityEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BlockShearEntityEvent), Flag, Synchronous, false;
    BrewingStartEvent, "BrewingStartEvent", "paper-api/src/main/java/org/bukkit/event/block/BrewingStartEvent.java", Some(EventKind::InventoryBlockStartEvent), Some(EventKind::InventoryBlockStartEvent), None, Synchronous, false;
    FluidLevelChangeEvent, "FluidLevelChangeEvent", "paper-api/src/main/java/org/bukkit/event/block/FluidLevelChangeEvent.java", Some(EventKind::BlockEvent), Some(EventKind::FluidLevelChangeEvent), Flag, Synchronous, false;
    InventoryBlockStartEvent, "InventoryBlockStartEvent", "paper-api/src/main/java/org/bukkit/event/block/InventoryBlockStartEvent.java", Some(EventKind::BlockEvent), Some(EventKind::InventoryBlockStartEvent), None, Synchronous, false;
    MoistureChangeEvent, "MoistureChangeEvent", "paper-api/src/main/java/org/bukkit/event/block/MoistureChangeEvent.java", Some(EventKind::BlockEvent), Some(EventKind::MoistureChangeEvent), Flag, Synchronous, false;
    SignChangeEvent, "SignChangeEvent", "paper-api/src/main/java/org/bukkit/event/block/SignChangeEvent.java", Some(EventKind::BlockEvent), Some(EventKind::SignChangeEvent), Flag, Synchronous, false;
    SpongeAbsorbEvent, "SpongeAbsorbEvent", "paper-api/src/main/java/org/bukkit/event/block/SpongeAbsorbEvent.java", Some(EventKind::BlockEvent), Some(EventKind::SpongeAbsorbEvent), Flag, Synchronous, false;
    TNTPrimeEvent, "TNTPrimeEvent", "paper-api/src/main/java/org/bukkit/event/block/TNTPrimeEvent.java", Some(EventKind::BlockEvent), Some(EventKind::TNTPrimeEvent), Flag, Synchronous, false;
    UnknownCommandEvent, "UnknownCommandEvent", "paper-api/src/main/java/org/bukkit/event/command/UnknownCommandEvent.java", Some(EventKind::Event), Some(EventKind::UnknownCommandEvent), None, Synchronous, false;
    EnchantItemEvent, "EnchantItemEvent", "paper-api/src/main/java/org/bukkit/event/enchantment/EnchantItemEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::EnchantItemEvent), Flag, Synchronous, false;
    PrepareItemEnchantEvent, "PrepareItemEnchantEvent", "paper-api/src/main/java/org/bukkit/event/enchantment/PrepareItemEnchantEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::PrepareItemEnchantEvent), Flag, Synchronous, false;
    CreatureSpawnEvent, "CreatureSpawnEvent", "paper-api/src/main/java/org/bukkit/event/entity/CreatureSpawnEvent.java", Some(EventKind::EntitySpawnEvent), Some(EventKind::EntitySpawnEvent), Flag, Synchronous, false;
    EnderDragonChangePhaseEvent, "EnderDragonChangePhaseEvent", "paper-api/src/main/java/org/bukkit/event/entity/EnderDragonChangePhaseEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EnderDragonChangePhaseEvent), Flag, Synchronous, false;
    EntityAirChangeEvent, "EntityAirChangeEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityAirChangeEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityAirChangeEvent), Flag, Synchronous, false;
    EntityCreatePortalEvent, "EntityCreatePortalEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityCreatePortalEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityCreatePortalEvent), Flag, Synchronous, false;
    EntityDamageByBlockEvent, "EntityDamageByBlockEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityDamageByBlockEvent.java", Some(EventKind::EntityDamageEvent), Some(EventKind::EntityDamageEvent), Flag, Synchronous, false;
    EntityDamageEvent, "EntityDamageEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityDamageEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityDamageEvent), Flag, Synchronous, false;
    EntityDeathEvent, "EntityDeathEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityDeathEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityDeathEvent), Flag, Synchronous, false;
    EntityEvent, "EntityEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityEvent.java", Some(EventKind::Event), None, None, Synchronous, true;
    EntityKnockbackByEntityEvent, "EntityKnockbackByEntityEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityKnockbackByEntityEvent.java", Some(EventKind::EntityKnockbackEvent), Some(EventKind::EntityKnockbackEvent), Flag, Synchronous, false;
    EntityKnockbackEvent, "EntityKnockbackEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityKnockbackEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityKnockbackEvent), Flag, Synchronous, false;
    EntityPortalEvent, "EntityPortalEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityPortalEvent.java", Some(EventKind::EntityTeleportEvent), Some(EventKind::EntityPortalEvent), Flag, Synchronous, false;
    EntityPortalExitEvent, "EntityPortalExitEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityPortalExitEvent.java", Some(EventKind::EntityTeleportEvent), Some(EventKind::EntityPortalExitEvent), Flag, Synchronous, false;
    EntityPoseChangeEvent, "EntityPoseChangeEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityPoseChangeEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityPoseChangeEvent), None, Synchronous, false;
    EntityRegainHealthEvent, "EntityRegainHealthEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityRegainHealthEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityRegainHealthEvent), Flag, Synchronous, false;
    EntityRemoveEvent, "EntityRemoveEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityRemoveEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityRemoveEvent), None, Synchronous, false;
    EntitySpawnEvent, "EntitySpawnEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntitySpawnEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntitySpawnEvent), Flag, Synchronous, false;
    EntityTargetEvent, "EntityTargetEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityTargetEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityTargetEvent), Flag, Synchronous, false;
    EntityTeleportEvent, "EntityTeleportEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityTeleportEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityTeleportEvent), Flag, Synchronous, false;
    EntityToggleSwimEvent, "EntityToggleSwimEvent", "paper-api/src/main/java/org/bukkit/event/entity/EntityToggleSwimEvent.java", Some(EventKind::EntityEvent), Some(EventKind::EntityToggleSwimEvent), Flag, Synchronous, false;
    FoodLevelChangeEvent, "FoodLevelChangeEvent", "paper-api/src/main/java/org/bukkit/event/entity/FoodLevelChangeEvent.java", Some(EventKind::EntityEvent), Some(EventKind::FoodLevelChangeEvent), Flag, Synchronous, false;
    ItemDespawnEvent, "ItemDespawnEvent", "paper-api/src/main/java/org/bukkit/event/entity/ItemDespawnEvent.java", Some(EventKind::EntityEvent), Some(EventKind::ItemDespawnEvent), Flag, Synchronous, false;
    ItemMergeEvent, "ItemMergeEvent", "paper-api/src/main/java/org/bukkit/event/entity/ItemMergeEvent.java", Some(EventKind::EntityEvent), Some(EventKind::ItemMergeEvent), Flag, Synchronous, false;
    ItemSpawnEvent, "ItemSpawnEvent", "paper-api/src/main/java/org/bukkit/event/entity/ItemSpawnEvent.java", Some(EventKind::EntitySpawnEvent), Some(EventKind::EntitySpawnEvent), Flag, Synchronous, false;
    ProjectileHitEvent, "ProjectileHitEvent", "paper-api/src/main/java/org/bukkit/event/entity/ProjectileHitEvent.java", Some(EventKind::EntityEvent), Some(EventKind::ProjectileHitEvent), Flag, Synchronous, false;
    SheepDyeWoolEvent, "SheepDyeWoolEvent", "paper-api/src/main/java/org/bukkit/event/entity/SheepDyeWoolEvent.java", Some(EventKind::EntityDyeEvent), Some(EventKind::EntityDyeEvent), Flag, Synchronous, false;
    SheepRegrowWoolEvent, "SheepRegrowWoolEvent", "paper-api/src/main/java/org/bukkit/event/entity/SheepRegrowWoolEvent.java", Some(EventKind::EntityEvent), Some(EventKind::SheepRegrowWoolEvent), Flag, Synchronous, false;
    SpawnerSpawnEvent, "SpawnerSpawnEvent", "paper-api/src/main/java/org/bukkit/event/entity/SpawnerSpawnEvent.java", Some(EventKind::EntitySpawnEvent), Some(EventKind::EntitySpawnEvent), Flag, Synchronous, false;
    StriderTemperatureChangeEvent, "StriderTemperatureChangeEvent", "paper-api/src/main/java/org/bukkit/event/entity/StriderTemperatureChangeEvent.java", Some(EventKind::EntityEvent), Some(EventKind::StriderTemperatureChangeEvent), Flag, Synchronous, false;
    HangingEvent, "HangingEvent", "paper-api/src/main/java/org/bukkit/event/hanging/HangingEvent.java", Some(EventKind::Event), None, None, Synchronous, true;
    BrewEvent, "BrewEvent", "paper-api/src/main/java/org/bukkit/event/inventory/BrewEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BrewEvent), Flag, Synchronous, false;
    BrewingStandFuelEvent, "BrewingStandFuelEvent", "paper-api/src/main/java/org/bukkit/event/inventory/BrewingStandFuelEvent.java", Some(EventKind::BlockEvent), Some(EventKind::BrewingStandFuelEvent), Flag, Synchronous, false;
    CraftItemEvent, "CraftItemEvent", "paper-api/src/main/java/org/bukkit/event/inventory/CraftItemEvent.java", Some(EventKind::InventoryClickEvent), Some(EventKind::InventoryClickEvent), Result, Synchronous, false;
    FurnaceBurnEvent, "FurnaceBurnEvent", "paper-api/src/main/java/org/bukkit/event/inventory/FurnaceBurnEvent.java", Some(EventKind::BlockEvent), Some(EventKind::FurnaceBurnEvent), Flag, Synchronous, false;
    FurnaceExtractEvent, "FurnaceExtractEvent", "paper-api/src/main/java/org/bukkit/event/inventory/FurnaceExtractEvent.java", Some(EventKind::BlockExpEvent), Some(EventKind::BlockExpEvent), None, Synchronous, false;
    FurnaceSmeltEvent, "FurnaceSmeltEvent", "paper-api/src/main/java/org/bukkit/event/inventory/FurnaceSmeltEvent.java", Some(EventKind::BlockCookEvent), Some(EventKind::BlockCookEvent), Flag, Synchronous, false;
    FurnaceStartSmeltEvent, "FurnaceStartSmeltEvent", "paper-api/src/main/java/org/bukkit/event/inventory/FurnaceStartSmeltEvent.java", Some(EventKind::InventoryBlockStartEvent), Some(EventKind::InventoryBlockStartEvent), None, Synchronous, false;
    InventoryClickEvent, "InventoryClickEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryClickEvent.java", Some(EventKind::InventoryInteractEvent), Some(EventKind::InventoryClickEvent), Result, Synchronous, false;
    InventoryCloseEvent, "InventoryCloseEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryCloseEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::InventoryCloseEvent), None, Synchronous, false;
    InventoryCreativeEvent, "InventoryCreativeEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryCreativeEvent.java", Some(EventKind::InventoryClickEvent), Some(EventKind::InventoryClickEvent), Result, Synchronous, false;
    InventoryDragEvent, "InventoryDragEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryDragEvent.java", Some(EventKind::InventoryInteractEvent), Some(EventKind::InventoryDragEvent), Result, Synchronous, false;
    InventoryEvent, "InventoryEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryEvent.java", Some(EventKind::Event), Some(EventKind::InventoryEvent), None, Synchronous, false;
    InventoryInteractEvent, "InventoryInteractEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryInteractEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::InventoryEvent), Result, Synchronous, true;
    InventoryMoveItemEvent, "InventoryMoveItemEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryMoveItemEvent.java", Some(EventKind::Event), Some(EventKind::InventoryMoveItemEvent), Flag, Synchronous, false;
    InventoryOpenEvent, "InventoryOpenEvent", "paper-api/src/main/java/org/bukkit/event/inventory/InventoryOpenEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::InventoryOpenEvent), Flag, Synchronous, false;
    PrepareAnvilEvent, "PrepareAnvilEvent", "paper-api/src/main/java/org/bukkit/event/inventory/PrepareAnvilEvent.java", Some(EventKind::PrepareResultEvent), Some(EventKind::PrepareInventoryResultEvent), None, Synchronous, false;
    PrepareGrindstoneEvent, "PrepareGrindstoneEvent", "paper-api/src/main/java/org/bukkit/event/inventory/PrepareGrindstoneEvent.java", Some(EventKind::LegacyPrepareGrindstoneEvent), Some(EventKind::PrepareInventoryResultEvent), None, Synchronous, false;
    PrepareInventoryResultEvent, "PrepareInventoryResultEvent", "paper-api/src/main/java/org/bukkit/event/inventory/PrepareInventoryResultEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::PrepareInventoryResultEvent), None, Synchronous, false;
    PrepareItemCraftEvent, "PrepareItemCraftEvent", "paper-api/src/main/java/org/bukkit/event/inventory/PrepareItemCraftEvent.java", Some(EventKind::InventoryEvent), Some(EventKind::PrepareItemCraftEvent), None, Synchronous, false;
    PrepareSmithingEvent, "PrepareSmithingEvent", "paper-api/src/main/java/org/bukkit/event/inventory/PrepareSmithingEvent.java", Some(EventKind::PrepareResultEvent), Some(EventKind::PrepareInventoryResultEvent), None, Synchronous, false;
    SmithItemEvent, "SmithItemEvent", "paper-api/src/main/java/org/bukkit/event/inventory/SmithItemEvent.java", Some(EventKind::InventoryClickEvent), Some(EventKind::InventoryClickEvent), Result, Synchronous, false;
    AsyncPlayerChatEvent, "AsyncPlayerChatEvent", "paper-api/src/main/java/org/bukkit/event/player/AsyncPlayerChatEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::AsyncPlayerChatEvent), Flag, Explicit, false;
    AsyncPlayerChatPreviewEvent, "AsyncPlayerChatPreviewEvent", "paper-api/src/main/java/org/bukkit/event/player/AsyncPlayerChatPreviewEvent.java", Some(EventKind::AsyncPlayerChatEvent), Some(EventKind::AsyncPlayerChatPreviewEvent), Flag, Explicit, false;
    AsyncPlayerPreLoginEvent, "AsyncPlayerPreLoginEvent", "paper-api/src/main/java/org/bukkit/event/player/AsyncPlayerPreLoginEvent.java", Some(EventKind::Event), Some(EventKind::AsyncPlayerPreLoginEvent), None, Asynchronous, false;
    PlayerAnimationEvent, "PlayerAnimationEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerAnimationEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerAnimationEvent), Flag, Synchronous, false;
    PlayerChangedMainHandEvent, "PlayerChangedMainHandEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerChangedMainHandEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerChangedMainHandEvent), None, Synchronous, false;
    PlayerChangedWorldEvent, "PlayerChangedWorldEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerChangedWorldEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerChangedWorldEvent), None, Synchronous, false;
    PlayerChannelEvent, "PlayerChannelEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerChannelEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerChannelEvent), None, Synchronous, true;
    PlayerChatEvent, "PlayerChatEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerChatEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerChatEvent), Flag, Synchronous, false;
    PlayerChatTabCompleteEvent, "PlayerChatTabCompleteEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerChatTabCompleteEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerChatTabCompleteEvent), None, Synchronous, false;
    PlayerCommandPreprocessEvent, "PlayerCommandPreprocessEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerCommandPreprocessEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerCommandPreprocessEvent), Flag, Synchronous, false;
    PlayerCommandSendEvent, "PlayerCommandSendEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerCommandSendEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerCommandSendEvent), None, Synchronous, false;
    PlayerEvent, "PlayerEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerEvent.java", Some(EventKind::Event), None, None, ExplicitSyncDefault, true;
    PlayerInteractAtEntityEvent, "PlayerInteractAtEntityEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerInteractAtEntityEvent.java", Some(EventKind::PlayerInteractEntityEvent), Some(EventKind::PlayerInteractEntityEvent), Flag, Synchronous, false;
    PlayerInteractEntityEvent, "PlayerInteractEntityEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerInteractEntityEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerInteractEntityEvent), Flag, Synchronous, false;
    PlayerInteractEvent, "PlayerInteractEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerInteractEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerInteractEvent), Interaction, Synchronous, false;
    PlayerItemBreakEvent, "PlayerItemBreakEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerItemBreakEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerItemBreakEvent), None, Synchronous, false;
    PlayerJoinEvent, "PlayerJoinEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerJoinEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerJoinEvent), None, Synchronous, false;
    PlayerKickEvent, "PlayerKickEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerKickEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerKickEvent), Flag, Synchronous, false;
    PlayerLevelChangeEvent, "PlayerLevelChangeEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerLevelChangeEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerLevelChangeEvent), None, Synchronous, false;
    PlayerLocaleChangeEvent, "PlayerLocaleChangeEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerLocaleChangeEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerLocaleChangeEvent), None, Synchronous, false;
    PlayerLoginEvent, "PlayerLoginEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerLoginEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerLoginEvent), None, Synchronous, false;
    PlayerMoveEvent, "PlayerMoveEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerMoveEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerMoveEvent), Flag, Synchronous, false;
    PlayerPortalEvent, "PlayerPortalEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerPortalEvent.java", Some(EventKind::PlayerTeleportEvent), Some(EventKind::PlayerPortalEvent), Flag, Synchronous, false;
    PlayerPreLoginEvent, "PlayerPreLoginEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerPreLoginEvent.java", Some(EventKind::Event), Some(EventKind::PlayerPreLoginEvent), None, Synchronous, false;
    PlayerQuitEvent, "PlayerQuitEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerQuitEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerQuitEvent), None, Synchronous, false;
    PlayerRegisterChannelEvent, "PlayerRegisterChannelEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerRegisterChannelEvent.java", Some(EventKind::PlayerChannelEvent), Some(EventKind::PlayerChannelEvent), None, Synchronous, false;
    PlayerRespawnEvent, "PlayerRespawnEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerRespawnEvent.java", Some(EventKind::AbstractRespawnEvent), Some(EventKind::PlayerRespawnEvent), None, Synchronous, false;
    PlayerSignOpenEvent, "PlayerSignOpenEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerSignOpenEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerSignOpenEvent), Flag, Synchronous, false;
    PlayerStatisticIncrementEvent, "PlayerStatisticIncrementEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerStatisticIncrementEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerStatisticIncrementEvent), Flag, Synchronous, false;
    PlayerTeleportEvent, "PlayerTeleportEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerTeleportEvent.java", Some(EventKind::PlayerMoveEvent), Some(EventKind::PlayerTeleportEvent), Flag, Synchronous, false;
    PlayerUnregisterChannelEvent, "PlayerUnregisterChannelEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerUnregisterChannelEvent.java", Some(EventKind::PlayerChannelEvent), Some(EventKind::PlayerChannelEvent), None, Synchronous, false;
    PlayerVelocityEvent, "PlayerVelocityEvent", "paper-api/src/main/java/org/bukkit/event/player/PlayerVelocityEvent.java", Some(EventKind::PlayerEvent), Some(EventKind::PlayerVelocityEvent), Flag, Synchronous, false;
    RaidEvent, "RaidEvent", "paper-api/src/main/java/org/bukkit/event/raid/RaidEvent.java", Some(EventKind::WorldEvent), None, None, Synchronous, true;
    BroadcastMessageEvent, "BroadcastMessageEvent", "paper-api/src/main/java/org/bukkit/event/server/BroadcastMessageEvent.java", Some(EventKind::ServerEvent), Some(EventKind::BroadcastMessageEvent), Flag, ExplicitSyncDefault, false;
    MapInitializeEvent, "MapInitializeEvent", "paper-api/src/main/java/org/bukkit/event/server/MapInitializeEvent.java", Some(EventKind::ServerEvent), Some(EventKind::MapInitializeEvent), None, ServerThreadDefault, false;
    PluginDisableEvent, "PluginDisableEvent", "paper-api/src/main/java/org/bukkit/event/server/PluginDisableEvent.java", Some(EventKind::PluginEvent), Some(EventKind::PluginDisableEvent), None, ServerThreadDefault, false;
    PluginEnableEvent, "PluginEnableEvent", "paper-api/src/main/java/org/bukkit/event/server/PluginEnableEvent.java", Some(EventKind::PluginEvent), Some(EventKind::PluginEnableEvent), None, ServerThreadDefault, false;
    PluginEvent, "PluginEvent", "paper-api/src/main/java/org/bukkit/event/server/PluginEvent.java", Some(EventKind::ServerEvent), None, None, ServerThreadDefault, true;
    RemoteServerCommandEvent, "RemoteServerCommandEvent", "paper-api/src/main/java/org/bukkit/event/server/RemoteServerCommandEvent.java", Some(EventKind::ServerCommandEvent), Some(EventKind::RemoteServerCommandEvent), Flag, ServerThreadDefault, false;
    ServerCommandEvent, "ServerCommandEvent", "paper-api/src/main/java/org/bukkit/event/server/ServerCommandEvent.java", Some(EventKind::ServerEvent), Some(EventKind::ServerCommandEvent), Flag, ServerThreadDefault, false;
    ServerEvent, "ServerEvent", "paper-api/src/main/java/org/bukkit/event/server/ServerEvent.java", Some(EventKind::Event), None, None, ServerThreadDefault, true;
    ServerListPingEvent, "ServerListPingEvent", "paper-api/src/main/java/org/bukkit/event/server/ServerListPingEvent.java", Some(EventKind::ServerEvent), Some(EventKind::ServerListPingEvent), None, Asynchronous, false;
    ServiceEvent, "ServiceEvent", "paper-api/src/main/java/org/bukkit/event/server/ServiceEvent.java", Some(EventKind::ServerEvent), None, None, ServerThreadDefault, true;
    TabCompleteEvent, "TabCompleteEvent", "paper-api/src/main/java/org/bukkit/event/server/TabCompleteEvent.java", Some(EventKind::Event), Some(EventKind::TabCompleteEvent), Flag, Synchronous, false;
    VehicleBlockCollisionEvent, "VehicleBlockCollisionEvent", "paper-api/src/main/java/org/bukkit/event/vehicle/VehicleBlockCollisionEvent.java", Some(EventKind::VehicleCollisionEvent), Some(EventKind::VehicleCollisionEvent), None, Synchronous, false;
    VehicleCollisionEvent, "VehicleCollisionEvent", "paper-api/src/main/java/org/bukkit/event/vehicle/VehicleCollisionEvent.java", Some(EventKind::VehicleEvent), Some(EventKind::VehicleCollisionEvent), None, Synchronous, true;
    VehicleEvent, "VehicleEvent", "paper-api/src/main/java/org/bukkit/event/vehicle/VehicleEvent.java", Some(EventKind::Event), None, None, Synchronous, true;
    WeatherEvent, "WeatherEvent", "paper-api/src/main/java/org/bukkit/event/weather/WeatherEvent.java", Some(EventKind::Event), None, None, Synchronous, true;
    AsyncStructureGenerateEvent, "AsyncStructureGenerateEvent", "paper-api/src/main/java/org/bukkit/event/world/AsyncStructureGenerateEvent.java", Some(EventKind::WorldEvent), Some(EventKind::AsyncStructureGenerateEvent), None, Explicit, false;
    AsyncStructureSpawnEvent, "AsyncStructureSpawnEvent", "paper-api/src/main/java/org/bukkit/event/world/AsyncStructureSpawnEvent.java", Some(EventKind::WorldEvent), Some(EventKind::AsyncStructureSpawnEvent), Flag, Asynchronous, false;
    ChunkEvent, "ChunkEvent", "paper-api/src/main/java/org/bukkit/event/world/ChunkEvent.java", Some(EventKind::WorldEvent), None, None, Synchronous, true;
    ChunkLoadEvent, "ChunkLoadEvent", "paper-api/src/main/java/org/bukkit/event/world/ChunkLoadEvent.java", Some(EventKind::ChunkEvent), Some(EventKind::ChunkLoadEvent), None, Synchronous, false;
    ChunkPopulateEvent, "ChunkPopulateEvent", "paper-api/src/main/java/org/bukkit/event/world/ChunkPopulateEvent.java", Some(EventKind::ChunkEvent), Some(EventKind::ChunkPopulateEvent), None, Synchronous, false;
    ChunkUnloadEvent, "ChunkUnloadEvent", "paper-api/src/main/java/org/bukkit/event/world/ChunkUnloadEvent.java", Some(EventKind::ChunkEvent), Some(EventKind::ChunkUnloadEvent), None, Synchronous, false;
    EntitiesLoadEvent, "EntitiesLoadEvent", "paper-api/src/main/java/org/bukkit/event/world/EntitiesLoadEvent.java", Some(EventKind::ChunkEvent), Some(EventKind::EntitiesLoadEvent), None, Synchronous, false;
    EntitiesUnloadEvent, "EntitiesUnloadEvent", "paper-api/src/main/java/org/bukkit/event/world/EntitiesUnloadEvent.java", Some(EventKind::ChunkEvent), Some(EventKind::EntitiesUnloadEvent), None, Synchronous, false;
    LootGenerateEvent, "LootGenerateEvent", "paper-api/src/main/java/org/bukkit/event/world/LootGenerateEvent.java", Some(EventKind::WorldEvent), Some(EventKind::LootGenerateEvent), Flag, Synchronous, false;
    SpawnChangeEvent, "SpawnChangeEvent", "paper-api/src/main/java/org/bukkit/event/world/SpawnChangeEvent.java", Some(EventKind::WorldEvent), Some(EventKind::SpawnChangeEvent), None, Synchronous, false;
    WorldEvent, "WorldEvent", "paper-api/src/main/java/org/bukkit/event/world/WorldEvent.java", Some(EventKind::Event), None, None, ExplicitSyncDefault, true;
    WorldSaveEvent, "WorldSaveEvent", "paper-api/src/main/java/org/bukkit/event/world/WorldSaveEvent.java", Some(EventKind::WorldEvent), Some(EventKind::WorldSaveEvent), None, Synchronous, false;
    WorldUnloadEvent, "WorldUnloadEvent", "paper-api/src/main/java/org/bukkit/event/world/WorldUnloadEvent.java", Some(EventKind::WorldEvent), Some(EventKind::WorldUnloadEvent), Flag, Synchronous, false;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceKind {
    Event(EventKind),
    Package,
    Contract,
    Enum,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceDescriptor {
    pub java_path: &'static str,
    pub kind: SourceKind,
}

/// Every unmapped Bukkit event source in the implementation inventory.
macro_rules! unmapped_sources {
    ($($path:literal => $kind:expr,)*) => {
        &[$(SourceDescriptor {
            java_path: concat!("paper-api/src/main/java/org/bukkit/event/", $path),
            kind: $kind,
        },)*]
    };
}

pub const UNMAPPED_SOURCES: &[SourceDescriptor; 127] = unmapped_sources![
    "EventException.java" => SourceKind::Contract,
    "EventHandler.java" => SourceKind::Contract,
    "block/BellResonateEvent.java" => SourceKind::Event(EventKind::BellResonateEvent),
    "block/BellRingEvent.java" => SourceKind::Event(EventKind::BellRingEvent),
    "block/BlockDamageAbortEvent.java" => SourceKind::Event(EventKind::BlockDamageAbortEvent),
    "block/BlockDamageEvent.java" => SourceKind::Event(EventKind::BlockDamageEvent),
    "block/BlockFromToEvent.java" => SourceKind::Event(EventKind::BlockFromToEvent),
    "block/BlockPhysicsEvent.java" => SourceKind::Event(EventKind::BlockPhysicsEvent),
    "block/BlockShearEntityEvent.java" => SourceKind::Event(EventKind::BlockShearEntityEvent),
    "block/BrewingStartEvent.java" => SourceKind::Event(EventKind::BrewingStartEvent),
    "block/FluidLevelChangeEvent.java" => SourceKind::Event(EventKind::FluidLevelChangeEvent),
    "block/InventoryBlockStartEvent.java" => SourceKind::Event(EventKind::InventoryBlockStartEvent),
    "block/MoistureChangeEvent.java" => SourceKind::Event(EventKind::MoistureChangeEvent),
    "block/SpongeAbsorbEvent.java" => SourceKind::Event(EventKind::SpongeAbsorbEvent),
    "block/package-info.java" => SourceKind::Package,
    "command/UnknownCommandEvent.java" => SourceKind::Event(EventKind::UnknownCommandEvent),
    "command/package-info.java" => SourceKind::Package,
    "enchantment/EnchantItemEvent.java" => SourceKind::Event(EventKind::EnchantItemEvent),
    "enchantment/PrepareItemEnchantEvent.java" => SourceKind::Event(EventKind::PrepareItemEnchantEvent),
    "enchantment/package-info.java" => SourceKind::Package,
    "entity/EnderDragonChangePhaseEvent.java" => SourceKind::Event(EventKind::EnderDragonChangePhaseEvent),
    "entity/EntityAirChangeEvent.java" => SourceKind::Event(EventKind::EntityAirChangeEvent),
    "entity/EntityCreatePortalEvent.java" => SourceKind::Event(EventKind::EntityCreatePortalEvent),
    "entity/EntityDamageByBlockEvent.java" => SourceKind::Event(EventKind::EntityDamageByBlockEvent),
    "entity/EntityEvent.java" => SourceKind::Event(EventKind::EntityEvent),
    "entity/EntityKnockbackByEntityEvent.java" => SourceKind::Event(EventKind::EntityKnockbackByEntityEvent),
    "entity/EntityKnockbackEvent.java" => SourceKind::Event(EventKind::EntityKnockbackEvent),
    "entity/EntityPortalEvent.java" => SourceKind::Event(EventKind::EntityPortalEvent),
    "entity/EntityPortalExitEvent.java" => SourceKind::Event(EventKind::EntityPortalExitEvent),
    "entity/EntityPoseChangeEvent.java" => SourceKind::Event(EventKind::EntityPoseChangeEvent),
    "entity/EntityRemoveEvent.java" => SourceKind::Event(EventKind::EntityRemoveEvent),
    "entity/EntityToggleSwimEvent.java" => SourceKind::Event(EventKind::EntityToggleSwimEvent),
    "entity/FoodLevelChangeEvent.java" => SourceKind::Event(EventKind::FoodLevelChangeEvent),
    "entity/ItemDespawnEvent.java" => SourceKind::Event(EventKind::ItemDespawnEvent),
    "entity/ItemMergeEvent.java" => SourceKind::Event(EventKind::ItemMergeEvent),
    "entity/ItemSpawnEvent.java" => SourceKind::Event(EventKind::ItemSpawnEvent),
    "entity/SheepDyeWoolEvent.java" => SourceKind::Event(EventKind::SheepDyeWoolEvent),
    "entity/SheepRegrowWoolEvent.java" => SourceKind::Event(EventKind::SheepRegrowWoolEvent),
    "entity/SpawnerSpawnEvent.java" => SourceKind::Event(EventKind::SpawnerSpawnEvent),
    "entity/StriderTemperatureChangeEvent.java" => SourceKind::Event(EventKind::StriderTemperatureChangeEvent),
    "entity/package-info.java" => SourceKind::Package,
    "hanging/HangingEvent.java" => SourceKind::Event(EventKind::HangingEvent),
    "hanging/package-info.java" => SourceKind::Package,
    "inventory/BrewEvent.java" => SourceKind::Event(EventKind::BrewEvent),
    "inventory/BrewingStandFuelEvent.java" => SourceKind::Event(EventKind::BrewingStandFuelEvent),
    "inventory/ClickType.java" => SourceKind::Enum,
    "inventory/CraftItemEvent.java" => SourceKind::Event(EventKind::CraftItemEvent),
    "inventory/DragType.java" => SourceKind::Enum,
    "inventory/FurnaceBurnEvent.java" => SourceKind::Event(EventKind::FurnaceBurnEvent),
    "inventory/FurnaceExtractEvent.java" => SourceKind::Event(EventKind::FurnaceExtractEvent),
    "inventory/FurnaceSmeltEvent.java" => SourceKind::Event(EventKind::FurnaceSmeltEvent),
    "inventory/FurnaceStartSmeltEvent.java" => SourceKind::Event(EventKind::FurnaceStartSmeltEvent),
    "inventory/InventoryAction.java" => SourceKind::Enum,
    "inventory/InventoryClickEvent.java" => SourceKind::Event(EventKind::InventoryClickEvent),
    "inventory/InventoryCloseEvent.java" => SourceKind::Event(EventKind::InventoryCloseEvent),
    "inventory/InventoryCreativeEvent.java" => SourceKind::Event(EventKind::InventoryCreativeEvent),
    "inventory/InventoryDragEvent.java" => SourceKind::Event(EventKind::InventoryDragEvent),
    "inventory/InventoryEvent.java" => SourceKind::Event(EventKind::InventoryEvent),
    "inventory/InventoryInteractEvent.java" => SourceKind::Event(EventKind::InventoryInteractEvent),
    "inventory/InventoryOpenEvent.java" => SourceKind::Event(EventKind::InventoryOpenEvent),
    "inventory/PrepareAnvilEvent.java" => SourceKind::Event(EventKind::PrepareAnvilEvent),
    "inventory/PrepareGrindstoneEvent.java" => SourceKind::Event(EventKind::PrepareGrindstoneEvent),
    "inventory/PrepareInventoryResultEvent.java" => SourceKind::Event(EventKind::PrepareInventoryResultEvent),
    "inventory/PrepareItemCraftEvent.java" => SourceKind::Event(EventKind::PrepareItemCraftEvent),
    "inventory/PrepareSmithingEvent.java" => SourceKind::Event(EventKind::PrepareSmithingEvent),
    "inventory/SmithItemEvent.java" => SourceKind::Event(EventKind::SmithItemEvent),
    "inventory/package-info.java" => SourceKind::Package,
    "package-info.java" => SourceKind::Package,
    "player/AsyncPlayerChatPreviewEvent.java" => SourceKind::Event(EventKind::AsyncPlayerChatPreviewEvent),
    "player/AsyncPlayerPreLoginEvent.java" => SourceKind::Event(EventKind::AsyncPlayerPreLoginEvent),
    "player/PlayerAnimationEvent.java" => SourceKind::Event(EventKind::PlayerAnimationEvent),
    "player/PlayerAnimationType.java" => SourceKind::Enum,
    "player/PlayerChangedMainHandEvent.java" => SourceKind::Event(EventKind::PlayerChangedMainHandEvent),
    "player/PlayerChangedWorldEvent.java" => SourceKind::Event(EventKind::PlayerChangedWorldEvent),
    "player/PlayerChannelEvent.java" => SourceKind::Event(EventKind::PlayerChannelEvent),
    "player/PlayerChatEvent.java" => SourceKind::Event(EventKind::PlayerChatEvent),
    "player/PlayerChatTabCompleteEvent.java" => SourceKind::Event(EventKind::PlayerChatTabCompleteEvent),
    "player/PlayerCommandSendEvent.java" => SourceKind::Event(EventKind::PlayerCommandSendEvent),
    "player/PlayerEvent.java" => SourceKind::Event(EventKind::PlayerEvent),
    "player/PlayerInteractAtEntityEvent.java" => SourceKind::Event(EventKind::PlayerInteractAtEntityEvent),
    "player/PlayerInteractEntityEvent.java" => SourceKind::Event(EventKind::PlayerInteractEntityEvent),
    "player/PlayerItemBreakEvent.java" => SourceKind::Event(EventKind::PlayerItemBreakEvent),
    "player/PlayerLevelChangeEvent.java" => SourceKind::Event(EventKind::PlayerLevelChangeEvent),
    "player/PlayerLocaleChangeEvent.java" => SourceKind::Event(EventKind::PlayerLocaleChangeEvent),
    "player/PlayerLoginEvent.java" => SourceKind::Event(EventKind::PlayerLoginEvent),
    "player/PlayerPortalEvent.java" => SourceKind::Event(EventKind::PlayerPortalEvent),
    "player/PlayerPreLoginEvent.java" => SourceKind::Event(EventKind::PlayerPreLoginEvent),
    "player/PlayerRegisterChannelEvent.java" => SourceKind::Event(EventKind::PlayerRegisterChannelEvent),
    "player/PlayerSignOpenEvent.java" => SourceKind::Event(EventKind::PlayerSignOpenEvent),
    "player/PlayerStatisticIncrementEvent.java" => SourceKind::Event(EventKind::PlayerStatisticIncrementEvent),
    "player/PlayerUnregisterChannelEvent.java" => SourceKind::Event(EventKind::PlayerUnregisterChannelEvent),
    "player/PlayerVelocityEvent.java" => SourceKind::Event(EventKind::PlayerVelocityEvent),
    "player/package-info.java" => SourceKind::Package,
    "raid/RaidEvent.java" => SourceKind::Event(EventKind::RaidEvent),
    "raid/package-info.java" => SourceKind::Package,
    "server/BroadcastMessageEvent.java" => SourceKind::Event(EventKind::BroadcastMessageEvent),
    "server/MapInitializeEvent.java" => SourceKind::Event(EventKind::MapInitializeEvent),
    "server/PluginDisableEvent.java" => SourceKind::Event(EventKind::PluginDisableEvent),
    "server/PluginEnableEvent.java" => SourceKind::Event(EventKind::PluginEnableEvent),
    "server/PluginEvent.java" => SourceKind::Event(EventKind::PluginEvent),
    "server/RemoteServerCommandEvent.java" => SourceKind::Event(EventKind::RemoteServerCommandEvent),
    "server/ServerCommandEvent.java" => SourceKind::Event(EventKind::ServerCommandEvent),
    "server/ServerEvent.java" => SourceKind::Event(EventKind::ServerEvent),
    "server/ServerListPingEvent.java" => SourceKind::Event(EventKind::ServerListPingEvent),
    "server/ServiceEvent.java" => SourceKind::Event(EventKind::ServiceEvent),
    "server/TabCompleteEvent.java" => SourceKind::Event(EventKind::TabCompleteEvent),
    "server/package-info.java" => SourceKind::Package,
    "vehicle/VehicleBlockCollisionEvent.java" => SourceKind::Event(EventKind::VehicleBlockCollisionEvent),
    "vehicle/VehicleCollisionEvent.java" => SourceKind::Event(EventKind::VehicleCollisionEvent),
    "vehicle/VehicleEvent.java" => SourceKind::Event(EventKind::VehicleEvent),
    "vehicle/package-info.java" => SourceKind::Package,
    "weather/WeatherEvent.java" => SourceKind::Event(EventKind::WeatherEvent),
    "weather/package-info.java" => SourceKind::Package,
    "world/AsyncStructureGenerateEvent.java" => SourceKind::Event(EventKind::AsyncStructureGenerateEvent),
    "world/AsyncStructureSpawnEvent.java" => SourceKind::Event(EventKind::AsyncStructureSpawnEvent),
    "world/ChunkEvent.java" => SourceKind::Event(EventKind::ChunkEvent),
    "world/ChunkLoadEvent.java" => SourceKind::Event(EventKind::ChunkLoadEvent),
    "world/ChunkPopulateEvent.java" => SourceKind::Event(EventKind::ChunkPopulateEvent),
    "world/ChunkUnloadEvent.java" => SourceKind::Event(EventKind::ChunkUnloadEvent),
    "world/EntitiesLoadEvent.java" => SourceKind::Event(EventKind::EntitiesLoadEvent),
    "world/EntitiesUnloadEvent.java" => SourceKind::Event(EventKind::EntitiesUnloadEvent),
    "world/LootGenerateEvent.java" => SourceKind::Event(EventKind::LootGenerateEvent),
    "world/SpawnChangeEvent.java" => SourceKind::Event(EventKind::SpawnChangeEvent),
    "world/WorldEvent.java" => SourceKind::Event(EventKind::WorldEvent),
    "world/WorldSaveEvent.java" => SourceKind::Event(EventKind::WorldSaveEvent),
    "world/WorldUnloadEvent.java" => SourceKind::Event(EventKind::WorldUnloadEvent),
    "world/package-info.java" => SourceKind::Package,
];
