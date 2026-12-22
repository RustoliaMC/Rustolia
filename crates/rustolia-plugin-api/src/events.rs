// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Uuid,
    inventory::ItemStack,
    pdc::NamespacedKey,
    player::Player,
    text::Component,
    world::{BlockPos, BlockState, Location, Vector3},
};
use std::sync::Arc;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventPriority {
    Lowest,
    Low,
    Normal,
    High,
    Highest,
    Monitor,
}
pub trait Cancellable {
    fn cancelled(&self) -> bool;
    fn set_cancelled(&mut self, cancelled: bool);
}
pub trait TypedEvent: Sized {
    const KIND: EventKind;
    fn downcast(event: &mut Event) -> Option<&mut Self>;
}
macro_rules! event_struct {
    ($ty:ident { $($field:ident: $t:ty),* }) => {
        #[derive(Clone, Debug)]
        pub struct $ty { $(pub $field: $t,)* pub cancelled: bool }
        crate::wire::record!($ty,$($field,)*cancelled);
    };
    ($ty:ident ($data:ident)) => {
        #[derive(Clone, Debug)]
        pub struct $ty { pub data: $data, pub cancelled: bool }
        crate::wire::record!($ty,data,cancelled);

        impl std::ops::Deref for $ty {
            type Target = $data;
            fn deref(&self) -> &$data { &self.data }
        }
        impl std::ops::DerefMut for $ty {
            fn deref_mut(&mut self) -> &mut $data { &mut self.data }
        }
    };
}
macro_rules! registration_helpers {
    ($($method:ident: $event:ty),* $(,)?) => {
        impl EventRegistry {
            $(
                pub fn $method(
                    &mut self,
                    priority: EventPriority,
                    ignore_cancelled: bool,
                    callback: impl Fn(&mut $event) + Send + Sync + 'static,
                ) {
                    self.listen(priority, ignore_cancelled, callback);
                }
            )*
        }
    };
}

macro_rules! events {
    ($($method:ident => $kind:ident: $ty:ident $body:tt),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum EventKind { $($kind),* }

        impl EventKind {
            pub const ALL: &'static [Self] = &[$(Self::$kind),*];
        }
        registration_helpers!($($method: $ty),*);

        #[cfg(test)]
        #[test]
        fn every_helper_registers_its_own_event_kind() {
            let mut registry = EventRegistry::default();
            $(registry.$method(EventPriority::Normal, false, |_: &mut $ty| {});)*
            assert_eq!(registry.0.iter().map(|l| l.kind).collect::<Vec<_>>(), EventKind::ALL);
        }

        #[derive(Clone, Debug)]
        pub enum Event { $($kind($ty)),* }

        impl Event {
            pub fn kind(&self) -> EventKind {
                match self { $(Self::$kind(_) => EventKind::$kind),* }
            }
        }

        impl crate::wire::Wire for EventKind {
            fn write(&self,out:&mut Vec<u8>){
                match self { $(Self::$kind=>String::from(stringify!($kind)).write(out)),* }
            }
            fn read(input:&mut &[u8])->Option<Self>{
                match String::read(input)?.as_str() {$(stringify!($kind)=>Some(Self::$kind),)*_=>None}
            }
        }
        impl crate::wire::Wire for Event {
            fn write(&self,out:&mut Vec<u8>){
                self.kind().write(out);
                match self { $(Self::$kind(e)=>e.write(out)),* }
            }
            fn read(input:&mut &[u8])->Option<Self>{
                match EventKind::read(input)? {$(EventKind::$kind=>Some(Self::$kind($ty::read(input)?)),)*}
            }
        }
        impl Cancellable for Event {
            fn cancelled(&self) -> bool {
                match self { $(Self::$kind(e) => e.cancelled),* }
            }
            fn set_cancelled(&mut self, cancelled: bool) {
                match self { $(Self::$kind(e) => e.cancelled = cancelled),* }
            }
        }

        $(
            event_struct!($ty $body);

            impl TypedEvent for $ty {
                const KIND: EventKind = EventKind::$kind;
                fn downcast(event: &mut Event) -> Option<&mut Self> {
                    if let Event::$kind(e) = event { Some(e) } else { None }
                }
            }

            impl Cancellable for $ty {
                fn cancelled(&self) -> bool { self.cancelled }
                fn set_cancelled(&mut self, cancelled: bool) { self.cancelled = cancelled }
            }
        )*
    };
}

