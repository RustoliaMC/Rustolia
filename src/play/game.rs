use super::session_error::{PacketDiagnostics, PacketOutcome, SessionError};
use super::time;
use super::*;
use crate::chunk::BlockState;
use crate::chunk_wire::{ChunkIds, LightPacket};
use crate::commands::view::Swing;
use crate::level::BuiltinDimension;
use crate::protocol::{
    ClientInformation, ConfiguredClient, Packet, PreparedFrame, keepalive::Reply, pack_position,
};
use crate::protocol_game::{ClientboundSectionBlocksUpdatePacket, SectionBlockChange, SectionPos};
use crate::protocol_game::{SERVERBOUND_TEMPLATE, ServerboundPingRequestPacket, WireCodec};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) mod advancements;
mod attack;
mod attributes;
pub(super) use attributes::entity_in_reach;
mod beds;
mod books;
pub(super) mod boost;
mod buckets;
mod camera;
mod channels;
mod chat;
mod chorus;
mod client_load;
mod operator_packets;
pub(super) use operator_packets::{DebugEvents, acknowledge_configuration};
mod queries;
mod shoulders;
pub use chat::ChatEvents;
pub(super) mod command;
pub use command::{PluginCommand, PluginCommands};
mod containers;
mod controls;
pub use controls::{
    BedEnterResult, CommandDamageActor, CommandDamageSource, ControlReply, CreeperSource,
    EffectCause, FireworkSource, GameModeCause, LifeChange, PlayerControl, PlayerControls,
    PlayerDeath, PlayerHands, RespawnSource, SpawnChangeCause, TeleportCause,
};
mod eating;
mod effects;
mod fishing;
mod hazards;
mod husbandry;
mod interaction;
mod inventory;
mod items;
mod level_info;
mod life;
pub(super) use life::bed_spawn::wake_villager;
mod light;
mod streaming;
pub(super) use light::ViewLights;
mod map_paint;
mod maps;
pub(super) use maps::Carriers;
mod mining;
mod mobs;
mod motion;
mod pearl;
mod pick;
mod portal;
mod profiles;
mod raid;
pub(super) mod recipe_book;
pub use raid::RaidBar;
mod region_bars;
mod riding;
mod rules;
mod scoreboard;
mod shield;
mod signs;
pub(super) mod statistics;
mod throw;
use crate::player_data::{Item, PlayerAbilities};
mod tracking;
mod transfer;
use super::roster::{Pose, Slot};
use super::world::View;
type PacketHandler = dyn Fn(bool, Packet) -> Option<Packet> + Send + Sync;

#[derive(Default)]
pub(super) struct PacketInterceptor {
    enabled: std::sync::atomic::AtomicBool,
    handler: std::sync::OnceLock<Box<PacketHandler>>,
}

impl PacketInterceptor {
    pub(super) fn set(
        &self,
        enabled: bool,
        handler: impl Fn(bool, Packet) -> Option<Packet> + Send + Sync + 'static,
    ) {
        if enabled {
            self.handler.get_or_init(|| Box::new(handler));
        }
        self.enabled.store(enabled, Ordering::Release);
    }

    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    fn intercept(&self, outbound: bool, packet: Packet) -> Option<Packet> {
        if self.enabled()
            && let Some(handler) = self.handler.get()
        {
            return handler(outbound, packet);
        }
        Some(packet)
    }
}

#[cfg(test)]
type Socket = Connection<transport::Transport>;
#[cfg(not(test))]
type Socket = Connection<PlayTransport>;

#[cfg(not(test))]
struct PlayTransport {
    inner: transport::Transport,
    intercept: Arc<PacketInterceptor>,
    threshold: i32,
    bypass: std::cell::Cell<bool>,
}

#[cfg(not(test))]
impl std::ops::Deref for PlayTransport {
    type Target = transport::Transport;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[cfg(not(test))]
impl Read for PlayTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

#[cfg(not(test))]
impl std::io::Write for PlayTransport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.intercept.enabled() || self.bypass.get() {
            self.inner.write_all(buf)?;
            return Ok(buf.len());
        }
        // Connection writes complete batches of play frames here, including
        // shared prepared chunks, before the transport encrypts the bytes.
        struct BatchReader<'a>(&'a [u8]);
        impl Read for BatchReader<'_> {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.0.read(out)
            }
        }
        impl std::io::Write for BatchReader<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                unreachable!("batch is read only")
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut input = Connection::new(BatchReader(buf));
        input.set_compression(self.threshold);
        let mut output = Connection::new(io::Cursor::new(Vec::new()));
        output.set_compression(self.threshold);
        while !input.stream().0.is_empty() {
            let packet = input.receive()?;
            if let Some(packet) = self.intercept.intercept(true, packet) {
                output.send(packet.id, &packet.payload)?;
            }
        }
        self.inner.write_all(output.stream().get_ref())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn send_channel_packet(conn: &mut Socket, packet: &Packet, from_pipeline: bool) -> io::Result<()> {
    #[cfg(not(test))]
    if from_pipeline {
        conn.flush_packets()?;
        conn.stream().bypass.set(true);
        let result = conn
            .send(packet.id, &packet.payload)
            .and_then(|()| conn.flush_packets());
        conn.stream().bypass.set(false);
        return result;
    }
    let _ = from_pipeline;
    conn.send(packet.id, &packet.payload)
}

const BLOCK_UPDATE: u32 = 8;
const SECTION_BLOCKS_UPDATE: u32 = 86;

struct BlockBatch<T>(BTreeMap<[i32; 3], SectionChanges<T>>);

type SectionChanges<T> = BTreeMap<u16, (u32, Option<T>)>;

impl<T> BlockBatch<T> {
    fn new() -> Self {
        Self(BTreeMap::new())
    }

    fn insert(&mut self, pos: [i32; 3], state: u32, entity: Option<T>) {
        let [x, y, z] = pos.map(|n| (n & 15) as u16);
        let relative = (x << 8) | (z << 4) | y;
        self.0
            .entry(pos.map(|n| n >> 4))
            .or_default()
            .insert(relative, (state, entity));
    }
}

fn single_block_packet(pos: [i32; 3], state: u32) -> Packet {
    let mut payload = pack_position(pos).to_be_bytes().to_vec();
    put_varint(&mut payload, state as usize);
    Packet {
        id: BLOCK_UPDATE,
        payload,
    }
}

fn section_block_packet<T>([x, y, z]: [i32; 3], changes: &SectionChanges<T>) -> io::Result<Packet> {
    if changes.len() == 1 {
        let (&relative, &(state, _)) = changes.first_key_value().expect("one change");
        let [dx, dy, dz] = SectionBlockChange {
            relative_pos: relative,
            state_id: state,
        }
        .relative_coordinates();
        return Ok(single_block_packet(
            [
                (x << 4) | i32::from(dx),
                (y << 4) | i32::from(dy),
                (z << 4) | i32::from(dz),
            ],
            state,
        ));
    }
    let payload = ClientboundSectionBlocksUpdatePacket {
        section_pos: SectionPos { x, y, z },
        changes: changes
            .iter()
            .map(|(&relative_pos, &(state_id, _))| SectionBlockChange {
                relative_pos,
                state_id,
            })
            .collect(),
    }
    .encode()?;
    Ok(Packet {
        id: SECTION_BLOCKS_UPDATE,
        payload,
    })
}

fn prepare_block_change(
    conn: &Socket,
    registry: &RegistrySnapshot,
    update: world::Change,
) -> io::Result<Vec<PreparedFrame>> {
    let (state, entity, fizz) = prepare_block_details(conn, registry, &update)?;
    let packet = single_block_packet(update.pos, state);
    let mut frames = vec![conn.prepare(packet.id, &packet.payload)?];
    frames.extend(entity);
    frames.extend(fizz);
    Ok(frames)
}

fn prepare_block_details(
    conn: &Socket,
    registry: &RegistrySnapshot,
    update: &world::Change,
) -> io::Result<(u32, Option<PreparedFrame>, Option<PreparedFrame>)> {
    let position = pack_position(update.pos).to_be_bytes();
    let block = registry
        .block_id(&update.state)
        .ok_or_else(|| invalid("unknown updated block"))?;
    let name = update.state.name().to_string_lossy();
    let entity = if let Some(sign) = &update.sign {
        let kind = crate::chunk::Sign::entity_id(&name)
            .ok_or_else(|| invalid("sign block entity lacks a matching block"))?;
        let body = crate::protocol::sign::block_entity_for(registry, update.pos, sign, kind)?;
        Some(conn.prepare(crate::protocol::sign::BLOCK_ENTITY_DATA, &body)?)
    } else {
        let entity = if let Some(banner) = &update.banner {
            if crate::chunk::Banner::dye(&update.state).is_none() {
                return Err(invalid("banner block entity lacks a matching block"));
            }
            Some((crate::chunk::BANNER, banner.update_tag()))
        } else if let Some(tag) = &update.entity_tag {
            Some((tag.0, tag.1.clone()))
        } else if name == "minecraft:end_gateway" || crate::chunk::Sign::entity_id(&name).is_some()
        {
            return Err(invalid("missing block entity for update"));
        } else {
            None
        };
        if let Some((kind, tag)) = entity {
            let kind = registry
                .block_entity_id(kind)
                .ok_or_else(|| invalid("missing block entity type"))?;
            let mut body = position.to_vec();
            put_varint(&mut body, kind as usize);
            body.extend(crate::nbt::write_network(&tag).map_err(io::Error::other)?);
            Some(conn.prepare(crate::protocol::sign::BLOCK_ENTITY_DATA, &body)?)
        } else {
            None
        }
    };
    let fizz = if update.fizz {
        let mut effect = 1501i32.to_be_bytes().to_vec(); // LevelEvent.LAVA_FIZZ
        effect.extend(position);
        effect.extend([0; 5]);
        Some(conn.prepare(47, &effect)?)
    } else {
        None
    };
    Ok((block, entity, fizz))
}

const OVERWORLD: &str = BuiltinDimension::Overworld.id();
// Network polls can run several times per owner tick (streaming or inbound traffic).
const MAX_SPAWNS_PER_TICK: usize = 128;

#[derive(Default)]
struct SpawnBudget {
    tick: Option<i64>,
    remaining: usize,
}

impl SpawnBudget {
    fn begin(&mut self, tick: i64) {
        if self.tick != Some(tick) {
            self.tick = Some(tick);
            self.remaining = MAX_SPAWNS_PER_TICK;
        }
    }

    fn admit(&mut self, count: usize) -> usize {
        let accepted = self.remaining.min(count);
        self.remaining -= accepted;
        accepted
    }

    fn take(&mut self) -> bool {
        self.admit(1) == 1
    }
}

fn remove_entities(conn: &mut Socket, ids: &[i32]) -> io::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut data = Vec::with_capacity(5 + ids.len() * 5);
    put_varint(&mut data, ids.len());
    for &id in ids {
        put_varint(&mut data, id as u32 as usize);
    }
    conn.send(crate::drops::REMOVE_ENTITIES, &data)
}

const NETWORK_POLL_INTERVAL: Duration = Duration::from_millis(50);
const STREAM_POLL_INTERVAL: Duration = Duration::from_millis(2);
const SERVERBOUND_PUNCH: u32 = 46;
const PLAY_PACKET_BUDGET: usize = 64;

struct SpawnDimension<'a> {
    key: &'a str,
    dimension_type: &'a str,
    sea_level: i32,
}

fn spawn_info(player: &Player, world: &World, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
    dimension_info(
        player,
        registry,
        SpawnDimension {
            key: world.dimension_key(),
            dimension_type: world.dimension_type_key(),
            sea_level: world.sea_level(),
        },
        world.seed(),
        world.flat(),
    )
}

fn dimension_info(
    player: &Player,
    registry: &RegistrySnapshot,
    dimension: SpawnDimension<'_>,
    seed: Option<i64>,
    flat: bool,
) -> io::Result<Vec<u8>> {
    let abilities = player.abilities;
    let mut login = Vec::new();
    let holder = registry
        .id("minecraft:dimension_type", dimension.dimension_type)
        .ok_or_else(|| invalid("missing destination dimension type"))?;
    put_varint(&mut login, holder as usize);
    put_string(&mut login, dimension.key);
    let seed = seed.map_or(0i64, |seed| {
        let digest = crate::crypto::sha256(&seed.to_le_bytes());
        i64::from_le_bytes(digest[..8].try_into().unwrap())
    });
    login.extend(seed.to_be_bytes());
    login.extend([
        abilities.mode.id(),
        abilities.previous.map_or(0, |prev| prev.id() + 1),
        0,
        flat as u8,
        player.life.previous_death.is_some() as u8,
    ]);
    if let Some((name, pos)) = &player.life.previous_death {
        put_string(&mut login, name);
        login.extend(interaction::pack(*pos).to_be_bytes());
    }
    put_varint(&mut login, player.life.portal_cooldown as u32 as usize);
    // FlatLevelSource overrides the noise generator sea level. Both
    // fields are signed Java VarInts, including the negative flat value.
    let sea_level = if flat { -63 } else { dimension.sea_level };
    put_varint(&mut login, sea_level as u32 as usize);
    Ok(login)
}

fn write_level_keys(
    login: &mut Vec<u8>,
    destination: &str,
    levels: &[&str],
) -> io::Result<()> {
    if !levels.contains(&destination)
        || levels
            .iter()
            .enumerate()
            .any(|(i, level)| levels[..i].contains(level))
    {
        return Err(invalid("invalid login level keys"));
    }
    put_varint(login, levels.len());
    for level in levels {
        put_string(login, level);
    }
    Ok(())
}

