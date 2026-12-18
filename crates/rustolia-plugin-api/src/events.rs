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
    };
    ($ty:ident ($data:ident)) => {
        #[derive(Clone, Debug)]
        pub struct $ty { pub data: $data, pub cancelled: bool }

        impl std::ops::Deref for $ty {
            type Target = $data;
            fn deref(&self) -> &$data { &self.data }
        }
        impl std::ops::DerefMut for $ty {
            fn deref_mut(&mut self) -> &mut $data { &mut self.data }
        }
    };
}
macro_rules! events {
    ($($kind:ident: $ty:ident $body:tt),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum EventKind { $($kind),* }

        #[derive(Clone, Debug)]
        pub enum Event { $($kind($ty)),* }

        impl Event {
            pub fn kind(&self) -> EventKind {
                match self { $(Self::$kind(_) => EventKind::$kind),* }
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

events!(
    PlayerJoin: PlayerJoinEvent { player: Player, message: Component },
    PlayerQuit: PlayerQuitEvent { player: Uuid, message: Component },
    PlayerChat: PlayerChatEvent { player: Uuid, message: Component },
    PlayerMove: PlayerMoveEvent { player: Uuid, from: Location, to: Location },
    PlayerCommandPreprocess: PlayerCommandPreprocessEvent { player: Uuid, command: String },
    ServerCommand: ServerCommandEvent { command: String },
    BlockBreak: BlockBreakEvent { player: Uuid, world: Uuid, block: BlockState },
    BlockPlace: BlockPlaceEvent { player: Uuid, world: Uuid, block: BlockState },
    PlayerInteractEntity: EntityInteractionEvent(EntityInteraction),
    PlayerInteract: PlayerInteractEvent(Interaction),
    EntityDamage: EntityDamageEvent(DamageData),
    EntityDeath: EntityDeathEvent(DeathData),
    ServerReady: ServerReadyEvent {},
    WorldLoad: WorldLoadEvent { world: Uuid },
    ChunkLoad: ChunkLoadEvent { world: Uuid, chunk: (i32, i32) },
    ChunkUnload: ChunkUnloadEvent { world: Uuid, chunk: (i32, i32) },
    ServerListPing: ServerListPingEvent { motd: Component, max_players: u32 },
    PlayerRespawn: PlayerRespawnEvent(RespawnData),
    ProjectileLaunch: ProjectileLaunchEvent(ProjectileLaunchData),
    ProjectileHit: ProjectileHitEvent(ProjectileHitData),
    PlayerDropItem: PlayerDropItemEvent(ItemDropData),
    PlayerPickupItem: PlayerPickupItemEvent(ItemPickupData),
    PlayerSwapHandItems: PlayerSwapHandItemsEvent(SwapHandsData),
    PlayerItemHeld: PlayerItemHeldEvent(ItemHeldData),
    PlayerToggleSneak: PlayerToggleSneakEvent(ToggleSneakData),
    FoodLevelChange: FoodLevelChangeEvent(FoodLevelData),
    InventoryClick: InventoryClickEvent(InventoryClickData),
    InventoryOpen: InventoryOpenEvent(InventoryViewData),
    InventoryClose: InventoryCloseEvent(InventoryViewData),
    EntityExplode: EntityExplodeEvent(ExplodeData),
    BlockExplode: BlockExplodeEvent(ExplodeData),
    BlockFromTo: BlockFromToEvent(BlockFromToData),
    PlayerBucketEmpty: PlayerBucketEmptyEvent(BucketData),
    PlayerBucketFill: PlayerBucketFillEvent(BucketData),
    BlockPistonExtend: BlockPistonExtendEvent(PistonData),
    BlockPistonRetract: BlockPistonRetractEvent(PistonData),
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
