//! Gameplay callbacks run on the region owner. Status callbacks run on handshake workers.
//! Block edits supply the pre-event snapshot. An adapter can overlay the
//! proposed state while dispatching placement events.
use super::*;
use crate::chunk::{BlockState, ChunkData};
use crate::drops::GroundItem;
use crate::player_data::Item;
use crate::scheduler::TickWorld;
use std::cell::Cell;

impl LocalServer {
    pub(crate) fn plugin_player_snapshots(&self) -> impl Fn() -> Vec<PlayerSnapshot> + Send + Sync + use<> {
        let roster = self.roster.clone();
        move || roster.snapshots()
    }
}

#[derive(Clone, Debug)]
pub struct BlockFromToEvent {
    pub world: crate::level::BuiltinDimension,
    pub from: [i32; 3],
    pub to: [i32; 3],
    pub block: BlockState,
}

/// False cancels only the proposed destination.
pub type BlockFromToEvents = Arc<dyn Fn(BlockFromToEvent) -> bool + Send + Sync>;

/// The entity and dimension must be captured together before owner dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameplayActor {
    pub world: crate::level::BuiltinDimension,
    pub id: i32,
}

/// Hunger ticks have no item. Meals retain the source stack for getItem().
pub type FoodLevelChangeEvents =
    Arc<dyn Fn(GameplayActor, i32, Option<&Item>) -> Option<i32> + Send + Sync>;
pub type AirChangeEvents = Arc<dyn Fn(GameplayActor, i32) -> Option<i32> + Send + Sync>;
pub type ToggleSwimEvents = Arc<dyn Fn(GameplayActor, bool) -> bool + Send + Sync>;
pub type EntityJumpEvents = Arc<dyn Fn(GameplayActor, [u8; 16]) -> bool + Send + Sync>;
pub type EntityDamageItemEvents =
    Arc<dyn Fn(GameplayActor, [u8; 16], &Item, i32) -> Option<i32> + Send + Sync>;

/// State IDs refer to the mounted block registry. None vetoes the write.
#[derive(Clone, Copy, Debug)]
pub struct BlockLevelChange {
    pub world: crate::level::BuiltinDimension,
    pub pos: [i32; 3],
    pub state: u32,
}
pub type BlockLevelEvents = Arc<dyn Fn(BlockLevelChange) -> Option<u32> + Send + Sync>;
pub type AbsorbedBlocks = Vec<([i32; 3], u32)>;
pub type SpongeAbsorbEvents = Arc<
    dyn Fn(crate::level::BuiltinDimension, [i32; 3], AbsorbedBlocks) -> Option<AbsorbedBlocks>
        + Send
        + Sync,
>;

#[derive(Clone, Copy, Debug)]
pub struct BlockDamageEvent {
    pub player: GameplayActor,
    pub pos: [i32; 3],
    pub face: u8,
    pub instant: bool,
}
pub type BlockDamageEvents = Arc<dyn Fn(BlockDamageEvent) -> Option<bool> + Send + Sync>;
pub type BlockDamageAbortEvents = Arc<dyn Fn(GameplayActor, [i32; 3]) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemLifecycle {
    Spawn,
    Despawn,
    Merge { target: i32 },
}
pub type ItemLifecycleEvents = Arc<dyn Fn(GameplayActor, ItemLifecycle) -> bool + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerAction {
    InteractEntity {
        target: i32,
        offhand: bool,
    },
    InteractAtEntity {
        target: i32,
        offhand: bool,
        hit: [f64; 3],
    },
    ArmSwing {
        offhand: bool,
    },
    Jump {
        from: PlayerLocation,
        to: PlayerLocation,
    },
}
pub type PlayerActionEvents = Arc<dyn Fn(GameplayActor, PlayerAction) -> bool + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerNotice {
    Locale(String),
    MainHand(u8),
    Track { target: i32, cancelled: Cell<bool> },
    Untrack { target: i32 },
    ClientTickEnd,
}

impl PlayerNotice {
    /// Veto the proposed pairing during the viewer's owner callback.
    pub fn cancel_tracking(&self) {
        if let Self::Track { cancelled, .. } = self {
            cancelled.set(true);
        }
    }

    pub(super) fn tracking_allowed(&self) -> bool {
        !matches!(self, Self::Track { cancelled, .. } if cancelled.get())
    }
}
pub type PlayerNoticeEvents = Arc<dyn Fn(GameplayActor, &PlayerNotice) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityNotice {
    Pose(u8),
    Remove(RemovalCause),
    VehicleBlockCollision([i32; 3]),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalCause {
    Despawn,
    Merge,
    Plugin,
    Discard,
}
pub type EntityNoticeEvents = Arc<dyn Fn(GameplayActor, EntityNotice) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnockbackCause {
    Damage,
    Attack,
    Explosion,
    ShieldBlock,
    Sweep,
}
#[derive(Clone, Copy, Debug)]
pub struct KnockbackEvent {
    pub entity: GameplayActor,
    pub cause: KnockbackCause,
    pub force: f64,
    pub raw: [f64; 3],
    pub velocity: [f64; 3],
    /// Proposed change relative to the current velocity.
    pub result: [f64; 3],
    pub attacker: Option<i32>,
}
pub type KnockbackEvents = Arc<dyn Fn(KnockbackEvent) -> Option<[f64; 3]> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReloadCause {
    Command,
    Plugin,
}
pub type ResourcesReloadedEvents = Arc<dyn Fn(ReloadCause) + Send + Sync>;

#[derive(Clone, Debug)]
pub struct MobDamageEvent {
    pub world: crate::level::BuiltinDimension,
    pub entity: [u8; 16],
    pub amount: f32,
    pub cause: String,
    pub attacker: Option<[u8; 16]>,
    pub projectile: Option<[u8; 16]>,
    pub projectile_kind: Option<String>,
}

/// None or an invalid amount cancels the hit before any effects.
pub type MobDamageEvents = Arc<dyn Fn(MobDamageEvent) -> Option<f32> + Send + Sync>;

#[derive(Clone, Debug)]
pub struct ServerListPingEvent {
    pub motd: String,
    pub max_players: u32,
    pub online_players: u32,
}

/// None preserves the live description and capacity.
pub type ServerListPingEvents =
    Arc<dyn Fn(ServerListPingEvent) -> Option<(String, u32)> + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct ChunkLifecycleEvent {
    pub world: crate::level::BuiltinDimension,
    pub chunk: ChunkPos,
    pub loaded: bool,
    /// Whether this load generated the chunk, or this unload retains it for saving.
    pub flag: bool,
}

pub type ChunkLifecycleEvents = Arc<dyn Fn(ChunkLifecycleEvent) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerChunkEvent {
    pub player: i32,
    pub world: crate::level::BuiltinDimension,
    pub chunk: ChunkPos,
    pub loaded: bool,
}

pub type PlayerChunkEvents = Arc<dyn Fn(PlayerChunkEvent) + Send + Sync>;

pub type WorldSaveEvents = Arc<dyn Fn(crate::level::BuiltinDimension) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ContainerAction {
    Open = 0,
    Close = 1,
    Drag = 2,
    Craft = 3,
    PrepareCraft = 4,
    PrepareAnvil = 5,
    PrepareSmithing = 6,
    PrepareGrindstone = 7,
    PrepareEnchant = 9,
    Enchant = 10,
    FurnaceBurn = 11,
    FurnaceSmelt = 12,
    FurnaceStart = 13,
    FurnaceExtract = 14,
    Brew = 15,
    BrewingFuel = 16,
    BrewingStart = 19,
    Creative = 18,
    Smith = 20,
    PrepareResult = 21,
    ItemCrafted = 22,
    LockCheck = 23,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContainerEvent<'a> {
    pub action: ContainerAction,
    pub player: Option<i32>,
    pub world: crate::level::BuiltinDimension,
    pub pos: [i32; 3],
    pub aux1: i32,
    pub aux2: i32,
    pub metadata: &'a str,
}

/// False vetoes a cancelable action before its staged changes are committed.
pub type ContainerEvents = Arc<dyn Fn(ContainerEvent<'_>) -> bool + Send + Sync>;

// The container callback is synchronous and returns a veto only. Scope
// editable stacks to the owner call, including nested event dispatches.
struct InventoryProposal {
    player: i32,
    action: ContainerAction,
    old: Option<Item>,
    cursor: Option<Item>,
    slots: Vec<(u8, Item)>,
}

thread_local! {
    static PROPOSAL: std::cell::Cell<Option<InventoryProposal>> = const { std::cell::Cell::new(None) };
}

// Proposal state belongs to this synchronous owner call, including reentrant
// plugin dispatch. The handler signature remains compatible with veto-only hooks.
pub struct LockCheck {
    pub key: Option<Item>,
    /// None evaluates the lock normally. Explicit decisions take precedence
    /// over both the key and the spectator bypass.
    pub allowed: Option<bool>,
    pub message: Option<Vec<u8>>,
    pub sound: Option<(String, u8, f32, f32)>,
}

pub struct EnchantChange {
    pub item: Item,
    pub lapis: Option<Item>,
    pub seed: i32,
    pub offers: [crate::enchanting::Offer; 3],
    pub cost: i32,
    pub enchantments: Vec<crate::enchanting::Enchantment>,
}

#[derive(Default)]
pub struct ContainerChanges {
    pub enchant: Option<EnchantChange>,
    pub lock: Option<LockCheck>,
    /// Workstations supply the ordered inputs and a single editable result.
    /// The value carries the level cost for an anvil.
    pub machine: crate::furnace::MachineChange,
    pub registry: Option<Arc<crate::registry::RegistrySnapshot>>,
    pub title: Option<Vec<u8>>,
}

thread_local! {
    static CHANGES: Cell<Option<(ContainerAction, Option<i32>, ContainerChanges)>> = const { Cell::new(None) };
}

impl ContainerEvent<'_> {
    // Result removal has committed. Only the XP proposal is editable, and
    // a rejected exchange leaves this recipe's original roll intact.
    pub(super) fn extraction_experience(
        handler: &ContainerEvents,
        registry: &Arc<crate::registry::RegistrySnapshot>,
        player: i32,
        world: crate::level::BuiltinDimension,
        pos: [i32; 3],
        taken: &Item,
        xp: i32,
    ) -> i32 {
        let event = ContainerEvent {
            action: ContainerAction::FurnaceExtract,
            player: Some(player),
            world,
            pos,
            aux1: i32::from(taken.count),
            aux2: xp,
            metadata: &taken.id,
        };
        let changes = ContainerChanges {
            machine: crate::furnace::MachineChange::new(xp, &[Some(taken.clone())]),
            registry: Some(registry.clone()),
            ..Default::default()
        };
        event
            .dispatch(handler, changes)
            .map_or(xp, |reply| reply.machine.value)
    }

    pub(super) fn process(
        self,
        handler: &ContainerEvents,
        registry: &Arc<crate::registry::RegistrySnapshot>,
        change: &mut crate::furnace::MachineChange,
    ) -> bool {
        let proposal = ContainerChanges {
            machine: std::mem::take(change),
            registry: Some(registry.clone()),
            ..Default::default()
        };
        let Some(reply) = self.dispatch(handler, proposal) else {
            return false;
        };
        *change = reply.machine;
        for result in change.results.iter().flatten() {
            let Ok(limit) = crate::furnace::stack_limit(result, registry) else {
                return false;
            };
            change.limit = limit;
        }
        true
    }

    pub(super) fn dispatch(
        self,
        handler: &ContainerEvents,
        changes: ContainerChanges,
    ) -> Option<ContainerChanges> {
        struct Restore(Option<(ContainerAction, Option<i32>, ContainerChanges)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CHANGES.set(self.0.take());
            }
        }
        let _restore = Restore(CHANGES.replace(Some((self.action, self.player, changes))));
        if !handler(self) {
            return None;
        }
        Some(CHANGES.take()?.2)
    }

    pub fn edit_changes(self, edit: impl FnOnce(&mut ContainerChanges) -> bool) -> bool {
        let Some((action, player, mut changes)) = CHANGES.take() else {
            return false;
        };
        let accepted = action == self.action && player == self.player && edit(&mut changes);
        CHANGES.set(Some((action, player, changes)));
        accepted
    }

    pub(super) fn propose(
        self,
        handler: &ContainerEvents,
        old: Option<Item>,
        cursor: Option<Item>,
        slots: Vec<(u8, Item)>,
    ) -> Option<Option<Item>> {
        struct Restore(Option<InventoryProposal>);
        impl Drop for Restore {
            fn drop(&mut self) {
                PROPOSAL.set(self.0.take());
            }
        }
        let _restore = Restore(PROPOSAL.replace(Some(InventoryProposal {
            player: self.player?,
            action: self.action,
            old,
            cursor,
            slots,
        })));
        if !handler(self) {
            return None;
        }
        Some(PROPOSAL.take()?.cursor)
    }

    /// During a drag, inspect the original cursor and proposed raw slots.
    /// During a creative edit the original stack is the target slot.
    /// Returning None vetoes the action. Some(None) clears the stack.
    pub fn edit_inventory(
        self,
        edit: impl FnOnce(Option<&Item>, Option<&Item>, &[(u8, Item)]) -> Option<Option<Item>>,
    ) -> bool {
        let Some(mut proposal) = PROPOSAL.take() else {
            return false;
        };
        let accepted = if self.player == Some(proposal.player)
            && self.action == proposal.action
            && let Some(next) = edit(
                proposal.old.as_ref(),
                proposal.cursor.as_ref(),
                &proposal.slots,
            ) {
            proposal.cursor = next;
            true
        } else {
            false
        };
        PROPOSAL.set(Some(proposal));
        accepted
    }
}