fn enter(session: &mut Session<'_>, player: &Player, profile: &Profile) -> io::Result<()> {
    let conn = &mut *session.conn;
    let slot = session.slot;
    let world = session.world;
    let registry = session.registry;
    let pose = player.pose;
    let abilities = player.abilities;
    #[cfg(not(test))]
    let transport = &conn.stream().inner;
    #[cfg(test)]
    let transport = conn.stream();
    let online = matches!(transport, transport::Transport::Encrypted(_));
    // ClientboundLoginPacket and CommonPlayerSpawnInfo
    let mut login = slot.id.to_be_bytes().to_vec();
    login.push(u8::from(world.hardcore()));
    let levels: Vec<_> = if let Some(worlds) = session.worlds {
        worlds
            .active_levels()
            .map(|level| level.world.dimension_key())
            .collect()
    } else {
        world
            .login_dimensions()
            .iter()
            .map(|level| level.id())
            .collect()
    };
    write_level_keys(&mut login, world.dimension_key(), &levels)?;
    put_varint(&mut login, slot.max_players());
    login.extend([world.view_distance(), world.simulation_distance()]);
    login.extend(session.client_rules.login());
    login.extend(spawn_info(player, world, registry)?);
    login.extend([online as u8, session.chat.login_enforces_secure_chat as u8]);
    conn.send(50, &login)?;

    conn.send(10, &level_info::difficulty(session.difficulty))?;
    conn.send(65, &abilities.packet())?;
    conn.send(107, &[player.selected as u8])?;
    let recipes = world.active_recipes();
    if let Some(tables) = &recipes.stonecutting {
        conn.send(crate::stonecutter::UPDATE_RECIPES, tables.update_packet())?;
    }
    let level = slot.operator_level();
    command::send_level(conn, slot.id, level.unwrap_or(4))?;
    // The Bukkit player and its permission attachments exist only after join.
    let commands = command::for_mounts(command::available(world, level, false), session.worlds);
    conn.send(16, &commands.tree())?;
    session.sent_level = level;
    session.sent_commands = commands;
    player.send_recipe_book(session, &recipes)?;
    session.sync_scoreboard()?;
    session.conn.send(73, &position_packet(1, pose))?;
    // Paper sends level info both before adding the player to the
    // destination and after publishing the initial player list.
    session.send_level_info()?;
    session.sync_bosses()?;
    session.send_view_settings()?;
    tracking::tab(session.conn, profile, abilities.mode)?;
    session.send_level_info()
}

fn position_packet(id: u32, pose: Pose) -> Vec<u8> {
    position_with_motion(id, pose, [0.; 3])
}

fn position_with_motion(id: u32, pose: Pose, motion: [f64; 3]) -> Vec<u8> {
    let mut data = Vec::new();
    put_varint(&mut data, id as usize);
    for v in pose.pos {
        data.extend(v.to_be_bytes());
    }
    for v in motion {
        data.extend(v.to_be_bytes());
    }
    for v in pose.rotation {
        data.extend(v.to_be_bytes());
    }
    data.extend([0; 4]);
    data
}

fn send_center(conn: &mut Socket, center: ChunkPos) -> io::Result<()> {
    let mut point = Vec::new();
    for c in [center.x, center.z] {
        put_varint(&mut point, c as u32 as usize);
    }
    conn.send(96, &point)
}

/// Per-connection state. An owner publishes immutable chunk snapshots and
/// queues edits. Only the connection thread writes prepared packets.
struct Session<'a> {
    conn: &'a mut Socket,
    registry: &'a RegistrySnapshot,
    world: &'a World,
    worlds: Option<&'a dimensions::Worlds>,
    slot: &'a Slot,
    /// Server-wide scoreboard, teams, boss bars, stopwatches and difficulty.
    time: &'a time::Time,
    /// Current level's rules, weather, sleep vote and clocks.
    level_time: &'a time::Time,
    armor: Option<&'a crate::armor::Armor>,
    targeting: Option<&'a crate::targeting::Targeting>,
    consumables: Option<&'a crate::consumption::Consumables>,
    plugin_commands: Option<&'a PluginCommands>,
    native_commands: Option<command::NativeCommands>,
    join_commands: Vec<Packet>,
    sent_level: Option<u8>,
    sent_commands: crate::commands::CommandSet,
    chat: chat::Chat<'a>,
    clicks: crate::protocol::custom::ClickHandler,
    payloads: Vec<crate::protocol::custom::Payload>,
    channels_ready: bool,
    client_info: Option<ClientInformation>,
    pending_packs: std::collections::VecDeque<([u8; 16], u8)>,
    controls: Option<&'a PlayerControls>,
    permissions: Option<&'a PlayerPermissions>,
    containers: &'a crate::config::PurpurContainers,
    player_details: bool,
    allow_flight: bool,
    movement_multiplier: f64,
    moved_wrongly_threshold: f64,
    interaction_buffer: f64,
    transfer_screen: bool,
    appearance: transfer::Appearance,
    filter_text: bool,
    cursor: time::Cursor,
    scores: time::ScoreCursor,
    boss_events: Arc<crate::boss::BossEvents>,
    bosses: crate::boss::Cursor,
    region_bars: &'a crate::config::RegionBars,
    flush_location_while_knockback: bool,
    filter_velocity_packet: bool,
    vanilla: Option<&'a command::vanilla::Runtime>,
    command_result: Option<i32>,
    command_feedback: Option<(BuiltinDimension, String)>,
    command_replies: std::collections::VecDeque<command::mailbox::PendingReplies>,
    border_revision: u64,
    spawn_revision: u64,
    difficulty: (crate::properties::Difficulty, bool),
    ticking: (TickRate, bool),
    last_tick_check: Instant,
    tick_updates: u64,
    last_book_edit: Option<Instant>,
    packet_diagnostics: PacketDiagnostics,
    interaction_swings: Option<[Swing; 2]>,
    recipe_watch: recipe_book::Watch,
    map_render: Option<&'a crate::maps::RenderMap>,
    client_rules: rules::ClientFlags,
    sent_simulation_distance: u8,
    view: View,
    stream: streaming::Stream,
    load_budget: Arc<world::streaming::Budget>,
    delivery: crate::config::ChunkDelivery,
    sent_distance: Option<u8>,
    lights: std::collections::HashMap<ChunkPos, Arc<light::Delivery>>,
    revisions: std::collections::HashMap<ChunkPos, u64>,
    core_refresh: std::collections::HashSet<ChunkPos>,
    core_retry_at: Option<Instant>,
}

impl<'a> Session<'a> {
    fn new(
        conn: &'a mut Socket,
        registry: &'a RegistrySnapshot,
        world: &'a World,
        slot: &'a Slot,
        time: &'a time::Time,
        settings: &'a PlaySettings,
        view: View,
    ) -> Self {
        let mut cursor = time::Cursor::default();
        let level_time = world.time.as_ref().unwrap_or(time);
        let difficulty = level_time.initial_difficulty(world, &mut cursor, settings.difficulty);
        if world.shared_time && world.builtin_dimension() != Some(BuiltinDimension::Overworld) {
            cursor.manager = Some(time.clone());
        }
        let mut stream = streaming::Stream::joining(settings.threshold);
        stream.set_events(
            settings.player_chunk_events.as_ref(),
            slot.id,
            world.dimension(),
        );
        let delivery = streaming::delivery(settings);
        Self {
            conn,
            registry,
            world,
            worlds: None,
            slot,
            view,
            stream,
            load_budget: Arc::new(world::streaming::Budget::new(delivery)),
            delivery,
            sent_distance: None,
            lights: Default::default(),
            revisions: Default::default(),
            core_refresh: Default::default(),
            core_retry_at: None,
            time,
            level_time,
            cursor,
            scores: Default::default(),
            boss_events: time.bosses(),
            bosses: Default::default(),
            region_bars: &settings.region_bars,
            flush_location_while_knockback: settings.flush_location_while_knockback,
            filter_velocity_packet: settings.filter_velocity_packet,
            vanilla: None,
            command_result: None,
            command_feedback: None,
            command_replies: Default::default(),
            border_revision: 0,
            spawn_revision: 0,
            difficulty,
            ticking: (settings.rate, false),
            last_tick_check: Instant::now(),
            tick_updates: world.live.tick_updates(),
            last_book_edit: None,
            packet_diagnostics: PacketDiagnostics::default(),
            interaction_swings: None,
            recipe_watch: Default::default(),
            map_render: settings.map_render.as_ref(),
            client_rules: rules::ClientFlags::from(level_time.rules()),
            sent_simulation_distance: slot.simulation_distance(world),
            armor: settings.armor.as_deref(),
            targeting: settings.targeting.as_deref(),
            consumables: settings.consumables.as_deref(),
            plugin_commands: settings.plugin_commands.as_ref(),
            native_commands: settings
                .plugin_commands
                .as_ref()
                .map(|_| command::NativeCommands::register(slot)),
            join_commands: Vec::new(),
            sent_level: None,
            sent_commands: crate::commands::CommandSet::only(&[]),
            chat: chat::Chat::new(settings),
            clicks: crate::protocol::custom::ClickHandler::new(
                &settings.configuration_tasks.clicks,
            ),
            payloads: Vec::new(),
            channels_ready: false,
            client_info: None,
            pending_packs: Default::default(),
            controls: settings.controls.as_ref(),
            permissions: settings.player_permissions.as_ref(),
            containers: &settings.purpur_containers,
            player_details: settings.player_details,
            allow_flight: settings.allow_flight,
            movement_multiplier: settings.moved_too_quickly_multiplier,
            moved_wrongly_threshold: settings.moved_wrongly_threshold,
            interaction_buffer: attributes::interaction_buffer(settings),
            transfer_screen: settings.display_world_load_screen_for_cross_region_transfers,
            appearance: Default::default(),
            filter_text: false,
        }
    }

    fn sync_bosses(&mut self) -> io::Result<()> {
        self.boss_events
            .sync(&mut self.bosses, self.slot.profile_id, |id, body| {
                self.conn.send(id, body)
            })
    }

    fn sync_time(&mut self) -> io::Result<()> {
        self.sync_rule_changes()?;
        self.sync_tick_state()?;
        self.sync_spawn()?;
        let view = self.slot.presentation.atmosphere(
            self.world.dimension(),
            self.level_time.game_time(),
            false,
        );
        self.cursor.select_clock(view.clock, view.resync);
        let (time, weather) = self.level_time.poll(&mut self.cursor, self.slot.id);
        self.level_time.poll_difficulty(&mut self.cursor);
        self.send_difficulty_changes()?;
        self.sync_scoreboard()?;
        self.sync_bosses()?;
        if let Some(packet) = time {
            self.conn.send(115, &packet)?;
        }
        if view.weather_changed {
            let raining = view.downfall.unwrap_or_else(|| {
                self.world.dimension() == BuiltinDimension::Overworld
                    && self.level_time.climate().1.is_raining()
            });
            self.conn
                .send(39, &[if raining { 2 } else { 1 }, 0, 0, 0, 0])?;
        }
        if let Some(rain) = view.rain {
            let [a, b, c, d] = rain.to_be_bytes();
            self.conn.send(39, &[7, a, b, c, d])?;
        }
        if self.world.dimension() == BuiltinDimension::Overworld {
            for mut body in weather {
                if let Some(downfall) = view.downfall {
                    if body[0] != 8 {
                        continue;
                    }
                    if !downfall {
                        body[1..].fill(0);
                    }
                }
                self.conn.send(39, &body)?;
            }
        }
        Ok(())
    }

    fn send_difficulty_changes(&mut self) -> io::Result<()> {
        for update in self.cursor.difficulty.drain(..) {
            self.difficulty = update;
            self.conn.send(10, &level_info::difficulty(update))?;
        }
        Ok(())
    }

    fn refresh(&mut self, player: &Player) -> io::Result<()> {
        self.slot.set_loading_mode(player.abilities.mode);
        self.recenter(player.pose.chunk())?;
        self.publish(player);
        Ok(())
    }

    fn publish(&self, player: &Player) {
        let metadata = player.metadata(&self.world.visual_settings());
        self.slot.publish(
            player.pose,
            player.equipment(),
            (player.abilities.mode, player.abilities.previous),
            metadata,
            self.player_details
                .then(|| (player.details(), &player.hidden_equipment)),
            self.player_details
                .then(|| player.plugin_snapshot(metadata.flags)),
            player.data_snapshot(self).ok().map(Arc::new),
        );
        if self.player_details {
            player.menus.publish(self.slot, &player.inventory);
        }
    }

    fn recenter(&mut self, center: ChunkPos) -> io::Result<()> {
        if center != self.view.center
            || (center != self.view.anchor() && self.slot.can_generate(self.world))
        {
            let (next, chunks) = self
                .world
                .watch_player(self.slot, center, Some(&self.view))?;
            self.install_view(next, chunks, center)?;
        }
        Ok(())
    }

    fn install_view(
        &mut self,
        mut next: View,
        mut chunks: Vec<Arc<crate::chunk::ChunkData>>,
        center: ChunkPos,
    ) -> io::Result<()> {
        let anchor = next.anchor();
        next.center = center;
        next.sync_simulation(
            self.world,
            self.slot
                .distances_for(self.world, self.delivery.auto_distance),
            self.slot.can_generate(self.world),
            &self.load_budget,
        )?;
        self.slot.move_to(center)?;
        self.flush()?;
        send_center(self.conn, anchor)?;
        let radius = self.send_distance();
        for old in world::grid(self.view.anchor()).filter(|&p| !world::visible(anchor, p)) {
            if radius != 0
                && let Some(revision) = self.revisions.get(&old)
            {
                let stamp = world::streaming::Stamp::retained_core(&self.view, old, *revision);
                if !self.stream.retain_core_column(anchor, old, radius, stamp) {
                    self.stream.forget(self.conn, old)?;
                }
            }
            self.lights.remove(&old);
            self.revisions.remove(&old);
            self.core_refresh.remove(&old);
        }
        // A promoted outer column remains visible to the client even if
        // its authoritative core replacement has to wait for an ACK.
        for pos in world::grid(anchor) {
            if let Some(revision) = self.stream.promoted_revision(pos) {
                self.revisions.insert(pos, revision);
            }
        }
        self.stream.relocate(self.conn, &next, radius)?;
        self.view = next;
        for chunk in &mut chunks {
            if let Some(fresh) = self.view.chunk(chunk.pos()) {
                *chunk = fresh;
            }
        }
        self.relight(&chunks)
    }
}

const ENTITY_VERTICAL_LIMIT: f64 = 20_000_000.;

fn clamp_entity_position([x, y, z]: [f64; 3], horizontal: f64) -> [f64; 3] {
    [
        x.clamp(-horizontal, horizontal),
        y.clamp(-ENTITY_VERTICAL_LIMIT, ENTITY_VERTICAL_LIMIT),
        z.clamp(-horizontal, horizontal),
    ]
}

pub(super) fn saved_entity_position(pos: [f64; 3]) -> [f64; 3] {
    clamp_entity_position(pos, 30_000_512.)
}

pub(super) fn allowed([x, y, z]: [f64; 3]) -> bool {
    x.abs() < 29_999_984. && z.abs() < 29_999_984. && y.abs() <= ENTITY_VERTICAL_LIMIT
}

