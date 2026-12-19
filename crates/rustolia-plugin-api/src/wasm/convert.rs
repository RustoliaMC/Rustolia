// SPDX-License-Identifier: GPL-3.0-only
use super::{abi, api};
use abi::{command as c, events as e, text as t, types as ty};
use api::{
    PluginMeta, Result,
    commands::*,
    entity::EntitySnapshot,
    events::*,
    inventory::{InventoryView, ItemStack},
    pdc,
    pdc::PersistentDataContainer,
    permissions::PermissionDefault,
    player::Player,
    player::{GameMode, PlayerSnapshot, PotionEffect},
    scoreboard::TeamOptions,
    text::{self, Component},
    unavailable,
    world::ParticleOptions,
    world::{BlockPos, BlockState, Border, Difficulty, Location, Vector3, Weather, WorldInfo},
};
macro_rules! same_fields {
    ($src:ty, $dst:ty, $($field:ident),*) => {
        impl From<$src> for $dst {
            fn from(v: $src) -> Self {
                Self { $($field: v.$field.into()),* }
            }
        }
    };
}
same_fields!(c::Invocation, CommandContext, sender, label, args);
macro_rules! both {
    ($src:ty, $dst:ty, $($field:ident),*) => {
        same_fields!($src, $dst, $($field),*);
        same_fields!($dst, $src, $($field),*);
    };
}
both!(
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
both!(Vector3, ty::Vector3, x, y, z);
both!(Border, abi::world::Border, x, z, diameter);
macro_rules! enum_both {
    ($src:ty, $dst:ty, $($case:ident),*) => {
        impl From<$src> for $dst {
            fn from(v: $src) -> Self {
                type Source = $src;
                match v { $(Source::$case => Self::$case),* }
            }
        }
        impl From<$dst> for $src {
            fn from(v: $dst) -> Self {
                type Source = $dst;
                match v { $(Source::$case => Self::$case),* }
            }
        }
    };
}
enum_both!(
    GameMode,
    ty::GameMode,
    Survival,
    Creative,
    Adventure,
    Spectator
);
enum_both!(Difficulty, ty::Difficulty, Peaceful, Easy, Normal, Hard);
enum_both!(Weather, abi::world::Weather, Clear, Rain, Thunder);
enum_both!(
    PermissionDefault,
    abi::permissions::PermissionDefault,
    Everyone,
    Op,
    NonOp,
    Nobody
);
macro_rules! convert_field {
    ($v:expr, one) => {
        $v.into()
    };
    ($v:expr, component) => {
        $v.convert_text()
    };
    ($v:expr, optional_component) => {
        $v.map(ConvertText::convert_text)
    };
    ($v:expr, opt) => {
        $v.map(Into::into)
    };
    ($v:expr, vec) => {
        $v.into_iter().map(Into::into).collect()
    };
}
macro_rules! records {
    ($src:ty, $dst:ty, { $($field:ident: $kind:ident),* $(,)? }) => {
        impl From<$src> for $dst {
            fn from(v: $src) -> Self {
                Self { $($field: convert_field!(v.$field, $kind)),* }
            }
        }
        impl From<$dst> for $src {
            fn from(v: $dst) -> Self {
                Self { $($field: convert_field!(v.$field, $kind)),* }
            }
        }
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
pub fn node(n: &Node) -> c::Node {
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
pub fn event_kind(kind: EventKind) -> Result<e::EventKind> {
    Ok(match kind {
        EventKind::PlayerJoin => e::EventKind::PlayerJoin,
        EventKind::PlayerQuit => e::EventKind::PlayerQuit,
        EventKind::PlayerChat => e::EventKind::PlayerChat,
        EventKind::PlayerMove => e::EventKind::PlayerMove,
        EventKind::PlayerCommandPreprocess => e::EventKind::PlayerCommandPreprocess,
        EventKind::ServerCommand => e::EventKind::ServerCommand,
        EventKind::ServerReady => e::EventKind::ServerReady,
        EventKind::BlockBreak => e::EventKind::BlockBreak,
        EventKind::BlockPlace => e::EventKind::BlockPlace,
        EventKind::PlayerInteract => e::EventKind::PlayerInteract,
        EventKind::PlayerInteractEntity => e::EventKind::PlayerInteractEntity,
        EventKind::EntityDamage => e::EventKind::EntityDamage,
        EventKind::EntityDeath => e::EventKind::EntityDeath,
        EventKind::WorldLoad => e::EventKind::WorldLoad,
        EventKind::ChunkLoad => e::EventKind::ChunkLoad,
        EventKind::ChunkUnload => e::EventKind::ChunkUnload,
        EventKind::ServerListPing => e::EventKind::ServerListPing,
        EventKind::PlayerRespawn => e::EventKind::PlayerRespawn,
        EventKind::ProjectileLaunch => e::EventKind::ProjectileLaunch,
        EventKind::ProjectileHit => e::EventKind::ProjectileHit,
        EventKind::PlayerDropItem => e::EventKind::PlayerDropItem,
        EventKind::PlayerPickupItem => e::EventKind::PlayerPickupItem,
        EventKind::PlayerSwapHandItems => e::EventKind::PlayerSwapHandItems,
        EventKind::PlayerItemHeld => e::EventKind::PlayerItemHeld,
        EventKind::PlayerToggleSneak => e::EventKind::PlayerToggleSneak,
        EventKind::FoodLevelChange => e::EventKind::FoodLevelChange,
        EventKind::InventoryClick => e::EventKind::InventoryClick,
        EventKind::InventoryOpen => e::EventKind::InventoryOpen,
        EventKind::InventoryClose => e::EventKind::InventoryClose,
        EventKind::EntityExplode => e::EventKind::EntityExplode,
        EventKind::BlockExplode => e::EventKind::BlockExplode,
        EventKind::BlockFromTo => e::EventKind::BlockFromTo,
        EventKind::PlayerBucketEmpty => e::EventKind::PlayerBucketEmpty,
        EventKind::PlayerBucketFill => e::EventKind::PlayerBucketFill,
        EventKind::BlockPistonExtend => e::EventKind::BlockPistonExtend,
        EventKind::BlockPistonRetract => e::EventKind::BlockPistonRetract,
        _ => return unavailable("native event registration"),
    })
}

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
impl From<ItemStack> for abi::item::ItemStack {
    fn from(v: ItemStack) -> Self {
        Self {
            material: v.material.into(),
            count: v.count,
            display_name: v.display_name.map(spans),
            lore: v.lore.into_iter().map(spans).collect(),
            custom_model_data: v.custom_model_data,
            damage: v.damage,
            unbreakable: v.unbreakable,
            dye_color: v.dye_color,
            potion_type: v.potion_type.map(Into::into),
            potion_color: v.potion_color,
            potion_effects: v.potion_effects.into_iter().map(Into::into).collect(),
            hide_flags: v.hide_flags,
            enchantments: v
                .enchantments
                .into_iter()
                .map(|(key, level)| (key.into(), level))
                .collect(),
            pdc: v
                .data
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        }
    }
}
impl From<abi::item::ItemStack> for ItemStack {
    fn from(v: abi::item::ItemStack) -> Self {
        Self {
            material: v.material.into(),
            count: v.count,
            display_name: v.display_name.map(ConvertText::convert_text),
            lore: v.lore.into_iter().map(ConvertText::convert_text).collect(),
            custom_model_data: v.custom_model_data,
            damage: v.damage,
            unbreakable: v.unbreakable,
            dye_color: v.dye_color,
            potion_type: v.potion_type.map(Into::into),
            potion_color: v.potion_color,
            potion_effects: v.potion_effects.into_iter().map(Into::into).collect(),
            hide_flags: v.hide_flags,
            enchantments: v
                .enchantments
                .into_iter()
                .map(|(key, level)| (key.into(), level))
                .collect(),
            data: PersistentDataContainer::from_entries(
                v.pdc
                    .into_iter()
                    .map(|(key, value)| (key.into(), value.into())),
            ),
        }
    }
}
trait ConvertText<T> {
    fn convert_text(self) -> T;
}
impl ConvertText<Vec<t::Span>> for Component {
    fn convert_text(self) -> Vec<t::Span> {
        spans(self)
    }
}
records!(PotionEffect, ty::PotionEffect, {
    kind: one, duration_ticks: one, amplifier: one, ambient: one, particles: one, icon: one
});
records!(PlayerSnapshot, abi::player::Snapshot, {
    name: one, id: one, mode: one, health: one, food: one, saturation: one, exp: one, exp_level: one, total_exp: one,
    inventory: one, ping: one, permissions: one
});
records!(InventoryView, abi::inventory::View, {
    id: one, title: component, size: one, viewers: one
});
records!(EntitySnapshot, abi::entity::Snapshot, {
    id: one, unique_id: one, kind: one, position: one, velocity: one,
    custom_name: optional_component, pdc: one
});
records!(ParticleOptions, abi::world::ParticleOptions, {
    offset: one, speed: one, color: one, scale: one, block: opt, item: opt
});
records!(WorldInfo, abi::world::WorldInfo, {
    name: one, id: one, dimension: one, seed: one, time: one, climate: one,
    boundary: one, rules: one, level: one
});
records!(TeamOptions, abi::scoreboard::TeamOptions, {
    color: one, prefix: optional_component, suffix: optional_component, friendly_fire: one,
    see_friendly_invisibles: one, nametag_visibility: one, collision_rule: one
});
records!(EntityInteraction, e::EntityInteraction, {
    player: one, entity: one, entity_kind: one, hand: one, sneaking: one
});
records!(Interaction, e::Interaction, {
    player: one, world: one, pos: one, action: one, hand: one, face: one,
    sneaking: one, item: opt
});
records!(DamageData, e::DamageData, {
    entity: one, amount: one, cause: one, attacker: one, projectile: one,
    projectile_kind: opt, is_player: one
});
records!(DeathData, e::DeathData, {
    entity: one, is_player: one, killer: one, keep_inventory: one,
    drop_exp: one, message: optional_component
});
records!(RespawnData, e::RespawnData, {
    player: one, destination: one, is_bed: one, is_anchor: one
});
records!(ProjectileLaunchData, e::ProjectileLaunchData, {
    projectile: one, kind: one, shooter: one, at: one, velocity: one
});
records!(ProjectileHitData, e::ProjectileHitData, {
    projectile: one, kind: one, shooter: one, at: one, hit_entity: one, hit_block: opt
});
records!(ItemDropData, e::ItemDropData, { player: one, stack: one });
records!(ItemPickupData, e::ItemPickupData, {
    player: one, item_entity: one, stack: one
});
records!(SwapHandsData, e::SwapHandsData, {
    player: one, main_hand: opt, off_hand: opt
});
records!(ItemHeldData, e::ItemHeldData, {
    player: one, previous_slot: one, new_slot: one
});
records!(ToggleSneakData, e::ToggleSneakData, { player: one, sneaking: one });
records!(FoodLevelData, e::FoodLevelData, { player: one, food: one, saturation: one });
records!(InventoryClickData, e::InventoryClickData, {
    player: one, inventory: one, slot: one, click: one, shift: one,
    clicked: opt, cursor: opt
});
records!(InventoryViewData, e::InventoryViewData, {
    player: one, inventory: one, title: component
});
records!(ExplodeData, e::ExplodeData, {
    source: one, world: one, at: one, blocks: vec, yield_: one
});
records!(BlockFromToData, e::BlockFromToData, {
    world: one, from: one, to: one, block: one
});
records!(BucketData, e::BucketData, {
    player: one, world: one, pos: one, face: one, bucket: one
});
records!(PistonData, e::PistonData, {
    world: one, pos: one, direction: one, blocks: vec
});
fn decoration_pairs() -> [(text::Decorations, t::Decorations); 5] {
    [
        (text::Decorations::BOLD, t::Decorations::BOLD),
        (text::Decorations::ITALIC, t::Decorations::ITALIC),
        (text::Decorations::UNDERLINED, t::Decorations::UNDERLINED),
        (
            text::Decorations::STRIKETHROUGH,
            t::Decorations::STRIKETHROUGH,
        ),
        (text::Decorations::OBFUSCATED, t::Decorations::OBFUSCATED),
    ]
}
impl From<text::Decorations> for t::Decorations {
    fn from(flags: text::Decorations) -> Self {
        let mut result = Self::empty();
        for (src, dst) in decoration_pairs() {
            if flags.contains(src) {
                result = result | dst;
            }
        }
        result
    }
}
impl From<t::Decorations> for text::Decorations {
    fn from(flags: t::Decorations) -> Self {
        let mut result = Self::empty();
        for (src, dst) in decoration_pairs() {
            if flags.contains(dst) {
                result = result | src;
            }
        }
        result
    }
}
pub fn spans(message: Component) -> Vec<t::Span> {
    message
        .0
        .into_iter()
        .map(|s| t::Span {
            value: match s.value {
                text::Content::Plain(s) => t::Content::Plain(s),
                text::Content::Translatable(k, a) => t::Content::Translatable((k, a)),
            },
            color: s.color,
            style: s.style.into(),
            unset: s.unset.into(),
            click: s.click.map(Into::into),
            hover: s.hover.map(Into::into),
        })
        .collect()
}
impl ConvertText<Component> for Vec<t::Span> {
    fn convert_text(self) -> Component {
        Component(
            self.into_iter()
                .map(|s| text::Span {
                    value: match s.value {
                        t::Content::Plain(s) => text::Content::Plain(s),
                        t::Content::Translatable((k, a)) => text::Content::Translatable(k, a),
                    },
                    color: s.color,
                    click: s.click.map(Into::into),
                    hover: s.hover.map(Into::into),
                    style: s.style.into(),
                    unset: s.unset.into(),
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
                message: j.message.convert_text(),
                cancelled,
            }),
            W::PlayerInteractEntity(i) => Self::PlayerInteractEntity(EntityInteractionEvent {
                data: i.into(),
                cancelled,
            }),
            W::PlayerInteract(i) => Self::PlayerInteract(PlayerInteractEvent {
                data: i.into(),
                cancelled,
            }),
            W::PlayerQuit((player, message)) => Self::PlayerQuit(PlayerQuitEvent {
                player,
                message: message.convert_text(),
                cancelled,
            }),
            W::PlayerChat((player, message)) => Self::PlayerChat(PlayerChatEvent {
                player,
                message: message.convert_text(),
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
            W::EntityDamage(d) => Self::EntityDamage(EntityDamageEvent {
                data: d.into(),
                cancelled,
            }),
            W::EntityDeath(d) => Self::EntityDeath(EntityDeathEvent {
                data: d.into(),
                cancelled,
            }),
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
                motd: motd.convert_text(),
                max_players,
                cancelled,
            }),
            W::PlayerRespawn(d) => Self::PlayerRespawn(PlayerRespawnEvent {
                data: d.into(),
                cancelled,
            }),
            W::ProjectileLaunch(d) => Self::ProjectileLaunch(ProjectileLaunchEvent {
                data: d.into(),
                cancelled,
            }),
            W::ProjectileHit(d) => Self::ProjectileHit(ProjectileHitEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerDropItem(d) => Self::PlayerDropItem(PlayerDropItemEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerPickupItem(d) => Self::PlayerPickupItem(PlayerPickupItemEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerSwapHandItems(d) => Self::PlayerSwapHandItems(PlayerSwapHandItemsEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerItemHeld(d) => Self::PlayerItemHeld(PlayerItemHeldEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerToggleSneak(d) => Self::PlayerToggleSneak(PlayerToggleSneakEvent {
                data: d.into(),
                cancelled,
            }),
            W::FoodLevelChange(d) => Self::FoodLevelChange(FoodLevelChangeEvent {
                data: d.into(),
                cancelled,
            }),
            W::InventoryClick(d) => Self::InventoryClick(InventoryClickEvent {
                data: d.into(),
                cancelled,
            }),
            W::InventoryOpen(d) => Self::InventoryOpen(InventoryOpenEvent {
                data: d.into(),
                cancelled,
            }),
            W::InventoryClose(d) => Self::InventoryClose(InventoryCloseEvent {
                data: d.into(),
                cancelled,
            }),
            W::EntityExplode(d) => Self::EntityExplode(EntityExplodeEvent {
                data: d.into(),
                cancelled,
            }),
            W::BlockExplode(d) => Self::BlockExplode(BlockExplodeEvent {
                data: d.into(),
                cancelled,
            }),
            W::BlockFromTo(d) => Self::BlockFromTo(BlockFromToEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerBucketEmpty(d) => Self::PlayerBucketEmpty(PlayerBucketEmptyEvent {
                data: d.into(),
                cancelled,
            }),
            W::PlayerBucketFill(d) => Self::PlayerBucketFill(PlayerBucketFillEvent {
                data: d.into(),
                cancelled,
            }),
            W::BlockPistonExtend(d) => Self::BlockPistonExtend(BlockPistonExtendEvent {
                data: d.into(),
                cancelled,
            }),
            W::BlockPistonRetract(d) => Self::BlockPistonRetract(BlockPistonRetractEvent {
                data: d.into(),
                cancelled,
            }),
        }
    }
}
impl TryFrom<Event> for e::Event {
    type Error = String;

    fn try_from(event: Event) -> Result<Self> {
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
            Event::PlayerInteractEntity(v) => W::PlayerInteractEntity(v.data.into()),
            Event::PlayerInteract(v) => W::PlayerInteract(v.data.into()),
            Event::PlayerQuit(v) => W::PlayerQuit((v.player, spans(v.message))),
            Event::PlayerChat(v) => W::PlayerChat((v.player, spans(v.message))),
            Event::PlayerMove(v) => W::PlayerMove((v.player, v.from.into(), v.to.into())),
            Event::PlayerCommandPreprocess(v) => W::PlayerCommandPreprocess((v.player, v.command)),
            Event::ServerCommand(v) => W::ServerCommand(v.command),
            Event::BlockBreak(v) => W::BlockBreak((v.player, v.world, v.block.into())),
            Event::BlockPlace(v) => W::BlockPlace((v.player, v.world, v.block.into())),
            Event::EntityDamage(v) => W::EntityDamage(v.data.into()),
            Event::EntityDeath(v) => W::EntityDeath(v.data.into()),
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
            Event::PlayerRespawn(v) => W::PlayerRespawn(v.data.into()),
            Event::ProjectileLaunch(v) => W::ProjectileLaunch(v.data.into()),
            Event::ProjectileHit(v) => W::ProjectileHit(v.data.into()),
            Event::PlayerDropItem(v) => W::PlayerDropItem(v.data.into()),
            Event::PlayerPickupItem(v) => W::PlayerPickupItem(v.data.into()),
            Event::PlayerSwapHandItems(v) => W::PlayerSwapHandItems(v.data.into()),
            Event::PlayerItemHeld(v) => W::PlayerItemHeld(v.data.into()),
            Event::PlayerToggleSneak(v) => W::PlayerToggleSneak(v.data.into()),
            Event::FoodLevelChange(v) => W::FoodLevelChange(v.data.into()),
            Event::InventoryClick(v) => W::InventoryClick(v.data.into()),
            Event::InventoryOpen(v) => W::InventoryOpen(v.data.into()),
            Event::InventoryClose(v) => W::InventoryClose(v.data.into()),
            Event::EntityExplode(v) => W::EntityExplode(v.data.into()),
            Event::BlockExplode(v) => W::BlockExplode(v.data.into()),
            Event::BlockFromTo(v) => W::BlockFromTo(v.data.into()),
            Event::PlayerBucketEmpty(v) => W::PlayerBucketEmpty(v.data.into()),
            Event::PlayerBucketFill(v) => W::PlayerBucketFill(v.data.into()),
            Event::BlockPistonExtend(v) => W::BlockPistonExtend(v.data.into()),
            Event::BlockPistonRetract(v) => W::BlockPistonRetract(v.data.into()),
            _ => return unavailable("native event conversion"),
        };
        Ok(Self { data, cancelled })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_metadata_and_decorations_round_trip() {
        let key = |name| pdc::NamespacedKey::new("minecraft", name).unwrap();
        let mut stack = ItemStack::new(key("potion"), 1);
        stack.display_name = Some(Component::text("Speed").bold().not_italic());
        stack.damage = Some(2);
        stack.unbreakable = true;
        stack.dye_color = Some(0xabcdef);
        stack.potion_type = Some(key("swiftness"));
        stack.potion_color = Some(0x123456);
        stack
            .potion_effects
            .push(PotionEffect::new(key("speed"), 60, 1));
        stack.hide_flags.push("attributes".into());
        let encoded: abi::item::ItemStack = stack.clone().into();
        let span = &encoded.display_name.as_ref().unwrap()[0];
        assert_eq!(span.style, t::Decorations::BOLD);
        assert_eq!(span.unset, t::Decorations::ITALIC);
        let decoded: ItemStack = encoded.into();
        assert_eq!(decoded.damage, stack.damage);
        assert!(decoded.unbreakable);
        assert_eq!(decoded.dye_color, stack.dye_color);
        assert_eq!(decoded.potion_type, stack.potion_type);
        assert_eq!(decoded.potion_color, stack.potion_color);
        assert_eq!(decoded.potion_effects, stack.potion_effects);
        assert_eq!(decoded.hide_flags, stack.hide_flags);
        let name = decoded.display_name.unwrap();
        assert_eq!(name.0[0].style, text::Decorations::BOLD);
        assert_eq!(name.0[0].unset, text::Decorations::ITALIC);
    }
}

pub fn component(spans: Vec<t::Span>) -> Component {
    spans.convert_text()
}