/// A player interacted with an entity.
#[derive(Clone, Debug)]
pub struct EntityInteraction {
    pub player: Uuid,
    pub entity: Uuid,
    pub entity_kind: NamespacedKey,
    pub hand: String,
    pub sneaking: bool,
}
/// A player used a held item or clicked a block.
#[derive(Clone, Debug)]
pub struct Interaction {
    pub player: Uuid,
    pub world: Uuid,
    pub pos: BlockPos,
    pub action: String,
    pub hand: String,
    pub face: String,
    pub sneaking: bool,
    pub item: Option<ItemStack>,
}
#[derive(Clone, Debug)]
pub struct DamageData {
    pub entity: Uuid,
    pub amount: f32,
    pub cause: String,
    pub attacker: Option<Uuid>,
    pub projectile: Option<Uuid>,
    pub projectile_kind: Option<NamespacedKey>,
    pub is_player: bool,
}
#[derive(Clone, Debug)]
pub struct DeathData {
    pub entity: Uuid,
    pub is_player: bool,
    pub killer: Option<Uuid>,
    pub keep_inventory: bool,
    pub drop_exp: u32,
    pub message: Option<Component>,
}
#[derive(Clone, Debug)]
pub struct RespawnData {
    pub player: Uuid,
    pub destination: Location,
    pub is_bed: bool,
    pub is_anchor: bool,
}
#[derive(Clone, Debug)]
pub struct ProjectileLaunchData {
    pub projectile: Uuid,
    pub kind: NamespacedKey,
    pub shooter: Option<Uuid>,
    pub at: Location,
    pub velocity: Vector3,
}
#[derive(Clone, Debug)]
pub struct ProjectileHitData {
    pub projectile: Uuid,
    pub kind: NamespacedKey,
    pub shooter: Option<Uuid>,
    pub at: Location,
    pub hit_entity: Option<Uuid>,
    pub hit_block: Option<BlockPos>,
}
#[derive(Clone, Debug)]
pub struct ItemDropData {
    pub player: Uuid,
    pub stack: ItemStack,
}
#[derive(Clone, Debug)]
pub struct ItemPickupData {
    pub player: Uuid,
    pub item_entity: Uuid,
    pub stack: ItemStack,
}
#[derive(Clone, Debug)]
pub struct SwapHandsData {
    pub player: Uuid,
    pub main_hand: Option<ItemStack>,
    pub off_hand: Option<ItemStack>,
}
#[derive(Clone, Debug)]
pub struct ItemHeldData {
    pub player: Uuid,
    pub previous_slot: u32,
    pub new_slot: u32,
}
#[derive(Clone, Debug)]
pub struct ToggleSneakData {
    pub player: Uuid,
    pub sneaking: bool,
}
#[derive(Clone, Debug)]
pub struct FoodLevelData {
    pub player: Uuid,
    pub food: u32,
    pub saturation: f32,
}
#[derive(Clone, Debug)]
pub struct InventoryClickData {
    pub player: Uuid,
    pub inventory: u64,
    pub slot: i32,
    pub click: String,
    pub shift: bool,
    pub clicked: Option<ItemStack>,
    pub cursor: Option<ItemStack>,
}
#[derive(Clone, Debug)]
pub struct InventoryViewData {
    pub player: Uuid,
    pub inventory: u64,
    pub title: Component,
}
#[derive(Clone, Debug)]
pub struct ExplodeData {
    pub source: Option<Uuid>,
    pub world: Uuid,
    pub at: Location,
    pub blocks: Vec<BlockPos>,
    /// Fraction of destroyed blocks that drop items.
    pub yield_: f32,
}
#[derive(Clone, Debug)]
pub struct BlockFromToData {
    pub world: Uuid,
    pub from: BlockPos,
    pub to: BlockPos,
    pub block: BlockState,
}
#[derive(Clone, Debug)]
pub struct BucketData {
    pub player: Uuid,
    pub world: Uuid,
    pub pos: BlockPos,
    pub face: String,
    pub bucket: NamespacedKey,
}
#[derive(Clone, Debug)]
pub struct PistonData {
    pub world: Uuid,
    pub pos: BlockPos,
    pub direction: String,
    pub blocks: Vec<BlockPos>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportCause {
    Command,
    Plugin,
    EnderPearl,
    EndGateway,
    Api(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalType {
    Nether,
    End,
    EndGateway,
}

events!(
    on_player_join => PlayerJoin: PlayerJoinEvent { player: Player, message: Component },
    on_player_quit => PlayerQuit: PlayerQuitEvent { player: Uuid, message: Component },
    on_player_chat => PlayerChat: PlayerChatEvent { player: Uuid, message: Component },
    on_player_move => PlayerMove: PlayerMoveEvent { player: Uuid, from: Location, to: Location },
    on_player_command_preprocess => PlayerCommandPreprocess: PlayerCommandPreprocessEvent { player: Uuid, command: String },
    on_server_command => ServerCommand: ServerCommandEvent { command: String },
    on_block_break => BlockBreak: BlockBreakEvent { player: Uuid, world: Uuid, block: BlockState },
    on_block_place => BlockPlace: BlockPlaceEvent { player: Uuid, world: Uuid, block: BlockState },
    on_player_interact_entity => PlayerInteractEntity: EntityInteractionEvent(EntityInteraction),
    on_player_interact => PlayerInteract: PlayerInteractEvent(Interaction),
    on_entity_damage => EntityDamage: EntityDamageEvent(DamageData),
    on_entity_death => EntityDeath: EntityDeathEvent(DeathData),
    on_server_ready => ServerReady: ServerReadyEvent {},
    on_world_load => WorldLoad: WorldLoadEvent { world: Uuid },
    on_chunk_load => ChunkLoad: ChunkLoadEvent { world: Uuid, chunk: (i32, i32) },
    on_chunk_unload => ChunkUnload: ChunkUnloadEvent { world: Uuid, chunk: (i32, i32) },
    on_server_list_ping => ServerListPing: ServerListPingEvent { motd: Component, max_players: u32 },
    on_player_respawn => PlayerRespawn: PlayerRespawnEvent(RespawnData),
    on_projectile_launch => ProjectileLaunch: ProjectileLaunchEvent(ProjectileLaunchData),
    on_projectile_hit => ProjectileHit: ProjectileHitEvent(ProjectileHitData),
    on_player_drop_item => PlayerDropItem: PlayerDropItemEvent(ItemDropData),
    on_player_pickup_item => PlayerPickupItem: PlayerPickupItemEvent(ItemPickupData),
    on_player_swap_hand_items => PlayerSwapHandItems: PlayerSwapHandItemsEvent(SwapHandsData),
    on_player_item_held => PlayerItemHeld: PlayerItemHeldEvent(ItemHeldData),
    on_player_toggle_sneak => PlayerToggleSneak: PlayerToggleSneakEvent(ToggleSneakData),
    on_food_level_change => FoodLevelChange: FoodLevelChangeEvent(FoodLevelData),
    on_inventory_click => InventoryClick: InventoryClickEvent(InventoryClickData),
    on_inventory_open => InventoryOpen: InventoryOpenEvent(InventoryViewData),
    on_inventory_close => InventoryClose: InventoryCloseEvent(InventoryViewData),
    on_entity_explode => EntityExplode: EntityExplodeEvent(ExplodeData),
    on_block_explode => BlockExplode: BlockExplodeEvent(ExplodeData),
    on_block_from_to => BlockFromTo: BlockFromToEvent(BlockFromToData),
    on_player_bucket_empty => PlayerBucketEmpty: PlayerBucketEmptyEvent(BucketData),
    on_player_bucket_fill => PlayerBucketFill: PlayerBucketFillEvent(BucketData),
    on_block_piston_extend => BlockPistonExtend: BlockPistonExtendEvent(PistonData),
    on_block_piston_retract => BlockPistonRetract: BlockPistonRetractEvent(PistonData),
    on_regionized_server_init => RegionizedServerInit: RegionizedServerInitEvent {},
    on_world_init => WorldInit: WorldInitEvent { world: Uuid },
    on_world_save => WorldSave: WorldSaveEvent { world: Uuid },
    on_world_unload_async => WorldUnloadAsync: WorldUnloadAsyncEvent { world: Uuid, save: bool },
    on_player_save => PlayerSave: PlayerSaveEvent { player: Uuid, world: Uuid, quit: bool },
    on_player_respawn_async => PlayerRespawnAsync: PlayerRespawnAsyncEvent(RespawnData),
    on_entity_teleport_async => EntityTeleportAsync: EntityTeleportAsyncEvent { entity: Uuid, from: Location, to: Location, cause: TeleportCause },
    on_entity_portal_async => EntityPortalAsync: EntityPortalAsyncEvent {
        entity: Uuid, from: Location, destination_world: Uuid, destination: Option<Location>, portal_type: PortalType
    },
    on_player_chunk_load => PlayerChunkLoad: PlayerChunkLoadEvent { player: Uuid, world: Uuid, chunk: (i32, i32) },
    on_player_chunk_unload => PlayerChunkUnload: PlayerChunkUnloadEvent { player: Uuid, world: Uuid, chunk: (i32, i32) },
    on_craft_item => CraftItem: CraftItemEvent { player: Uuid, world: Uuid, pos: BlockPos, recipe: String },
    on_furnace_burn => FurnaceBurn: FurnaceBurnEvent {
        world: Uuid, pos: BlockPos, fuel: ItemStack, ticks: i32, burning: bool, consuming: bool
    },
    on_furnace_start => FurnaceStart: FurnaceStartEvent {
        world: Uuid, pos: BlockPos, recipe: String, source: ItemStack, ticks: i32
    },
    on_furnace_smelt => FurnaceSmelt: FurnaceSmeltEvent {
        world: Uuid, pos: BlockPos, recipe: String, source: ItemStack, result: Option<ItemStack>
    },
    on_furnace_extract => FurnaceExtract: FurnaceExtractEvent {
        player: Uuid, world: Uuid, pos: BlockPos, item: ItemStack, amount: i32, experience: i32
    },
    on_enchant_item => EnchantItem: EnchantItemEvent {
        player: Uuid, world: Uuid, pos: BlockPos, cost: u32, offer: u32
    },
    on_player_exp_change => PlayerExpChange: PlayerExpChangeEvent { player: Uuid, amount: i32 },
    on_player_toggle_flight => PlayerToggleFlight: PlayerToggleFlightEvent { player: Uuid, flying: bool },
    on_entity_mount => EntityMount: EntityMountEvent { entity: Uuid, vehicle: Uuid },
    on_entity_dismount => EntityDismount: EntityDismountEvent { entity: Uuid, vehicle: Uuid },
    on_async_player_pre_login => AsyncPlayerPreLogin: AsyncPlayerPreLoginEvent { player: Uuid, name: String, address: String, denial: Option<Component> },
    on_player_login => PlayerLogin: PlayerLoginEvent { player: Uuid, name: String, denial: Option<Component> },
    on_player_kick => PlayerKick: PlayerKickEvent { player: Uuid, reason: Component, cause: String },
    on_player_loaded => PlayerLoaded: PlayerLoadedEvent { player: Uuid, timeout: bool },
    on_player_spawn_location => PlayerSpawnLocation: PlayerSpawnLocationEvent { player: Uuid, location: Location },
    on_player_set_spawn => PlayerSetSpawn: PlayerSetSpawnEvent { player: Uuid, location: Option<Location>, notify: bool },
    on_player_post_respawn => PlayerPostRespawn: PlayerPostRespawnEvent { player: Uuid, location: Location, alive: bool },
    on_player_changed_world => PlayerChangedWorld: PlayerChangedWorldEvent { player: Uuid, from: Uuid, to: Uuid },
    on_player_teleport => PlayerTeleport: PlayerTeleportEvent { player: Uuid, from: Location, to: Location, cause: TeleportCause },
    on_player_post_teleport => PlayerPostTeleport: PlayerPostTeleportEvent { player: Uuid, from: Location, to: Location, cause: TeleportCause },
    on_player_command_send => PlayerCommandSend: PlayerCommandSendEvent { player: Uuid, commands: Vec<String> },
    on_player_interact_at_entity => PlayerInteractAtEntity: PlayerInteractAtEntityEvent { player: Uuid, entity: Uuid, hand: String, position: Vector3 },
    on_player_animation => PlayerAnimation: PlayerAnimationEvent { player: Uuid, animation: String },
    on_player_locale_change => PlayerLocaleChange: PlayerLocaleChangeEvent { player: Uuid, locale: String },
    on_player_changed_main_hand => PlayerChangedMainHand: PlayerChangedMainHandEvent { player: Uuid, hand: String },
    on_player_client_options_change => PlayerClientOptionsChange: PlayerClientOptionsChangeEvent { player: Uuid, locale: String, view_distance: u8, main_hand: String, chat_colors: bool, skin_parts: u8 },
    on_player_item_break => PlayerItemBreak: PlayerItemBreakEvent { player: Uuid, slot: u32, item: ItemStack },
    on_player_item_damage => PlayerItemDamage: PlayerItemDamageEvent { player: Uuid, item: ItemStack, damage: i32, original: i32 },
    on_player_item_consume => PlayerItemConsume: PlayerItemConsumeEvent { player: Uuid, item: ItemStack, off_hand: bool },
    on_player_portal => PlayerPortal: PlayerPortalEvent { player: Uuid, from: Location, destination_world: Uuid, portal_type: PortalType },
    on_player_jump => PlayerJump: PlayerJumpEvent { player: Uuid, from: Location, to: Location },
    on_player_armor_change => PlayerArmorChange: PlayerArmorChangeEvent { player: Uuid, slot: u32, old: Option<ItemStack>, new: Option<ItemStack> },
    on_player_statistic_increment => PlayerStatisticIncrement: PlayerStatisticIncrementEvent { player: Uuid, statistic: String, value: String, previous: i32, current: i32 },
    on_player_track_entity => PlayerTrackEntity: PlayerTrackEntityEvent { player: Uuid, entity: Uuid },
    on_player_untrack_entity => PlayerUntrackEntity: PlayerUntrackEntityEvent { player: Uuid, entity: Uuid },
    on_player_sign_open => PlayerSignOpen: PlayerSignOpenEvent { player: Uuid, world: Uuid, pos: BlockPos, front: bool },
    on_player_register_channel => PlayerRegisterChannel: PlayerRegisterChannelEvent { player: Uuid, channel: String },
    on_player_unregister_channel => PlayerUnregisterChannel: PlayerUnregisterChannelEvent { player: Uuid, channel: String },
    on_plugin_message => PluginMessage: PluginMessageEvent { player: Uuid, channel: String, data: Vec<u8> },
    on_player_connection_validate_login => PlayerConnectionValidateLogin: PlayerConnectionValidateLoginEvent { player: Uuid, name: String, denial: Option<Component> },
    on_player_connection_close => PlayerConnectionClose: PlayerConnectionCloseEvent { player: Uuid, name: String },
    on_async_chat => AsyncChat: AsyncChatEvent { player: Uuid, message: Component },
    on_chat => Chat: ChatEvent { player: Uuid, message: Component },
    on_unknown_command => UnknownCommand: UnknownCommandEvent { player: Option<Uuid>, command: String, message: Option<Component> },
    on_player_toggle_sprint => PlayerToggleSprint: PlayerToggleSprintEvent { player: Uuid, sprinting: bool },
    on_player_level_change => PlayerLevelChange: PlayerLevelChangeEvent { player: Uuid, old: i32, new: i32 },
    on_player_game_mode_change => PlayerGameModeChange: PlayerGameModeChangeEvent { player: Uuid, mode: crate::player::GameMode },
    on_player_bed_enter => PlayerBedEnter: PlayerBedEnterEvent { player: Uuid, world: Uuid, pos: BlockPos },
    on_player_bed_leave => PlayerBedLeave: PlayerBedLeaveEvent { player: Uuid, world: Uuid, pos: BlockPos },
    on_player_deep_sleep => PlayerDeepSleep: PlayerDeepSleepEvent { player: Uuid },
    on_player_input => PlayerInput: PlayerInputEvent { player: Uuid, flags: u8 },
    on_player_resource_pack_status => PlayerResourcePackStatus: PlayerResourcePackStatusEvent { player: Uuid, pack: Uuid, status: u8 },
    on_player_client_tick_end => PlayerClientTickEnd: PlayerClientTickEndEvent { player: Uuid },

    on_block_damage => BlockDamage: BlockDamageEvent { player: Uuid, world: Uuid, pos: BlockPos, item: Option<ItemStack>, instant: bool },
    on_block_damage_abort => BlockDamageAbort: BlockDamageAbortEvent { player: Uuid, world: Uuid, pos: BlockPos, item: Option<ItemStack> },
    on_fluid_level_change => FluidLevelChange: FluidLevelChangeEvent { world: Uuid, block: BlockState, new_state: BlockState },
    on_moisture_change => MoistureChange: MoistureChangeEvent { world: Uuid, block: BlockState, new_state: BlockState },
    on_sponge_absorb => SpongeAbsorb: SpongeAbsorbEvent { world: Uuid, pos: BlockPos, blocks: Vec<BlockState> },
    on_bell_ring => BellRing: BellRingEvent { world: Uuid, pos: BlockPos, face: u32, entity: Option<Uuid> },
    on_bell_resonate => BellResonate: BellResonateEvent { world: Uuid, pos: BlockPos, entities: Vec<Uuid> },
    on_brewing_stand_fuel => BrewingStandFuel: BrewingStandFuelEvent { world: Uuid, pos: BlockPos, fuel: ItemStack, power: i32, consuming: bool },
    on_brewing_start => BrewingStart: BrewingStartEvent { world: Uuid, pos: BlockPos, ingredient: ItemStack, ticks: i32 },
    on_brew => Brew: BrewEvent { world: Uuid, pos: BlockPos, results: Vec<ItemStack>, fuel: i32 },
    on_player_shear_block => PlayerShearBlock: PlayerShearBlockEvent { player: Uuid, world: Uuid, pos: BlockPos, tool: ItemStack, drops: Vec<ItemStack> },
    on_block_shear_entity => BlockShearEntity: BlockShearEntityEvent { world: Uuid, pos: BlockPos, entity: Uuid, tool: ItemStack, drops: Vec<ItemStack> },

    on_item_spawn => ItemSpawn: ItemSpawnEvent { entity: Uuid, at: Location, stack: ItemStack },
    on_item_despawn => ItemDespawn: ItemDespawnEvent { entity: Uuid, at: Location, stack: ItemStack },
    on_item_merge => ItemMerge: ItemMergeEvent { entity: Uuid, target: Uuid },
    on_entity_portal => EntityPortal: EntityPortalEvent { entity: Uuid, from: Location, to: Option<Location> },
    on_entity_portal_enter => EntityPortalEnter: EntityPortalEnterEvent { entity: Uuid, world: Uuid, pos: BlockPos },
    on_entity_portal_exit => EntityPortalExit: EntityPortalExitEvent { entity: Uuid, from: Location, to: Location, before: Vector3, after: Vector3 },
    on_entity_pose_change => EntityPoseChange: EntityPoseChangeEvent { entity: Uuid, pose: String },
    on_entity_air_change => EntityAirChange: EntityAirChangeEvent { entity: Uuid, amount: i32 },
    on_entity_remove => EntityRemove: EntityRemoveEvent { entity: Uuid, cause: String },
    on_entity_remove_from_world => EntityRemoveFromWorld: EntityRemoveFromWorldEvent { entity: Uuid, world: Uuid },
    on_entity_add_to_world => EntityAddToWorld: EntityAddToWorldEvent { entity: Uuid, world: Uuid },
    on_entity_toggle_swim => EntityToggleSwim: EntityToggleSwimEvent { entity: Uuid, swimming: bool },
    on_entity_toggle_glide => EntityToggleGlide: EntityToggleGlideEvent { entity: Uuid, gliding: bool },
    on_entity_knockback => EntityKnockback: EntityKnockbackEvent { entity: Uuid, cause: String, force: f64, velocity: Vector3 },
    on_entity_knockback_by_entity => EntityKnockbackByEntity: EntityKnockbackByEntityEvent { entity: Uuid, attacker: Uuid, velocity: Vector3 },
    on_entity_move => EntityMove: EntityMoveEvent { entity: Uuid, from: Location, to: Location },
    on_entity_jump => EntityJump: EntityJumpEvent { entity: Uuid },
    on_entity_equipment_changed => EntityEquipmentChanged: EntityEquipmentChangedEvent { entity: Uuid, slot: u32, old: Option<ItemStack>, new: Option<ItemStack> },
    on_entity_damage_item => EntityDamageItem: EntityDamageItemEvent { entity: Uuid, item: ItemStack, damage: i32 },
    on_spawner_spawn => SpawnerSpawn: SpawnerSpawnEvent { entity: Uuid, world: Uuid, spawner: BlockPos },
    on_slime_split => SlimeSplit: SlimeSplitEvent { entity: Uuid, count: i32 },
    on_slime_change_direction => SlimeChangeDirection: SlimeChangeDirectionEvent { entity: Uuid, yaw: f32 },
    on_slime_pathfind => SlimePathfind: SlimePathfindEvent { entity: Uuid },
    on_slime_swim => SlimeSwim: SlimeSwimEvent { entity: Uuid },
    on_slime_target_living_entity => SlimeTargetLivingEntity: SlimeTargetLivingEntityEvent { entity: Uuid, target: Uuid },
    on_slime_wander => SlimeWander: SlimeWanderEvent { entity: Uuid },
    on_ender_dragon_change_phase => EnderDragonChangePhase: EnderDragonChangePhaseEvent { entity: Uuid, old: String, new: String },
    on_ender_dragon_flame => EnderDragonFlame: EnderDragonFlameEvent { entity: Uuid, cloud: Uuid },
    on_dragon_egg_form => DragonEggForm: DragonEggFormEvent { world: Uuid, pos: BlockPos, dragon: Uuid },
    on_sheep_dye_wool => SheepDyeWool: SheepDyeWoolEvent { entity: Uuid, player: Option<Uuid>, color: String },
    on_sheep_regrow_wool => SheepRegrowWool: SheepRegrowWoolEvent { entity: Uuid },
    on_entity_tame => EntityTame: EntityTameEvent { entity: Uuid, owner: Uuid },
    on_tameable_death_message => TameableDeathMessage: TameableDeathMessageEvent { entity: Uuid, owner: Uuid, message: Component },
    on_player_shear_entity => PlayerShearEntity: PlayerShearEntityEvent { player: Uuid, entity: Uuid, tool: ItemStack, drops: Vec<ItemStack> },

    on_inventory_creative => InventoryCreative: InventoryCreativeEvent(InventoryClickData),
    on_smith_item => SmithItem: SmithItemEvent(InventoryClickData),
    on_prepare_smithing => PrepareSmithing: PrepareSmithingEvent { inventory: u64, result: Option<ItemStack> },
    on_prepare_result => PrepareResult: PrepareResultEvent { inventory: u64, result: Option<ItemStack> },
    on_item_crafted => ItemCrafted: ItemCraftedEvent { player: Uuid, recipe: String, result: ItemStack },
    on_lootable_inventory_replenish => LootableInventoryReplenish: LootableInventoryReplenishEvent { inventory: u64, player: Option<Uuid> },

    on_server_tick_start => ServerTickStart: ServerTickStartEvent { tick: u64 },
    on_server_tick_end => ServerTickEnd: ServerTickEndEvent { tick: u64, duration_ms: f64, remaining_ns: i64 },
    on_server_resources_reloaded => ServerResourcesReloaded: ServerResourcesReloadedEvent { cause: String },
    on_paper_server_list_ping => PaperServerListPing: PaperServerListPingEvent { motd: Component, max_players: u32, online_players: u32 },
    on_whitelist_state_update => WhitelistStateUpdate: WhitelistStateUpdateEvent { enabled: bool },
    on_server_exception => ServerException: ServerExceptionEvent { message: String, plugin: Option<String> },
    on_world_game_rule_change => WorldGameRuleChange: WorldGameRuleChangeEvent { world: Uuid, player: Option<Uuid>, rule: String, value: String },
    on_world_unload => WorldUnload: WorldUnloadEvent { world: Uuid, save: bool },
    on_loot_generate => LootGenerate: LootGenerateEvent { world: Uuid, table: NamespacedKey, entity: Option<Uuid>, loot: Vec<ItemStack> },
    on_map_initialize => MapInitialize: MapInitializeEvent { world: Uuid, map: i32 },
    on_async_structure_generate => AsyncStructureGenerate: AsyncStructureGenerateEvent { world: Uuid, structure: NamespacedKey, chunk: (i32, i32) },
    on_structure_grow => StructureGrow: StructureGrowEvent { world: Uuid, pos: BlockPos, species: String, blocks: Vec<BlockState> },
    on_vehicle_block_collision => VehicleBlockCollision: VehicleBlockCollisionEvent { vehicle: Uuid, world: Uuid, pos: BlockPos },
    on_pre_lookup_profile => PreLookupProfile: PreLookupProfileEvent { name: String, player: Option<Uuid> },
    on_lookup_profile => LookupProfile: LookupProfileEvent { player: Uuid, name: String },
    on_pre_fill_profile => PreFillProfile: PreFillProfileEvent { player: Uuid, name: String },
    on_fill_profile => FillProfile: FillProfileEvent { player: Uuid, name: String },
    on_profile_whitelist_verify => ProfileWhitelistVerify: ProfileWhitelistVerifyEvent { player: Uuid, name: String, allowed: bool },
    on_lifecycle_datapack_discovery => LifecycleDatapackDiscovery: LifecycleDatapackDiscoveryEvent { packs: Vec<String> },
    on_lifecycle_tags_pre_flatten => LifecycleTagsPreFlatten: LifecycleTagsPreFlattenEvent { registry: NamespacedKey, tags: Vec<NamespacedKey> },
    on_lifecycle_tags_post_flatten => LifecycleTagsPostFlatten: LifecycleTagsPostFlattenEvent { registry: NamespacedKey, tags: Vec<NamespacedKey> },
    on_lifecycle_registry_freeze => LifecycleRegistryFreeze: LifecycleRegistryFreezeEvent { registry: NamespacedKey },
    on_lifecycle_registry_entry_add => LifecycleRegistryEntryAdd: LifecycleRegistryEntryAddEvent { registry: NamespacedKey, key: NamespacedKey },
);

#[derive(Clone)]
pub struct Listener {
    pub kind: EventKind,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
    callback: Arc<dyn Fn(&mut Event) + Send + Sync>,
}
impl Listener {
    pub fn invoke(&self, event: &mut Event) {
        if self.kind != event.kind() || (self.ignore_cancelled && event.cancelled()) {
            return;
        }
        if self.priority == EventPriority::Monitor {
            (self.callback)(&mut event.clone())
        } else {
            (self.callback)(event)
        }
    }
}
#[derive(Default)]
pub struct EventRegistry(pub Vec<Listener>);
impl EventRegistry {
    pub fn listen<E: TypedEvent + 'static>(
        &mut self,
        priority: EventPriority,
        ignore_cancelled: bool,
        f: impl Fn(&mut E) + Send + Sync + 'static,
    ) {
        self.0.push(Listener {
            kind: E::KIND,
            priority,
            ignore_cancelled,
            callback: Arc::new(move |event| {
                if let Some(e) = E::downcast(event) {
                    f(e)
                }
            }),
        });
        self.0.sort_by_key(|entry| entry.priority);
    }
    pub fn dispatch(&self, event: &mut Event) {
        for listener in &self.0 {
            listener.invoke(event)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_helpers_preserve_event_priority_cancellation_and_monitor_views() {
        let mut registry = EventRegistry::default();
        registry.on_player_exp_change(EventPriority::Highest, true, |_| {
            panic!("cancelled event reached a listener configured to skip it");
        });
        registry.on_player_exp_change(EventPriority::Low, false, |event| {
            event.amount *= 2;
            event.set_cancelled(true);
        });
        registry.on_player_exp_change(EventPriority::Monitor, false, |event| {
            assert_eq!(event.amount, 14);
            event.amount = 0;
            event.set_cancelled(false);
        });
        let mut event = Event::PlayerExpChange(PlayerExpChangeEvent {
            player: (1, 3),
            amount: 7,
            cancelled: false,
        });
        registry.dispatch(&mut event);
        let event = PlayerExpChangeEvent::downcast(&mut event).unwrap();
        assert!(event.cancelled());
        assert_eq!(event.amount, 14);
    }
}

/// Bukkit names for types originally exposed under shorter Rust names.
pub type PlayerInteractEntityEvent = EntityInteractionEvent;
pub type ClientTickEndEvent = PlayerClientTickEndEvent;
registration_helpers!(on_client_tick_end: ClientTickEndEvent);