struct Player {
    stats: statistics::Statistics,
    random: crate::random::XoroshiroRandomSource,
    abilities: PlayerAbilities,
    flight_override: Option<(GameMode, bool)>,
    invisibility_override: Option<(bool, bool)>,
    mining: Option<mining::Dig>,
    attack: attack::AttackState,
    life: life::Life,
    client_load: client_load::ClientLoad,
    motion: motion::Movement,
    velocity: [f64; 3],
    camera: Option<camera::Camera>,
    waypoint: crate::protocol::waypoint::Icon,
    post_effects: crate::player_data::PostEffects,
    ride: Option<riding::Ride>,
    shoulders: shoulders::Shoulders,
    experience: crate::experience::Experience,
    bars: crate::player_data::RegionBars,
    persistent_data: Arc<std::sync::Mutex<crate::auxiliary::PersistentData>>,
    scoreboard_tags: Arc<std::sync::Mutex<crate::auxiliary::EntityTags>>,
    warden: Arc<std::sync::Mutex<crate::player_data::WardenTracker>>,
    advancements: Option<advancements::Progress>,
    recipe_book: Option<Arc<recipe_book::LiveBook>>,
    displays: region_bars::Displays,
    attributes: crate::attributes::Attributes,
    attribute_packet: Option<Arc<[u8]>>,
    equipment_attribute_keys: Vec<crate::attributes::Key>,
    xp_delay: i32,
    pose: Pose,
    last_move: Option<PlayerLocation>,
    teleport: u32,
    waiting: bool,
    debug_tracking: Option<Box<operator_packets::DebugTracking>>,
    debug_subscriptions: std::collections::BTreeSet<crate::protocol_game::DebugSubscription>,
    selected: usize,
    inventory: [Option<Item>; 41],
    hidden_equipment: [Option<Item>; 2],
    menus: containers::Containers,
    sign_editor: Option<world::SignEditor>,
    ender: containers::EnderChest,
    drop_window: Option<(Instant, u8)>,
    confirmed: Option<Pose>,
    disable_player_saving: bool,
    confirmed_dimension: String,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            stats: Default::default(),
            random: crate::random::XoroshiroRandomSource::new(0),
            abilities: PlayerAbilities::new(GameMode::Creative),
            flight_override: None,
            invisibility_override: None,
            mining: None,
            attack: Default::default(),
            life: Default::default(),
            client_load: Default::default(),
            motion: Default::default(),
            velocity: [0.; 3],
            camera: None,
            waypoint: Default::default(),
            post_effects: Default::default(),
            ride: None,
            shoulders: Default::default(),
            experience: Default::default(),
            bars: Default::default(),
            persistent_data: Default::default(),
            scoreboard_tags: Default::default(),
            warden: Default::default(),
            advancements: None,
            recipe_book: None,
            displays: Default::default(),
            attributes: Default::default(),
            attribute_packet: None,
            equipment_attribute_keys: Vec::new(),
            xp_delay: 0,
            pose: Pose::default(),
            last_move: None,
            teleport: 1,
            waiting: true,
            debug_tracking: None,
            debug_subscriptions: Default::default(),
            selected: 0,
            inventory: std::array::from_fn(|_| None),
            hidden_equipment: Default::default(),
            menus: Default::default(),
            sign_editor: None,
            ender: Default::default(),
            drop_window: None,
            confirmed: None,
            disable_player_saving: false,
            confirmed_dimension: OVERWORLD.to_owned(),
        }
    }
}

fn read<const N: usize>(data: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    data.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn end(data: &[u8]) -> io::Result<()> {
    if data.is_empty() {
        Ok(())
    } else {
        Err(invalid("trailing packet data"))
    }
}

impl Player {
    fn details(&self) -> roster::DetailSource<'_> {
        roster::DetailSource {
            inventory: &self.inventory,
            selected: self.selected,
            vitals: self.life.state,
            max_health: self.max_health(),
            experience: self.experience,
            xp_delay: self.xp_delay,
            sleep_ticks: self.life.sleep_ticks,
        }
    }

    fn decode_movement(&self, id: u32, mut data: &[u8]) -> io::Result<Pose> {
        let mut pose = self.pose;
        if matches!(id, 0 | 30 | 31) {
            for v in &mut pose.pos {
                *v = f64::from_be_bytes(read(&mut data)?);
                if !v.is_finite() {
                    return Err(invalid("invalid player position"));
                }
            }
        }
        if matches!(id, 0 | 31 | 32) {
            for v in &mut pose.rotation {
                *v = f32::from_be_bytes(read(&mut data)?);
                if !v.is_finite() {
                    return Err(invalid("invalid player rotation"));
                }
            }
        }
        if matches!(id, 30 | 31) {
            pose.pos = clamp_entity_position(pose.pos, 30_000_000.);
        }
        if id == 0 {
            // The echo can be for a position loaded at the saved entity bounds.
            pose.pos = saved_entity_position(pose.pos);
            // Protocol 777 echoes the final absolute angles and omits movement flags.
            pose.rotation = pose
                .rotation
                .map(crate::entity_ai_core::control::wrap_degrees);
            pose.grounded = false;
        } else {
            pose.grounded = read::<1>(&mut data)?[0] & 1 != 0;
        }
        end(data)?;
        Ok(pose)
    }

    fn movement(&mut self, id: u32, data: &[u8], multiplier: Option<f64>) -> io::Result<bool> {
        let pose = self.decode_movement(id, data)?;
        self.apply_movement(id, pose, multiplier)
    }

    fn apply_movement(&mut self, id: u32, pose: Pose, multiplier: Option<f64>) -> io::Result<bool> {
        if !self.prepare_movement(id, pose) {
            return Ok(false);
        }
        if self.moved_too_quickly(pose, multiplier) {
            self.begin_teleport(self.pose.pos);
            return Ok(true);
        }
        self.pose = pose;
        Ok(false)
    }

    fn prepare_movement(&mut self, id: u32, pose: Pose) -> bool {
        if self.waiting
            || self.life.sleeping.is_some()
            || (id != 0 && (!self.client_load.ready() || self.camera.is_some()))
        {
            return false;
        }
        if self.ride.is_some() {
            // A passenger may look around, but cannot independently walk.
            self.pose.rotation = pose.rotation;
            self.motion.passenger_look();
            return false;
        }
        true
    }

    fn refresh_after_profile_change(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let mut fields = spawn_info(self, session.world, session.registry)?;
        fields.push(3); // KEEP_ALL_DATA
        session.conn.send(84, &fields)?;
        session.conn.send(65, &self.abilities.packet())?;
        self.begin_teleport(self.pose.pos);
        session.conn.send(73, &position_packet(self.teleport, self.pose))?;
        session.resend_permissions()?;
        session.send_level_info()?;
        self.sync_contents(session)?;
        self.refresh_self_data(session)?;
        session.conn.send(107, &[self.selected as u8])?;
        session.conn.send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        self.send_active_effects(session)?;
        self.life.sent = None;
        self.sync_health(session)
    }

    fn begin_teleport(&mut self, pos: [f64; 3]) {
        self.motion.reset_position(pos);
        if let Some(ride) = &mut self.ride {
            ride.reset_floating();
        }
        self.sign_editor = None;
        self.life.state.fall_distance = 0.;
        // internalTeleport wraps before sending Integer.MAX_VALUE.
        self.teleport = (self.teleport + 1) % i32::MAX as u32;
        self.pose.pos = pos;
        self.last_move = Some(self.pose.into());
        self.mining = None;
        self.waiting = true;
    }

    /// ServerGamePacketListenerImpl resets lastActionTime for actions and
    /// accepted displacement. A client's routine tick traffic is passive.
    fn active_input(&self, id: u32, previous: [f64; 3], slot: &Slot) -> bool {
        let loaded = self.client_load.ready();
        match id {
            12 => true, // Client command, including respawn
            _ if self.dead() => false,
            1 => loaded && self.abilities.mode != GameMode::Spectator,
            7 | 8 => true,
            9 => slot.chat_visibility() != roster::ChatVisibility::Hidden,
            crate::menu::CONTAINER_BUTTON_CLICK | crate::menu::CONTAINER_CLICK => true,
            26 | 41..=43 | 66 | 67 => loaded,
            30 | 31 if loaded && !self.waiting => {
                self.pose
                    .pos
                    .into_iter()
                    .zip(previous)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f64>()
                    > f64::from(1.0e-5_f32)
            }
            39 | SERVERBOUND_PUNCH | 54 | 62 => true, // Place recipe, punch, hotbar, sign
            63 => loaded && self.abilities.mode == GameMode::Spectator,
            // The editor and debug handlers do not reset lastActionTime.
            _ => false,
        }
    }

    fn select_hotbar(&mut self, session: &mut Session<'_>, selected: usize) -> io::Result<()> {
        if self.selected == selected {
            return Ok(());
        }
        if self
            .life
            .active
            .as_ref()
            .is_some_and(|(active, _)| active.hand() == crate::consumption::Hand::Main)
        {
            self.cancel_use(session)?;
        }
        self.selected = selected;
        Ok(())
    }

    fn handle(&mut self, packet: Packet, session: &mut Session<'_>) -> Result<(), SessionError> {
        // A plugin callback can run between two frames in one socket read.
        // Apply the accepted selection before interpreting an echo or drop.
        if session.player_details {
            for _ in 0..command::mailbox::CAPACITY {
                if !session.slot.pending_player_edits() || session.slot.kick_message().is_some() {
                    break;
                }
                self.poll_commands(session)?;
            }
        }
        self.refresh_enchantments(session)?;
        // Capture the animation before an interaction can consume or replace the stack.
        if matches!(packet.id, 26 | 66 | 67)
            || (packet.id == 41 && packet.payload.first() == Some(&6))
        {
            session.interaction_swings =
                Some([false, true].map(|offhand| self.item_swing(offhand, false)));
        }
        let result = self.handle_packet(packet, session);
        session.interaction_swings = None;
        result
    }

    fn handle_packet(
        &mut self,
        packet: Packet,
        session: &mut Session<'_>,
    ) -> Result<(), SessionError> {
        let mut data = packet.payload.as_slice();
        match packet.id {
            21 | 22 | 50 => return session.handle_channel(packet),
            16 | 23 | 27 | 45 | 55 | 56 | 59 | 60 | 61 | 65 | 68 => {
                self.operator_packet(session, packet.id, data)?;
            }
            id if self.life.sleeping.is_some() && !matches!(id, 0 | 5..=15 | 30..=33 | 42 | 44) => {
            }
            id if self.dead() && !matches!(id, 0 | 6 | 10..=15 | 44) => {}
            1 if !self.waiting
                && self.client_load.ready()
                && self.abilities.mode != GameMode::Spectator =>
            {
                let entity = varint(&mut data, 5)? as i32;
                end(data)?;
                if entity == session.slot.id {
                    return Err(invalid("cannot attack self").into());
                }
                self.attack_from_client(session, entity)?;
            }
            2 | 25 => self.tag_query(session, packet.id, data)?,
            4 => {
                // Paper only accepts changes through the server difficulty command.
                varint(&mut data, 5)?;
                end(data)?;
            }
            29 => {
                let [locked] = read(&mut data)?;
                end(data)?;
                if session.slot.operator_level().is_none_or(|level| level >= 2) {
                    session
                        .level_time
                        .lock_difficulty(session.world, locked != 0)?;
                    session.level_time.poll_difficulty(&mut session.cursor);
                    session.send_difficulty_changes()?;
                }
            }
            3 if !self.waiting => {
                let slot = varint(&mut data, 5)? as i32;
                let index = varint(&mut data, 5)? as i32;
                end(data)?;
                if index < -1 {
                    return Err(invalid("invalid bundle selection").into());
                }
                self.select_bundle(session, slot, index)?;
            }
            5 if !self.waiting => {
                let mode =
                    GameMode::from_id(varint(&mut data, 5)? as i32).unwrap_or(GameMode::Survival);
                end(data)?;
                if session
                    .permitted(session.slot.operator_level(), self.confirmed.is_some())?
                    .contains(crate::commands::CommandKind::GameMode)
                {
                    self.change_mode(mode, session, true)?;
                }
            }
            6 => session.chat_ack(data)?,
            7 | 8
                if self.waiting
                    && self.confirmed.is_none()
                    && session.plugin_commands.is_some() =>
            {
                // The initial position precedes PlayerJoinEvent. There is no
                // Bukkit sender yet, so retain only a bounded set of packets.
                // Allow the full command plus signature and last-seen fields.
                if data.len() > 128 * 1024
                    || session.join_commands.len() >= command::mailbox::CAPACITY
                {
                    return Err(invalid("command buffer exceeded before join").into());
                }
                session.join_commands.push(packet);
            }
            7 | 8 if !self.waiting || session.plugin_commands.is_some() => {
                // The listener checks spam after dispatch, including a
                // command cancelled by a preprocessing callback.
                if packet.id == 8 {
                    if let Some(input) = session.signed_command(data)? {
                        let result = self.execute_command(session, input);
                        session.chat.clear_command();
                        result?;
                    }
                } else {
                    self.command(session, data)?;
                }
                session.check_command_spam()?;
            }
            9 if !self.waiting => session.player_chat(data)?,
            10 => session.chat_session(data)?,
            11 => {
                let rate = f32::from_be_bytes(read(&mut data)?);
                end(data)?;
                session.stream.acknowledged(rate);
            }
            12 => {
                let action = varint(&mut data, 5)?;
                end(data)?;
                if action == 0 {
                    if let Some(detached) = self.exit_credits() {
                        self.finish_respawn(session, detached, true)?;
                    } else {
                        self.respawn(session)?;
                    }
                } else if action == 1 {
                    self.stats.reply(session)?;
                } else if action == 2
                    && !self.waiting
                    && session
                        .commands()
                        .contains(crate::commands::CommandKind::GameRule)
                {
                    session.send_rules()?;
                }
            }
            13 => {
                end(data)?;
                self.attack.client_tick_end();
                session.slot.player_notice(PlayerNotice::ClientTickEnd);
            }
            44 => {
                end(data)?;
                self.client_load.confirm();
                if self.confirmed.is_some() {
                    self.client_load.notify(session.slot)?;
                }
            }
            14 => {
                let info = ClientInformation::decode(data)?;
                session.appearance = (&info).into();
                session.filter_text = info.filter_text;
                session.slot.update_client_options(&info);
                session.client_info = Some(info);
            }
            15 => {
                let (id, text) = command::suggestion_request(
                    data,
                    session.slot.operator_level().is_none_or(|level| level >= 2),
                )?;
                let Some(text) = text else {
                    session.empty_suggestions(id)?;
                    return Ok(());
                };
                if !self.waiting
                    && text
                        .strip_prefix('/')
                        .unwrap_or(text)
                        .starts_with("attribute ")
                {
                    command::attribute::suggest(self, session, id, text)?;
                } else {
                    session.suggest(id, text, !self.waiting)?;
                }
            }
            crate::menu::CONTAINER_BUTTON_CLICK if !self.waiting => {
                self.handle_button(session, data)?
            }
            crate::menu::CONTAINER_CLICK if !self.waiting => self.handle_click(session, data)?,
            crate::menu::CONTAINER_CLOSE => self.handle_close(session, data)?,
            20 if !self.waiting => self.toggle_crafter_slot(session, data)?,
            recipe_book::SETTINGS => self.change_book_settings(session, data)?,
            recipe_book::SEEN => self.mark_recipe_seen(session, data)?,
            advancements::SEEN => self.seen_advancements(session, data)?,
            crate::menu::RENAME_ITEM if !self.waiting => self.handle_rename(session, data)?,
            books::EDIT_BOOK if !self.waiting => self.edit_book(session, data)?,
            26 if !self.waiting && self.client_load.ready() => {
                self.interact_animal(session, data)?
            }
            34 => self.vehicle_packet(session, data)?,
            35 => self.paddle_boat(data)?,
            36 | 37 if !self.waiting && self.client_load.ready() => {
                self.pick_item(session, packet.id, data)?
            }
            30..=33 if self.ride.is_some() => {
                self.movement(packet.id, data, None)?;
                self.update_steering();
            }
            30..=33 if self.life.sleeping.is_some() && self.client_load.ready() => {
                let requested = self.decode_movement(packet.id, data)?;
                if !self.waiting && self.movement_distance_squared(requested) > 1. {
                    let [yaw, pitch] = requested
                        .rotation
                        .map(crate::entity_ai_core::control::wrap_degrees);
                    // Canvas builds the event destination with zero relative offsets.
                    self.correction_teleport(
                        session,
                        PlayerLocation {
                            pos: self.pose.pos.map(|coord| 0. + coord),
                            rotation: [0. + yaw, (0. + pitch).clamp(-90., 90.)],
                        },
                    )?;
                }
            }
            30..=33 if self.camera.is_some() || !self.client_load.ready() => {
                // Decode and reject malformed movement even while loading.
                self.movement(packet.id, data, None)?;
            }
            0 | 30..=33 => {
                if packet.id == 0 {
                    if varint(&mut data, 5)? != self.teleport {
                        return Ok(());
                    }
                    if !self.waiting {
                        return Err(invalid("duplicate teleport response").into());
                    }
                }
                let requested = self.decode_movement(packet.id, data)?;
                if packet.id == 0 {
                    // begin_teleport already snapped the pose. Validate the echo
                    // from that destination, even after a dimension change.
                    session.recenter(self.pose.chunk())?;
                    self.confirm_teleport();
                }
                let old = self.pose;
                let supported = self.motion.collision_below;
                if self.checked_movement(packet.id, requested, session)? {
                    session
                        .conn
                        .send(73, &position_packet(self.teleport, self.pose))?;
                } else if self.redirect_move(session, old)? {
                    return Ok(());
                } else if self.blocked_spectator_move(session, old)? {
                    session
                        .conn
                        .send(73, &position_packet(self.teleport, self.pose))?;
                } else {
                    self.fall(session, old)?;
                    if !self.waiting {
                        self.accept_movement(session, old, supported);
                        self.attack.moved(old.pos, self.pose.pos);
                    }
                }
            }
            39 if !self.waiting => self.handle_place_recipe(session, data)?,
            40 => {
                let [flags] = read(&mut data)?;
                end(data)?;
                let flying = flags & 2 != 0;
                if !self.waiting && self.allows_flight() && self.abilities.flying != flying {
                    if session
                        .control(PlayerControl::ToggleFlight(flying))?
                        .cancelled
                    {
                        self.send_plugin_abilities(session)?;
                    } else {
                        self.abilities.flying = flying;
                    }
                }
            }
            41 | 66 => self.interact(packet.id, data, session)?,
            42 if !self.waiting => self.player_command(session, data)?,
            43 if !self.waiting => self.input(session, data)?,
            SERVERBOUND_PUNCH => {
                // Protocol 777 punches have no hand field. Offhand swings
                // originate from the corresponding item or entity interaction.
                end(data)?;
                if !self.waiting && self.abilities.mode != GameMode::Spectator {
                    self.punch(session)?;
                }
            }
            crate::menu::SELECT_TRADE if !self.waiting => self.select_trade(session, data)?,
            53 if !self.waiting => self.select_beacon(session, data)?,
            54 => {
                let selected = usize::from(u16::from_be_bytes(read(&mut data)?));
                if selected >= 9 {
                    return Err(invalid("unknown hotbar slot").into());
                }
                end(data)?;
                if self.selected == selected || self.waiting {
                    return Ok(());
                }
                if session
                    .control(PlayerControl::HeldSlot {
                        from: self.selected as u8,
                        to: selected as u8,
                    })?
                    .cancelled
                {
                    session.conn.send(107, &[self.selected as u8])?;
                    return Ok(());
                }
                self.select_hotbar(session, selected)?;
            }
            57 if self.abilities.mode == GameMode::Creative && !self.waiting => {
                self.creative_slot(data, session)?
            }
            58 if !self.waiting
                && session
                    .commands()
                    .contains(crate::commands::CommandKind::GameRule) =>
            {
                session.set_rules(data)?
            }
            crate::protocol::sign::SIGN_UPDATE if !self.waiting && self.client_load.ready() => {
                self.update_sign(session, data)?;
            }
            63 | 64
                if !self.waiting
                    && self.client_load.ready()
                    && self.abilities.mode == GameMode::Spectator =>
            {
                self.spectator_action(session, packet.id, data)?;
            }
            67 if !self.waiting => self.use_item(session, data)?,
            // Guarded actions above are ignored when the player's state disallows them.
            1 | 3 | 5 | 7 | 8 | 9 | 17 | 18 | 20 | 24 | 26 | 36 | 37 | 39 | 42 | 43 | 49 | 52
            | 53 | 57 | 58 | 62 | 63 | 64 | 67 => (),
            _ => session.packet_diagnostics.rejected(
                PacketOutcome::Ignored,
                format_args!("unknown game packet {}", packet.id),
            ),
        }
        Ok(())
    }
    // Position and world are one persistence checkpoint. An unacknowledged
    // transfer must not save old coordinates in the destination dimension.
    fn confirm_pose(&mut self, world: &World) {
        self.confirmed = Some(self.pose);
        world.dimension_key().clone_into(&mut self.confirmed_dimension);
    }

    fn finish_join(
        &mut self,
        session: &mut Session<'_>,
        settings: &PlaySettings,
    ) -> Result<(), SessionError> {
        session.slot.finish_joining();
        self.publish_cooldown(session);
        if let Some(events) = &settings.player_events {
            session.slot.join(session.world, events)?;
        }
        session.start_channels()?;
        session.send_plugin_commands()?;
        // Some clients finish terrain before acknowledging position.
        // Announce loading only after the join hook.
        self.client_load.notify(session.slot)?;
        self.confirm_pose(session.world);
        let center = self.pose.chunk();
        let message = format!(
            "[INFO] Player {} joined {} at chunk ({}, {})",
            session.slot.name,
            session.world.dimension().id(),
            center.x,
            center.z
        );
        println!("{message}");
        crate::util_runtime::eventlog::log_line(&message);
        for packet in std::mem::take(&mut session.join_commands) {
            self.handle_packet(packet, session)?;
        }
        Ok(())
    }
}

