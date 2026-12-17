// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::world::{BlockPos, BlockState, Location};
use abi::{command as c, events as e, text as t, types as ty};
macro_rules! same_fields {
    ($src:ty, $dst:ty, $($field:ident),*) => {
        impl From<$src> for $dst {
            fn from(v: $src) -> Self {
                Self { $($field: v.$field.into()),* }
            }
        }
    };
}
same_fields!(
    PluginMeta,
    ty::PluginMeta,
    name,
    version,
    api_version,
    authors,
    description,
    depend,
    soft_depend,
    load_before,
    folia_supported
);
same_fields!(c::Invocation, CommandContext, sender, label, args);
macro_rules! both {
    ($src:ty, $dst:ty, $($field:ident),*) => {
        same_fields!($src, $dst, $($field),*);
        same_fields!($dst, $src, $($field),*);
    };
}
both!(BlockPos, ty::BlockPos, x, y, z);
both!(
    BlockState,
    abi::block::BlockState,
    pos,
    material,
    properties
);
both!(pdc::NamespacedKey, ty::NamespacedKey, namespace, key);
impl From<ty::Location> for Location {
    fn from(v: ty::Location) -> Self {
        Self {
            world: v.world,
            x: v.position.x,
            y: v.position.y,
            z: v.position.z,
            yaw: v.yaw,
            pitch: v.pitch,
        }
    }
}
impl From<Location> for ty::Location {
    fn from(v: Location) -> Self {
        Self {
            world: v.world,
            position: ty::Vector3 {
                x: v.x,
                y: v.y,
                z: v.z,
            },
            yaw: v.yaw,
            pitch: v.pitch,
        }
    }
}
impl From<c::CommandSender> for CommandSender {
    fn from(v: c::CommandSender) -> Self {
        match v {
            c::CommandSender::Console => Self::Console,
            c::CommandSender::Player(id) => Self::Player(id),
        }
    }
}
pub(super) fn node(n: &Node) -> c::Node {
    c::Node {
        parent: n.parent,
        name: n.name.clone(),
        kind: n
            .argument
            .map(|a| c::NodeKind::Argument(a.into()))
            .unwrap_or(c::NodeKind::Literal),
        permission: n.permission.clone(),
        executable: n.executable,
    }
}
macro_rules! cases {
    ($src:ident, $dst:ty, $($case:ident),*) => {
        impl From<$src> for $dst {
            fn from(v: $src) -> Self {
                match v { $($src::$case => Self::$case),* }
            }
        }
    };
}
cases!(
    ArgumentType,
    c::ArgumentType,
    String,
    Int,
    Float,
    Bool,
    Player,
    World,
    BlockPos,
    GreedyString
);
cases!(
    EventPriority,
    e::EventPriority,
    Lowest,
    Low,
    Normal,
    High,
    Highest,
    Monitor
);
cases!(
    EventKind,
    e::EventKind,
    PlayerJoin,
    PlayerQuit,
    PlayerChat,
    PlayerMove,
    PlayerCommandPreprocess,
    ServerCommand,
    ServerReady,
    BlockBreak,
    BlockPlace,
    PlayerInteract,
    EntityDamage,
    EntityDeath,
    WorldLoad,
    ChunkLoad,
    ChunkUnload,
    ServerListPing
);
macro_rules! variants {
    ($src:ty, $dst:ty, $($case:ident),*) => {
        impl From<$src> for $dst {
            fn from(v: $src) -> Self {
                type Source = $src;
                match v { $(Source::$case(x) => Self::$case(x.into())),* }
            }
        }
        impl From<$dst> for $src {
            fn from(v: $dst) -> Self {
                type Source = $dst;
                match v { $(Source::$case(x) => Self::$case(x.into())),* }
            }
        }
    };
}
impl From<Vec<u8>> for pdc::CompoundNbt {
    fn from(v: Vec<u8>) -> Self {
        Self(v)
    }
}
impl From<pdc::CompoundNbt> for Vec<u8> {
    fn from(v: pdc::CompoundNbt) -> Self {
        v.0
    }
}
variants!(
    pdc::Value,
    abi::pdc::Value,
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    String,
    ByteArray,
    IntArray,
    LongArray,
    CompoundNbt
);
variants!(
    text::Click,
    t::ClickEvent,
    OpenUrl,
    RunCommand,
    SuggestCommand,
    Copy
);
variants!(text::Hover, t::HoverEvent, ShowText, ShowItem, ShowEntity);
pub(super) fn spans(message: Component) -> Vec<t::Span> {
    message
        .0
        .into_iter()
        .map(|s| {
            let mut style = t::Decorations::empty();
            style.set(t::Decorations::BOLD, s.bold);
            style.set(t::Decorations::ITALIC, s.italic);
            style.set(t::Decorations::UNDERLINED, s.underlined);
            style.set(t::Decorations::STRIKETHROUGH, s.strikethrough);
            style.set(t::Decorations::OBFUSCATED, s.obfuscated);
            t::Span {
                value: match s.value {
                    text::Content::Plain(s) => t::Content::Plain(s),
                    text::Content::Translatable(k, a) => t::Content::Translatable((k, a)),
                },
                color: s.color,
                style,
                click: s.click.map(Into::into),
                hover: s.hover.map(Into::into),
            }
        })
        .collect()
}
impl From<Vec<t::Span>> for Component {
    fn from(v: Vec<t::Span>) -> Self {
        Self(
            v.into_iter()
                .map(|s| text::Span {
                    value: match s.value {
                        t::Content::Plain(s) => text::Content::Plain(s),
                        t::Content::Translatable((k, a)) => text::Content::Translatable(k, a),
                    },
                    color: s.color,
                    click: s.click.map(Into::into),
                    hover: s.hover.map(Into::into),
                    bold: s.style.contains(t::Decorations::BOLD),
                    italic: s.style.contains(t::Decorations::ITALIC),
                    underlined: s.style.contains(t::Decorations::UNDERLINED),
                    strikethrough: s.style.contains(t::Decorations::STRIKETHROUGH),
                    obfuscated: s.style.contains(t::Decorations::OBFUSCATED),
                })
                .collect(),
        )
    }
}
impl From<e::Event> for Event {
    fn from(input: e::Event) -> Self {
        use e::Payload as W;
        let cancelled = input.cancelled;
        match input.data {
            W::ServerReady => Self::ServerReady(ServerReadyEvent { cancelled }),
            W::PlayerJoin(j) => Self::PlayerJoin(PlayerJoinEvent {
                player: Player {
                    id: j.player,
                    name: j.name,
                    location: j.at.into(),
                },
                message: j.message.into(),
                cancelled,
            }),
            W::PlayerInteract(i) => Self::PlayerInteract(PlayerInteractEvent {
                player: i.player,
                world: i.world,
                pos: i.pos.into(),
                action: i.action,
                cancelled,
            }),
            W::PlayerQuit((player, message)) => Self::PlayerQuit(PlayerQuitEvent {
                player,
                message: message.into(),
                cancelled,
            }),
            W::PlayerChat((player, message)) => Self::PlayerChat(PlayerChatEvent {
                player,
                message: message.into(),
                cancelled,
            }),
            W::PlayerMove((player, from, to)) => Self::PlayerMove(PlayerMoveEvent {
                player,
                from: from.into(),
                to: to.into(),
                cancelled,
            }),
            W::PlayerCommandPreprocess((player, command)) => {
                Self::PlayerCommandPreprocess(PlayerCommandPreprocessEvent {
                    player,
                    command,
                    cancelled,
                })
            }
            W::ServerCommand(command) => {
                Self::ServerCommand(ServerCommandEvent { command, cancelled })
            }
            W::BlockBreak((player, world, block)) => Self::BlockBreak(BlockBreakEvent {
                player,
                world,
                block: block.into(),
                cancelled,
            }),
            W::BlockPlace((player, world, block)) => Self::BlockPlace(BlockPlaceEvent {
                player,
                world,
                block: block.into(),
                cancelled,
            }),
            W::EntityDamage((entity, damage)) => Self::EntityDamage(EntityDamageEvent {
                entity,
                damage,
                cancelled,
            }),
            W::EntityDeath(entity) => Self::EntityDeath(EntityDeathEvent { entity, cancelled }),
            W::WorldLoad(world) => Self::WorldLoad(WorldLoadEvent { world, cancelled }),
            W::ChunkLoad((world, chunk)) => Self::ChunkLoad(ChunkLoadEvent {
                world,
                chunk: (chunk.x, chunk.z),
                cancelled,
            }),
            W::ChunkUnload((world, chunk)) => Self::ChunkUnload(ChunkUnloadEvent {
                world,
                chunk: (chunk.x, chunk.z),
                cancelled,
            }),
            W::ServerListPing((motd, max_players)) => Self::ServerListPing(ServerListPingEvent {
                motd: motd.into(),
                max_players,
                cancelled,
            }),
        }
    }
}
impl From<Event> for e::Event {
    fn from(event: Event) -> Self {
        use e::Payload as W;
        let cancelled = event.cancelled();
        let data = match event {
            Event::ServerReady(_) => W::ServerReady,
            Event::PlayerJoin(j) => W::PlayerJoin(e::Join {
                player: j.player.id,
                name: j.player.name,
                at: j.player.location.into(),
                message: spans(j.message),
            }),
            Event::PlayerInteract(i) => W::PlayerInteract(e::Interaction {
                player: i.player,
                world: i.world,
                pos: i.pos.into(),
                action: i.action,
            }),
            Event::PlayerQuit(v) => W::PlayerQuit((v.player, spans(v.message))),
            Event::PlayerChat(v) => W::PlayerChat((v.player, spans(v.message))),
            Event::PlayerMove(v) => W::PlayerMove((v.player, v.from.into(), v.to.into())),
            Event::PlayerCommandPreprocess(v) => W::PlayerCommandPreprocess((v.player, v.command)),
            Event::ServerCommand(v) => W::ServerCommand(v.command),
            Event::BlockBreak(v) => W::BlockBreak((v.player, v.world, v.block.into())),
            Event::BlockPlace(v) => W::BlockPlace((v.player, v.world, v.block.into())),
            Event::EntityDamage(v) => W::EntityDamage((v.entity, v.damage)),
            Event::EntityDeath(v) => W::EntityDeath(v.entity),
            Event::WorldLoad(v) => W::WorldLoad(v.world),
            Event::ChunkLoad(v) => W::ChunkLoad((
                v.world,
                ty::ChunkPos {
                    x: v.chunk.0,
                    z: v.chunk.1,
                },
            )),
            Event::ChunkUnload(v) => W::ChunkUnload((
                v.world,
                ty::ChunkPos {
                    x: v.chunk.0,
                    z: v.chunk.1,
                },
            )),
            Event::ServerListPing(v) => W::ServerListPing((spans(v.motd), v.max_players)),
        };
        Self { data, cancelled }
    }
}