mod raid;
pub use raid::{RaidAction, RaidEvent, RaidEvents, RaidStatus};
mod warden;
pub use warden::{WardenAngerEvent, WardenAngerEvents};
mod witch;
pub use witch::{WitchAction, WitchEvent, WitchEvents};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MobPortalAction {
    Inside,
    Enter,
    Transfer,
    Post,
}

pub enum PortalActor {
    Mob,
    Item(Box<crate::drops::GroundItem>),
    Orb(Box<crate::experience::Orb>),
    Projectile(Box<BottleImpact>),
    Bullet {
        shooter: [u8; 16],
        target: Option<[u8; 16]>,
        ticks: i32,
        left_owner: bool,
    },
    DragonFireball {
        shooter: [u8; 16],
        ticks: i32,
        left_owner: bool,
    },
    Vehicle(VehicleSnapshot),
    Tnt {
        source: Option<[u8; 16]>,
        fuse: i32,
        incendiary: bool,
        yield_radius: f32,
    },
    Falling {
        state: BlockState,
        start: [i32; 3],
        ticks: i32,
    },
    Stand {
        fire: i16,
        appearance: crate::player_data::StandAppearance,
        equipment: Arc<[Option<Item>; 6]>,
    },
}

pub struct MobPortalEvent {
    pub action: MobPortalAction,
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub actor: PortalActor,
    pub origin: PlayerLocation,
    /// The entry location for gateway contact, then the requested landing
    /// for the asynchronous teleport and its completion.
    pub gateway: Option<PlayerLocation>,
    pub end: bool,
    pub from: crate::level::BuiltinDimension,
    pub to: crate::level::BuiltinDimension,
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct MobPortalDecision {
    pub to: crate::level::BuiltinDimension,
    /// Coordinate edits are available only on gateway teleport events.
    pub destination: Option<PlayerLocation>,
}

/// Transfer may change the destination. Inside, Enter and Transfer
/// honour cancellation (None), while Post is notification only.
pub type MobPortalEvents = Arc<dyn Fn(MobPortalEvent) -> Option<MobPortalDecision> + Send + Sync>;

/// The criterion event can deny credit. The completion event may change
/// the announcement, encoded as a network text component.
pub enum AdvancementDecision {
    Default,
    Cancel,
    Message(Vec<u8>),
}
pub type AdvancementEvents =
    Arc<dyn Fn(i32, &str, Option<&str>) -> AdvancementDecision + Send + Sync>;

/// Increment approval by actor id, namespaced stat type, value key, old and new count.
pub type StatisticEvents = Arc<dyn Fn(i32, &str, &str, i32, i32) -> bool + Send + Sync>;

/// CraftEventFactory.handleStatisticsIncrease skips these frequent custom stats.
/// Filter before scheduling an owner callback, including in plugin-backed play.
pub fn statistic_event_needed(kind: &str, key: &str) -> bool {
    kind != "minecraft:custom"
        || !matches!(
            key,
            "minecraft:fall_one_cm"
                | "minecraft:boat_one_cm"
                | "minecraft:climb_one_cm"
                | "minecraft:walk_on_water_one_cm"
                | "minecraft:walk_under_water_one_cm"
                | "minecraft:fly_one_cm"
                | "minecraft:horse_one_cm"
                | "minecraft:minecart_one_cm"
                | "minecraft:pig_one_cm"
                | "minecraft:play_time"
                | "minecraft:swim_one_cm"
                | "minecraft:walk_one_cm"
                | "minecraft:sprint_one_cm"
                | "minecraft:crouch_one_cm"
                | "minecraft:time_since_death"
                | "minecraft:sneak_time"
                | "minecraft:total_world_time"
                | "minecraft:time_since_rest"
                | "minecraft:aviate_one_cm"
                | "minecraft:strider_one_cm"
                | "minecraft:happy_ghast_one_cm"
                | "minecraft:nautilus_one_cm"
        )
}

/// Resolver order: pushed blocks, then broken blocks. Neither list is mutable.
pub struct PistonEvent {
    pub owner: Arc<TickWorld>,
    pub pos: [i32; 3],
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub extending: bool,
    pub direction: usize,
    pub blocks: Vec<[i32; 3]>,
}
pub type PistonEvents = Arc<dyn Fn(PistonEvent) -> bool + Send + Sync>;

/// Paper BlockBreakBlockEvent fires once per popped block after the
/// piston event. Only the block's loot and experience can be replaced.
pub struct PistonBreakEvent {
    pub owner: Arc<TickWorld>,
    pub pos: [i32; 3],
    pub piston: [i32; 3],
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub drops: Vec<Item>,
    pub experience: i32,
}
pub type PistonBreakEvents =
    Arc<dyn Fn(PistonBreakEvent) -> Option<(Vec<Item>, i32)> + Send + Sync>;

#[derive(Clone)]
pub enum PlateEntity {
    Vehicle(crate::play::VehicleSnapshot),
    Arrow(Box<crate::play::ArrowSource>),
    Stand(Box<PickTarget>),
    Primed(TntSource, Option<[u8; 16]>),
    Falling {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        state: u32,
        start: [i32; 3],
        ticks: i32,
    },
    Player(i32),
    Mob(i32, HitMob),
    Item(Box<GroundItem>),
    Orb(Box<crate::experience::Orb>),
}

/// GenericGameEvent at the source, then BlockReceiveGameEvent at each
/// applicable listener. None cancels, a generic reply can adjust the radius.
pub struct GameEvent {
    pub origin: [f64; 3],
    pub pos: [i32; 3],
    pub name: &'static str,
    pub source: Option<PlateEntity>,
    pub listener: bool,
    pub cancelled: bool,
    pub radius: i32,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}
pub type GameEvents = Arc<dyn Fn(GameEvent) -> Option<i32> + Send + Sync>;

/// EntityPotentSulfurLaunchEvent observes the launch before velocity changes.
pub struct GeyserEvent {
    pub pos: [i32; 3],
    pub source: [i32; 3],
    pub entity: PlateEntity,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type GeyserEvents = Arc<dyn Fn(GeyserEvent) + Send + Sync>;

pub struct PlateEvent {
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
    pub inside: bool,
    pub entity: PlateEntity,
}
pub type PlateEvents = Arc<dyn Fn(PlateEvent) -> bool + Send + Sync>;

/// Tame or recolor on the player's initiative, or toggle the sitting pose
/// on the animal's own tick. The current pose is distinct from its orders.
pub struct WolfEvent {
    pub player: Option<[u8; 16]>,
    pub entity: i32,
    pub mob: HitMob,
    pub owner_uuid: Option<[u8; 16]>,
    pub collar: u8,
    pub baby: bool,
    pub seated: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
/// None as input requests taming, Some(color) proposes dyeing the collar.
/// A None reply vetoes the change. The approved color is used only for dye.
pub type WolfEvents = Arc<dyn Fn(WolfEvent, Option<u8>) -> Option<u8> + Send + Sync>;
pub type WolfSitEvents = Arc<dyn Fn(WolfEvent) -> bool + Send + Sync>;

pub type HorseEvents = Arc<dyn Fn(HorseEvent) -> bool + Send + Sync>;

/// Returning None vetoes attachment, player release or distance snapping.
/// A vanished holder or animal must unlink regardless of the drop decision.
pub type LeashEvents = Arc<dyn Fn(LeashEvent) -> Option<bool> + Send + Sync>;

pub struct LeashEvent {
    /// The animal endpoint, including the prior holder on a transfer.
    pub holder_mob: Option<(i32, HitMob)>,
    pub knot: Option<LeashKnot>,
    pub entity: i32,
    pub mob: HitMob,
    pub player: i32,
    pub holder: i32,
    pub hand: u8,
    /// 0 attach, 1 player release, 2 distance, 3 holder gone, 4 animal gone.
    pub cause: u8,
    pub drop_lead: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone, Copy, Debug)]
pub struct LeashKnot {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub pos: [i32; 3],
}

pub type KnotEvents = Arc<dyn Fn(KnotEvent) -> bool + Send + Sync>;

pub struct MobDeathEvent<'a> {
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
    pub entity: i32,
    pub uuid: [u8; 16],
    pub damage_type: &'static str,
    pub attacker: Option<i32>,
    pub projectile: Option<i32>,
    pub drops: &'a [Item],
    pub experience: i32,
}

pub enum MobDeathDecision {
    Revive(f64),
    Drop { items: Vec<Item>, experience: i32 },
}

pub type MobDeathEvents = Arc<dyn Fn(MobDeathEvent<'_>) -> Option<MobDeathDecision> + Send + Sync>;

pub type ArmorStandEvents = Arc<dyn Fn(ArmorStandEvent<'_>) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct TradeEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub profession: &'static str,
    pub biome: &'static str,
    pub level: i32,
    pub player: i32,
    /// 0 acquire, 1 purchase, 2 select, 3 replenish.
    pub action: u8,
    pub offer: crate::trading::Offer,
    /// Wandering trader's despawn delay and optional navigation target.
    pub wandering: Option<(i32, Option<[i32; 3]>)>,
    pub selection: Option<Box<crate::menu::TradeSelection>>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone, Default)]
pub struct TradeReply {
    pub increase_uses: bool,
    pub reward_exp: bool,
    pub selection_cancelled: bool,
    /// The callback's transaction recipe. A replacement purchase recipe is detached from stock.
    pub recipe: Option<(crate::trading::Offer, bool)>,
    pub menu: crate::menu::EventMenuEdits,
    pub offers: Option<Vec<crate::trading::Offer>>,
}

pub type TradeEvents = Arc<dyn Fn(TradeEvent) -> Option<TradeReply> + Send + Sync>;

pub(super) enum TradeAction {
    Open {
        entity: i32,
        level: i32,
        hero: i32,
        main: bool,
    },
    Feedback {
        merchant: Box<crate::menu::Merchant>,
        ready: bool,
    },
    Select {
        merchant: Box<crate::menu::Merchant>,
        selection: Box<crate::menu::TradeSelection>,
        hero: i32,
    },
    Buy {
        merchant: Box<crate::menu::Merchant>,
        indices: Vec<usize>,
        payment: [Option<Item>; 2],
        hero: i32,
    },
}

pub(super) enum TradeOutcome {
    Rejected,
    Unhappy,
    Selected,
    Selection(Box<crate::menu::Merchant>, bool, crate::menu::EventMenuEdits),
    Stock(Box<crate::menu::Merchant>),
    Purchased(Box<crate::menu::Merchant>, usize, [Option<Item>; 2]),
}

#[derive(Clone, Copy, Debug)]
pub enum StandCause<'a> {
    Player,
    Fire([i32; 3]),
    Campfire([i32; 3]),
    Lava([i32; 3]),
    Burning,
    Void,
    Explosion,
    RespawnBlock([i32; 3], u32),
    Creeper(super::CreeperSource),
    Arrow(&'a ArrowSource),
    Fireball(&'a FireballHit),
    Wind(&'a WindContact),
    Crystal {
        entity: i32,
        uuid: [u8; 16],
        center: [f64; 3],
        base: bool,
        attacker: i32,
    },
}

pub struct StandDeath {
    pub drops: Vec<Item>,
    pub experience: i32,
}

pub struct ArmorStandEvent<'a> {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub armor: [Option<Item>; 4],
    pub hands: [Option<Item>; 2],
    /// Only initial placement commits changes to this appearance.
    pub appearance: &'a mut crate::player_data::StandAppearance,
    pub health: f32,
    pub fire_ticks: i16,
    pub cause: StandCause<'a>,
    /// Only a combustion callback may change this duration, in seconds.
    pub duration: Option<&'a mut f32>,
    /// An environmental event has no acting player (-1).
    pub player: i32,
    pub hand: u8,
    /// Placement, manipulation, damage, death, block ignition, generic ignition.
    pub action: u8,
    pub held: Option<Item>,
    pub slot: u8,
    pub face: u8,
    pub pos: [i32; 3],
    pub damage: f32,
    pub death: Option<&'a mut StandDeath>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct KnotEvent {
    pub knot: LeashKnot,
    /// 0 place, 1 physics, 2 obstruction, 3 player break.
    pub cause: u8,
    pub player: i32,
    pub hand: u8,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct HorseEvent {
    pub player: [u8; 16],
    pub entity: i32,
    pub horse: HitMob,
    pub owner_uuid: Option<[u8; 16]>,
    pub tamed: bool,
    pub saddled: bool,
    pub temper: i32,
    pub max_temper: i32,
    /// A horse jump or a camel's requested posture. Both are None for taming.
    pub jump: Option<f32>,
    pub sit: Option<bool>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// None vetoes the action. Only CAUGHT_FISH consumes the returned XP.
pub type FishingEvents = Arc<dyn Fn(FishingEvent) -> Option<i32> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FishingState {
    pub wait: i32,
    pub approach: i32,
    pub wait_range: [i32; 2],
    pub lure_range: [i32; 2],
    pub lure_angle: [f32; 2],
    pub distance: f32,
    pub influences: u8,
    pub bite_chance: f64,
}

impl Default for FishingState {
    fn default() -> Self {
        Self {
            wait: 0,
            approach: 0,
            wait_range: [100, 600],
            lure_range: [20, 80],
            lure_angle: [0., 360.],
            distance: 32.,
            influences: 7,
            bite_chance: -1.,
        }
    }
}

impl FishingState {
    pub fn words(self) -> [i32; 12] {
        let chance = self.bite_chance.to_bits();
        [
            self.wait,
            self.approach,
            self.wait_range[0],
            self.wait_range[1],
            self.lure_range[0],
            self.lure_range[1],
            self.lure_angle[0].to_bits() as i32,
            self.lure_angle[1].to_bits() as i32,
            self.distance.to_bits() as i32,
            i32::from(self.influences),
            (chance >> 32) as i32,
            chance as i32,
        ]
    }

    pub fn parse(fields: &mut std::str::SplitWhitespace<'_>) -> Option<Self> {
        let mut next = || fields.next()?.parse::<i32>().ok();
        let wait = next()?;
        let approach = next()?;
        let wait_range = [next()?, next()?];
        let lure_range = [next()?, next()?];
        let lure_angle = [next()?, next()?].map(|bits| f32::from_bits(bits as u32));
        let distance = f32::from_bits(next()? as u32);
        let influences = u8::try_from(next()?).ok()?;
        let bite_chance = f64::from_bits((u64::from(next()? as u32) << 32) | u64::from(next()? as u32));
        (wait_range[0] >= 0
            && wait_range[0] <= wait_range[1]
            && lure_range[0] >= 0
            && lure_range[0] <= lure_range[1]
            && lure_angle.iter().all(|n| n.is_finite())
            && lure_angle[0] <= lure_angle[1]
            && distance.is_finite()
            && distance > 0.
            && influences <= 7
            && (bite_chance == -1. || (0. ..=1.).contains(&bite_chance)))
            .then_some(Self {
                wait,
                approach,
                wait_range,
                lure_range,
                lure_angle,
                distance,
                influences,
                bite_chance,
            })
    }
}

#[derive(Default)]
pub struct FishingReply {
    pub state: Option<FishingState>,
    pub target: Option<i32>,
    pub pulls: Vec<i32>,
    pub reset: bool,
    pub enter_lure: bool,
}

impl FishingReply {
    pub fn read_edits(&mut self, mut fields: std::str::SplitWhitespace<'_>) -> Option<()> {
        let target = fields.next()?.parse::<i32>().ok()?;
        if target < -1 {
            return None;
        }
        self.target = (target >= 0).then_some(target);
        match fields.next()? {
            "0" => {}
            "1" => self.reset = true,
            "2" => self.enter_lure = true,
            _ => return None,
        }
        self.state = Some(FishingState::parse(&mut fields)?);
        for field in fields {
            let target = field.parse::<i32>().ok()?;
            if target <= 0 || self.pulls.len() >= 32 {
                return None;
            }
            self.pulls.push(target);
        }
        Some(())
    }
}

pub struct FishingEvent {
    pub player: [u8; 16],
    pub hand: Option<u32>,
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub open_water: bool,
    pub biting: bool,
    pub bobbing: bool,
    pub wait: i32,
    pub approach: i32,
    pub state: FishingState,
    pub hooked: i32,
    pub nibble: i32,
    pub action: FishingAction,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
    pub(crate) edits: Arc<std::sync::Mutex<FishingReply>>,
}

impl FishingEvent {
    pub fn edit(&self, reply: FishingReply) {
        *self.edits.lock().unwrap() = reply;
    }
}

pub enum FishingAction {
    Fishing,
    Launch,
    Lured,
    Bite,
    FailedAttempt,
    CaughtFish { item: Box<GroundItem>, xp: i32 },
    HitPlayer(i32),
    HitItem(Box<GroundItem>),
    HitMob(i32, HitMob),
    CaughtPlayer(i32),
    CaughtItem(Box<GroundItem>),
    CaughtMob(i32, HitMob),
    InGround,
    ReelIn,
}

/// Villager firework launches and FireworkExplodeEvent for free rockets.
/// When the source leaves the region, shooter is zero and its UUID is retained.
pub type FireworkEvents =
    Arc<dyn Fn(FireworkEvent) -> Option<crate::play::LaunchEdit> + Send + Sync>;

pub struct FireworkEvent {
    pub launch: bool,
    pub rocket: FireworkSource,
    pub shooter: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// A lingering impact allocates the entity before the event. The owner
/// publishes it only when the listener result permits creation.
#[derive(Clone, Copy, Debug)]
pub struct CloudProposal {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pos: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudTuning {
    pub radius: f32,
    pub radius_on_use: f32,
    pub radius_per_tick: f32,
    pub duration: i32,
    pub duration_on_use: i32,
    pub wait: i32,
    pub delay: i32,
}

pub struct CloudApplyReply {
    pub targets: Vec<i32>,
    pub cancelled: bool,
    pub removed: bool,
    pub tuning: Option<CloudTuning>,
    pub particle: Option<crate::nbt::Compound>,
}

pub type CloudApplyEvents = Arc<dyn Fn(CloudApplyEvent) -> Option<CloudApplyReply> + Send + Sync>;

pub struct CloudApplyEvent {
    pub cloud: CloudProposal,
    pub age: i32,
    pub tuning: CloudTuning,
    pub particle: Option<Vec<u8>>,
    pub shooter: Option<[u8; 16]>,
    pub dragon_breath: bool,
    pub creeper: bool,
    pub custom_color: Option<i32>,
    /// Empty for a creeper cloud or a potion with no base potion.
    pub potion: String,
    pub custom_effects: Vec<crate::brewing::Effect>,
    pub targets: Vec<i32>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// WaterBottleSplashEvent runs independently of the ordinary or lingering
/// splash event. Proposals use the players captured by the impact owner.
pub type PotionSplashEvents = Arc<dyn Fn(PotionSplashEvent) -> PotionSplashReply + Send + Sync>;

pub enum PotionHit {
    Block([i32; 3], usize),
    Entity(i32),
}

/// The event returns a signed XP amount and an independent audiovisual flag.
/// ThrownExperienceBottle.onHit does not consult the inherited cancel flag.
pub type XpBottleEvents = Arc<dyn Fn(BottleImpact, i32) -> (i32, bool) + Send + Sync>;

/// Before any item-specific impact, false suppresses an entity hit.
/// A block veto only suppresses BlockState.onProjectileHit in Canvas.
pub type ProjectileHitEvents = Arc<dyn Fn(BottleImpact, Option<HitMob>) -> bool + Send + Sync>;

/// A gateway contact needs the projectile's live actor, not a hit on a
/// solid face. None destination denotes inside/enter, Some denotes the
/// cancellable async teleport before exit-height adjustment.
pub type GatewayEvents = Arc<dyn Fn(GatewayEvent) -> Option<[f64; 3]> + Send + Sync>;

pub struct GatewayEvent {
    pub impact: BottleImpact,
    pub pos: [i32; 3],
    pub destination: Option<[f64; 3]>,
    pub can_enter: bool,
}

/// BellRingEvent is cancellable for a player, a projectile's player owner,
/// a villager raising the alarm, or an unowned ring such as a redstone edge.
pub struct BellEvent {
    pub pos: [i32; 3],
    pub face: usize,
    pub player: Option<(i32, [u8; 16])>,
    pub villager: Option<(i32, HitMob)>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type BellEvents = Arc<dyn Fn(BellEvent) -> bool + Send + Sync>;

/// TargetHitEvent follows a permitted block hit, before checking for a
/// pending reset. None cancels. Zero is a valid edited output.
pub type TargetHitEvents = Arc<dyn Fn(BottleImpact, u8) -> Option<u8> + Send + Sync>;

/// EntityShootBowEvent followed by ProjectileLaunchEvent. Return the final
/// velocity, or None if the arrow must not enter the world.
pub struct ArrowEvent {
    pub arrow: ArrowSource,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type ArrowEvents = Arc<dyn Fn(ArrowEvent) -> Option<crate::play::LaunchEdit> + Send + Sync>;

pub struct ArrowPickupEvent {
    pub arrow: ArrowSource,
    pub actor: i32,
    pub dropped: Box<GroundItem>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type ArrowPickupEvents = Arc<dyn Fn(ArrowPickupEvent) -> Option<Item> + Send + Sync>;

pub struct SmallFireballEvent {
    pub projectile: FireballHit,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type SmallFireballEvents =
    Arc<dyn Fn(SmallFireballEvent) -> Option<crate::play::LaunchEdit> + Send + Sync>;
pub type FireballPrimeEvents = Arc<dyn Fn(SmallFireballEvent) -> Option<(f32, bool)> + Send + Sync>;

/// EntitySpawnEvent applies independently to each grounded fang in a cast.
pub type FangSpawnEvents = Arc<dyn Fn(FangSpawnEvent) -> bool + Send + Sync>;

pub struct FangSpawnEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub caster: i32,
    pub mob: HitMob,
    pub delay: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type CompostEvents = Arc<dyn Fn(CompostEvent) -> Option<i32> + Send + Sync>;

pub struct CompostEvent {
    pub pos: [i32; 3],
    pub item: crate::player_data::Item,
    pub layers: i32,
    /// No actor for automation. A player has a login ID only, a villager
    /// carries its immutable entity snapshot as well.
    pub actor: Option<(i32, Option<HitMob>)>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type SpellEvents = Arc<dyn Fn(SpellEvent) -> bool + Send + Sync>;

pub struct SpellEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub spell: &'static str,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitMob {
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
}

pub type MobResurrectEvents = Arc<dyn Fn(MobResurrectEvent) -> bool + Send + Sync>;

pub struct MobResurrectEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub hand: Option<u32>,
    pub item: Option<Item>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone)]
pub enum PickTarget {
    Block([i32; 3]),
    Mob(i32, HitMob),
    Vehicle(VehicleSnapshot),
    Knot(LeashKnot),
    Painting(DecorationTarget),
    Cushion {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        stack: Item,
        passenger: Option<i32>,
    },
    Frame {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        glow: bool,
        pos: [i32; 3],
        face: u8,
        rotation: u8,
        item: Option<Item>,
    },
    Crystal {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        showing_base: bool,
    },
    Stand {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        health: f32,
        fire: i16,
        appearance: crate::player_data::StandAppearance,
        equipment: Arc<[Option<Item>; 6]>,
    },
}

/// The client supplies just a target. Slots and item are resolved by the
/// server, and only the target hotbar slot and source slot are mutable.
pub struct PickEvent {
    pub player: [u8; 16],
    pub target: PickTarget,
    pub item: Item,
    pub include_data: bool,
    pub target_slot: i32,
    pub source_slot: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type PickEvents = Arc<dyn Fn(PickEvent) -> Option<(i32, i32)> + Send + Sync>;

/// Damage can arrive on the target connection after projectile removal.
#[derive(Clone, Debug, PartialEq)]
pub struct WindContact {
    pub id: i32,
    pub uuid: [u8; 16],
    pub owner: i32,
    pub shooter: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub breeze: bool,
    pub shooter_mob: Option<HitMob>,
    pub ticks: i32,
    pub left_shooter: bool,
}

/// A Breeze shot or delayed projectile from an ominous item spawner. The
/// latter has no shooter until after ProjectileLaunchEvent.
pub struct WindLaunchEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub item: Item,
    pub shooter: Option<(i32, HitMob)>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type WindLaunchEvents =
    Arc<dyn Fn(WindLaunchEvent) -> Option<crate::play::LaunchEdit> + Send + Sync>;

/// ExplosionPrimeEvent follows any direct hit, and also runs on expiry.
pub struct WindPrimeEvent {
    pub projectile: WindLaunchEvent,
    pub breeze: bool,
    pub shooter_id: i32,
    pub shooter_uuid: Option<[u8; 16]>,
    pub ticks: i32,
    pub left_shooter: bool,
    pub radius: f32,
}
pub type WindPrimeEvents = Arc<dyn Fn(WindPrimeEvent) -> Option<f32> + Send + Sync>;

pub struct StandTarget {
    pub appearance: crate::player_data::StandAppearance,
    pub equipment: Arc<[Option<Item>; 6]>,
    pub fire_ticks: i16,
}

pub struct BottleImpact {
    pub spit: bool,
    pub llama: Option<(i32, HitMob)>,
    pub snow_golem: Option<(i32, HitMob)>,
    pub vehicle: Option<VehicleSnapshot>,
    pub decoration: Option<DecorationTarget>,
    /// Additional data for a non-Mob living target on ProjectileHitEvent.
    pub stand: Option<StandTarget>,
    pub witch: Option<(i32, HitMob)>,
    pub rocket: Option<FireworkSource>,
    /// Present on wind charges. True for Breeze shots even if the shooter left.
    pub wind: Option<(bool, Option<HitMob>)>,
    pub arrow: Option<ArrowSource>,
    pub fireball: Option<FireballHit>,
    pub projectile: i32,
    pub uuid: [u8; 16],
    pub shooter: i32,
    pub shooter_uuid: Option<[u8; 16]>,
    pub left_shooter: bool,
    pub pose: crate::auxiliary::EntityPose,
    pub item: Item,
    pub ticks: i32,
    pub hit: PotionHit,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub struct PotionSplashEvent {
    pub impact: BottleImpact,
    pub cloud: Option<CloudProposal>,
    pub players: Vec<(i32, f64)>,
    pub extinguish: Vec<i32>,
}

#[derive(Default)]
pub struct PotionSplashReply {
    /// An approved water event permits block dousing. Either approval
    /// permits the ordinary splash sound and particle event.
    pub water: bool,
    pub potion: bool,
    pub create_cloud: bool,
    pub cloud_tuning: Option<CloudTuning>,
    pub cloud_particle: Option<crate::nbt::Compound>,
    pub players: Vec<(i32, f64)>,
    pub extinguish: Vec<i32>,
}

/// PlayerEggThrowEvent and ThrownEggHatchEvent run on the egg's owner
/// before placement, even when the natural roll yielded zero chicks.
/// Return the final chicken count. Zero suppresses hatching.
pub type EggHatchEvents = Arc<dyn Fn(EggHatchEvent) -> u8 + Send + Sync>;

pub struct EggHatchEvent {
    pub projectile: i32,
    pub uuid: [u8; 16],
    /// A disconnected or restored flight may have no active shooter ID.
    pub shooter: i32,
    pub shooter_uuid: Option<[u8; 16]>,
    pub left_shooter: bool,
    pub pose: crate::auxiliary::EntityPose,
    pub item: Item,
    pub ticks: i32,
    pub count: u8,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Pig and Strider are both Bukkit vehicles. The vehicle event precedes
/// its entity counterpart and a cancellable veto stops the sequence.
pub type RideEvents = Arc<dyn Fn(RideEvent) -> bool + Send + Sync>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RideAction {
    Create,
    Enter,
    Mount,
    Exit,
    Dismount,
}

pub struct RideEvent {
    pub action: RideAction,
    /// When absent the rider is the live player identified by entity_id.
    pub rider: Option<HitMob>,
    pub cancellable: bool,
    pub uuid: [u8; 16],
    pub entity_id: i32,
    pub animal_id: i32,
    pub animal_uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub saddled: bool,
    pub baby: bool,
    /// Rider order before the attempted change.
    pub passengers: Vec<i32>,
    /// A boat's non-player passenger, always last in the rider order.
    pub occupant: Option<HitMob>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Called with the actual candidate and both post-movement parents.
/// A cancelled breed returns None. Nonpositive XP only suppresses the orb.
pub type BreedEvents = Arc<dyn Fn(BreedEvent) -> Option<i32> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurtleAction {
    Home,
    Dig,
    Lay(i32),
}

pub struct TurtleEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub home: [i32; 3],
    pub has_egg: bool,
    pub pos: [i32; 3],
    pub action: TurtleAction,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// None vetoes the action. A lay listener may return a new egg count.
pub type TurtleEvents = Arc<dyn Fn(TurtleEvent) -> Option<i32> + Send + Sync>;

pub struct BatEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub awake: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type BatEvents = Arc<dyn Fn(BatEvent) -> bool + Send + Sync>;

pub struct PiglinBarterEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub input: Item,
    pub outcome: Vec<Item>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type PiglinBarterEvents = Arc<dyn Fn(PiglinBarterEvent) -> Option<Vec<Item>> + Send + Sync>;

pub struct PhantomEvent {
    pub player: i32,
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
/// None aborts this player's remaining group, Some(false) skips one phantom.
pub type PhantomEvents = Arc<dyn Fn(PhantomEvent) -> Option<bool> + Send + Sync>;

/// Frog and turtle fertilization has no live child entity.
pub type FertilizeEvents = Arc<dyn Fn(FertilizeEvent) -> Option<i32> + Send + Sync>;

pub struct FertilizeEvent {
    pub parent: HitMob,
    pub partner: HitMob,
    pub parent_id: i32,
    pub partner_id: i32,
    pub breeder: Option<[u8; 16]>,
    pub food: Option<Item>,
    pub experience: i32,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub struct BreedEvent {
    pub parent: HitMob,
    pub partner: HitMob,
    pub child: HitMob,
    pub parent_id: i32,
    pub partner_id: i32,
    pub child_id: i32,
    pub breeder: Option<[u8; 16]>,
    pub food: Option<Item>,
    pub experience: i32,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// InventoryCarrier.pickUpItem and BehaviorUtils.throwItem. A pickup veto
/// leaves both sides untouched. A cancelled throw still costs the split stack.
pub type VillagerItemEvents = Arc<dyn Fn(VillagerItemEvent) -> bool + Send + Sync>;

pub struct VillagerItemEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub biome: &'static str,
    pub profession: &'static str,
    pub level: i32,
    pub drop: bool,
    pub item: Box<GroundItem>,
    pub held: Option<Box<crate::player_data::Item>>,
    pub remaining: i32,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub type CareerEvents = Arc<dyn Fn(CareerEvent) -> Option<String> + Send + Sync>;

pub struct CareerEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub biome: &'static str,
    pub profession: &'static str,
    pub level: i32,
    pub kind: &'static str,
    pub next: &'static str,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type EnterHiveEvents = Arc<dyn Fn(EnterHiveEvent) -> bool + Send + Sync>;

pub struct EnterHiveEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub pos: [i32; 3],
    pub nectar: bool,
    pub baby: bool,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub type CureEffectEvents = Arc<dyn Fn(CureEffectEvent) -> Option<bool> + Send + Sync>;

pub struct CureEffectEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub kind: crate::effects::Kind,
    pub old: Option<crate::effects::Instance>,
    pub new: Option<crate::effects::Details>,
    pub will_override: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// EntityConstructEvent sees the unconsumed pattern, in column-major order.
pub type GolemEvents = Arc<dyn Fn(GolemEvent) -> bool + Send + Sync>;
pub struct GolemEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub blocks: Vec<[i32; 3]>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub type MobRegainEvents = Arc<dyn Fn(MobRegainEvent) -> Option<f64> + Send + Sync>;

/// Paper initially validates eligible targets and then asks about
/// destination sorting at the start and end of the interaction.
pub type CopperSortEvents = Arc<dyn Fn(CopperSortEvent) -> Option<bool> + Send + Sync>;
pub struct CopperSortEvent {
    pub validate: bool,
    pub entity: i32,
    pub mob: HitMob,
    pub held: Option<Item>,
    pub pos: [i32; 3],
    pub partner: Option<[i32; 3]>,
    pub slots: Vec<Option<Item>>,
    pub chunk: Arc<ChunkData>,
    pub partner_chunk: Option<Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub type ShearEntityEvents = Arc<dyn Fn(ShearEntityEvent) -> Option<Vec<Item>> + Send + Sync>;
pub struct ShearEntityEvent {
    pub dispenser: Option<([i32; 3], Arc<crate::registry::RegistrySnapshot>)>,
    pub player: i32,
    pub hand: u32,
    pub tool: Item,
    pub entity: i32,
    pub mob: HitMob,
    pub wool_color: u8,
    pub drops: Vec<Item>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct MobRegainEvent {
    pub player_created: bool,
    pub entity: i32,
    pub mob: HitMob,
    pub amount: f64,
    pub reason: &'static str,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Only eligible adult feeds reach EntityEnterLoveModeEvent. An event veto
/// spends the food. A failed dispatch (None) abandons the whole interaction.
pub type LoveEvents = Arc<dyn Fn(LoveEvent) -> Option<LoveReply> + Send + Sync>;

pub enum LoveReply {
    Cancel,
    Ticks(i32),
}

pub struct LoveEvent {
    pub uuid: [u8; 16],
    pub entity_id: i32,
    pub offhand: bool,
    pub food: Item,
    pub animal_id: i32,
    pub animal_uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub previous_ticks: i32,
    pub previous_cause: Option<[u8; 16]>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// PlayerMapFilledEvent runs on the owner with the original stack and a
/// newly allocated map. None keeps the created stack. The event has no veto.
pub type MapFilledEvents = Arc<dyn Fn([u8; 16], Item, Item) -> Option<Item> + Send + Sync>;

/// PlayerShearBlockEvent receives the pre-edit block and proposed loot.
/// None vetoes the interaction. An empty list still spends tool durability.
pub type ShearBlockEvents = Arc<dyn Fn(ShearBlockEvent) -> Option<Vec<Item>> + Send + Sync>;

pub struct ShearBlockEvent {
    pub uuid: [u8; 16],
    pub pos: [i32; 3],
    pub hand: u32,
    pub tool: Item,
    pub drops: Vec<Item>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// RIGHT_CLICK_BLOCK for supported block interactions. The item result
/// gates the later ItemStack.useOn fallback independently.
pub type BlockInteractEvents = Arc<dyn Fn(BlockInteractEvent) -> BlockUse + Send + Sync>;

pub struct BlockClick {
    pub pos: [i32; 3],
    pub face: usize,
    pub hand: u32,
    pub hit: [f64; 3],
    pub item: Option<Item>,
    pub spectator: bool,
    pub on_cooldown: bool,
    /// The held item has a use path independent of the clicked block.
    pub usable: bool,
    /// A use-item ray hit a block without a matching use-on dispatch.
    pub item_only: bool,
}

impl BlockClick {
    /// A bottle used in air has no clicked block. Its position anchors
    /// the event to a loaded chunk on the player's owner.
    pub const AIR_FACE: usize = 6;
}

pub struct BlockInteractEvent {
    pub uuid: [u8; 16],
    pub entity_id: i32,
    pub click: BlockClick,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockUse {
    pub deny_block: bool,
    pub deny_item: bool,
}

impl BlockUse {
    pub const DENY: Self = Self {
        deny_block: true,
        deny_item: true,
    };
}

/// The block owner supplies a count-one proposal before insertion, or the
/// whole stored stack for a menu action. None vetoes either operation.
pub type LecternInsertEvents = Arc<dyn Fn(LecternEvent) -> Option<Item> + Send + Sync>;
/// Return the requested page before clamping, or the old page for a take.
pub type LecternEvents = Arc<dyn Fn(LecternEvent) -> Option<i32> + Send + Sync>;

pub struct LecternEvent {
    pub uuid: [u8; 16],
    pub pos: [i32; 3],
    /// 0 insert, 1 previous page, 2 next page, 3 take. Direct jumps skip events.
    pub button: u32,
    pub page: i32,
    pub book: Item,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConversionReason {
    PiglinZombified,
    Frozen,
    Drowned,
    Cured,
    Infection,
    Metamorphosis,
    Lightning,
}

/// A transform veto retains the original. A subsequent spawn veto only
/// suppresses the candidate because Mob.convertTo still discards the source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConversionStage {
    Transform,
    Spawn,
}

pub type ConversionEvents = Arc<dyn Fn(ConversionEvent) -> bool + Send + Sync>;

pub struct ConversionEvent {
    pub stage: ConversionStage,
    pub reason: ConversionReason,
    pub original_id: i32,
    pub original: HitMob,
    pub converted_id: i32,
    pub converted: HitMob,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Paper CreeperIgniteEvent can edit the requested flag. None vetoes
/// either change. A power hook receives the bolt that struck this mob.
pub type CreeperEvents = Arc<dyn Fn(CreeperEvent) -> Option<bool> + Send + Sync>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreeperAction {
    Ignite,
    Power,
}

pub struct CreeperEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub powered: bool,
    pub ignited: bool,
    pub player: i32,
    pub action: CreeperAction,
    pub bolt: Option<(i32, [u8; 16], crate::auxiliary::EntityPose)>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Spawn reasons delivered by CreatureSpawnEvent for slimes and magma cubes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlimeSpawnReason {
    Command,
    Natural,
    SpawnerEgg,
    DispenseEgg,
    Spawner,
    PotionEffect,
    SlimeSplit,
}

/// Called for each newly created slime before publication. False discards
/// this candidate only, including when other siblings have been approved.
pub type SlimeSpawnEvents = Arc<dyn Fn(SlimeSpawnEvent) -> bool + Send + Sync>;

pub struct SlimeSpawnEvent {
    pub kind: &'static str,
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub size: u8,
    pub reason: SlimeSpawnReason,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// A shulker has found a destination. Approval returns the coordinates
/// before block rounding. The owner validates any redirect before use.
pub struct EntityTeleportEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub to: [f64; 3],
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}
pub type EntityTeleportEvents = Arc<dyn Fn(EntityTeleportEvent) -> Option<[f64; 3]> + Send + Sync>;

/// CreatureSpawnEvent for supported spawners, natural monsters and other
/// creature sources. A veto prevents the creature from being added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatureSpawnReason {
    Bucket,
    SpawnerEgg,
    DispenseEgg,
    Duplication,
    Rehydration,
    Spell,
    SilverfishBlock,
    Raid,
    Spawner,
    Natural,
    EnderPearl,
    NetherPortal,
    Lightning,
    Trap,
    Jockey,
    Mount,
    Breeding,
    Beehive,
    Default,
    BuildIronGolem,
    BuildSnowman,
    BuildWither,
    BuildCopperGolem,
    Reanimate,
    VillageDefense,
    VillageInvasion,
    Patrol,
    TrialSpawner,
    Egg,
    ShoulderEntity,
    Reinforcements,
}

/// Fired before CreatureSpawnEvent for a trial spawner candidate.
pub type TrialSpawnEvents = Arc<dyn Fn(TrialSpawnEvent) -> bool + Send + Sync>;

pub struct TrialSpawnEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub pos: [i32; 3],
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// Called before adding a new cursor. A veto still consumes the death XP.
pub type SculkBloomEvents = Arc<dyn Fn(SculkBloomEvent) -> Option<i32> + Send + Sync>;

pub struct SculkBloomEvent {
    pub pos: [i32; 3],
    pub charge: i32,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}

/// A veto is distinct from an approved empty list. State changes use no items,
/// and a display uses zero or one. Trial spawners share the dispense action.
pub type VaultEvents = Arc<dyn Fn(VaultEvent) -> Option<Vec<Item>> + Send + Sync>;

pub struct VaultEvent {
    pub pos: [i32; 3],
    pub player: Option<i32>,
    /// 0 state transition, 1 dispense loot, 2 display item.
    pub action: u8,
    /// State codes: inactive, active, unlocking, ejecting.
    pub from: u8,
    pub to: u8,
    pub loot_table: String,
    pub items: Vec<Item>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// PreCreatureSpawnEvent uses the caller's block, before testing the
/// candidate for obstructions. None aborts and sets its golem memory.
pub type VillageDefenseEvents = Arc<dyn Fn(VillageDefenseEvent) -> Option<bool> + Send + Sync>;

pub struct VillageDefenseEvent {
    pub creaking: bool,
    pub warden: bool,
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type LightningSource = (i32, [u8; 16], crate::auxiliary::EntityPose);

/// A ground item's block contact on its owner. None cancels the step.
/// Only a combustion reply replaces the duration, expressed in seconds.
pub type GroundDamageEvents = Arc<dyn Fn(GroundDamageEvent) -> Option<f32> + Send + Sync>;

pub struct GroundDamageEvent {
    pub item: crate::drops::GroundItem,
    /// 0 = damage, 1 = inside block, 2 = combust by fire, 3 = spill.
    pub action: u8,
    pub drop: Option<crate::drops::GroundItem>,
    pub cause: &'static str,
    pub damage: f32,
    pub pos: Option<[i32; 3]>,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}

/// None vetoes the action. Combust returns seconds, and vehicle damage
/// returns the accepted damage amount.
pub type LightningEvents = Arc<dyn Fn(LightningEvent) -> Option<f32> + Send + Sync>;

pub type SkeletonTrapEvents = Arc<dyn Fn(SkeletonTrapEvent) -> bool + Send + Sync>;

pub struct SkeletonTrapEvent {
    pub entity: i32,
    pub horse: HitMob,
    pub trap_time: i32,
    pub players: Vec<i32>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct LightningEvent {
    pub bolt: LightningSource,
    pub action: LightningAction,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub enum LightningAction {
    Command,
    Weather,
    Trap,
    WeatherTrap,
    Combust(i32, HitMob),
    Item(Box<crate::drops::GroundItem>),
    PigZap {
        pig_id: i32,
        pig: HitMob,
        piglin_id: i32,
        piglin: HitMob,
    },
    VillagerZap {
        villager_id: i32,
        villager: HitMob,
        witch_id: i32,
        witch: HitMob,
    },
    Vehicle {
        vehicle: Box<VehicleSnapshot>,
        fire_ticks: i16,
        action: LightningVehicleAction,
    },
    Crystal {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        showing_base: bool,
        /// None is the combustion check before damage.
        damage: Option<f32>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightningVehicleAction {
    Combust,
    Damage(f32),
    Destroy(f32),
}

pub type CreatureSpawnEvents = Arc<dyn Fn(CreatureSpawnEvent) -> bool + Send + Sync>;

pub struct CreatureSpawnEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub reason: CreatureSpawnReason,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreSpawnerSpawnDecision {
    Continue,
    Skip,
    Abort,
}

pub type PreSpawnerSpawnEvents =
    Arc<dyn Fn(PreSpawnerSpawnEvent) -> PreSpawnerSpawnDecision + Send + Sync>;

pub struct PreSpawnerSpawnEvent {
    pub spawner: [i32; 3],
    pub pos: [f64; 3],
    pub kind: &'static str,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type SpawnerSpawnEvents = Arc<dyn Fn(SpawnerSpawnEvent) -> bool + Send + Sync>;

pub struct SpawnerSpawnEvent {
    pub spawner: [i32; 3],
    pub entity: i32,
    pub mob: HitMob,
    pub slime_size: u8,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// An absent destination cancels the movement.
pub type MobMoveEvents =
    Arc<dyn Fn(GameplayActor, PlayerLocation, PlayerLocation) -> Option<PlayerLocation> + Send + Sync>;

/// A local target can disappear before the owner starts the timer. The
/// event then receives a null target. None vetoes anger, including pursuit.
pub struct PigZombieAngerEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub target: i32,
    pub anger: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type PigZombieAngerEvents = Arc<dyn Fn(PigZombieAngerEvent) -> Option<i32> + Send + Sync>;

/// The focus check starts cancelled if the player was disguised or not staring.
pub struct EndermanAttackPlayerEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub player: i32,
    pub player_uuid: [u8; 16],
    pub default_cancelled: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type EndermanAttackPlayerEvents = Arc<dyn Fn(EndermanAttackPlayerEvent) -> bool + Send + Sync>;

pub struct EndermanEscapeEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub reason: &'static str,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type EndermanEscapeEvents = Arc<dyn Fn(EndermanEscapeEvent) -> bool + Send + Sync>;

/// After a live shulker teleports, both ShulkerDuplicateEvent and
/// CreatureSpawnEvent (BREEDING) must permit adding the new sentry.
pub type ShulkerDuplicateEvents = Arc<dyn Fn(ShulkerDuplicateEvent) -> bool + Send + Sync>;

pub struct ShulkerDuplicateEvent {
    pub parent: ShulkerSnapshot,
    pub child: ShulkerSnapshot,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

#[derive(Clone, Copy)]
pub struct ShulkerSnapshot {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub face: u8,
    pub peek: u8,
}

/// SlimeSplitEvent on the dying slime's owner. A veto or non-positive
/// count prevents the split without undoing removal of the parent.
pub type SlimeSplitEvents = Arc<dyn Fn(SlimeSplitEvent) -> Option<i32> + Send + Sync>;

pub struct SlimeSplitEvent {
    pub kind: &'static str,
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub size: u8,
    pub count: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// SignChangeEvent runs after the editor and wax checks. None preserves
/// the previous side. The chunk still contains the original sign text.
pub type SignChangeEvents =
    Arc<dyn Fn(SignChangeEvent) -> Option<[Option<crate::nbt::Tag>; 4]> + Send + Sync>;

pub struct SignChangeEvent {
    pub uuid: [u8; 16],
    pub pos: [i32; 3],
    pub front: bool,
    pub lines: [String; 4],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Called synchronously by the current block owner. The block in the
/// snapshot still has its old state. The returned current is the listener's
/// decision, including for binary devices that require exactly 0 or 15.
pub type RedstoneEvents = Arc<dyn Fn(RedstoneEvent) -> i32 + Send + Sync>;

pub struct RedstoneEvent {
    pub pos: [i32; 3],
    pub old_current: i32,
    pub new_current: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Return false to cancel before changing the block or producing drops.
/// These random ticks consult cancellation only, even if a listener edits
/// the detached BlockFadeEvent proposal.
pub type DecayEvents = Arc<dyn Fn(DecayEvent) -> bool + Send + Sync>;

pub struct DecayEvent {
    pub pos: [i32; 3],
    pub old: BlockState,
    /// None for LeavesDecayEvent, Some(proposal) for BlockFadeEvent.
    pub fade: Option<BlockState>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Natural ice, snow accumulation, Frost Walker and lava hardening. None vetoes the change.
/// An approved event places its possibly edited proposal.
pub type FormEvents = Arc<dyn Fn(FormEvent) -> Option<BlockState> + Send + Sync>;

pub struct FormEvent {
    pub snow_golem: Option<(i32, HitMob)>,
    /// The slain entity is the actor of the EntityBlockFormEvent.
    pub wither_rose: Option<(i32, HitMob)>,
    /// EntityBlockFormEvent for a wearer, BlockFormEvent for other formations.
    pub player: Option<[u8; 16]>,
    pub pos: [i32; 3],
    pub old: BlockState,
    pub new: BlockState,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// The second, independent veto in Level.destroyBlock, after any actor
/// permission check. The replacement is determined by the fluid state.
pub type BlockDestroyEvents =
    Arc<dyn Fn(BlockDestroyEvent) -> Option<BlockDestroyReply> + Send + Sync>;
pub struct BlockDestroyEvent {
    pub pos: [i32; 3],
    pub old: BlockState,
    pub new: BlockState,
    pub experience: i32,
    pub drops: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub struct BlockDestroyReply {
    pub effect: Option<u32>,
    pub experience: i32,
    pub drops: bool,
}

/// Return false to veto a proposed entity block change.
pub type EntityChangeBlockEvents = Arc<dyn Fn(EntityChangeBlockEvent) -> bool + Send + Sync>;

pub enum EntityChangeSource {
    Projectile(Box<BottleImpact>),
    Lightning(LightningSource),
    Mob(i32, HitMob),
    /// Source removal precedes insertion. A landing has a positive tick count.
    Falling {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        state: BlockState,
        start: [i32; 3],
        ticks: i32,
    },
    Player([u8; 16]),
    Potion {
        id: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        ticks: i32,
        item: Item,
        shooter: i32,
        shooter_uuid: [u8; 16],
        left_shooter: bool,
    },
}

impl EntityChangeSource {
    pub(in crate::play) fn potion(shot: &crate::thrown::Thrown, shooter_uuid: [u8; 16]) -> Self {
        Self::Potion {
            id: shot.id,
            uuid: shot.uuid,
            pose: shot.pose,
            ticks: shot.ticks,
            item: shot.item.clone(),
            shooter: shot.owner,
            shooter_uuid,
            left_shooter: shot.left_owner,
        }
    }
}

pub struct EntityChangeBlockEvent {
    pub source: EntityChangeSource,
    /// Initial Bukkit cancellation state. A listener can still permit the change.
    pub default_cancelled: bool,
    pub pos: [i32; 3],
    pub old: BlockState,
    pub new: BlockState,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Paper fires this after completing the End podium and gateway. A repeat
/// victory can start cancelled. A listener may still enable egg placement.
pub type DragonEggFormEvents = Arc<dyn Fn(DragonEggFormEvent) -> Option<BlockState> + Send + Sync>;

pub struct DragonEggFormEvent {
    pub pos: [i32; 3],
    pub old: BlockState,
    pub new: BlockState,
    pub cancelled: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// Paper sends a single pre-search event for a nonempty list of structures.
/// Returning None cancels the lookup. A supplied result bypasses generation.
pub type StructuresLocateEvents =
    Arc<dyn Fn(StructuresLocateEvent) -> Option<StructuresLocateReply> + Send + Sync>;

pub struct StructuresLocateEvent {
    pub origin: [i32; 3],
    pub structures: Vec<&'static str>,
    pub radius: i32,
    pub find_unexplored: bool,
    pub chunk: Option<Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub enum StructuresLocateReply {
    Search {
        structures: Vec<&'static str>,
        radius: i32,
    },
    Result {
        structure: &'static str,
        pos: [i32; 3],
    },
}

impl StructuresLocateEvent {
    /// Resolve just a registered structure, never a tag or an arbitrary plugin string.
    pub fn structure(key: &str) -> Option<&'static str> {
        if key.starts_with('#') {
            return None;
        }
        crate::commands::locate::targets(key)?.first().copied()
    }
}

/// PortalShape and PortalForcer capture the final state of each position
/// in last-write order. Listeners can replace the destination list or veto creation.
/// FIRE listeners see the temporary flame and return approval for the fixed rectangle.
pub type PortalCreateEvents =
    Arc<dyn Fn(PortalCreateEvent) -> Option<Vec<GrowthChange>> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalCreateReason {
    Fire,
    NetherPair,
}

pub struct PortalCreateEvent {
    pub dimension: crate::level::BuiltinDimension,
    pub player: Option<[u8; 16]>,
    pub reason: PortalCreateReason,
    pub blocks: Vec<([i32; 3], BlockState)>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// Scheduled burnout checks cancellation through DecayEvents. Shape
/// changes and spread accept replacements of the proposed block instead.
pub type FireEvents = Arc<dyn Fn(FireEvent) -> FireReply + Send + Sync>;

pub struct FireEvent {
    pub source: [i32; 3],
    pub pos: [i32; 3],
    pub action: FireAction,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub enum FireAction {
    Dispenser,
    Lightning(LightningSource),
    SmallFireball(FireballHit),
    Projectile(Box<BottleImpact>),
    Explosion,
    Crystal {
        id: i32,
        uuid: [u8; 16],
        center: [f64; 3],
        showing_base: bool,
    },
    Player {
        uuid: [u8; 16],
        charge: bool,
    },
    Lava,
    Burn,
    Ignite,
    Grow(BlockState),
    Spread(BlockState),
    Fade(BlockState),
}

pub enum FireReply {
    Allow,
    Cancel,
    Replace(BlockState),
}

/// Failed controls the empty click. Pre sees the selected stack before
/// splitting. Ejection supports item and velocity edits. Buckets stay on target.
pub type DispenseEvents = Arc<dyn Fn(DispenseEvent) -> DispenseReply + Send + Sync>;

pub struct DispenseEvent {
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
    pub action: DispenseAction,
}

pub enum DispenseAction {
    Failed,
    Pre {
        slot: usize,
        item: Item,
    },
    Dispense {
        item: Item,
        velocity: [f64; 3],
    },
    PlaceVehicle {
        item: Item,
        position: [f64; 3],
    },
    Equip {
        item: Item,
        target: PlateEntity,
    },
    EquipStand {
        item: Item,
        stand: Box<PickTarget>,
    },
    Launch {
        item: Item,
        entity: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
    },
    PreSpawn {
        pos: [i32; 3],
        kind: &'static str,
    },
    ArmorStand {
        entity: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        appearance: crate::player_data::StandAppearance,
        name: Option<String>,
    },
    /// BlockItem.canPlace dispatches on the intended destination.
    CanBuild {
        pos: [i32; 3],
        state: BlockState,
        buildable: bool,
    },
    /// Targeted use carries block coordinates in getVelocity.
    Target {
        item: Item,
        pos: [i32; 3],
    },
}

pub enum DispenseReply {
    Launch(crate::play::LaunchEdit),
    Allow,
    Cancel,
    Replace { item: Item, velocity: [f64; 3] },
}

/// InventoryMoveItemEvent runs on the initiating hopper or dropper owner.
/// Both inventories are detached. The callback must return its decision
/// synchronously without waiting on another owner or scheduling a world edit.
pub type InventoryMoveEvents = Arc<dyn Fn(InventoryMoveEvent) -> InventoryMoveReply + Send + Sync>;

/// The search event selects an inventory for this owner's transfer.
pub type InventorySearchEvents =
    Arc<dyn Fn(InventorySearchEvent) -> crate::hopper::InventorySelection + Send + Sync>;

pub struct InventorySearchEvent {
    pub hopper: [i32; 3],
    pub search: [i32; 3],
    pub destination: bool,
    pub inventory: Option<MoveInventory>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// PaperPrepareHopperTransferEvent returns a mask of disallowed source slots.
/// Both inventories still contain their full staged counts at this point.
pub type InventoryPrepareEvents = Arc<dyn Fn(InventoryPrepareEvent) -> u64 + Send + Sync>;

pub struct InventoryPrepareEvent {
    pub push: bool,
    pub source: MoveInventory,
    pub destination: MoveInventory,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub struct InventoryMoveEvent {
    /// True if the source initiated this move, false for a pull.
    pub push: bool,
    pub source: MoveInventory,
    pub destination: MoveInventory,
    pub slot: usize,
    pub item: Item,
    /// Published block snapshots for ownership and block state lookups.
    /// Use the inventories above for the current staged slot contents.
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// InventoryPickupItemEvent sees the whole ground stack before insertion.
/// False skips this entity only. A later candidate may still be collected.
pub type InventoryPickupEvents = Arc<dyn Fn(InventoryPickupEvent) -> bool + Send + Sync>;

pub struct InventoryPickupEvent {
    pub inventory: MoveInventory,
    pub item: GroundItem,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// A moving chest holder captured on the same owner as the hopper.
pub struct BoatInventory {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub passengers: Vec<i32>,
}

pub struct MoveInventory {
    /// For chest vehicles pos is the floored hull position, not a chest block.
    pub vehicle: Option<BoatInventory>,
    /// CompoundContainer's first block (physical RIGHT half) comes first.
    pub pos: [i32; 3],
    pub partner: Option<[i32; 3]>,
    /// The selected source stack temporarily shows the transfer amount.
    pub slots: Vec<Option<Item>>,
}

pub type HarvestEvents = Arc<dyn Fn(HarvestEvent) -> Option<Vec<Item>> + Send + Sync>;

pub struct HarvestEvent {
    pub player: [u8; 16],
    pub hand: u32,
    pub pos: [i32; 3],
    pub drops: Vec<Item>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type GrowthChange = ([i32; 3], BlockState);
/// None cancels the whole capture. A listener may reorder, remove or
/// replace states at the original positions before they are committed.
pub type GrowthEvents = Arc<dyn Fn(GrowthEvent) -> Option<Vec<GrowthChange>> + Send + Sync>;

pub struct GrowthEvent {
    /// The triggering plant, even if a 2x2 tree grows from another corner.
    pub pos: [i32; 3],
    /// Present only for player fertilization.
    pub player: Option<[u8; 16]>,
    /// A dispenser fires BlockFertilizeEvent even without a player.
    pub dispenser: bool,
    /// Selected configured feature, absent for non-tree fertilization.
    pub feature: Option<String>,
    pub changes: Vec<GrowthChange>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

/// A block-origin explosion after entity damage. Listeners may edit the
/// captured target list and yield or cancel block destruction.
pub struct BlockExplodeEvent {
    pub pos: [i32; 3],
    pub prior: u32,
    /// Beds and respawn anchors were removed before detonation.
    pub origin_removed: bool,
    pub dimension: crate::level::BuiltinDimension,
    pub decay: bool,
    pub blocks: Vec<[i32; 3]>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub type BlockExplodeEvents =
    Arc<dyn Fn(BlockExplodeEvent) -> Option<(Vec<[i32; 3]>, f32)> + Send + Sync>;

/// The actor has an identity and position but is not yet inserted.
pub struct CrystalPlaceEvent {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub center: [f64; 3],
    pub player: [u8; 16],
    pub hand: u32,
    pub face: u32,
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type CrystalPlaceEvents = Arc<dyn Fn(CrystalPlaceEvent) -> bool + Send + Sync>;

/// BoatItem gives EntityPlaceEvent the player's horizontal direction,
/// distinct from the ray face used in PlayerInteractEvent.
pub struct BoatPlaceEvent {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub player: [u8; 16],
    pub hand: u32,
    pub face: u32,
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type BoatPlaceEvents = Arc<dyn Fn(BoatPlaceEvent) -> bool + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub struct VehicleSnapshot {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub passengers: Vec<i32>,
    pub occupant: Option<HitMob>,
}

pub enum VehicleAction {
    Tick(crate::auxiliary::EntityPose),
    LilyPad([i32; 3]),
    BubbleColumn([i32; 3]),
    Cart(VehicleSnapshot),
    Player(i32),
    Mob {
        id: i32,
        mob: HitMob,
        action: Option<RideAction>,
        forced: bool,
    },
}

pub struct VehicleEvent {
    pub vehicle: VehicleSnapshot,
    pub action: VehicleAction,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}

pub type VehicleEvents = Arc<dyn Fn(VehicleEvent) -> bool + Send + Sync>;

impl VehicleEvent {
    /// Tick snapshots bracket movement. Only report a stopped horizontal
    /// component when the hull actually touches a terrain collision shape.
    fn blocking_cell(&self, registry: &RegistrySnapshot) -> Option<[i32; 3]> {
        let VehicleAction::Tick(old) = &self.action else {
            return None;
        };
        let at = self.vehicle.pose;
        let [x, y, z] = at.pos;
        let body = if self.vehicle.kind.ends_with("minecart") {
            let r = f64::from(0.98f32) * 0.5;
            crate::registry::CollisionBox {
                min: [x - r, y, z - r],
                max: [x + r, y + f64::from(0.7f32), z + r],
            }
        } else {
            world::Boat::bounds(at.pos)
        };
        for axis in [0, 2] {
            if old.motion[axis] == 0. || at.motion[axis] != 0. {
                continue;
            }
            let mut delta = [0.; 3];
            delta[axis] = old.motion[axis].signum() * 1e-6;
            let probe = body.translated(delta);
            let lo = probe.min.map(|n| n.floor() as i32);
            let hi = probe.max.map(|n| n.floor() as i32);
            for x in lo[0]..=hi[0] {
                for z in lo[2]..=hi[2] {
                    let Some(chunk) = self.chunks.get(&ChunkPos::new(x >> 4, z >> 4)) else {
                        continue;
                    };
                    for y in lo[1] - 1..=hi[1] {
                        let Some(meta) = chunk
                            .block(x, y, z)
                            .and_then(|s| registry.chunk_metadata(s))
                        else {
                            continue;
                        };
                        let pos = [x, y, z];
                        if meta.collision.iter().any(|shape| {
                            let shape = shape.translated(pos.map(f64::from));
                            !shape.intersects(&body) && shape.intersects(&probe)
                        }) {
                            return Some(pos);
                        }
                    }
                }
            }
        }
        None
    }
}

pub(super) fn install_vehicle_collisions(
    settings: &mut PlaySettings,
    registry: Arc<RegistrySnapshot>,
    worlds: Arc<std::sync::OnceLock<std::sync::Weak<dimensions::Worlds>>>,
) {
    let Some(notify) = settings.entity_notice_events.clone() else {
        return;
    };
    let previous = settings.vehicle_events.take();
    settings.vehicle_events = Some(Arc::new(move |event| {
        if let Some(pos) = event.blocking_cell(&registry)
            && let Some(worlds) = worlds.get().and_then(std::sync::Weak::upgrade)
            && let Some(level) = worlds
                .levels
                .iter()
                .find(|level| Arc::ptr_eq(&level.world.live, &event.owner))
        {
            notify(
                GameplayActor {
                    id: event.vehicle.id,
                    world: level.world.dimension(),
                },
                EntityNotice::VehicleBlockCollision(pos),
            );
        }
        previous.as_ref().is_none_or(|handler| handler(event))
    }));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemFrameAction {
    Place,
    Add,
    Remove,
    Rotate,
    Break,
}

pub struct ItemFrameEvent {
    pub action: ItemFrameAction,
    pub player: i32,
    pub uuid: [u8; 16],
    pub entity: i32,
    pub frame_uuid: [u8; 16],
    pub pos: [i32; 3],
    pub face: u8,
    pub glow: bool,
    pub rotation: u8,
    /// Placing and adding expose the full hand stack. Removing and rotating
    /// expose the displayed item. Breaking an empty frame has no item.
    pub item: Option<Item>,
    pub hand: u32,
    pub damage: f32,
    pub chunk: Arc<ChunkData>,
    pub support_chunk: Option<Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}
/// Outer None vetoes the operation. A listener can clear the proposed item.
pub type ItemFrameEvents = Arc<dyn Fn(ItemFrameEvent) -> Option<Option<Item>> + Send + Sync>;

/// CushionItem placement, Entity mount and dismount, and the four
/// BlockAttachedEntity removal causes. An absent actor is encoded as -1.
pub struct CushionEvent {
    /// 0 place, 1 mount, 2 dismount, 3 attack, 4 support, 5 obstruction, 6 fire.
    pub action: u8,
    pub entity: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub stack: Item,
    pub passenger: Option<i32>,
    pub player: i32,
    pub hand: u8,
    pub clicked: [i32; 3],
    pub face: u8,
    pub cancellable: bool,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}
pub type CushionEvents = Arc<dyn Fn(CushionEvent) -> bool + Send + Sync>;

/// PlayerNameEntityEvent is evaluated before the name or held stack
/// changes. Exactly one living target is present on the owner's thread.
pub struct NameEntityEvent {
    pub player: i32,
    pub entity: i32,
    pub mob: Option<HitMob>,
    pub stand: Option<PickTarget>,
    pub original: Option<String>,
    pub persistent: bool,
    pub name: String,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct NameEntityReply {
    pub name: Option<String>,
    pub persistent: bool,
}

pub type NameEntityEvents = Arc<dyn Fn(NameEntityEvent) -> Option<NameEntityReply> + Send + Sync>;

/// The non-living target is captured independently of the projectile.
/// The stack identifies the decoration itself, displayed is frame content.
#[derive(Clone)]
pub struct DecorationTarget {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pos: [i32; 3],
    pub face: u8,
    pub pose: crate::auxiliary::EntityPose,
    pub stack: Item,
    pub displayed: Option<Item>,
    pub rotation: u8,
    pub variant: Option<String>,
}

pub struct DecorationEvent {
    /// 0 painting place, 1 painting attack, 2 physics, 3 obstruction,
    /// 4 projectile damage, 6 explosion, 7 piston motion.
    pub action: u8,
    pub player: i32,
    pub hand: u8,
    pub entity: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pos: [i32; 3],
    pub face: u8,
    pub pose: crate::auxiliary::EntityPose,
    pub stack: Item,
    pub displayed: Option<Item>,
    pub rotation: u8,
    pub variant: Option<String>,
    pub damage: f32,
    pub projectile: Option<Box<BottleImpact>>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type DecorationEvents = Arc<dyn Fn(DecorationEvent) -> Option<Option<Item>> + Send + Sync>;

pub struct BoatBlast {
    pub source: TntCause,
    /// Pre-removal state of a charged anchor or a bed head.
    pub prior: Option<u32>,
    /// The responsible entity can have left the local region by detonation.
    pub attributed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BoatHazard {
    Inside,
    Combust,
    OnFire,
    Fire,
    Lava,
    Cactus,
}

/// Pre-attack passes cooled strength and accepts zero to retain the charge.
/// VehicleDamageEvent can replace incoming damage. VehicleDestroyEvent
/// observes accumulated damage and can veto removal. None cancels each stage.
pub struct BoatDamageEvent {
    pub blast: Option<BoatBlast>,
    /// The touching block may lie in a neighbor of the vehicle's chunk.
    /// OnFire uses the vehicle position and has no block source.
    pub hazard: Option<(BoatHazard, [i32; 3], Arc<ChunkData>, i16)>,
    pub entity: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: crate::auxiliary::EntityPose,
    pub passengers: Vec<i32>,
    pub occupant: Option<HitMob>,
    pub attacker: i32,
    pub damage: f32,
    pub pre: bool,
    pub destroy: bool,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}
pub type BoatDamageEvents = Arc<dyn Fn(BoatDamageEvent) -> Option<f32> + Send + Sync>;

/// Nonliving damage and priming precede removal and blast effects.
pub struct CrystalHitEvent {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub attacker: i32,
    pub center: [f64; 3],
    pub dimension: crate::level::BuiltinDimension,
    pub showing_base: bool,
    pub damage: f32,
    pub owner: Arc<TickWorld>,
}
pub type CrystalHitEvents = Arc<dyn Fn(CrystalHitEvent) -> bool + Send + Sync>;

/// ExplosionPrimeEvent runs at the completed fuse before victim selection.
/// Cancellation resets the swell and clears manual ignition.
pub struct CreeperPrimeEvent {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub health: f32,
    pub powered: bool,
    pub radius: f32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
pub type CreeperPrimeEvents = Arc<dyn Fn(CreeperPrimeEvent) -> Option<(f32, bool)> + Send + Sync>;

/// Entity identity and synchronized data remain available until the last
/// affected player consumes their damage receipt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TntSource {
    pub minecart: bool,
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: crate::auxiliary::EntityPose,
    pub fuse: i32,
    pub radius: f32,
    pub player: i32,
}

pub enum TntCause {
    Block([i32; 3]),
    Fireball(Box<FireballHit>),
    Tnt(TntSource),
    Creeper(crate::play::CreeperSource),
    Crystal((i32, [u8; 16], [f64; 3], bool)),
}

pub enum TntAction {
    Player(i32),
    BlockBreak(i32),
    Redstone,
    Dispenser([i32; 3]),
    Fire([i32; 3]),
    Explosion(TntCause),
    Projectile(Box<BottleImpact>),
    Prime(TntSource),
    IgniteCart(TntSource),
}

pub struct TntEvent {
    pub pos: [i32; 3],
    pub action: TntAction,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// None vetoes a transition. ExplosionPrimeEvent can adjust both values.
pub type TntEvents = Arc<dyn Fn(TntEvent) -> Option<(f32, bool)> + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct PluginExplosionSource {
    pub id: i32,
    pub uuid: [u8; 16],
    pub exclude: bool,
    pub tnt: bool,
    pub causing: Option<(i32, [u8; 16])>,
    pub actor: Option<super::CommandDamageActor>,
    pub cause_actor: Option<super::CommandDamageActor>,
}

/// The block phase of an entity blast, or one EnderDragon.checkWalls pass.
pub struct EntityExplodeEvent {
    pub plugin_source: bool,
    pub radius: f32,
    pub fireball: Option<FireballHit>,
    pub tnt: Option<TntSource>,
    pub creeper: Option<(crate::auxiliary::EntityPose, f32, bool, f32)>,
    pub dragon: Option<(crate::auxiliary::EntityPose, f32)>,
    pub entity: i32,
    pub uuid: [u8; 16],
    pub attacker: i32,
    pub center: [f64; 3],
    pub showing_base: bool,
    pub dimension: crate::level::BuiltinDimension,
    pub decay: bool,
    pub blocks: Vec<[i32; 3]>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}
pub type EntityExplodeEvents =
    Arc<dyn Fn(EntityExplodeEvent) -> Option<(Vec<[i32; 3]>, f32)> + Send + Sync>;

pub type BlockEvents = Arc<dyn Fn(BlockEvent) -> bool + Send + Sync>;
/// When installed, replaces BlockEvents only for player breaks. Returning
/// None vetoes the edit. Item drops and experience are independent.
pub type BreakEvents = Arc<dyn Fn(BlockEvent, BreakRewards) -> Option<BreakRewards> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakRewards {
    pub drop_items: bool,
    pub experience: i32,
}

/// Adapters should show the new block in the event preview. The supplied item
/// entities are the prepared but unpublished drops. This event also runs
/// for an empty batch unless the break was cancelled or drops suppressed.
pub type BlockDropEvents = Arc<dyn Fn(BlockEvent, &[GroundItem]) -> BlockDropReply + Send + Sync>;

#[derive(Debug, PartialEq, Eq)]
pub enum BlockDropReply {
    Keep,
    /// Discard the items only. Experience and the block edit still apply.
    Cancel,
    /// One entry per proposed entity. None removes that entity. Invalid
    /// batches are discarded in full before anything is published.
    Replace(Vec<Option<Item>>),
    Edit(Vec<(Option<Item>, crate::drops::PickupEdits)>),
}

impl BlockDropReply {
    pub(super) fn apply(self, items: &mut Vec<GroundItem>, registry: &RegistrySnapshot) {
        match self {
            Self::Keep => (),
            Self::Replace(stacks) => Self::Edit(
                stacks.into_iter().map(|stack| (stack, Default::default())).collect(),
            ).apply(items, registry),
            Self::Edit(edits) if items.len() == edits.len() => {
                for (drop, (stack, pickup)) in items.iter_mut().zip(edits) {
                    if drop.replace_stack(stack, registry).is_err() {
                        items.clear();
                        return;
                    }
                    drop.apply_pickup_edits(pickup);
                }
                items.retain(|drop| !drop.is_removed());
            }
            _ => items.clear(),
        }
    }
}

pub type BucketEvents = Arc<dyn Fn(BucketEvent) -> BucketReply + Send + Sync>;

/// Both item snapshots precede removal and inventory changes. The result
/// already carries the fish's bucket data and any variant components.
pub type FishBucketEvents = Arc<dyn Fn(FishBucketEvent) -> BucketReply + Send + Sync>;
pub struct FishBucketEvent {
    pub axolotl: u8,
    pub age: i32,
    pub age_locked: bool,
    pub from_bucket: bool,
    pub name: Option<String>,
    pub player: i32,
    pub entity: i32,
    pub mob: HitMob,
    pub salmon: u8,
    pub tropical: i32,
    pub puff: u8,
    pub hand: u32,
    pub item: Item,
    pub result: Item,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type FlowerPotEvents = Arc<dyn Fn(FlowerPotEvent) -> bool + Send + Sync>;
pub type CampfireEvents = Arc<dyn Fn(CampfireEvent) -> Option<CampfireReply> + Send + Sync>;
pub struct CampfireEvent {
    pub pos: [i32; 3],
    pub slot: usize,
    pub source: Item,
    pub result: Item,
    pub recipe: Option<String>,
    pub ticks: i32,
    pub start: bool,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}
pub struct CampfireReply {
    pub ticks: i32,
    pub result: Option<Item>,
}

pub struct FlowerPotEvent {
    pub player: i32,
    pub pos: [i32; 3],
    pub stack: crate::player_data::Item,
    pub placing: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type AnvilDamageEvents =
    Arc<dyn Fn(AnvilDamageEvent) -> Option<crate::menu::AnvilDamageReply> + Send + Sync>;
pub struct AnvilDamageEvent {
    pub repair_items: i32,
    pub cost: i32,
    pub maximum_cost: i32,
    pub bypass_levels: bool,
    pub inventory: Box<crate::menu::Inventory>,
    pub cursor: Option<Item>,
    pub selected: usize,
    pub player: i32,
    pub pos: [i32; 3],
    pub proposed: u8,
    pub slots: [Option<crate::player_data::Item>; 3],
    pub name: Option<String>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type GrindstoneEvents = Arc<dyn Fn(GrindstoneEvent) -> i32 + Send + Sync>;
pub struct GrindstoneEvent {
    pub pos: [i32; 3],
    pub xp: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type NoteEvents = Arc<dyn Fn(NoteEvent) -> Option<(u8, u8)> + Send + Sync>;
pub struct NoteEvent {
    pub pos: [i32; 3],
    pub instrument: u8,
    pub note: u8,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type TargetEvents = Arc<dyn Fn(TargetEvent) -> Option<Option<i32>> + Send + Sync>;
pub type PathfindEvents = Arc<dyn Fn(PathfindEvent) -> bool + Send + Sync>;

pub struct PathfindEvent {
    pub entity: i32,
    pub source: HitMob,
    pub pos: [i32; 3],
    pub target: Option<i32>,
    pub owner: Arc<TickWorld>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
}

pub struct TargetEvent {
    /// Creaking home and hunting state for source, previous and candidate.
    pub creaking: [Option<(Option<[i32; 3]>, bool)>; 3],
    pub source: HitMob,
    pub source_id: i32,
    pub previous: Option<i32>,
    pub previous_mob: Option<HitMob>,
    pub proposed: Option<i32>,
    pub target_mob: Option<HitMob>,
    pub target_item: Option<Box<crate::drops::GroundItem>>,
    pub reason: crate::mobs::TargetReason,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type CrystalPrimeEvents = Arc<dyn Fn(CrystalPrimeEvent) -> Option<(f32, bool)> + Send + Sync>;
pub struct CrystalPrimeEvent {
    pub entity: i32,
    pub uuid: [u8; 16],
    pub center: [f64; 3],
    pub dimension: crate::level::BuiltinDimension,
    pub showing_base: bool,
    pub direct_hit: Option<(i32, f32)>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type CrafterEvents =
    Arc<dyn Fn(CrafterEvent) -> Option<crate::player_data::Item> + Send + Sync>;
pub struct CrafterEvent {
    pub pos: [i32; 3],
    pub recipe: String,
    pub crafter: crate::chunk::Crafter,
    pub result: crate::player_data::Item,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub type BeaconEvents = Arc<dyn Fn(BeaconEvent) -> Option<BeaconAction> + Send + Sync>;
pub struct BeaconEvent {
    pub player: Option<i32>,
    pub pos: [i32; 3],
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
    pub action: BeaconAction,
}

#[derive(Clone, Copy)]
pub enum BeaconAction {
    Active(bool),
    Effect {
        primary: bool,
        kind: crate::effects::Kind,
        details: crate::effects::Details,
    },
    Change {
        primary: Option<crate::effects::Kind>,
        secondary: Option<crate::effects::Kind>,
        consume: bool,
    },
}

pub type PufferStateEvents = Arc<dyn Fn(PufferStateEvent) -> bool + Send + Sync>;
pub struct PufferStateEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub puff: u8,
    pub next: u8,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// The acting entity is absent for precipitation. Entity details are
/// captured on the owning tick thread before extinguishing.
#[derive(Debug, Clone, PartialEq)]
pub enum CauldronSource {
    Natural,
    Player([u8; 16]),
    Item(Box<crate::drops::GroundItem>),
    Vehicle(Box<VehicleSnapshot>, i16),
    Mob {
        id: i32,
        uuid: [u8; 16],
        kind: &'static str,
        pos: [f64; 3],
    },
}

#[derive(Clone)]
pub struct CauldronEvent {
    pub source: CauldronSource,
    pub pos: [i32; 3],
    pub old: BlockState,
    pub new: BlockState,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

/// CauldronLevelChangeEvent sees the old block after any player bucket
/// listener has approved the exchange. Return a cauldron state or veto
/// the entire change with None.
pub type CauldronEvents = Arc<
    dyn Fn(CauldronEvent, crate::fluids::containers::Reason) -> Option<BlockState> + Send + Sync,
>;

/// A bucket action after target and eligibility checks, before a
/// change to either the target block or the player's inventory.
pub struct BucketEvent {
    pub player: String,
    pub uuid: [u8; 16],
    /// A permitted click can pour into a protected neighbor. A listener
    /// must explicitly allow the change to override the initial cancellation.
    pub initially_cancelled: bool,
    pub pos: [i32; 3],
    pub clicked: [i32; 3],
    /// Minecraft direction ID or [Self::SELF_FACE] for an entity interaction.
    pub face: u32,
    pub hand: u32,
    pub item: Item,
    /// Event result, even in creative mode. An emptying event starts with
    /// one empty bucket. A filling event starts with the collected bucket.
    pub result: Item,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

impl BucketEvent {
    /// AbstractCow passes a null direction, exposed as Bukkit BlockFace.SELF.
    pub const SELF_FACE: u32 = 6;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BucketReply {
    Allow,
    Cancel,
    /// A listener changed the result. None represents an empty stack.
    Replace(Option<Item>),
}

#[derive(Clone, Debug)]
pub struct BlockPlacement {
    /// Yaw and horizontal hit coordinates relative to the lower door cell.
    /// Rechecked on its owner before committing the collision-tested shape.
    pub door: Option<(f32, [f64; 2])>,
    pub against: [i32; 3],
    pub hand: u32,
    pub item: Item,
}

/// The first captured cell is the clicked frame. Snapshots are taken
/// before placement. A veto discards the whole proposed change.
#[derive(Clone)]
pub struct BlockMultiPlaceEvent {
    pub player: String,
    pub uuid: [u8; 16],
    pub place: BlockPlacement,
    pub blocks: Vec<([i32; 3], BlockState, BlockState)>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<ChunkData>>,
    pub owner: Arc<TickWorld>,
}
pub type BlockMultiPlaceEvents = Arc<dyn Fn(BlockMultiPlaceEvent) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct BlockEvent {
    pub player: String,
    pub uuid: [u8; 16],
    pub pos: [i32; 3],
    pub old: BlockState,
    pub new: BlockState,
    /// None for a break, including a break that exposes fluid.
    pub place: Option<BlockPlacement>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub(super) struct BucketEdit {
    pub cauldron: Option<crate::fluids::containers::Reason>,
    pub initially_cancelled: bool,
    pub clicked: [i32; 3],
    pub clicked_state: BlockState,
    pub face: u32,
    pub hand: u32,
    pub item: Item,
    pub result: Item,
    pub drops: bool,
}

pub(super) enum Action {
    Bucket(Box<BucketEdit>),
    Bottle(crate::fluids::containers::Reason),
    Place(BlockPlacement),
    Break,
    Disarm,
    Harvest(Option<Item>),
}

/// An action can span several ticks. Compare the original state again on
/// the owner to avoid overwriting an intervening change.
pub(super) struct PlayerEdit {
    pub expected: BlockState,
    pub player: String,
    pub uuid: [u8; 16],
    pub action: Action,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::VANILLA_SNAPSHOT;

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn block_drop_edits_retain_identity_and_reject_invalid_batches() {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let stack = Item::new("diamond", 1).unwrap();
        let mut batch = Vec::new();
        for id in [1, 2] {
            let mut item = GroundItem::new(
                id,
                [id as u8; 16],
                stack.clone(),
                [42.5, 64., 40.5],
                [0.02, 0.2, -0.01],
                &registry,
            )
            .unwrap();
            item.set_pickup_delay(10);
            batch.push(item);
        }
        let mut changed = batch.clone();
        let replacement = Item::new("emerald", 2).unwrap();
        BlockDropReply::Replace(vec![None, Some(replacement.clone())])
            .apply(&mut changed, &registry);
        assert_eq!(changed.len(), 1);
        let item = &changed[0];
        assert_eq!(item.id(), 2);
        assert_eq!(item.uuid(), [2; 16]);
        assert_eq!(item.pos(), batch[1].pos());
        assert_eq!(item.motion(), batch[1].motion());
        assert_eq!(item.pickup_delay(), 10);
        assert_eq!(item.item(), Some(&replacement));

        for reply in [
            BlockDropReply::Cancel,
            BlockDropReply::Replace(vec![Some(stack)]),
            BlockDropReply::Replace(vec![
                Some(replacement),
                Some(Item::new("diamond", 65).unwrap()),
            ]),
        ] {
            let mut invalid = batch.clone();
            reply.apply(&mut invalid, &registry);
            assert!(invalid.is_empty());
        }
    }
}

#[test]
fn extraction_exchange_uses_only_accepted_points_and_actual_stack() -> std::io::Result<()> {
    let registry = Arc::new(crate::registry::heightmap_registry());
    let taken = Item::new("stone", 2)?;
    for (accepted, expected) in [(true, 7), (false, 0)] {
        let handler: ContainerEvents = Arc::new(move |event| {
            assert_eq!(event.action as u8, 14);
            assert_eq!((event.player, event.pos), (Some(19), [1, 65, 3]));
            assert_eq!(
                (event.metadata, event.aux1, event.aux2),
                ("minecraft:stone", 2, 0)
            );
            event.edit_changes(|change| {
                assert_eq!(
                    change.machine.inputs,
                    [Some(Item::new("stone", 2).unwrap())]
                );
                assert_eq!(change.machine.value, 0);
                change.machine.value = 7;
                accepted
            })
        });
        assert_eq!(
            ContainerEvent::extraction_experience(
                &handler,
                &registry,
                19,
                crate::level::BuiltinDimension::Overworld,
                [1, 65, 3],
                &taken,
                0,
            ),
            expected
        );
    }
    Ok(())
}