type InitialView = (View, Vec<Arc<crate::chunk::ChunkData>>);

pub(super) struct Prewarm {
    center: ChunkPos,
    dimension: String,
    budget: Arc<world::streaming::Budget>,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<io::Result<InitialView>>,
}

impl Prewarm {
    pub(super) fn start(
        world: &Arc<World>,
        settings: &PlaySettings,
        slot: &Slot,
        saved: Option<&crate::player_data::PlayerData>,
    ) -> Option<Self> {
        Self::start_at(world, settings, slot, saved, None)
    }

    pub(super) fn start_at(
        world: &Arc<World>,
        settings: &PlaySettings,
        slot: &Slot,
        saved: Option<&crate::player_data::PlayerData>,
        spawn: Option<Pose>,
    ) -> Option<Self> {
        if saved.is_some_and(|data| GameMode::from_id(data.game_type) == Some(GameMode::Spectator))
            || ((saved.is_none() || settings.force_mode)
                && *world.default_mode.lock().unwrap() == GameMode::Spectator)
        {
            return None;
        }
        let dimension = world.dimension_key();
        let center = spawn.map(|pose| pose.chunk()).or_else(|| {
            saved
                .filter(|data| {
                    data.dimension_key() == dimension && data.pose.pos.iter().all(|v| v.is_finite())
                })
                .map(|data| {
                    let [x, _, z] = saved_entity_position(data.pose.pos);
                    ChunkPos::new((x.floor() as i32) >> 4, (z.floor() as i32) >> 4)
                })
        }).unwrap_or_else(|| world.spawn().chunk());
        let delivery = streaming::delivery(settings);
        let distances = slot.distances_for(world, delivery.auto_distance);
        let budget = Arc::new(world::streaming::Budget::new(delivery));
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, result) = mpsc::channel();
        let handle = Self {
            center,
            dimension: dimension.to_owned(),
            budget: budget.clone(),
            cancel: cancel.clone(),
            result,
        };
        let world = world.clone();
        std::thread::Builder::new()
            .name("login-terrain".into())
            .spawn(move || {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let result = world.watch(center).and_then(|(mut view, chunks)| {
                    if !cancel.load(Ordering::Acquire) && world.staged_loading() {
                        view.sync_simulation(&world, distances, true, &budget)?;
                    }
                    Ok((view, chunks))
                });
                if !cancel.load(Ordering::Acquire) {
                    let _ = send.send(result);
                }
            })
            .ok()?;
        Some(handle)
    }
}

impl Drop for Prewarm {
    fn drop(&mut self) {
        // Dropping the receiver also releases any queued view and its lease.
        self.cancel.store(true, Ordering::Release);
    }
}

pub(super) fn run(
    client: &mut ConfiguredClient<'_, transport::Transport>,
    profile: &Profile,
    destination: &dimensions::Mounted,
    registry: &RegistrySnapshot,
    slot: &Slot,
    runtime: (&dimensions::Worlds, &command::vanilla::Runtime),
    initial: (Option<crate::player_data::PlayerData>, Option<Pose>),
    prewarm: Option<Prewarm>,
    runtime_connection: &Mutex<paper_connection::Connection>,
) -> io::Result<bool> {
    let result = run_session(
        client,
        profile,
        destination,
        registry,
        slot,
        runtime,
        initial,
        prewarm,
        runtime_connection,
    );
    match &result {
        Ok(true) => (),
        Ok(false) => {
            let message = format!(
                "[INFO] Player {} disconnected: connection closed",
                profile.name
            );
            println!("{message}");
            crate::util_runtime::eventlog::log_line(&message);
        }
        Err(error) => crate::util_runtime::eventlog::log_error(&format!(
            "[INFO] Player {} disconnected: {error}",
            profile.name
        )),
    }
    result
}

