// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    Uuid,
    player::Player,
    text::Component,
    world::{BlockPos, BlockState, Location},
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
macro_rules! events {
    ($($kind:ident: $ty:ident { $($field:ident: $t:ty),* }),* $(,)?) => {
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
            #[derive(Clone, Debug)]
            pub struct $ty { $(pub $field: $t,)* pub cancelled: bool }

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

events!(
    PlayerJoin: PlayerJoinEvent { player: Player, message: Component },
    PlayerQuit: PlayerQuitEvent { player: Uuid, message: Component },
    PlayerChat: PlayerChatEvent { player: Uuid, message: Component },
    PlayerMove: PlayerMoveEvent { player: Uuid, from: Location, to: Location },
    PlayerCommandPreprocess: PlayerCommandPreprocessEvent { player: Uuid, command: String },
    ServerCommand: ServerCommandEvent { command: String },
    BlockBreak: BlockBreakEvent { player: Uuid, world: Uuid, block: BlockState },
    BlockPlace: BlockPlaceEvent { player: Uuid, world: Uuid, block: BlockState },
    PlayerInteract: PlayerInteractEvent { player: Uuid, world: Uuid, pos: BlockPos, action: String },
    EntityDamage: EntityDamageEvent { entity: Uuid, damage: f32 },
    EntityDeath: EntityDeathEvent { entity: Uuid },
    ServerReady: ServerReadyEvent {},
    WorldLoad: WorldLoadEvent { world: Uuid },
    ChunkLoad: ChunkLoadEvent { world: Uuid, chunk: (i32, i32) },
    ChunkUnload: ChunkUnloadEvent { world: Uuid, chunk: (i32, i32) },
    ServerListPing: ServerListPingEvent { motd: Component, max_players: u32 },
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