fn run_session(
    client: &mut ConfiguredClient<'_, transport::Transport>,
    profile: &Profile,
    destination: &dimensions::Mounted,
    registry: &RegistrySnapshot,
    slot: &Slot,
    runtime: (&dimensions::Worlds, &command::vanilla::Runtime),
    initial: (Option<crate::player_data::PlayerData>, Option<Pose>),
    prewarm: Option<Prewarm>,
    runtime_connection: &Mutex<paper_connection::Connection>,
) -> io::Result<bool> {
    let (worlds, vanilla) = runtime;
    let mut world = destination.world.as_ref();
    let mut settings = &destination.settings;
    let time = worlds
        .primary()
        .time
        .as_ref()
        .ok_or_else(|| invalid("world clock is unavailable"))?;
    let packet_interceptor = slot.packet_interceptor();
    #[cfg(not(test))]
    let mut play = {
        let placeholder =
            transport::Transport::Local(client.connection.stream().socket().try_clone()?);
        std::mem::replace(client.connection, Connection::new(placeholder)).map_stream(|inner| {
            PlayTransport {
                inner,
                intercept: packet_interceptor.clone(),
                threshold: settings.threshold,
                bypass: std::cell::Cell::new(false),
            }
        })
    };
    #[cfg(not(test))]
    let conn = &mut play;
    #[cfg(test)]
    let conn = &mut *client.connection;
    let start = client.state.start;
    let keepalive = &mut client.state.keepalive;
    slot.set_latency(keepalive.latency_ms());
    let mut last_action = Instant::now();
    let (saved, spawn) = initial;
    let (mut player, mut data) = Player::load_from(world, profile, settings, registry, saved, spawn)?;
    player.refresh_effect_invisibility();
    if let Some(progress) = &player.advancements {
        slot.attach_advancements(progress.live.clone());
    }
    slot.attach_recipe_book(player.recipe_book.clone());
    slot.publish_spawnpoint(player.life.respawn.clone());
    slot.attach_persistent_data(player.persistent_data.clone());
    slot.attach_tags(player.scoreboard_tags.clone(), player.experience.level);
    slot.remember_waypoint(&player.waypoint);
    slot.attach_warden(player.warden.clone());
    if settings.player_details {
        slot.attach_ender(world, &player.ender);
        player.stats.attach(slot, time);
    }
    if let Some(tables) = settings.armor.as_ref() {
        tables.stats(&player.inventory, registry)?;
    }
    let center = player.pose.chunk();
    slot.set_loading_mode(player.abilities.mode);
    let generate = slot.can_generate(world);
    let prewarmed = prewarm
        .filter(|warm| {
            warm.center == center
                && warm.dimension == world.dimension_key()
                && !player.dead()
                && generate
                && player.abilities.mode != GameMode::Spectator
        })
        .and_then(|warm| {
            let view = warm.result.recv().ok()?.ok()?;
            Some((view, warm.budget.clone()))
        });
    let ((view, chunks), budget) = match prewarmed {
        Some((view, budget)) => (view, Some(budget)),
        None => (world.watch_player(slot, center, None)?, None),
    };
    slot.move_to(center)?;
    conn.batch_play();
    let mut session = Session::new(conn, registry, world, slot, time, settings, view);
    if let Some(budget) = budget {
        session.load_budget = budget;
    }
    session.view.sync_simulation(
        world,
        slot.distances_for(world, session.delivery.auto_distance),
        generate,
        &session.load_budget,
    )?;
    session.worlds = Some(worlds);
    session.vanilla = Some(vanilla);
    vanilla.remember(profile);
    session.clicks = client.state.clicks.clone();
    session.payloads = std::mem::take(&mut client.state.payloads);
    session.pending_packs = std::mem::take(&mut client.state.pending_packs);
    slot.set_pack_status(client.state.pack_status);
    for payload in &session.payloads {
        if let Some(brand) = payload.brand()? {
            slot.set_brand(brand);
        }
    }
    session.client_info = client.state.info.take();
    if let Some(info) = &session.client_info {
        session.appearance = info.into();
        session.filter_text = info.filter_text;
    }
    player.refresh_enchantments(&session)?;
    enter(&mut session, &player, profile)?;
    if player.dead() {
        // Joining while dead still restores active effects. Their removal
        // belongs to reset, after the client requests respawn.
        for effect in player.life.effects.iter() {
            session.conn.send(
                crate::effects::UPDATE_MOB_EFFECT,
                &effect.packet(slot.id, registry, false)?,
            )?;
        }
    } else {
        player.restore_effects(&mut session)?;
    }
    player.send_post_effects(&mut session)?;
    if player.dead() {
        // Paper's fallback must reach the client even when the normal
        // chunk loader is still busy. Never cache it as delivered terrain.
        session.conn.send(
            46,
            &light::dead_join_chunk(
                center, registry, world.section_range(),
            )?,
        )?;
        player.sync_health(&mut session)?;
    }
    session.conn.flush_packets()?;
    session.send_join_terrain(&chunks)?;
    drop(chunks);
    if !player.dead() {
        session.prewarm_stream_terrain()?;
        session.slot.remember_attributes(&player.attributes);
        player.publish_attributes(&mut session)?;
    }
    player.send_inventory(session.conn, registry)?;
    let mut resume_ride = world.parked_mount(profile.id).is_some() || data.java_mount().is_some();
    let mut checkpoints = slot.register_saves();
    // Ender pearl chunk tickets belong to the thrower's login and the
    // projectile's level. Keep them while the player travels via a portal.
    let mut pearls = worlds
        .levels
        .iter()
        .map(|level| {
            let world = level.world.as_ref();
            let log = world.pearl_log(
                slot.profile_id,
                level.settings.log_ender_pearl_rewrite_actions,
            );
            (world, world::PearlTickets::default(), log)
        })
        .collect::<Vec<_>>();
    let mut reconfigure = false;
    let mut result = (|| -> Result<(), SessionError> {
        if player.dead() {
            // The saved death location is already authoritative. An
            // immediate respawn may supersede the first teleport before
            // its acknowledgement, and must still follow the join hook.
            session.publish(&player);
            player.finish_join(&mut session, settings)?;
        }
        let mut tracker = tracking::Tracker::new(
            &session.world.visual_settings(),
            session
                .world
                .combat_settings()
                .restore_old_attack_delay_mechanics,
        );
        let fresh_trackers = |settings: &PlaySettings| {
            let ground = items::Tracker::new(
                settings.filter_velocity_packet,
                settings.strip_lore_from_entity_items,
            );
            let ranges = settings
                .tracking
                .scaled(settings.entity_broadcast_range_percentage);
            let boats = tracking::boats::Tracker::new(settings.filter_velocity_packet);
            let clouds = tracking::cloud::Tracker::new(ranges.other);
            let thrown = tracking::thrown::Tracker::new(
                settings.filter_velocity_packet,
                settings.strip_lore_from_entity_items,
                ranges.other,
            );
            let falling =
                tracking::falling::Tracker::new(settings.filter_velocity_packet, ranges.other);
            let mobs = mobs::Tracker::new(settings.filter_velocity_packet);
            (ground, boats, clouds, thrown, falling, mobs)
        };
        let (mut ground, mut boats, mut clouds, mut thrown, mut falling, mut mobs) =
            fresh_trackers(settings);
        let mut painter = map_paint::Painter::default();
        let mut viewer = maps::Viewer::default();
        let mut last_save = Instant::now();
        let mut last_chunk_save = last_save;
        let mut arena_check = None;
        let mut dragon = tracking::dragon::Tracker::default();
        let mut raid = raid::Tracker::default();
        let mut crystals = tracking::crystals::Tracker::default();
        let mut primed = tracking::tnt::Tracker::default();
        let mut lightning = tracking::lightning::Tracker::default();
        let mut fishing = tracking::fishing::Tracker::default();
        let mut frames = tracking::frames::Tracker::default();
        let mut cushions = tracking::cushions::Tracker::default();
        let mut paintings = tracking::paintings::Tracker::default();
        let mut stands = tracking::stands::Tracker::default();
        let mut displays = tracking::displays::Tracker::default();
        let mut bullets = tracking::bullets::Tracker::default();
        let mut last_teleport = player.teleport;
        let requested = || {
            runtime_connection.lock().unwrap().phase()
                == paper_connection::Phase::AwaitingConfigurationAcknowledgement
        };
        loop {
            if requested() {
                reconfigure = true;
                return Ok(());
            }
            let conn = &mut *session.conn;
            let poll = keepalive.poll(start.elapsed().as_nanos() as i64);
            if let Some(id) = poll.challenge {
                conn.send(45, &id.to_be_bytes())?;
                conn.flush_packets()?;
            }
            if poll.disconnect {
                if session
                    .disconnect_player("TIMEOUT", &chat::translated("disconnect.timeout", false)?)?
                {
                    return Err(SessionError::Disconnect("disconnect.timeout".into()));
                }
                keepalive.restart_timeout(start.elapsed().as_nanos() as i64);
            }
            player.refresh_plugin_flight(&mut session, &mut last_teleport)?;
            if !std::ptr::eq(world, session.world) {
                if !player.arriving_ride(session.world) {
                    player.release_ride(world);
                }
                if !player.life.rockets.is_empty() {
                    player.life.rockets.clear();
                    session.slot.publish_rockets(&[]);
                }
                world = session.world;
                let Some(mounted) = worlds.get_by_key(world.dimension_key()) else {
                    return Err(invalid("unmounted destination dimension").into());
                };
                settings = &mounted.settings;
                // Entity IDs and timestamps in the old level cannot identify
                // entities in the new one. The tab list remains global.
                arena_check = None;
                crystals = Default::default();
                primed = Default::default();
                lightning = Default::default();
                fishing = Default::default();
                frames = Default::default();
                cushions = Default::default();
                paintings = Default::default();
                stands = Default::default();
                displays = Default::default();
                bullets = Default::default();
                dragon.reset(session.conn)?;
                raid.reset(&mut session)?;
                player.displays.reset(&mut session)?;
                player.displays = Default::default();
                player.debug_tracking = None;
                tracker.changed_world(world);
                session.slot.visibility.reset_tracking();
                (ground, boats, clouds, thrown, falling, mobs) = fresh_trackers(settings);
                painter = Default::default();
                viewer = Default::default();
            }
            let live_settings = world.reload.current();
            let settings = live_settings.as_deref().unwrap_or(settings);
            session.allow_flight = settings.allow_flight;
            session.movement_multiplier = settings.moved_too_quickly_multiplier;
            session.moved_wrongly_threshold = settings.moved_wrongly_threshold;
            if live_settings.is_some() {
                session.interaction_buffer = attributes::interaction_buffer(settings);
                session.filter_velocity_packet = settings.filter_velocity_packet;
                session.flush_location_while_knockback = settings.flush_location_while_knockback;
                session.transfer_screen =
                    settings.display_world_load_screen_for_cross_region_transfers;
            }
            if resume_ride
                && player.confirmed.is_some()
                && player.client_load.ready()
                && !player.waiting
            {
                resume_ride = false;
                player.resume_ride(&mut session, &mut data)?;
            }
            if session.player_details {
                for index in slot.receive_mending(&mut player.inventory) {
                    player.send_slot(session.conn, session.registry, index)?;
                }
            }
            if session.player_details
                && slot.receive_experience(&mut player.experience, &mut player.xp_delay)
            {
                session.conn.send(
                    crate::experience::SET_EXPERIENCE,
                    &player.experience.packet(),
                )?;
            }
            checkpoints.poll(|| {
                slot.receive_spawnpoint(&mut player.life.respawn, false);
                player.save_vehicle(world, &mut data)?;
                player.save_plugin_profile(&world.players, &mut data, registry)?;
                slot.notify_saved(false);
                last_save = Instant::now();
                Ok(())
            });
            if settings.autosave_players && last_save.elapsed() >= Duration::from_secs(30) {
                slot.receive_spawnpoint(&mut player.life.respawn, false);
                let profile = player
                    .save_vehicle(world, &mut data)
                    .and_then(|()| player.save_plugin_profile(&world.players, &mut data, registry));
                match profile {
                    Ok(()) => slot.notify_saved(false),
                    Err(error) => crate::util_runtime::eventlog::log_error(&format!(
                        "[WARN] Periodic player autosave failed: {error}"
                    )),
                }
                last_save = Instant::now();
            }
            if settings.autosave_players && last_chunk_save.elapsed() >= Duration::from_secs(2) {
                world.trigger_background_autosave();
                last_chunk_save = Instant::now();
            }
            // End credits keep a live connection and a pinned view while
            // the player's entity queue is detached. Keepalive and the
            // client's PERFORM_RESPAWN remain available during this wait.
            let mut dismounted = false;
            if player.watching_credits() {
                player.release_ride(world);
                dragon.reset(session.conn)?;
                player.debug_tracking = None;
                raid.reset(&mut session)?;
                player.displays.reset(&mut session)?;
                session.slot.region_samples.poll(false);
            } else {
                let joined = player.confirmed.is_some();
                if joined && slot.take_command_refresh() {
                    session.resend_permissions()?;
                } else {
                    session.refresh_permissions(joined)?;
                }
                if joined && !player.dead() && !player.waiting {
                    tracker.refresh_own_profile(&mut session, &mut player)?;
                }
                player.fit_spectator_view(&mut session)?;
                session.sync_time()?;
                player.stats.drain(&session);
                player.advance_owner_events(&mut session)?;
                player.flush_recipe_edits(&mut session)?;
                player.poll_commands(&mut session)?;
                player.poll_native_commands(&mut session)?;
                if player.post_effects.dirty {
                    player.send_post_effects(&mut session)?;
                }
                player.poll_camera(&mut session)?;
                if player.waiting {
                    slot.set_mob_active(false);
                }
                if !std::ptr::eq(world, session.world) {
                    continue;
                }
                if player.confirmed.is_some() {
                    player.displays.tick(&mut session, &player.bars)?;
                }
                let discard =
                    player.dead() && session.level_time.rules().ender_pearls_vanish_on_death;
                let tick = session.slot.tick();
                for (level, tickets, log) in &mut pearls {
                    // A remote level may renew a UUID-based pearl request,
                    // never another projectile's local entity-ID request.
                    let owner = if std::ptr::eq(*level, world) {
                        session.slot.id
                    } else {
                        0
                    };
                    tickets.refresh(level, session.slot.profile_id, owner, tick, discard)?;
                    log.spawned(tickets, level.dimension());
                }
                player.poll_bed(&mut session)?;
                player.poll_pearls(&mut session)?;
                if !std::ptr::eq(world, session.world) {
                    session.conn.flush_packets()?;
                    continue;
                }
                dismounted = player.poll_ride(&mut session)?;
                if !dismounted && player.poll_driver_portal(&mut session)? {
                    session.conn.flush_packets()?;
                    continue;
                }
                if world.dimension() == BuiltinDimension::End
                    && !player.dead()
                    && !player.waiting
                    && player.confirmed.is_some()
                    && player.client_load.ready()
                {
                    let now = session.slot.tick();
                    if arena_check.is_none_or(|last| now.wrapping_sub(last) >= 20) {
                        // Region threads only publish snapshots. The connection
                        // can safely wait for the arena's tickets and files.
                        arena_check = Some(now);
                        world.ensure_end_fight(player.pose.pos)?;
                    }
                }
                player.push_lids(&mut session)?;
                player.tick_life(&mut session, settings)?;
                player.poll_shoulders(&mut session)?;
                if player.ride.as_ref().is_some_and(|ride| ride.submerged) {
                    dismounted |= player.poll_ride(&mut session)?;
                }
                if player.poll_portal(&mut session)? {
                    session.conn.flush_packets()?;
                    continue;
                }
                session.slot.set_mob_active(
                    !player.dead() && !player.waiting && player.client_load.ready(),
                );
                player.tick_player_hits(&mut session)?;
                player.tick_mob_strikes(&mut session)?;
                player.publish_glide(&session);
                player.tick_attack(&mut session)?;
                player.tick_mining(&mut session)?;
                player.poll_sign_editor();
                player.poll_menu(&mut session)?;
                player.tick_lodestone_compasses(&mut session)?;
                player.publish_attributes(&mut session)?;
                // The first packet for a newly held map must use the same
                // player tick as its initial surface sample.
                let map_tick = session.slot.tick();
                painter.update(&session, &player, map_tick)?;
                if player.waiting {
                    ground.suspend();
                } else {
                    ground.sync(&mut session, &mut player)?;
                }
                player.check_recipe_triggers(&mut session, settings.disable_criterion_trigger)?;
                player.flush_advancements(&mut session, true)?;
                if !player.waiting {
                    raid.sync(&mut session, &player)?;
                    dragon.sync(
                        &mut session,
                        &player,
                        settings.entity_broadcast_range_percentage,
                    )?;
                    mobs.sync(&mut session, &player)?;
                    falling.sync(&mut session, &player)?;
                    primed.sync(&mut session, &player, settings)?;
                    lightning.sync(&mut session, &player)?;
                    crystals.sync(&mut session, &player)?;
                    frames.sync(&mut session, &player, settings.strip_lore_from_entity_items)?;
                    stands.sync(&mut session, &player, settings.strip_lore_from_entity_items)?;
                    displays.sync(&mut session, &player, settings.strip_lore_from_entity_items)?;
                    viewer.sync(&mut session, &player, map_tick, frames.maps())?;
                    let shots = session.world.shot_snapshot(session.tracking_view());
                    thrown.sync(&mut session, &player, &shots)?;
                    bullets.sync(&mut session, &player)?;
                    let nearby = session.world.cloud_snapshot(session.tracking_view());
                    clouds.sync(&mut session, &player, &nearby)?;
                }
                // A passive tick can change hunger, health or inventory in the
                // absence of any client packets.
                if session.player_details && !player.waiting {
                    slot.refresh_details(player.details());
                    player.menus.publish(slot, &player.inventory);
                    let flags = player.metadata(&world.visual_settings()).flags;
                    slot.refresh_plugin_state(player.plugin_snapshot(flags));
                }
                session.flush()?;
                if !player.dead() {
                    if player.waiting {
                        session.prewarm_stream_terrain()?;
                    } else {
                        session.stream_terrain()?;
                    }
                }
                for message in slot.announcements.try_iter() {
                    session.conn.send(124, &message)?;
                }
                for text in slot.inbox.try_iter() {
                    session.message(&text)?;
                }
                if session.controls.is_some() {
                    for _ in 0..slot.take_spawn_notices() {
                        session.spawn_notification()?;
                    }
                }
            }
            let send_distance = session.send_distance();
            if let Some(request) = slot.kick_message() {
                if session.disconnect_player(&request.cause, &request.reason)? {
                    return Err(SessionError::Disconnect(request.cause.clone()));
                }
                slot.cancel_kick();
            }
            player.reply_tag_queries(&session);
            for (packet, from_pipeline) in session.channel_packets()? {
                send_channel_packet(session.conn, &packet, from_pipeline)?;
                if matches!(packet.id, 81 | 82) {
                    ConfigurationTasks::track_pack(
                        &mut session.pending_packs,
                        packet.id == 82,
                        &packet.payload,
                    );
                }
            }
            let conn = &mut *session.conn;
            // A peer may publish while this connection is still joining.
            // Begin tracking after join hooks and the permission-filtered
            // command tree. Keep tracking through later teleport requests.
            if !player.watching_credits() && player.confirmed.is_some() {
                tracker.set_locator(
                    &player,
                    time,
                    settings,
                    session.level_time.rules().locator_bar,
                    slot.id,
                );
                tracker.sync_mob_waypoints(
                    conn,
                    session.world,
                    player.ride.as_ref().map(riding::Ride::vehicle_id),
                )?;
                tracker.sync(
                    conn,
                    registry,
                    slot,
                    &mut session.chat,
                    |pose| {
                        session.world.tracking.player.contains(
                            player.pose.pos,
                            pose.pos,
                            send_distance,
                        ) && (world::visible(session.view.anchor(), pose.chunk())
                            || session.stream.contains(pose.chunk()))
                    },
                    session.armor,
                )?;
                tracker
                    .boosts
                    .sync(conn, registry, slot.id, &player, settings, &slot.visibility.hidden_mobs())?;
                for packet in slot.chat_inbox.try_iter() {
                    session.deliver_chat(&packet)?;
                }
                if !player.waiting {
                    boats.sync(&mut session, &player, &tracker, &mobs)?;
                    mobs.passengers(session.conn, slot.id, &tracker, &boats)?;
                    cushions.sync(&mut session, &player, &tracker)?;
                    paintings.sync(&mut session, &player)?;
                    fishing.sync(&mut session, &player, &tracker)?;
                    player.pair_camera(&mut session, |id| {
                        tracker.shown(id)
                            || mobs.shown(id)
                            || stands.shown(id)
                            || boats.shown(id)
                            || thrown.shown(id)
                            || ground.shown(id)
                            || dragon.shown(id)
                            || crystals.shown(id)
                    })?;
                }
                player.sync_debug(&mut session, &mobs, &tracker)?;
                let conn = &mut *session.conn;
                if let Some((id, motion)) = player.life.dismount_correction.take()
                    && player.waiting
                    && player.teleport == id
                {
                    conn.send(73, &position_with_motion(id, player.pose, motion))?;
                } else if dismounted {
                    conn.send(73, &position_packet(player.teleport, player.pose))?;
                }
                if let Ok(payload) = slot.latency.try_recv() {
                    conn.send(71, &payload)?;
                }
            }
            let idle_minutes = slot.roster.limits.idle_minutes();
            if idle_minutes > 0
                && !player.watching_credits()
                && last_action.elapsed().as_millis() > idle_minutes as u128 * 60_000
            {
                last_action = Instant::now();
                if session.disconnect_player(
                    "IDLING",
                    &chat::translated("multiplayer.disconnect.idling", false)?,
                )? {
                    return Err(SessionError::Disconnect("disconnect.idling".into()));
                }
            }
            let streaming = if player.waiting {
                session.stream_prewarming()
            } else {
                session.stream_active()
            };
            let poll_interval = if !player.watching_credits() && !player.dead() && streaming {
                STREAM_POLL_INTERVAL
            } else {
                NETWORK_POLL_INTERVAL
            };
            let conn = &mut *session.conn;
            conn.flush_packets()?;
            if !conn.has_buffered_input() {
                conn.stream()
                    .socket()
                    .set_read_timeout(Some(poll_interval))?;
                match conn.poll_play_input() {
                    Ok(false) => return Ok(()),
                    Ok(true) => (),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            let remaining = keepalive.remaining(start.elapsed().as_nanos() as i64);
            if remaining.is_zero() {
                continue;
            }
            // A timeout after consuming any part of a frame ends the session.
            // Complete buffered frames need neither a socket read nor a timeout change.
            if !conn.has_buffered_frame() {
                conn.stream()
                    .socket()
                    .set_read_timeout(Some(remaining.min(Duration::from_secs(15))))?;
            }
            for index in 0..PLAY_PACKET_BUDGET {
                if requested() || (index != 0 && !session.conn.has_buffered_frame()) {
                    break;
                }
                let conn = &mut *session.conn;
                let packet = conn.receive_play().map_err(|error| {
                    if error.kind() == io::ErrorKind::UnexpectedEof {
                        io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "unexpected EOF while reading or decoding a play frame",
                        )
                    } else {
                        error
                    }
                })?;
                let Some(packet) = packet_interceptor.intercept(false, packet) else {
                    continue;
                };
                if keepalive
                    .remaining(start.elapsed().as_nanos() as i64)
                    .is_zero()
                {
                    break;
                }
                if SERVERBOUND_TEMPLATE.by_id(packet.id as i32).is_none() {
                    session.packet_diagnostics.rejected(
                        PacketOutcome::Ignored,
                        format_args!("unknown game packet {}", packet.id),
                    );
                    continue;
                }
                if packet.id == 28 {
                    let id = i64::from_be_bytes(
                        packet
                            .payload
                            .try_into()
                            .map_err(|_| invalid("invalid keepalive response"))?,
                    );
                    if keepalive.reply(start.elapsed().as_nanos() as i64, id) == Reply::Accepted {
                        slot.set_latency(keepalive.latency_ms());
                    } else {
                        session
                            .packet_diagnostics
                            .rejected(PacketOutcome::Ignored, "unmatched keep-alive response");
                    }
                } else if packet.id == 38 {
                    // Ping requests use the same listener while the player watches credits.
                    let ping = ServerboundPingRequestPacket::decode(&packet.payload)
                        .map_err(|_| invalid("invalid ping request"))?;
                    conn.send(63, &ping.time.to_be_bytes())?;
                    conn.flush_packets()?;
                } else {
                    let id = packet.id;
                    if player.watching_credits() && (id != 12 || packet.payload != [0]) {
                        player.operator_packet(&mut session, id, &packet.payload)?;
                        break;
                    }
                    let previous = player.pose.pos;
                    let transition = (
                        player.teleport,
                        player.waiting,
                        player.confirmed.is_some(),
                        player.watching_credits(),
                        player.dead(),
                    );
                    player.handle(packet, &mut session)?;
                    if player.waiting || player.dead() {
                        if player.dead() || !player.arriving_ride(session.world) {
                            player.release_ride(world);
                        }
                        slot.set_mob_active(false);
                    }
                    if player.active_input(id, previous, slot) {
                        last_action = Instant::now();
                    }
                    if !player.waiting {
                        session.refresh(&player)?;
                        if player.confirmed.is_none() {
                            player.finish_join(&mut session, settings)?;
                        } else {
                            player.confirm_pose(session.world);
                        }
                    }
                    // Acknowledging a teleport can share a read with a keepalive.
                    // Drain complete frames before starting the first pairing pass.
                    if id == 0
                        && transition.1
                        && !player.waiting
                        && std::ptr::eq(world, session.world)
                    {
                        continue;
                    }
                    if !std::ptr::eq(world, session.world)
                        || transition
                            != (
                                player.teleport,
                                player.waiting,
                                player.confirmed.is_some(),
                                player.watching_credits(),
                                player.dead(),
                            )
                    {
                        break;
                    }
                }
            }
        }
    })();
    // Disconnect, shutdown and protocol errors all take this path. Persist
    // a committed respawn or the last acknowledged position. An ordinary
    // pending teleport must never overwrite it.
    let world = session.world;
    let personal = player.menus.active.id() == 0;
    slot.refresh_menu(|menu| menu.disconnect_personal = Some(personal));
    player.quit_ride(world);
    session.level_time.sleep_leave(session.slot.id);
    SessionError::cleanup(
        &mut result,
        "close plugin menu",
        player.disconnect_plugin_menu(&mut session),
    );
    SessionError::cleanup(
        &mut result,
        "leave bed",
        player.leave_bed(&mut session, beds::Wake::Disconnect),
    );
    SessionError::cleanup(
        &mut result,
        "release openers",
        player.release_openers(&session),
    );
    player.ender.close();
    player.stats.drain(&session);
    SessionError::cleanup(
        &mut result,
        "advance owner events",
        player.advance_owner_events(&mut session),
    );
    player.stats.custom(&session, "minecraft:leave_game", 1);
    if reconfigure {
        let entities = slot.roster.entities();
        client.state.pack_status = entities.resource_pack_status(slot.id);
        runtime_connection.lock().unwrap().brand = entities.client_brand(slot.id);
    }
    slot.notify_quit();
    slot.receive_experience(&mut player.experience, &mut player.xp_delay);
    slot.receive_mending(&mut player.inventory);
    // Accepted writes still belong to this login if the socket closed
    // before the next mailbox pass.
    while let Some(batch) = slot.take_inventory_batch() {
        player.apply_inventory_batch(&batch);
        if let Some(selected) = batch.selected {
            player.selected = selected;
        }
    }
    for (level, _tickets, log) in pearls {
        log.saved(level);
    }
    player.ender.seal();
    player.stats.seal();
    slot.receive_spawnpoint(&mut player.life.respawn, true);
    let vehicle_saved = SessionError::cleanup(
        &mut result,
        "save vehicle",
        player.save_vehicle(world, &mut data),
    );
    let profile_saved = SessionError::cleanup(
        &mut result,
        "save player profile",
        player.save_plugin_profile(&world.players, &mut data, registry),
    );
    if profile_saved {
        slot.notify_saved(false);
    }
    if vehicle_saved && profile_saved {
        let ride_saved = if player.disable_player_saving {
            player.release_ride(world);
            true
        } else {
            SessionError::cleanup(&mut result, "park ride", player.park_ride(world, &data))
        };
        if ride_saved {
            slot.notify_saved(true);
            checkpoints.saved_on_exit();
        }
    } else {
        player.release_ride(world);
    }
    SessionError::cleanup(&mut result, "save chunks", session.world.save_chunks());
    SessionError::finish(result)?;
    if reconfigure {
        session.conn.flush_packets()?;
        client.state.info = session.client_info.take();
        client.state.pending_packs = std::mem::take(&mut session.pending_packs);
        drop(session);
        // Restore the actual cipher, compression and unread input, never
        // the temporary socket clone used to borrow the Play interceptor.
        #[cfg(not(test))]
        {
            *client.connection = play.map_stream(|transport| transport.inner);
        }
    }
    Ok(reconfigure)
}

impl<'a> Session<'a> {
    fn resolve_world(&self, name: &str) -> Option<&'a World> {
        if self.world.mount.is_active() && self.world.matches_dimension_key(name) {
            return Some(self.world);
        }
        Some(&self.worlds?.get_by_key(name)?.world)
    }

    /// The connection holds both views until the destination scheduler has
    /// accepted this login. On failure the detached guard remains bound to
    /// its original owner and the old view has not been invalidated.
    fn place_player(
        &mut self,
        detached: &crate::entity::DetachedEntity,
        destination: &'a World,
        pose: Pose,
        view: View,
    ) -> io::Result<()> {
        self.place_party(detached, destination, pose, view, None)
            .map(drop)
    }

    fn place_party(
        &mut self,
        detached: &crate::entity::DetachedEntity,
        destination: &'a World,
        pose: Pose,
        mut view: View,
        driver: Option<(&world::DriverLanding, Pose)>,
    ) -> io::Result<bool> {
        let center = pose.chunk();
        if view.center != center {
            return Err(invalid("destination view does not contain the player"));
        }
        if std::ptr::eq(self.world, destination) {
            // Register the accepted area before dropping the old one so
            // overlapping simulation chunks keep their queues and clocks.
            view.sync_simulation(
                destination,
                self.slot
                    .distances_for(destination, self.delivery.auto_distance),
                self.slot.can_generate(destination),
                &self.load_budget,
            )?;
            let arrived = detached
                .transfer(center)
                .ok_or_else(|| invalid("player transfer unavailable"))?
                .recv_timeout(Duration::from_secs(5))
                .map_err(io::Error::other)?;
            if arrived != center {
                return Err(invalid("player transfer reached the wrong region"));
            }
            if let Some((landing, old)) = driver
                && !landing.publish(destination, &self.slot.roster.checkpoints)
            {
                let restored = detached
                    .transfer(old.chunk())
                    .ok_or_else(|| invalid("driver rollback unavailable"))?
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(io::Error::other)?;
                if restored != old.chunk() {
                    return Err(invalid("driver rollback reached the wrong region"));
                }
                return Ok(false);
            }
        } else {
            let mounted = self
                .worlds
                .and_then(|levels| levels.get_by_key(destination.dimension_key()))
                .filter(|mounted| std::ptr::eq(mounted.world.as_ref(), destination))
                .ok_or_else(|| invalid("destination was not mounted for this login"))?;
            let destination_time = destination
                .time
                .as_ref()
                .ok_or_else(|| invalid("destination clock unavailable"))?;
            let _source = self
                .world
                .mount
                .arrive()
                .ok_or_else(|| invalid("source world is unloading"))?;
            self.slot.handoff(detached, destination, pose)?;
            if let Some((landing, old)) = driver
                && !landing.publish(destination, &self.slot.roster.checkpoints)
            {
                self.slot.handoff(detached, self.world, old)?;
                return Ok(false);
            }
            self.level_time.sleep_leave(self.slot.id);
            self.level_time = destination_time;
            self.world = destination;
            self.load_budget = Arc::new(world::streaming::Budget::new(self.delivery));
            self.region_bars = &mounted.settings.region_bars;
            self.cursor = Default::default();
            if destination.shared_time && destination.builtin_dimension() != Some(BuiltinDimension::Overworld) {
                self.cursor.manager = Some(self.time.clone());
            }
            self.difficulty = self.level_time.initial_difficulty(
                destination,
                &mut self.cursor,
                mounted.settings.difficulty,
            );
            self.border_revision = 0;
            self.spawn_revision = 0;
        }
        self.slot.require_location(center)?;
        self.stream.reset(self.conn, Some(self.view.center))?;
        self.stream.set_dimension(self.world.dimension());
        self.view = view;
        self.lights.clear();
        self.revisions.clear();
        self.core_refresh.clear();
        self.core_retry_at = None;
        Ok(true)
    }
}

#[cfg(test)]
mod respawn_tests;
#[cfg(test)]
pub(super) use respawn_tests::transfer_to_custom_for_test;

#[cfg(test)]
mod tests {
    use super::*;

    fn coords(x: f64) -> Vec<u8> {
        let mut data = Vec::new();
        for v in [x, 64., 40.5] {
            data.extend(v.to_be_bytes());
        }
        data
    }

    fn with_control_session(
        controls: PlayerControls,
        test: impl FnOnce(&mut Player, &mut Session<'_>) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        let dir = tempfile::tempdir()?;
        let mut registry = crate::registry::terrain_registry(&[]);
        registry.test_table(
            "minecraft:world_clock",
            &["minecraft:overworld", "minecraft:the_end"],
        );
        registry.test_table("minecraft:timeline", &["minecraft:day"]);
        let mut timeline = Vec::new();
        crate::protocol::put_string(&mut timeline, "minecraft:timeline");
        timeline.push(1);
        crate::protocol::put_string(&mut timeline, "minecraft:day");
        timeline.push(1);
        let day = crate::nbt::Tag::Compound(
            [
                (
                    "clock",
                    crate::nbt::Tag::String("minecraft:overworld".into()),
                ),
                ("period_ticks", crate::nbt::Tag::Int(24_000)),
            ]
            .into_iter()
            .collect(),
        );
        timeline.extend(crate::nbt::write_network(&day).map_err(io::Error::other)?);
        registry.test_packet(7, timeline);
        let settings = PlaySettings {
            controls: Some(controls),
            ..Default::default()
        };
        let (world, executor) = World::open(dir.path(), settings.rate)?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    id: [24; 16],
                    name: "Movement".into(),
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let mut player = Player {
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        let (view, _) = world.watch(player.pose.chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.refresh(&player)?;
        let result = test(&mut player, &mut session);
        drop(slot);
        executor.shutdown().unwrap();
        result
    }

    #[test]
    fn respawn_redirect_to_an_unmounted_world_retains_the_original_proposal()
    -> Result<(), SessionError> {
        let edited = PlayerLocation {
            pos: [42., 65., 41.],
            rotation: [27., -10.],
        };
        with_control_session(
            Arc::new(move |_, action| {
                let PlayerControl::Respawn { source, .. } = action else {
                    panic!("expected pre-respawn event");
                };
                ControlReply {
                    destination: Some(edited),
                    respawn_dimension: (source == RespawnSource::Bed)
                        .then_some(BuiltinDimension::Nether),
                    cancelled: true,
                    ..Default::default()
                }
            }),
            |player, session| {
                let origin = player.pose;
                let world = session.world;
                assert_eq!(
                    session.respawn_target(world, origin, RespawnSource::Bed, false)?,
                    (BuiltinDimension::Overworld, origin)
                );
                let (dimension, placed) =
                    session.respawn_target(world, origin, RespawnSource::World, false)?;
                assert_eq!(dimension, BuiltinDimension::Overworld);
                assert_eq!(PlayerLocation::from(placed), edited);
                Ok(())
            },
        )
    }

    #[test]
    fn spawn_setting_validates_the_edit_before_publishing_the_saved_point()
    -> Result<(), SessionError> {
        use crate::player_data::RespawnConfig;
        with_control_session(
            Arc::new(|_, action| {
                let PlayerControl::SetSpawn { mut point, .. } = action else {
                    panic!("expected spawn setting event");
                };
                if point.pos[0] == 40 {
                    point.dimension = BuiltinDimension::Nether.id().into();
                }
                point.rotation = [12., -17.];
                point.forced = true;
                ControlReply {
                    spawn: Some(point),
                    spawn_notify: Some(false),
                    ..Default::default()
                }
            }),
            |player, session| {
                let mut proposed = RespawnConfig {
                    dimension: BuiltinDimension::Overworld.id().into(),
                    pos: [40, 64, 40],
                    rotation: [0.; 2],
                    forced: false,
                };
                session.set_spawn(&mut player.life.respawn, Some(proposed.clone()))?;
                assert_eq!(player.life.respawn, None);
                proposed.pos[0] = 41;
                session.set_spawn(&mut player.life.respawn, Some(proposed.clone()))?;

                proposed.rotation = [12., -17.];
                proposed.forced = true;
                assert_eq!(player.life.respawn, Some(proposed.clone()));
                let mut saved = None;
                session.slot.receive_spawnpoint(&mut saved, false);
                assert_eq!(saved, Some(proposed));
                Ok(())
            },
        )
    }

    #[test]
    fn sleeping_movement_corrects_only_displacement_and_applies_cancelled_destination()
    -> Result<(), SessionError> {
        let (send, events) = std::sync::mpsc::channel();
        let target = PlayerLocation {
            pos: [42., 64., 40.5],
            rotation: [-45., 12.],
        };
        with_control_session(
            Arc::new(move |_, event| {
                send.send(event).unwrap();
                ControlReply {
                    cancelled: true,
                    destination: Some(target),
                    ..Default::default()
                }
            }),
            |player, session| {
                let bed =
                    crate::chunk::Bed::placement("minecraft:white_bed", [40, 64, 40], 0.).unwrap();
                player.life.sleeping = Some(bed);
                let initial = player.pose;
                let packet = |x, yaw: f32| {
                    let mut payload = coords(x);
                    payload.extend(yaw.to_be_bytes());
                    payload.extend(0_f32.to_be_bytes());
                    payload.push(0);
                    Packet { id: 31, payload }
                };
                player.handle_packet(packet(41.5, 60.), session)?;
                assert!(!player.waiting);
                assert_eq!(player.pose, initial);

                player.handle_packet(packet(42.5, initial.rotation[0]), session)?;
                assert!(player.waiting);
                assert_eq!(player.pose, initial);
                assert!(events.try_recv().is_err());
                player.handle_packet(packet(42.5, 45.), session)?;
                assert!(events.try_recv().is_err());

                player.confirm_teleport();
                player.handle_packet(packet(42.5, 405.), session)?;
                assert_eq!(
                    events.try_recv().unwrap(),
                    PlayerControl::CorrectionTeleport {
                        from: initial.into(),
                        to: PlayerLocation {
                            pos: initial.pos,
                            rotation: [45., 0.]
                        },
                    }
                );
                assert_eq!(PlayerLocation::from(player.pose), target);
                assert_eq!(player.life.sleeping, Some(bed));
                assert!(player.waiting);
                assert!(events.try_recv().is_err());
                session.conn.flush_packets()?;
                let transport::Transport::Memory(stream) = session.conn.stream() else {
                    unreachable!();
                };
                let mut client = Connection::new(std::io::Cursor::new(stream.get_ref().clone()));
                assert_eq!(client.receive()?.id, 73);
                let correction = client.receive()?;
                assert_eq!(correction.id, 73);
                assert_eq!(
                    correction.payload,
                    position_packet(player.teleport, player.pose)
                );
                assert_eq!(client.stream().position(), stream.get_ref().len() as u64);
                Ok(())
            },
        )
    }

    #[test]
    fn cancelled_move_uses_edited_rollback_in_the_async_teleport() -> Result<(), SessionError> {
        let (send, events) = std::sync::mpsc::channel();
        let rollback = PlayerLocation {
            pos: [41.5, 64., 41.5],
            rotation: [15., -10.],
        };
        with_control_session(
            Arc::new(move |_, event| {
                let edited_to = match event {
                    PlayerControl::Move { to, .. } => Some(to),
                    _ => None,
                };
                send.send(event).unwrap();
                ControlReply {
                    cancelled: edited_to.is_some(),
                    destination: edited_to,
                    move_rollback: edited_to.map(|_| (None, rollback)),
                    ..Default::default()
                }
            }),
            |player, session| {
                let old = player.pose;
                player.pose.pos[0] += 0.5;
                let requested = player.pose;
                assert!(player.redirect_move(session, old)?);
                assert_eq!(
                    events.try_recv().unwrap(),
                    PlayerControl::Move {
                        from: old.into(),
                        to: requested.into()
                    }
                );
                assert_eq!(
                    events.try_recv().unwrap(),
                    PlayerControl::Teleport {
                        from: old.into(),
                        to: rollback,
                        cause: TeleportCause::Plugin,
                    }
                );
                assert!(matches!(
                    events.try_recv().unwrap(),
                    PlayerControl::PostTeleport { .. }
                ));
                assert!(events.try_recv().is_err());
                assert_eq!(PlayerLocation::from(player.pose), rollback);
                Ok(())
            },
        )
    }

    #[test]
    fn client_selection_is_visible_to_both_entity_tasks_after_held_event() -> io::Result<()> {
        use std::io::Cursor;
        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let players = roster.entities();
        let profile = Profile { id: [7; 16], name: "Selection".into(), properties: vec![] };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let entity = players.get(profile.id).unwrap();
        let (send, observations) = mpsc::channel();
        let read = |players: &roster::PlayerEntities, id| {
            let before = players.details(id).unwrap().selected;
            let (view, _) = players.plugin_inventory_snapshot(id).unwrap();
            let hand = view.inventory[view.selected].clone().unwrap();
            (before, hand, players.details(id).unwrap().selected)
        };
        let settings = PlaySettings {
            player_details: true,
            controls: Some(Arc::new({
                let players = players.clone();
                move |id, event| {
                    let PlayerControl::HeldSlot { from, to } = event else {
                        return ControlReply::default();
                    };
                    assert_eq!(read(&players, id).0, usize::from(from));
                    let players = players.clone();
                    let send = send.clone();
                    let next = entity.clone();
                    assert!(entity.execute(1, move |_| {
                        assert!(players.owns_entity(id));
                        send.send(read(&players, id)).unwrap();
                        let players = players.clone();
                        let send = send.clone();
                        assert!(next.execute(1, move |_| send.send(read(&players, id)).unwrap(), None));
                    }, None));
                    ControlReply { cancelled: to == 2, ..Default::default() }
                }
            })),
            ..Default::default()
        };
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player { waiting: false, ..Default::default() };
        player.inventory[0] = Some(Item::new("stick", 1)?);
        player.inventory[1] = Some(Item::new("diamond", 1)?);
        session.publish(&player);

        for (requested, accepted) in [(1, 1), (0, 0), (2, 0)] {
            player.handle(Packet { id: 54, payload: vec![0, requested] }, &mut session).unwrap();
            assert_eq!(player.selected, accepted);
            // Hold the connection here, before its normal session.refresh.
            // Both owner tasks must already see the accepted selection.
            for _ in 0..2 {
                assert_eq!(
                    observations.recv_timeout(Duration::from_secs(5)).unwrap(),
                    (accepted, player.inventory[accepted].clone().unwrap(), accepted),
                );
            }
        }
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn plugin_held_slot_echo_drop_preview_and_mode_use_committed_state() -> io::Result<()> {
        use std::io::Cursor;
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let players = roster.entities();
        world.effects.attach(players.clone())?;
        let profile = Profile {
            id: [8; 16],
            name: "Selection".into(),
            properties: vec![],
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let id = slot.id;
        let (events, received) = mpsc::channel();
        let listener = players.clone();
        let settings = PlaySettings {
            player_details: true,
            controls: Some(Arc::new(move |id, event| {
                let mut reply = ControlReply::default();
                match event {
                    PlayerControl::HeldSlot { from, to } => {
                        events.send((from, to)).unwrap();
                        reply.cancelled = to == 4;
                    }
                    PlayerControl::DropItem(_) => {
                        let view = listener.details(id).unwrap();
                        assert_eq!(view.selected, 3);
                        assert!(view.inventory[3].is_none());
                        events.send((3, 3)).unwrap();
                    }
                    PlayerControl::GameMode { .. } => panic!("accepted mode dispatched twice"),
                    _ => {}
                }
                reply
            })),
            ..Default::default()
        };
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        session.publish(&player);
        let owner = players.clone();
        slot.on_owner(&world.live, move || {
            assert_eq!(
                owner.plugin_set_item(id, 3, Some(Item::new("diamond", 3).unwrap())),
                Some(true)
            );
            assert_eq!(
                owner.plugin_inventory(id, vec![], false, Some(3)),
                Some(true)
            );
            assert_eq!(owner.details(id).unwrap().selected, 3);
        })?;
        let select = |to| Packet {
            id: 54,
            payload: vec![0, to],
        };
        player.handle(select(3), &mut session).unwrap();
        assert_eq!(player.selected, 3);
        assert!(received.try_recv().is_err());
        player.throw_selected(&mut session, true)?;
        assert_eq!(received.try_recv().unwrap(), (3, 3));
        assert!(player.inventory[3].is_none());
        player.handle(select(4), &mut session).unwrap();
        assert_eq!(received.try_recv().unwrap(), (3, 4));
        assert_eq!(player.selected, 3);
        player.handle(select(5), &mut session).unwrap();
        assert_eq!(received.try_recv().unwrap(), (3, 5));
        assert_eq!(player.selected, 5);
        session.publish(&player);
        let owner = players.clone();
        slot.on_owner(&world.live, move || {
            owner
                .plugin_change_game_mode(id, GameMode::Adventure, |old| old == GameMode::Creative)
                .unwrap();
        })?;
        assert_eq!(players.state(id).unwrap().mode, GameMode::Adventure);
        player.poll_commands(&mut session)?;
        assert_eq!(player.abilities.mode, GameMode::Adventure);
        assert_eq!(players.previous_game_mode(id), Some(GameMode::Creative));
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn plugin_inventory_batch_syncs_silent_armor_and_persists_hidden_equipment() -> io::Result<()> {
        use std::io::Cursor;
        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let players = roster.entities();
        world.effects.attach(players.clone())?;
        let settings = PlaySettings {
            player_details: true,
            ..Default::default()
        };
        let profile = Profile {
            id: [6; 16],
            name: "Equipment".into(),
            properties: vec![],
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry)?;
        player.confirmed = Some(player.pose);
        player.waiting = false;
        let (view, _) = world.watch(player.pose.chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.publish(&player);
        slot.set_mob_active(true);
        let mut offset = 0;
        for (helmet, silent) in [("iron_helmet", true), ("diamond_helmet", false)] {
            let writes = vec![
                (39, Some(Item::new(helmet, 1)?)),
                (40, Some(Item::new("torch", 1)?)),
                (41, Some(Item::new("diamond", 2)?)),
                (42, Some(Item::new("stick", 3)?)),
            ];
            let owner = players.clone();
            let id = slot.id;
            slot.on_owner(&world.live, move || {
                assert_eq!(owner.plugin_inventory(id, writes, silent, None), Some(true));
            })?;
            player.poll_commands(&mut session)?;
            assert_eq!(player.inventory[39], Some(Item::new(helmet, 1)?));
            assert_eq!(
                player.hidden_equipment,
                [Some(Item::new("diamond", 2)?), Some(Item::new("stick", 3)?)]
            );
            let (view, hidden) = players.plugin_inventory_snapshot(id).unwrap();
            assert_eq!(*view.inventory, player.inventory);
            assert_eq!(hidden, player.hidden_equipment);
            session.conn.flush_packets()?;
            let transport::Transport::Memory(stream) = session.conn.stream() else {
                unreachable!()
            };
            let bytes = stream.get_ref();
            let mut client = Connection::new(Cursor::new(bytes[offset..].to_vec()));
            let mut sounds = 0;
            let mut slots = vec![];
            while client.stream().position() < (bytes.len() - offset) as u64 {
                let packet = client.receive()?;
                match packet.id {
                    crate::protocol::sound::SOUND => sounds += 1,
                    110 => slots.push(packet.payload[0]),
                    _ => {}
                }
            }
            assert_eq!(sounds, usize::from(!silent));
            assert_eq!(
                slots,
                if offset == 0 {
                    vec![39, 40, 41, 42]
                } else {
                    vec![39]
                }
            );
            offset = bytes.len();
        }
        player.save(&world.players, &mut data, &registry)?;
        let (restored, _) = Player::load(&world, &profile, &settings, &registry)?;
        assert_eq!(restored.hidden_equipment, player.hidden_equipment);
        assert_eq!(restored.inventory, player.inventory);
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn movement_uses_entity_vertical_bounds() -> io::Result<()> {
        for (start, requested, expected) in [
            (512., 513., 513.),
            (-2048., -2049., -2049.),
            (19_999_999., 21_000_000., 20_000_000.),
            (-19_999_999., -21_000_000., -20_000_000.),
        ] {
            let mut player = Player::default();
            player.waiting = false;
            player.client_load.confirm();
            player.pose.pos[1] = start;
            let pos = [player.pose.pos[0], requested, player.pose.pos[2]];
            let mut packet: Vec<_> = pos.into_iter().flat_map(f64::to_be_bytes).collect();
            packet.push(0);
            assert!(!player.movement(30, &packet, Some(10.))?);
            assert_eq!(player.pose.pos[1], expected);
        }
        Ok(())
    }

    #[test]
    fn movement_requires_finite_coordinates_and_correct_packet_shape() {
        let mut player = Player::default();
        let mut moved = coords(42.);
        moved.push(1);
        assert!(!player.movement(30, &moved, Some(10.)).unwrap());
        assert_eq!(player.pose.pos, SPAWN);
        player.waiting = false;
        player.client_load.confirm();
        assert!(player.movement(30, &moved[..24], Some(10.)).is_err());
        assert!(!player.movement(30, &moved, Some(10.)).unwrap());
        assert_eq!(player.pose.pos, [42., 64., 40.5]);
        for value in [f64::NAN, f64::INFINITY] {
            let mut invalid = coords(value);
            invalid.push(0);
            assert!(player.movement(30, &invalid, Some(10.)).is_err());
        }
        let mut too_far = coords(1000.);
        too_far.push(0);
        assert!(player.movement(30, &too_far, Some(10.)).unwrap());
        assert!(player.waiting);
        assert_eq!(player.pose.pos, [42., 64., 40.5]);
        assert_eq!(player.teleport, 2);
        player.teleport = i32::MAX as u32 - 1;
        player.begin_teleport(SPAWN);
        assert_eq!(player.teleport, 0);
    }
}

#[cfg(test)]
mod dense_join {
    use super::*;
    use crate::drops::wire;
    use std::net::TcpStream;

    #[test]
    fn repeated_network_polls_share_one_spawn_budget() {
        let mut budget = SpawnBudget::default();
        for tick in 0..12 {
            let mut sent = 0;
            for _ in 0..10 {
                budget.begin(tick);
                sent += budget.admit(70);
            }
            assert_eq!(sent, 128);
        }
    }

    fn login(server: &LocalServer) -> io::Result<(Connection<TcpStream>, Vec<u8>)> {
        let socket = TcpStream::connect(server.address())?;
        socket.set_read_timeout(Some(Duration::from_secs(15)))?;
        let mut client = Connection::new(socket);
        let mut handshake = b"\x89\x06\x09localhost".to_vec();
        handshake.extend(server.address().port().to_be_bytes());
        handshake.push(2);
        client.send(0, &handshake)?;
        let mut hello = b"\x04Alex".to_vec();
        hello.extend([0; 16]);
        client.send(0, &hello)?;
        assert_eq!(client.receive()?.id, 2);
        client.send(3, &[])?;
        loop {
            let packet = client.receive()?;
            match packet.id {
                3 => break,
                4 => client.send(4, &packet.payload)?,
                15 => client.send(7, &[0])?,
                _ => (),
            }
        }
        client.send(3, &[])?;
        let mut ack = Vec::new();
        let mut chunks = 0;
        let mut keepalive = false;
        let deadline = Instant::now() + Duration::from_secs(20);
        while ack.is_empty() || chunks < 25 || !keepalive {
            assert!(Instant::now() < deadline);
            let packet = client.receive()?;
            match packet.id {
                wire::ADD_ENTITY => panic!("entity arrived before teleport acknowledgement"),
                73 => {
                    ack.clear();
                    let mut data = packet.payload.as_slice();
                    let id = varint(&mut data, 5)?;
                    put_varint(&mut ack, id as usize);
                    ack.extend(&data[..24]);
                    ack.extend(&data[48..56]);
                }
                46 => chunks += 1,
                45 => {
                    client.send(28, &packet.payload)?;
                    keepalive = true;
                }
                11 => client.send(11, &32_f32.to_be_bytes())?,
                _ => (),
            }
        }
        Ok((client, ack))
    }

    #[test]
    fn async_initial_spawn_changes_join_position_and_rotation() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (send, selected) = mpsc::channel();
        let target = PlayerLocation {
            pos: [230.25, 72., -90.5],
            rotation: [135., -25.],
        };
        let settings = PlaySettings {
            threshold: -1,
            configure_events: Some(Arc::new(|_, _| true)),
            initial_spawn_events: Some(Arc::new(move |id, dimension, original, first| {
                send.send((id, dimension, original, first)).unwrap();
                Some((dimension, target))
            })),
            ..Default::default()
        };
        let server = LocalServer::with_settings(directory.path(), 0, registry, settings)?;
        let (mut client, ack) = login(&server)?;
        let (_, dimension, original, first) = selected.try_recv().unwrap();
        assert_eq!(dimension, BuiltinDimension::Overworld);
        assert!(first);
        assert_ne!(original, target);
        let mut data = ack.as_slice();
        varint(&mut data, 5)?;
        let mut expected = target.pos.into_iter().flat_map(f64::to_be_bytes).collect::<Vec<_>>();
        expected.extend(target.rotation.into_iter().flat_map(f32::to_be_bytes));
        assert_eq!(data, expected);
        client.send(0, &ack)?;
        client.stream().shutdown(std::net::Shutdown::Write)?;
        io::copy(&mut client.stream(), &mut io::sink())?;
        server.shutdown()?;
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn live_floating_kick_ignores_claimed_ground() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings {
            threshold: -1,
            default_mode: GameMode::Survival,
            ..Default::default()
        };
        let server = LocalServer::with_settings(dir.path(), 0, registry, settings)?;
        let (mut client, ack) = login(&server)?;
        client.send(0, &ack)?;
        client.send(44, &[])?;
        let mut data = ack.as_slice();
        varint(&mut data, 5)?;
        let mut position = data[..24].to_vec();
        let y = f64::from_be_bytes(position[8..16].try_into().unwrap());
        position[8..16].copy_from_slice(&(y + 5.).to_be_bytes());
        position.push(1);
        client.send(30, &position)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            assert!(Instant::now() < deadline, "no floating disconnect");
            let packet = client.receive()?;
            match packet.id {
                45 => client.send(28, &packet.payload)?,
                32 => {
                    assert_eq!(
                        packet.payload,
                        chat::translated("multiplayer.disconnect.flying", false)?
                    );
                    break;
                }
                73 => panic!("unexpected correction"),
                _ => (),
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn live_reconfiguration_releases_world_and_rejoins_on_same_socket() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (send, events) = mpsc::channel();
        let settings = PlaySettings {
            threshold: -1,
            player_events: Some(Arc::new(move |event| {
                let _ = send.send((event.kind, event.id));
            })),
            ..Default::default()
        };
        let server = LocalServer::with_settings(dir.path(), 0, registry, settings)?;
        let wait = |kind| loop {
            let (event, id) = events.recv_timeout(Duration::from_secs(15)).unwrap();
            if event == kind {
                break id;
            }
        };
        let (mut client, ack) = login(&server)?;
        client.send(14, b"\x05fr_fr\x08\x00\x01\x7f\x01\x00\x01\x00")?;
        client.send(0, &ack)?;
        client.send(44, &[])?;
        let mut id = wait(roster::PlayerEventKind::Join);
        for _ in 0..2 {
            server.reenter_configuration(id).unwrap();
            assert!(server.reenter_configuration(id).is_err());
            loop {
                let packet = client.receive()?;
                if packet.id == 120 {
                    assert!(packet.payload.is_empty());
                    break;
                }
            }
            assert_eq!(wait(roster::PlayerEventKind::Quit), id);
            assert!(server.players().is_empty());
            assert!(
                server
                    .worlds
                    .claim(crate::protocol::Profile::offline("Alex")?.id)
                    .is_none()
            );
            client.send(33, &[0])?;
            client.send(16, &[])?;
            assert_eq!(client.receive()?.id, 1);
            loop {
                let packet = client.receive()?;
                match packet.id {
                    15 => client.send(7, &[0])?,
                    4 => client.send(4, &packet.payload)?,
                    3 => break,
                    _ => (),
                }
            }
            client.send(3, &[])?;
            let login = client.receive()?;
            assert_eq!(login.id, 50);
            let next = i32::from_be_bytes(login.payload[..4].try_into().unwrap());
            assert_ne!(id, next);
            loop {
                let packet = client.receive()?;
                match packet.id {
                    45 => client.send(28, &packet.payload)?,
                    73 => {
                        let mut data = packet.payload.as_slice();
                        let mut ack = Vec::new();
                        put_varint(&mut ack, varint(&mut data, 5)? as usize);
                        ack.extend(&data[..24]);
                        ack.extend(&data[48..56]);
                        client.send(0, &ack)?;
                        client.send(44, &[])?;
                        break;
                    }
                    _ => (),
                }
            }
            id = wait(roster::PlayerEventKind::Join);
            assert_eq!(id, next);
            assert_eq!(
                server.player_entities().connection_info(id).unwrap().locale,
                "fr_fr"
            );
        }
        client.stream().shutdown(std::net::Shutdown::Write)?;
        io::copy(&mut client.stream(), &mut io::sink())?;
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn dense_rejoin_waits_for_teleport_then_streams_and_batches_removal() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (send, events) = mpsc::channel();
        let settings = PlaySettings {
            threshold: -1,
            player_events: Some(Arc::new(move |event| {
                let _ = send.send(event.kind);
            })),
            ..Default::default()
        };
        let server = LocalServer::with_settings(dir.path(), 0, registry, settings)?;
        let wait = |kind| {
            while events.recv_timeout(Duration::from_secs(15)).unwrap() != kind {}
        };
        let (mut first, ack) = login(&server)?;
        first.send(0, &ack)?;
        wait(roster::PlayerEventKind::Join);
        // The quit hook runs before the login reservation is released.
        // Drain the server's final writes and wait for the session to close.
        first.stream().shutdown(std::net::Shutdown::Write)?;
        io::copy(&mut first.stream(), &mut io::sink())?;
        wait(roster::PlayerEventKind::Quit);
        let profile = crate::protocol::Profile::offline("Alex")?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while server.worlds.claim(profile.id).is_none() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        let (view, _) = server.world.watch(server.world.spawn().chunk())?;
        let ids = server.world.join_test_herd(1536)?;
        let (mut client, ack) = login(&server)?;
        assert!(
            !events
                .try_iter()
                .any(|kind| kind == roster::PlayerEventKind::Join)
        );
        client.send(0, &ack)?;
        client.send(44, &[])?;
        let join_deadline = Instant::now() + Duration::from_secs(15);
        client
            .stream()
            .set_read_timeout(Some(Duration::from_millis(50)))?;
        loop {
            if events
                .try_iter()
                .any(|kind| kind == roster::PlayerEventKind::Join)
            {
                break;
            }
            assert!(Instant::now() < join_deadline, "timed out waiting for Join");
            match client.receive() {
                Ok(packet) => match packet.id {
                    73 => {
                        let mut data = packet.payload.as_slice();
                        let id = varint(&mut data, 5)?;
                        let mut retry = Vec::new();
                        put_varint(&mut retry, id as usize);
                        retry.extend(&data[..24]);
                        retry.extend(&data[48..56]);
                        client.send(0, &retry)?;
                    }
                    45 => client.send(28, &packet.payload)?,
                    11 => client.send(11, &32_f32.to_be_bytes())?,
                    _ => (),
                },
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(error) => return Err(error),
            }
        }
        client
            .stream()
            .set_read_timeout(Some(Duration::from_secs(15)))?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut paired = Vec::new();
        let mut ping = false;
        loop {
            assert!(Instant::now() < deadline);
            let packet = client.receive()?;
            match packet.id {
                wire::ADD_ENTITY => {
                    let id = varint(&mut packet.payload.as_slice(), 5)? as i32;
                    paired.push(id);
                    if paired.len() == 128 {
                        assert_eq!(paired, &ids[ids.len() - 128..]);
                        client.send(38, &[42; 8])?;
                    }
                    if paired.len() == ids.len() {
                        assert!(ping);
                        paired.sort_unstable();
                        assert_eq!(paired, ids);
                        server.world.join_test_herd(0)?;
                    }
                }
                63 => ping = packet.payload == [42; 8],
                45 => client.send(28, &packet.payload)?,
                11 => client.send(11, &32_f32.to_be_bytes())?,
                wire::REMOVE_ENTITIES => {
                    let mut data = packet.payload.as_slice();
                    let count = varint(&mut data, 5)?;
                    let mut removed = (0..count)
                        .map(|_| varint(&mut data, 5).map(|v| v as i32))
                        .collect::<io::Result<Vec<_>>>()?;
                    removed.sort_unstable();
                    assert_eq!(removed, ids);
                    assert!(data.is_empty());
                    break;
                }
                _ => (),
            }
        }
        client.stream().shutdown(std::net::Shutdown::Write)?;
        io::copy(&mut client.stream(), &mut io::sink())?;
        drop(view);
        server.shutdown()
    }
}
