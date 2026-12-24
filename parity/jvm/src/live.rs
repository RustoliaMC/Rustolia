//! Optional, synchronous JVM-hosted TCP server. The LocalServer and all tick
//! workers stop before FFM upcalls are released. Each owner exposes read-only
//! published chunks and its event preview to Java. The normal crate and CLI
//! do not load a JVM, search for plugins or enable this route.

use crate::plugins::{Visit, ffi, live_access, register_live};
use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::ChunkIds;
use rustolia::play::{
    BlockEvent, BreakEvents, BreakRewards, LocalServer, PlaySettings, PlayerEntities,
    PlayerEventKind, WorldAccess,
};
use rustolia::player_data::Item;
use rustolia::region::ChunkPos;
use rustolia::registry::RegistrySnapshot;
use rustolia::scheduler::TickWorld;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Enqueue a packet ID and payload from the virtual channel on the live play writer.
///
/// # Safety
/// `data` must point to `len` readable bytes for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_live_virtual_packet(id: i32, data: *const u8, len: i32) -> i32 {
    ffi(|| {
        let len = usize::try_from(len).ok()?;
        if !(1..=1024 * 1024).contains(&len) || data.is_null() {
            return None;
        }
        let live = live_access()?;
        // SAFETY: the confined Java arena owns the buffer until this downcall returns.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        Some(i32::from(live.players.send_virtual_packet(id, bytes)))
    })
}

type InterceptPacket = extern "C" fn(i32, i32, i32, *const u8, i32) -> i32;

thread_local! {
    static PACKET_REWRITE: RefCell<Option<rustolia::protocol::Packet>> = const { RefCell::new(None) };
}

// SAFETY: the event loop is joined after Rust's session writers have stopped.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_virtual_intercept(
    id: i32,
    callback: Option<InterceptPacket>,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        Some(i32::from(live.players.set_packet_interceptor(
            id,
            callback.is_some(),
            move |outbound, packet| {
                let callback = callback?;
                let previous = PACKET_REWRITE.replace(None);
                let result = callback(
                    id,
                    i32::from(outbound),
                    packet.id as i32,
                    packet.payload.as_ptr(),
                    packet.payload.len() as i32,
                );
                let rewritten = PACKET_REWRITE.replace(previous);
                match result {
                    0 => None,
                    1 => rewritten,
                    _ => Some(packet),
                }
            },
        )))
    })
}

/// Return the accepted frame from the synchronous pipeline on the calling thread.
///
/// # Safety
/// `data` must point to `len` readable bytes for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_live_virtual_rewrite(data: *const u8, len: i32) -> i32 {
    ffi(|| {
        let len = usize::try_from(len).ok()?;
        if !(1..=rustolia::protocol_game::MAX_PACKET_BODY).contains(&len) || data.is_null() {
            return None;
        }
        // SAFETY: the Java caller lends a confined buffer for this downcall.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        let mut reader = rustolia::network_core::PacketReader::new(bytes);
        let id = u32::try_from(reader.read_var_i32().ok()?).ok()?;
        PACKET_REWRITE.replace(Some(rustolia::protocol::Packet {
            id,
            payload: reader.unread_bytes().to_vec(),
        }));
        Some(1)
    })
}

mod animals;
pub(crate) mod arrows;
pub(crate) use animals::write_mob;
mod advancement_events;
mod beacons;
mod boats;
mod border;
mod buckets;
mod campfires;
mod cauldrons;
mod connections;
mod conversion;
mod copper;
mod crafters;
pub(crate) mod creepers;
pub(crate) mod crystals;
mod cushions;
mod decorations;
pub(super) mod dimensions;
pub(super) mod drops;
mod endermen;
mod environment;
pub(crate) mod event_mask;
pub(super) mod explosion;
mod eyes;
pub(super) mod feedback;
mod fire;
pub(crate) mod fireballs;
mod fishing;
mod gameplay_events;
pub(super) mod garden;
pub(crate) mod growth;
mod hoppers;
mod interactions;
pub(super) mod inventory;
mod item_frames;
mod lecterns;
mod lightning;
mod limits;
mod locate;
mod machines;
mod maps;
pub(crate) use maps::{map_operation, map_snapshot};
pub(crate) mod mob_death;
mod mob_portals;
mod operators;
mod packs;
mod picking;
mod paper_events;
mod physics_and_dragon;
mod pistons;
mod plates;
pub(super) mod portal_creation;
mod raid;
mod regions;
pub(crate) mod repairs;
pub(super) mod signs;
mod slime;
mod stands;
mod statistics;
mod targets;
mod teleports;
pub(crate) mod tnt;
mod trial;
pub(super) mod viewer;
pub(crate) mod villagers;
mod visibility;
mod warden;
mod witch;

type Client = extern "C" fn(port: i32) -> i32;
type Finish = extern "C" fn() -> i32;
type Redstone = extern "C" fn(x: i32, y: i32, z: i32, old: i32, proposed: i32) -> i32;
type Lifecycle = extern "C" fn(
    name_hi: i64,
    name_lo: i64,
    uuid_hi: i64,
    uuid_lo: i64,
    id: i32,
    chunk_x: i32,
    chunk_z: i32,
    kind: i32,
) -> i32;
type Dispatch = extern "C" fn(
    name_hi: i64,
    name_lo: i64,
    uuid_hi: i64,
    uuid_lo: i64,
    x: i32,
    y: i32,
    z: i32,
    old: i32,
    new: i32,
    against_x: i32,
    against_y: i32,
    against_z: i32,
    hand: i32,
    item: i32,
    count: i32,
) -> i32;

enum Snapshots {
    Single(i32, Arc<ChunkData>),
    Multiple(i32, HashMap<ChunkPos, Arc<ChunkData>>),
}

pub(crate) fn entity_pose(
    data: &mut Vec<u8>,
    (id, uuid, pose): (i32, [u8; 16], rustolia::auxiliary::EntityPose),
) {
    data.extend(id.to_be_bytes());
    data.extend(uuid);
    for value in pose.pos.into_iter().chain(pose.motion) {
        data.extend(value.to_be_bytes());
    }
    for value in pose.rotation {
        data.extend(value.to_be_bytes());
    }
}

/// The event actor and the eventual stalactite damager share one snapshot.
pub(crate) fn falling(
    data: &mut Vec<u8>,
    id: i32,
    uuid: [u8; 16],
    pose: rustolia::auxiliary::EntityPose,
    state: u32,
    ticks: i32,
) {
    entity_pose(data, (id, uuid, pose));
    data.push(u8::from(pose.grounded));
    data.extend(state.to_be_bytes());
    data.extend(ticks.to_be_bytes());
}

fn pre_spawner_spawn(callback: crate::commands::Dispatch) -> rustolia::play::PreSpawnerSpawnEvents {
    use rustolia::play::PreSpawnerSpawnDecision::{Abort, Continue, Skip};
    Arc::new(move |event| {
        let exchange = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            if !frame.captures(event.spawner) {
                return None;
            }
            let mut data = vec![8, frame.dimension() as u8];
            for value in event.spawner {
                data.extend(value.to_be_bytes());
            }
            for value in event.pos {
                data.extend(value.to_be_bytes());
            }
            data.extend([0; 8]); // The pre-spawn location has no yaw or pitch.
            data.extend(event.kind.as_bytes());
            frame.event_reply(&live.players, callback, -1, 263, data)
        };
        match exchange().as_deref() {
            Some("abort") => Abort,
            Some("cancel") => Skip,
            _ => Continue,
        }
    })
}

fn spawner_spawn(callback: crate::commands::Dispatch) -> rustolia::play::SpawnerSpawnEvents {
    Arc::new(move |event| {
        let exchange = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            if !frame.captures(event.spawner) || !event.owner.owns(event.mob.pose.chunk()) {
                return None;
            }
            let mut data = vec![6, frame.dimension() as u8];
            for value in event.spawner {
                data.extend(value.to_be_bytes());
            }
            data.extend(event.entity.to_be_bytes());
            data.push(event.slime_size);
            let mob = event.mob;
            animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 263, data)
        };
        exchange().as_deref() != Some("cancel")
    })
}

struct Frame {
    chunks: Snapshots,
    preview: Vec<([i32; 3], i32)>,
    rewards: Option<BreakRewards>,
    consumed_feed: Option<(i32, usize)>,
}

impl Frame {
    // A player and block may share coordinates across a handoff. The
    // block's owner must be the scheduler of this login's active world.
    fn player(
        live: &LiveAccess,
        uuid: [u8; 16],
        owner: &Arc<TickWorld>,
        chunk: Arc<ChunkData>,
    ) -> Option<(i32, Self)> {
        if FRAME.with_borrow(Option::is_some) {
            return None;
        }
        Self::player_scoped(live, uuid, owner, chunk)
    }

    fn player_scoped(
        live: &LiveAccess,
        uuid: [u8; 16],
        owner: &Arc<TickWorld>,
        chunk: Arc<ChunkData>,
    ) -> Option<(i32, Self)> {
        let player = live.players.get(uuid)?;
        let id = i32::try_from(player.id()).ok()?;
        let dimension = i32::from(dimensions::code(live.players.dimension(id)?));
        if !Arc::ptr_eq(owner, &live.dimension(dimension)?.scheduler())
            || !owner.owns(chunk.pos())
            || !live.players.owns_entity(id)
        {
            return None;
        }
        Some((
            id,
            Self {
                chunks: Snapshots::Single(dimension, chunk),
                preview: Vec::new(),
                rewards: None,
                consumed_feed: None,
            },
        ))
    }

    fn multiple(
        live: &LiveAccess,
        owner: &Arc<TickWorld>,
        chunks: HashMap<ChunkPos, Arc<ChunkData>>,
    ) -> Option<Self> {
        Self::in_world(live, 0, owner, chunks)
    }

    fn in_world(
        live: &LiveAccess,
        dimension: i32,
        owner: &Arc<TickWorld>,
        chunks: HashMap<ChunkPos, Arc<ChunkData>>,
    ) -> Option<Self> {
        if FRAME.with_borrow(Option::is_some)
            || !Arc::ptr_eq(owner, &live.dimension(dimension)?.scheduler())
            || chunks
                .iter()
                .any(|(&pos, data)| data.pos() != pos || !owner.owns(pos))
        {
            return None;
        }
        Some(Self {
            chunks: Snapshots::Multiple(dimension, chunks),
            preview: Vec::new(),
            rewards: None,
            consumed_feed: None,
        })
    }

    fn dimension(&self) -> i32 {
        match &self.chunks {
            Snapshots::Single(id, _) | Snapshots::Multiple(id, _) => *id,
        }
    }

    fn local(live: &LiveAccess, owner: &Arc<TickWorld>, chunk: Arc<ChunkData>) -> Option<Self> {
        if FRAME.with_borrow(Option::is_some) {
            return None;
        }
        Self::local_scoped(live, owner, chunk)
    }

    fn local_scoped(live: &LiveAccess, owner: &Arc<TickWorld>, chunk: Arc<ChunkData>) -> Option<Self> {
        if !owner.owns(chunk.pos()) {
            return None;
        }
        let dimension = live.world_index(owner)?;
        Some(Self {
            chunks: Snapshots::Single(dimension, chunk),
            preview: Vec::new(),
            rewards: None,
            consumed_feed: None,
        })
    }

    fn captures(&self, [x, y, z]: [i32; 3]) -> bool {
        (-64..320).contains(&y)
            && self
                .chunk(ChunkPos::new(x >> 4, z >> 4))
                .and_then(|chunk| chunk.block(x, y, z))
                .is_some()
    }

    fn chunk(&self, pos: ChunkPos) -> Option<&ChunkData> {
        match &self.chunks {
            Snapshots::Single(_, chunk) => (chunk.pos() == pos).then_some(chunk.as_ref()),
            Snapshots::Multiple(_, chunks) => chunks.get(&pos).map(Arc::as_ref),
        }
    }

    fn scoped<T>(self, callback: impl FnOnce() -> T) -> T {
        struct Restore(Option<Frame>);
        impl Drop for Restore {
            fn drop(&mut self) {
                FRAME.set(self.0.take());
            }
        }
        let _restore = Restore(FRAME.replace(Some(self)));
        callback()
    }

    // Owner callbacks end with one decision. Only the acting
    // player's callback can precede it with sendMessage lines, even on veto.
    fn event_reply(
        self,
        players: &PlayerEntities,
        callback: crate::commands::Dispatch,
        sender: i32,
        action: i32,
        input: Vec<u8>,
    ) -> Option<String> {
        let mut lines = self.scoped(|| crate::commands::exchange_bytes(callback, sender, action, input))?;
        let decision = lines.pop()?;
        if !lines.is_empty() {
            if sender < 0 {
                return None;
            }
            players.plugin_messages(sender, lines);
        }
        Some(decision)
    }
}

pub(super) struct LiveAccess {
    pub console_command: rustolia::play::ConsoleCommandRunner,
    pub(super) status: Arc<dyn Fn() -> String + Send + Sync>,
    health: rustolia::play::HealthReporter,
    pub(super) world: WorldAccess,
    worlds: [Option<WorldAccess>; 3],
    pub(super) unload: rustolia::play::WorldUnloadAccess,
    tickets: regions::Tickets,
    pub(super) teleports: teleports::Completions,
    pub(super) players: PlayerEntities,
    pub(super) operators: Option<Arc<rustolia::play::Operators>>,
    pub(super) permissions: Option<rustolia::play::PlayerPermissions>,
    pub(super) rules: [Option<rustolia::play::GameRuleAccess>; 3],
    pub(super) registry: Arc<RegistrySnapshot>,
    pub(super) advancements: Option<Arc<rustolia::advancements::Advancements>>,
    pub(super) host_config: crate::api_bridge::services::HostConfig,
}

impl LiveAccess {
    /// Preserve the previous stack on a zero reply. An explicit empty
    /// replacement is distinct from an unchanged stack.
    pub(crate) fn item_change(&self, value: &str) -> Option<Option<Option<Item>>> {
        if let Some(encoded) = value.strip_prefix("stack:") {
            return Some(Some(decode_event_stack(encoded, &self.registry)?));
        }
        let (value, patch) = value
            .split_once(':')
            .map_or((value, None), |(code, patch)| (code, Some(patch)));
        let value = value.parse().ok()?;
        let mut stack = None;
        self.apply_item(&mut stack, value)?;
        if let Some(encoded) = patch {
            let bytes = crate::commands::decode_hex(encoded)?;
            if !rustolia::menu::read_patch(&bytes, &self.registry, stack.as_mut()?).ok()? {
                return None;
            }
        }
        Some((value != 0).then_some(stack))
    }

    /// A mutable block snapshot returns a registry state ID. Preserve the
    /// native representation when the listener left the proposal unchanged.
    fn state_reply(&self, reply: &str, proposed: u32, original: BlockState) -> Option<BlockState> {
        let next = reply.strip_prefix("state ")?.parse::<u32>().ok()?;
        self.state_edit(next, proposed, original)
    }

    fn state_edit(&self, next: u32, proposed: u32, original: BlockState) -> Option<BlockState> {
        if next == proposed {
            return Some(original);
        }
        let state = self.registry.block_state(next)?;
        Some(state.pairs().fold(
            BlockState::new(state.name.as_str()),
            |block, (key, value)| block.with_property(key, value),
        ))
    }

    /// JVM stack edits preserve the supplied stack at 0, clear it at 1, or
    /// encode a plain item ID followed by an 8-bit count. Fail closed on
    /// disabled items, unknown IDs, overflows or malformed replies.
    pub(super) fn apply_item(&self, stack: &mut Option<Item>, value: i64) -> Option<()> {
        *stack = match value {
            0 => return Some(()),
            1 => None,
            256.. => {
                let id = u32::try_from(value >> 8).ok()?;
                let count = value as u8;
                let metadata = self.registry.item_metadata(id)?;
                if !metadata.enabled || count == 0 || count > metadata.max_stack_size {
                    return None;
                }
                let name = self.registry.name("minecraft:item", id)?;
                Some(Item::new(name, count).ok()?)
            }
            _ => return None,
        };
        Some(())
    }
}

fn decode_event_stack(encoded: &str, registry: &RegistrySnapshot) -> Option<Option<Item>> {
    let bytes = crate::commands::decode_hex(encoded)?;
    rustolia::menu::read_plugin_stacks(&bytes, 1, registry).ok()?.pop()
}

#[test]
fn event_stack_decodes_custom_data_and_removed_components() -> std::io::Result<()> {
    use rustolia::nbt::{Compound, Tag};
    fn put_varint(output: &mut Vec<u8>, mut value: usize) {
        while value >= 128 {
            output.push((value as u8) | 128);
            value >>= 7;
        }
        output.push(value as u8);
    }

    let registry = RegistrySnapshot::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rustolia::registry::VANILLA_SNAPSHOT),
    )?;
    let custom_data = Tag::Compound(
        [("probe", Tag::String("metadata".into()))].into_iter().collect::<Compound>()
    );
    let custom_bytes = rustolia::nbt::write_network(&custom_data).map_err(std::io::Error::other)?;
    let item = registry.id("minecraft:item", "minecraft:apple").unwrap();
    let component = |name| registry.id("minecraft:data_component_type", name).unwrap() as usize;
    let mut stack = vec![1];
    put_varint(&mut stack, item as usize);
    stack.extend([1, 1]);
    put_varint(&mut stack, component("minecraft:custom_data"));
    put_varint(&mut stack, custom_bytes.len());
    stack.extend(custom_bytes);
    put_varint(&mut stack, component("minecraft:food"));

    let mut payload = Vec::new();
    put_varint(&mut payload, stack.len());
    payload.extend(stack);
    let hex = |data: &[u8]| data.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let decoded = decode_event_stack(&hex(&payload), &registry).flatten().unwrap();
    assert_eq!(decoded.id, "minecraft:apple");
    assert_eq!(decoded.components().get("minecraft:custom_data"), Some(&custom_data));
    assert!(decoded.components().get("!minecraft:food").is_some());
    assert!(decode_event_stack(&hex(&payload[..payload.len() - 1]), &registry).is_none());
    Ok(())
}

thread_local! {
    static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

pub(crate) fn in_event_frame() -> bool {
    FRAME.with_borrow(Option::is_some)
}

struct ScopedFrame;

impl Drop for ScopedFrame {
    fn drop(&mut self) {
        FRAME.take();
    }
}

fn halves(bytes: &[u8; 16]) -> (i64, i64) {
    let [hi, lo] = bytes.as_chunks::<8>().0 else {
        unreachable!()
    };
    (i64::from_be_bytes(*hi), i64::from_be_bytes(*lo))
}

fn encoded_name(player: &str) -> Option<(i64, i64)> {
    if !player.is_ascii() || player.contains('\0') {
        return None;
    }
    let mut name = [0u8; 16];
    name.get_mut(..player.len())?
        .copy_from_slice(player.as_bytes());
    Some(halves(&name))
}

fn dispatch(
    event: BlockEvent,
    registry: &Arc<RegistrySnapshot>,
    callback: Dispatch,
    rewards: Option<&mut BreakRewards>,
) -> Option<bool> {
    let [x, y, z] = event.pos;
    let pos = ChunkPos::new(x >> 4, z >> 4);
    if event.chunk.pos() != pos || !event.owner.owns(pos) || FRAME.with_borrow(Option::is_some) {
        return None;
    }
    let old = i32::try_from(registry.block_id(&event.old)?).ok()?;
    let new = i32::try_from(registry.block_id(&event.new)?).ok()?;
    let ([ax, ay, az], hand, item, count) = match &event.place {
        Some(place) => {
            // Reject unsupported item patches and cross-owner reads as a
            // denied edit, without terminating the caller's entire session.
            let [ax, _, az] = place.against;
            if place.hand > 1 || !event.owner.owns(ChunkPos::new(ax >> 4, az >> 4)) {
                return Some(false);
            }
            // The legacy callback carries only type and count. The plugin
            // launcher routes patched stacks through interactions::placement.
            if matches!(
                place.item.id.as_str(),
                "minecraft:potion" | "minecraft:splash_potion" | "minecraft:lingering_potion"
            ) && *event.new.name() == "minecraft:mud"
            {
                let mut water = Item::new(&place.item.id, place.item.count).ok()?;
                water.set_potion("minecraft:water", registry).ok()?;
                if place.item != water {
                    return Some(false);
                }
            } else if place.item.has_components() {
                return Some(false);
            }
            let id = registry.id("minecraft:item", &place.item.id)?;
            (
                place.against,
                place.hand as i32,
                i32::try_from(id).ok()?,
                i32::from(place.item.count),
            )
        }
        // No held stack on a break. Use its count field for the initial
        // award so the placement and legacy callback ABI is unchanged.
        None => ([0; 3], -1, -1, rewards.as_ref().map_or(0, |r| r.experience)),
    };
    let (name_hi, name_lo) = encoded_name(&event.player)?;
    let (uuid_hi, uuid_lo) = halves(&event.uuid);
    let live = live_access()?;
    let (_, mut frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
    frame
        .preview
        .push((event.pos, if hand == -1 { old } else { new }));
    frame.rewards = rewards.as_deref().copied();
    FRAME.set(Some(frame));
    let _frame = ScopedFrame;
    match callback(
        name_hi, name_lo, uuid_hi, uuid_lo, x, y, z, old, new, ax, ay, az, hand, item, count,
    ) {
        0 => {
            if let Some(result) = rewards {
                *result = FRAME.with_borrow(|f| f.as_ref()?.rewards)?;
            }
            Some(true)
        }
        1..=3 => Some(false),
        _ => None,
    }
}

/// Write only into the current break upcall. Cancelled events discard
/// their proposed rewards with the rest of the edit.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_break_rewards(items: i32, experience: i32) -> i32 {
    ffi(|| {
        FRAME.with_borrow_mut(|frame| {
            let rewards = frame.as_mut()?.rewards.as_mut()?;
            if !matches!(items, 0 | 1) {
                return None;
            }
            rewards.drop_items = items == 1;
            rewards.experience = experience.max(0);
            Some(0)
        })
    })
}

/// Invoke the TCP client with the selected port. A nonzero status signals
/// failure. Upcalls must be callable from native threads, must not throw,
/// and must stay valid until this call returns.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
) -> i32 {
    rustolia_live_run_plugins(client, callback, visit, None, None, None, None)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run_events(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
) -> i32 {
    rustolia_live_run_plugins(client, callback, visit, lifecycle, finish, commands, None)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run_plugins(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
    rules: Option<crate::rules::Dispatch>,
) -> i32 {
    rustolia_live_run_interactions(
        client, callback, visit, lifecycle, finish, commands, rules, None,
    )
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run_interactions(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
    rules: Option<crate::rules::Dispatch>,
    buckets: Option<buckets::Dispatch>,
) -> i32 {
    rustolia_live_run_signals(
        client, callback, visit, lifecycle, finish, commands, rules, buckets, None,
    )
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run_signals(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
    rules: Option<crate::rules::Dispatch>,
    buckets: Option<buckets::Dispatch>,
    redstone: Option<Redstone>,
) -> i32 {
    rustolia_live_run_difficulty(
        client, callback, visit, lifecycle, finish, commands, rules, buckets, redstone, None,
    )
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run_difficulty(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
    rules: Option<crate::rules::Dispatch>,
    buckets: Option<buckets::Dispatch>,
    redstone: Option<Redstone>,
    difficulty: Option<crate::rules::DifficultyDispatch>,
) -> i32 {
    rustolia_live_run_debug(
        client, callback, visit, lifecycle, finish, commands, rules, buckets, redstone, difficulty,
        0,
    )
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_run_debug(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
    rules: Option<crate::rules::Dispatch>,
    buckets: Option<buckets::Dispatch>,
    redstone: Option<Redstone>,
    difficulty: Option<crate::rules::DifficultyDispatch>,
    debug: i32,
) -> i32 {
    // Debug server startup exceeds the JVM caller's stack. Joining keeps
    // the host's shared upcall stubs alive through shutdown and worker joins.
    let worker = std::thread::Builder::new()
        .name("rustolia-live-host".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            run_live_session(
                client, callback, visit, lifecycle, finish, commands, rules, buckets, redstone,
                difficulty, debug,
            )
        });
    match worker {
        Ok(worker) => worker.join().unwrap_or(-1),
        Err(error) => {
            eprintln!("Live host thread start failed: {error}");
            -1
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep the callback arguments of the live FFM entry point explicit"
)]
fn run_live_session(
    client: Option<Client>,
    callback: Option<Dispatch>,
    visit: Option<Visit>,
    lifecycle: Option<Lifecycle>,
    finish: Option<Finish>,
    commands: Option<crate::commands::Dispatch>,
    rules: Option<crate::rules::Dispatch>,
    buckets: Option<buckets::Dispatch>,
    redstone: Option<Redstone>,
    difficulty: Option<crate::rules::DifficultyDispatch>,
    debug: i32,
) -> i32 {
    ffi(|| {
        let (client, callback, visit) = (client?, callback?, visit?);
        let root = std::env::var_os("RUSTOLIA_PLUGIN_SAVE")?;
        let registry = RegistrySnapshot::load(std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")?)
            .inspect_err(|err| eprintln!("Live registry load failed: {err}"))
            .ok()?;
        let registry = Arc::new(registry);
        let dedicated_root =
            std::env::var_os("RUSTOLIA_PLUGIN_SERVER_ROOT").map(std::path::PathBuf::from);
        let dedicated = dedicated_root
            .as_deref()
            .map(|root| {
                rustolia::properties::ServerProperties::load(root.join("server.properties"))
            })
            .transpose()
            .inspect_err(|err| eprintln!("Live server properties failed: {err}"))
            .ok()?;
        let dedicated_world = match (dedicated_root.as_deref(), dedicated.as_ref()) {
            (Some(root), Some(properties)) => Some(
                rustolia::play::DedicatedWorld::resolve(root, properties)
                    .inspect_err(|err| eprintln!("Live world resolution failed: {err}"))
                    .ok()?,
            ),
            _ => None,
        };
        let directory = dedicated_world
            .as_ref()
            .map_or(std::path::Path::new(&root), |world| world.directory());
        let config_root = std::env::var_os("RUSTOLIA_PLUGIN_CONFIG").map(std::path::PathBuf::from);
        let defaults = config_root
            .as_deref()
            .or(dedicated_root.as_deref())
            .or_else(|| directory.parent())?;
        let mut config = rustolia::config::CanvasConfig::load(defaults)
            .inspect_err(|err| eprintln!("Live Canvas configuration failed: {err}"))
            .ok()?;
        config
            .apply_dimension(directory)
            .inspect_err(|err| eprintln!("Live Canvas world configuration failed: {err}"))
            .ok()?;
        let ids = registry.clone();
        let break_ids = ids.clone();
        let failed = Arc::new(AtomicBool::new(false));
        let failure = failed.clone();
        let break_failure = failed.clone();
        let lifecycle_failure = failed.clone();
        let signal_failure = failed.clone();
        let base = match dedicated.as_ref() {
            Some(properties) => PlaySettings::from_config_at(properties, &config, defaults)
                .inspect_err(|err| eprintln!("Live server configuration failed: {err}"))
                .ok()?,
            None => PlaySettings::default(),
        };
        let mut settings = PlaySettings {
            dev_commands: debug == 1,
            rate: rustolia::tick::TickRate::from_config(
                config.server.region_scheduler.default_tick_rate,
            )
            .inspect_err(|err| eprintln!("Live Canvas tick rate failed: {err}"))
            .ok()?,
            overloaded_log_millis: config.server.region_scheduler.overloaded_log_millis,
            mc227337: config.server.vanilla_fixes.mc227337,
            mc136249: config.server.vanilla_fixes.mc136249,
            vanilla_fixes: config.server.vanilla_fixes.clone(),
            mc30391: config.server.vanilla_fixes.mc30391,
            mc245394: config.server.vanilla_fixes.mc245394,
            blacklist_non_player_entities_from_entering_nether_portals: config
                .server
                .blacklist_non_player_entities_from_entering_nether_portals,
            blacklist_non_player_entities_from_entering_end_portals: config
                .server
                .blacklist_non_player_entities_from_entering_end_portals,
            blacklist_non_player_entities_from_entering_gateway_portals: config
                .server
                .blacklist_non_player_entities_from_entering_gateway_portals,
            log_ender_pearl_rewrite_actions: config.server.logs.log_ender_pearl_rewrite_actions,
            display_world_load_screen_for_cross_region_transfers: config
                .server
                .display_world_load_screen_for_cross_region_transfers,
            purpur_containers: config.server.purpur_containers.clone(),
            disable_locator_bar_in_all_worlds: config.server.disable_locator_bar_in_all_worlds,
            optimize_treasure_map_locating: config
                .server
                .chunk_system
                .optimize_treasure_map_locating,
            fluid_post_processing_algorithm: config
                .server
                .chunk_system
                .fluid_post_processing_algorithm,
            enchant_command: config.server.enchant_command.clone(),
            strip_lore_from_entity_items: config.server.networking.strip_lore_from_entity_items,
            filter_velocity_packet: config.server.networking.filter_velocity_packet,
            flush_location_while_knockback: config.server.networking.flush_location_while_knockback,
            disable_chat_reporting: config.server.chat.disable_chat_reporting,
            drop_settings: rustolia::drops::DropSettings {
                mc206922: config.server.vanilla_fixes.mc206922,
                ..Default::default()
            },
            player_permissions: commands.map(crate::commands::permissions),
            plugin_commands: commands.map(crate::commands::provider),
            chat_events: commands.map(crate::commands::chat_provider),
            controls: commands.map(crate::commands::controls),
            configure_events: commands.map(crate::commands::configure),
            paper_events: commands.map(paper_events::provider).unwrap_or_default(),
            initial_spawn_events: commands.map(crate::commands::initial_spawn),
            player_details: commands.is_some(),
            bucket_events: buckets.map(buckets::provider),
            fish_bucket_events: commands.map(buckets::fish),
            puffer_state_events: commands.map(buckets::puffer),
            beacon_events: commands.map(beacons::provider),
            mob_portal_events: commands.map(mob_portals::provider),
            campfire_events: commands.map(campfires::provider),
            harvest_events: commands.map(garden::harvest),
            shear_entity_events: commands.map(animals::shear),
            compost_events: commands.map(garden::compost),
            flower_pot_events: commands.map(garden::pot),
            crafter_events: commands.map(crafters::provider),
            sign_change_events: commands.map(signs::provider),
            conversion_events: commands.map(conversion::provider),
            slime_split_events: commands.map(slime::provider),
            slime_spawn_events: commands.map(slime::spawning),
            lectern_events: commands.map(lecterns::buttons),
            lectern_insert_events: commands.map(lecterns::insertion),
            block_interact_events: commands.map(interactions::provider),
            shear_block_events: commands.map(interactions::shear),
            block_multi_place_events: commands.map(eyes::provider),
            love_events: commands.map(animals::provider),
            ride_events: commands.map(animals::riding),
            advancement_events: commands.map(advancement_events::provider),
            statistic_events: commands.map(statistics::provider),
            horse_events: commands.map(animals::horse),
            wolf_events: commands.map(animals::wolf),
            wolf_sit_events: commands.map(animals::sit),
            block_physics_events: commands.map(physics_and_dragon::block_physics),
            dragon_fireball_events: commands.map(physics_and_dragon::dragon_fireball),
            piston_events: commands.map(pistons::provider),
            piston_break_events: commands.map(pistons::breaking),
            game_events: commands.map(plates::game),
            sculk_bloom_events: commands.map(plates::bloom),
            plate_events: commands.map(plates::provider),
            geyser_events: commands.map(plates::geyser),
            raid_events: commands.map(raid::provider),
            trial_spawn_events: commands.map(trial::spawn),
            spell_events: commands.map(animals::spells),
            fang_spawn_events: commands.map(animals::fangs),
            vault_events: commands.map(trial::vault),
            bell_events: commands.map(plates::bells),
            mob_death_events: commands.map(mob_death::provider),
            armor_stand_events: commands.map(stands::provider),
            leash_events: commands.map(animals::leash),
            knot_events: commands.map(animals::knot),
            boat_place_events: commands.map(boats::place),
            item_frame_events: commands.map(item_frames::provider),
            boat_damage_events: commands.map(boats::damage),
            vehicle_events: commands.map(boats::vehicles),
            egg_hatch_events: commands.map(animals::hatching),
            water_bottle_events: commands.map(animals::water),
            potion_splash_events: commands.map(animals::splashing),
            cloud_apply_events: commands.map(animals::applying),
            xp_bottle_events: commands.map(animals::xp_bottles),
            projectile_hit_events: commands.map(animals::projectile_hits),
            arrow_events: commands.map(arrows::launches),
            wind_launch_events: commands.map(animals::wind_launches),
            wind_prime_events: commands.map(animals::wind_primes),
            arrow_pickup_events: commands.map(arrows::pickup),
            fishing_events: commands.map(fishing::provider),
            gateway_events: commands.map(animals::gateways),
            target_hit_events: commands.map(animals::target_hits),
            block_explode_events: commands.map(explosion::provider),
            crystal_place_events: commands.map(crystals::place),
            crystal_prime_events: commands.map(crystals::prime),
            tnt_events: commands.map(tnt::provider),
            creeper_prime_events: commands.map(creepers::prime),
            creeper_events: commands.map(creepers::change),
            lightning_events: commands.map(lightning::provider),
            skeleton_trap_events: commands.map(lightning::traps),
            entity_explode_events: commands.map(crystals::explode),
            entity_change_block_events: commands.map(environment::changing),
            enderman_attack_events: commands.map(endermen::attacks),
            pig_zombie_anger_events: commands.map(animals::anger),
            warden_anger: commands.map(warden::anger),
            witch_events: commands.map(witch::provider),
            enderman_escape_events: commands.map(endermen::escapes),
            entity_teleport_events: commands.map(animals::teleport),
            shulker_duplicate_events: commands.map(animals::duplicate),
            creature_spawn_events: commands.map(animals::spawning),
            pre_spawner_spawn_events: commands.map(pre_spawner_spawn),
            spawner_spawn_events: commands.map(spawner_spawn),
            mob_move_events: commands.map(crate::commands::gameplay::mob_movement),
            career_events: commands.map(villagers::career),
            trade_events: commands.map(villagers::trade),
            villager_item_events: commands.map(villagers::items),
            piglin_barter_events: commands.map(villagers::barter),
            enter_hive_events: commands.map(animals::hive),
            target_events: commands.map(targets::provider),
            pathfind_events: commands.map(targets::pathfind),
            cushion_events: commands.map(cushions::provider),
            decoration_events: commands.map(decorations::provider),
            pick_events: commands.map(picking::provider),
            name_entity_events: commands.map(picking::name),
            breed_events: commands.map(animals::breed),
            fertilize_events: commands.map(animals::fertilize),
            bat_events: commands.map(animals::bat),
            phantom_events: commands.map(animals::phantom),
            turtle_events: commands.map(animals::turtle),
            regain_events: commands.map(animals::regain),
            mob_resurrect_events: commands.map(animals::resurrect),
            golem_events: commands.map(animals::construct),
            copper_sort_events: commands.map(copper::provider),
            village_defense_events: commands.map(animals::defense),
            cure_effect_events: commands.map(animals::cure_effect),
            firework_events: commands.map(animals::fireworks),
            small_fireball_events: commands.map(fireballs::launches),
            fireball_prime_events: commands.map(fireballs::prime),
            cauldron_events: commands.map(cauldrons::provider),
            decay_events: commands.map(environment::decay),
            form_events: commands.map(environment::form),
            block_destroy_events: commands.map(environment::destroy),
            dragon_egg_form_events: commands.map(environment::egg),
            growth_events: commands.map(growth::provider),
            fire_events: commands.map(fire::provider),
            portal_create_events: commands.map(portal_creation::provider),
            structures_locate_events: commands.map(locate::provider),
            dispense_events: commands.map(hoppers::dispense),
            inventory_move_events: commands.map(hoppers::provider),
            inventory_prepare_events: commands.map(hoppers::prepare_provider),
            inventory_search_events: commands.map(hoppers::search_provider),
            anvil_damage_events: commands.map(repairs::anvil),
            grindstone_events: commands.map(repairs::grindstone),
            inventory_pickup_events: commands.map(hoppers::pickup_provider),
            map_filled_events: commands.map(maps::provider),
            map_initialize: commands.map(maps::initialize),
            map_render: commands.map(maps::render),
            note_events: commands.map(environment::note),
            redstone_events: redstone.map(|callback| -> rustolia::play::RedstoneEvents {
                Arc::new(move |event| {
                    let [x, y, z] = event.pos;
                    let pos = ChunkPos::new(x >> 4, z >> 4);
                    if event.chunk.pos() != pos
                        || !event.owner.owns(pos)
                        || FRAME.with_borrow(Option::is_some)
                    {
                        signal_failure.store(true, Ordering::Relaxed);
                        return event.old_current;
                    }
                    // A redstone event observes the state before the change,
                    // including reevaluations of a wire already edited this tick.
                    let Some(frame) = live_access()
                        .and_then(|live| Frame::local(&live, &event.owner, event.chunk))
                    else {
                        signal_failure.store(true, Ordering::Relaxed);
                        return event.old_current;
                    };
                    FRAME.set(Some(frame));
                    let _frame = ScopedFrame;
                    callback(x, y, z, event.old_current, event.new_current)
                })
            }),
            block_drop_events: commands.map(drops::provider),
            ground_damage_events: commands.map(drops::damage),
            dimension_rule_events: rules.map(crate::rules::provider),
            clock_time_skip_events: commands.map(crate::rules::night_skip),
            weather_events: commands.map(crate::rules::weather),
            border_events: commands.map(border::provider),
            difficulty_events: difficulty.map(crate::rules::difficulty_provider),
            player_events: lifecycle.map(|callback| -> rustolia::play::PlayerEvents {
                Arc::new(move |event| {
                    let (uuid_hi, uuid_lo) = halves(&event.uuid);
                    let success = encoded_name(&event.name).is_some_and(|(name_hi, name_lo)| {
                        callback(
                            name_hi,
                            name_lo,
                            uuid_hi,
                            uuid_lo,
                            event.id,
                            event.chunk.x,
                            event.chunk.z,
                            match event.kind {
                                PlayerEventKind::Quit => 0,
                                PlayerEventKind::Join => 1,
                                PlayerEventKind::Loaded { timeout: false } => 2,
                                PlayerEventKind::Loaded { timeout: true } => 3,
                                PlayerEventKind::Saved { quit: false } => 4,
                                PlayerEventKind::Saved { quit: true } => 5,
                            },
                        ) == 0
                    });
                    if !success {
                        lifecycle_failure.store(true, Ordering::Relaxed);
                    }
                })
            }),
            break_events: commands.map(|_| -> BreakEvents {
                Arc::new(move |event, mut rewards| {
                    match dispatch(event, &break_ids, callback, Some(&mut rewards)) {
                        Some(true) => Some(rewards),
                        Some(false) => None,
                        None => {
                            break_failure.store(true, Ordering::Relaxed);
                            None
                        }
                    }
                })
            }),
            block_events: Some(Arc::new(move |event| {
                if let Some(commands) = commands
                    && event
                        .place
                        .as_ref()
                        .is_some_and(|place| place.item.has_components())
                {
                    return interactions::placement(event, commands).unwrap_or(false);
                }
                dispatch(event, &ids, callback, None).unwrap_or_else(|| {
                    failure.store(true, Ordering::Relaxed);
                    false
                })
            })),
            ..base
        };
        let gameplay_events = commands
            .map(|dispatch| {
                gameplay_events::Bridge::attach(&mut settings, dispatch, failed.clone())
            })
            .transpose()
            .inspect_err(|error| eprintln!("Live gameplay event worker failed: {error}"))
            .ok()?;
        load_gameplay(&mut settings, &registry, buckets.is_some())?;
        settings.apply_world(&config.worlds);
        let name = directory
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("world");
        settings
            .apply_overworld_settings(defaults, directory, name)
            .inspect_err(|err| eprintln!("Live Spigot or Paper configuration failed: {err}"))
            .ok()?;
        settings.config_root = config_root;
        let permissions = settings.player_permissions.clone();
        let is_dedicated = dedicated_world.is_some();
        if is_dedicated {
            if let Some(root) = settings.config_root.as_deref() {
                if let Err(err) = rustolia::util_runtime::eventlog::init_server_log(root) {
                    eprintln!("Server log initialization failed: {err}");
                }
                rustolia::util_runtime::eventlog::log_line(
                    "Starting Rustolia server (plugin host mode)",
                );
            }
            match &settings.proxy_forwarding {
                rustolia::protocol::proxy::ProxyForwarding::None => {}
                rustolia::protocol::proxy::ProxyForwarding::Velocity { .. } => {
                    println!("Proxy forwarding: Velocity (modern)");
                    rustolia::util_runtime::eventlog::log_line(
                        "Proxy forwarding: Velocity (modern)",
                    );
                }
                rustolia::protocol::proxy::ProxyForwarding::BungeeCord => {
                    println!("Proxy forwarding: BungeeCord (legacy)");
                    rustolia::util_runtime::eventlog::log_line(
                        "Proxy forwarding: BungeeCord (legacy)",
                    );
                    eprintln!("Warning: Restrict backend access to the trusted BungeeCord proxy");
                }
            }
            if dedicated.as_ref().is_some_and(|p| p.online_mode)
                && settings.proxy_forwarding != rustolia::protocol::proxy::ProxyForwarding::None
            {
                eprintln!(
                    "Warning: Proxy forwarding handles login authentication; set backend online-mode=false"
                );
            }
        }
        let server = match dedicated_world {
            Some(world) => LocalServer::with_properties(world, registry.clone(), settings),
            None => start_server(directory, registry.clone(), settings),
        }
        .inspect_err(|err| eprintln!("Live server start failed: {err}"))
        .ok()?;
        if let Some(callback) = commands {
            locate::structure_events(&server, callback);
        }
        let registration = register_server(
            &server,
            registry,
            visit,
            (&*config.server).into(),
            permissions,
        );
        if registration.is_some()
            && let Some(callback) = commands
        {
            animals::strider_temperature_events(&server, callback);
        }
        let address = server.address();
        if is_dedicated {
            rustolia::util_runtime::eventlog::log_line(&format!("RUSTOLIA READY {address}"));
        }
        let status = if registration.is_some() && (is_dedicated || address.ip().is_loopback()) {
            client(i32::from(address.port()))
        } else {
            -1
        };
        // Keep the registration and callbacks live through the socket
        // shutdown and worker joins. Session disconnects are handled by
        // the network service while player quit and save hooks can run.
        let mut finish_status = 0;
        let shutdown = server.shutdown_with(|| {
            drop(gameplay_events);
            if let Some(finish) = finish
                && registration.is_some()
            {
                finish_status = regions::finish_plugins(finish);
            }
        });
        drop(registration);
        if let Err(error) = shutdown {
            eprintln!("Live server shutdown failed: {error}");
            return None;
        }
        if finish_status != 0 {
            eprintln!("Live plugin disable callback failed with status {finish_status}");
            return None;
        }
        if failed.load(Ordering::Relaxed) {
            eprintln!("Live event callback failed before shutdown completed");
            return None;
        }
        Some(status)
    })
}

pub(super) fn register_server(
    server: &LocalServer,
    registry: Arc<RegistrySnapshot>,
    visit: Visit,
    host_config: crate::api_bridge::services::HostConfig,
    permissions: Option<rustolia::play::PlayerPermissions>,
) -> Option<crate::plugins::Registration> {
    register_live(
        LiveAccess {
            status: server.status_reporter(),
            health: server.health_reporter(),
            console_command: server.console_command_runner(),
            world: server.world_access(),
            worlds: dimensions::mounts(server),
            unload: server.world_unload_access(),
            advancements: server.advancements(),
            tickets: regions::Tickets::new(server),
            teleports: teleports::Completions::default(),
            players: server.player_entities(),
            operators: server.operators(),
            permissions,
            rules: crate::rules::mounts(server),
            registry,
            host_config,
        },
        visit,
    )
}

fn load_gameplay(
    settings: &mut PlaySettings,
    registry: &RegistrySnapshot,
    buckets: bool,
) -> Option<()> {
    if std::env::var_os("RUSTOLIA_PLUGIN_GAMEPLAY").as_deref() == Some(std::ffi::OsStr::new("1")) {
        return rustolia::play::assets::load(settings, registry, true)
            .inspect_err(|err| eprintln!("Live gameplay tables load failed: {err}"))
            .ok();
    }

    // Direct FFM hosts supply individual paths and may have a different working directory.
    let advancements = std::env::var_os("RUSTOLIA_PLUGIN_ADVANCEMENTS")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let sibling = std::env::var_os("RUSTOLIA_PLUGIN_REGISTRY")
                .map(std::path::PathBuf::from)
                .map(|path| path.with_file_name("advancements.json"));
            let bundled = std::path::PathBuf::from(rustolia::advancements::VANILLA_ADVANCEMENTS);
            sibling
                .into_iter()
                .chain([bundled])
                .find(|path| path.is_file())
        });
    settings.advancements = advancements
        .map(|path| rustolia::advancements::Advancements::load(path, registry).map(Arc::new))
        .transpose()
        .inspect_err(|err| eprintln!("Live advancements load failed: {err}"))
        .ok()?;
    settings.map_colors = std::env::var_os("RUSTOLIA_PLUGIN_MAP_COLORS")
        .map(|path| rustolia::maps::colors::Colors::load(path, registry).map(Arc::new))
        .transpose()
        .inspect_err(|err| eprintln!("Live map colors load failed: {err}"))
        .ok()?;
    settings.targeting = if buckets {
        let path = std::env::var_os("RUSTOLIA_PLUGIN_TARGETING")?;
        let targets = rustolia::targeting::Targeting::load(path, registry)
            .inspect_err(|err| eprintln!("Live targeting load failed: {err}"))
            .ok()?;
        Some(Arc::new(targets))
    } else {
        None
    };
    settings.consumables = if let Some(path) = std::env::var_os("RUSTOLIA_PLUGIN_CONSUMPTION") {
        let table = rustolia::consumption::Consumables::load(path, registry)
            .inspect_err(|error| eprintln!("Live consumables load failed: {error}"))
            .ok()?;
        Some(Arc::new(table))
    } else {
        None
    };
    settings.loot = if let Some(path) = std::env::var_os("RUSTOLIA_PLUGIN_LOOT") {
        let table = rustolia::loot::LootTables::load(path)
            .inspect_err(|error| eprintln!("Live loot load failed: {error}"))
            .ok()?;
        Some(Arc::new(table))
    } else {
        None
    };
    settings.brewing = std::env::var_os("RUSTOLIA_PLUGIN_BREWING")
        .map(|path| rustolia::brewing::Brewing::load(path, registry).map(Arc::new))
        .transpose()
        .inspect_err(|err| eprintln!("Live brewing tables load failed: {err}"))
        .ok()?;
    settings.anvils = std::env::var_os("RUSTOLIA_PLUGIN_ANVIL")
        .map(|path| rustolia::anvil::Anvils::load(path, registry).map(Arc::new))
        .transpose()
        .inspect_err(|err| eprintln!("Live anvil rules load failed: {err}"))
        .ok()?;
    settings.recipes = std::env::var_os("RUSTOLIA_PLUGIN_CRAFTING")
        .map(|path| rustolia::crafting::RecipeBook::load(path, registry).map(Arc::new))
        .transpose()
        .inspect_err(|err| eprintln!("Live crafting tables load failed: {err}"))
        .ok()?;
    settings.furnaces = std::env::var_os("RUSTOLIA_PLUGIN_FURNACES")
        .map(|path| rustolia::furnace::Furnaces::load(path, registry).map(Arc::new))
        .transpose()
        .inspect_err(|err| eprintln!("Live furnace tables load failed: {err}"))
        .ok()?;
    Some(())
}

// The plugin fixture stays flat unless the host explicitly selected
// generated terrain. Use the same world resolver and mounts as the console.
fn start_server(
    directory: &std::path::Path,
    registry: Arc<RegistrySnapshot>,
    mut settings: PlaySettings,
) -> std::io::Result<LocalServer> {
    use rustolia::fluids::{Fluids, VANILLA_FLUIDS};
    use rustolia::play::{DedicatedWorld, MAX_PLAYERS};
    use rustolia::properties::ServerProperties;
    use std::io::{Error, ErrorKind};

    let Some(seed) = std::env::var_os("RUSTOLIA_PLUGIN_SEED") else {
        return LocalServer::with_settings(directory, 0, registry, settings);
    };
    let seed = seed
        .to_str()
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidInput,
                "expected a signed 64-bit plugin seed",
            )
        })?;
    let properties = ServerProperties::from_bytes(
        format!("online-mode=false\nserver-ip=127.0.0.1\nserver-port=0\nmax-players={MAX_PLAYERS}\nlevel-seed={seed}\n").as_bytes(),
    )?;
    let root = directory
        .parent()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "missing plugin session"))?;
    let world = DedicatedWorld::resolve(root, &properties)?;
    if world.directory() != directory {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "unexpected generated plugin world path",
        ));
    }
    if settings.fluids.is_none() {
        settings.fluids = Some(Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?));
    }
    LocalServer::with_properties(world, registry, settings)
}

fn read(
    dimension: i32,
    pos: ChunkPos,
    operation: impl FnOnce(&RegistrySnapshot, &ChunkData, Option<&Frame>) -> Option<i32>,
) -> Option<i32> {
    let access = live_access()?;
    let world = access.dimension(dimension)?;
    if !world.scheduler().owns(pos) {
        return Some(-2);
    }
    FRAME.with_borrow(|current| {
        if let Some(frame) = current
            && frame.dimension() == dimension
            && let Some(chunk) = frame.chunk(pos)
        {
            return operation(&access.registry, chunk, Some(frame));
        }
        let chunk = world.owned_chunk(pos)?;
        operation(&access.registry, &chunk, None)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_chunk_at(x: i32, z: i32) -> i32 {
    rustolia_live_world_chunk_at(0, x, z)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_chunk_at(dimension: i32, x: i32, z: i32) -> i32 {
    ffi(|| read(dimension, ChunkPos::new(x, z), |_, _, _| Some(0)))
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_block_get(x: i32, y: i32, z: i32) -> i32 {
    rustolia_live_world_block_get(0, x, y, z)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_block_get(dimension: i32, x: i32, y: i32, z: i32) -> i32 {
    ffi(|| {
        read(
            dimension,
            ChunkPos::new(x >> 4, z >> 4),
            |registry, chunk, preview| {
                if let Some(&(_, state)) = preview
                    .and_then(|frame| frame.preview.iter().find(|(pos, _)| *pos == [x, y, z]))
                {
                    return Some(state);
                }
                i32::try_from(registry.block_id(chunk.block(x, y, z)?)?).ok()
            },
        )
    })
}

/// Dispatch once, returning -2 for unknown commands and -1 for unavailable sessions.
///
/// # Safety
/// The caller lends disjoint buffers of `cmd_len` readable and `out_cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_live_console_command(
    cmd: *const u8,
    cmd_len: i32,
    out: *mut u8,
    out_cap: i32,
) -> i32 {
    ffi(|| {
        if cmd.is_null() || out.is_null() || cmd_len <= 0 || out_cap <= 0 {
            return None;
        }
        let live = live_access()?;
        let scheduler = live.world.scheduler();
        if scheduler.is_stopped() || scheduler.owns_global() {
            return None;
        }
        // SAFETY: the input is borrowed only for the duration of this call.
        let bytes = unsafe { std::slice::from_raw_parts(cmd, cmd_len as usize) };
        let line = std::str::from_utf8(bytes).ok()?;
        if line.trim().is_empty() || line.contains(['\0', '\n', '\r']) {
            return None;
        }
        let Some(lines) = (live.console_command)(line) else {
            return (!scheduler.is_stopped()).then_some(-2);
        };
        let report = lines.join("\n");
        let length = report.floor_char_boundary(report.len().min(out_cap as usize));
        // SAFETY: the copy is bounded by the supplied capacity.
        unsafe { std::ptr::copy_nonoverlapping(report.as_ptr(), out, length) };
        Some(length as i32)
    })
}

/// Copy the live status report as UTF-8 without a trailing NUL.
///
/// # Safety
/// `buffer` must point to `capacity` writable bytes for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_live_status(buffer: *mut u8, capacity: i32) -> i32 {
    ffi(|| {
        let capacity = usize::try_from(capacity).ok()?;
        if buffer.is_null() || capacity == 0 {
            return None;
        }
        let live = live_access()?;
        let report = (live.status)();
        if report.is_empty() {
            return None;
        }
        let length = report.floor_char_boundary(capacity.min(report.len()));
        // SAFETY: the caller lends a writable buffer and length is bounded by capacity.
        let output = unsafe { std::slice::from_raw_parts_mut(buffer, length) };
        output.copy_from_slice(&report.as_bytes()[..length]);
        i32::try_from(length).ok()
    })
}

/// Copy the complete live health JSON as UTF-8 without a trailing NUL.
///
/// Returns the byte count, or -1 if health is unavailable or the document will not fit.
///
/// # Safety
/// `buffer` must point to `capacity` writable bytes for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_live_health_json(buffer: *mut u8, capacity: i32) -> i32 {
    ffi(|| {
        let capacity = usize::try_from(capacity).ok()?;
        if buffer.is_null() || capacity == 0 {
            return None;
        }
        let live = live_access()?;
        let bytes = encode_health_json(&(live.health)()?, capacity)?;
        // SAFETY: the destination is writable and the complete document fits.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len()) };
        i32::try_from(bytes.len()).ok()
    })
}

pub(super) fn encode_health_json(
    health: &rustolia::play::LiveHealthSnapshot,
    capacity: usize,
) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(&health_json(health)?).ok()?;
    (bytes.len() <= capacity).then_some(bytes)
}

fn health_json(health: &rustolia::play::LiveHealthSnapshot) -> Option<serde_json::Value> {
    use rustolia::canvas_runtime::spark::plugin::TpsWindow;
    use rustolia::level::BuiltinDimension;
    use rustolia::scheduler::profiler::SparkSnapshot;
    use rustolia::scheduler::{RegionMetrics, SchedulerPolicy};
    use serde_json::{Map, json};

    let global = &health
        .worlds
        .iter()
        .find(|world| world.dimension == BuiltinDimension::Overworld)?
        .scheduler;
    let scheduler_type = match global.policy {
        SchedulerPolicy::Edf => "EDF",
        SchedulerPolicy::Affinity => "Affinity",
        SchedulerPolicy::WorkStealing => "WorkStealing",
    };
    let window = |report: Option<RegionMetrics>, scheduler: &SparkSnapshot| {
        report.map_or((f64::from(scheduler.target_tps), 0.0, 0.0), |report| {
            (report.tps, report.mspt, report.utilisation)
        })
    };
    let (tps_5s, mspt_5s, util_5s) = window(global.global_report_5s, global);
    let (tps_15s, mspt_15s, util_15s) = window(global.global_report_15s, global);
    let (tps_1m, mspt_1m, util_1m) = window(global.global_report_1m, global);
    let workers: usize = health
        .worlds
        .iter()
        .map(|world| world.scheduler.worker_count)
        .sum();
    let mut player_regions = Map::new();
    let worlds: Vec<_> = health
        .worlds
        .iter()
        .map(|world| {
            let dimension = world.dimension.id();
            let scheduler = &world.scheduler;
            for player in health
                .players
                .iter()
                .filter(|player| player.dimension == world.dimension)
            {
                if scheduler
                    .world
                    .regions
                    .iter()
                    .any(|region| region.id == player.region)
                {
                    player_regions.insert(
                        player.id.to_string(),
                        json!({
                            "world": world.name,
                            "dimension": dimension,
                            "region_id": player.region,
                        }),
                    );
                }
            }
            let regions: Vec<_> = scheduler
                .world
                .regions
                .iter()
                .map(|region| {
                    let (tps_15s, mspt_15s, util_15s) = window(region.metrics_15s, scheduler);
                    let (tps_1m, mspt_1m, util_1m) = window(region.metrics_1m, scheduler);
                    // Canvas's short region history spans 15 seconds.
                    let duration = region.tick_statistics.duration(TpsWindow::TenSeconds);
                    json!({
                        "id": region.id,
                        "center_chunk_x": region.center.center_block_x >> 4,
                        "center_chunk_z": region.center.center_block_z >> 4,
                        "util_15s": util_15s,
                        "mspt_15s": mspt_15s,
                        "tps_15s": tps_15s,
                        "util_1m": util_1m,
                        "mspt_1m": mspt_1m,
                        "tps_1m": tps_1m,
                        "mspt_min": duration.min(),
                        "mspt_p50": duration.median(),
                        "mspt_p95": duration.percentile95th(),
                        "mspt_max": duration.max(),
                        "chunks": region.chunks.len(),
                        "players": region.players,
                        "entities": region.tracked_entities,
                        "sprinting": region.sprinting,
                        "frozen": region.frozen,
                    })
                })
                .collect();
            json!({ "name": world.name, "dimension": dimension, "regions": regions })
        })
        .collect();
    let phases = health.phases;
    Some(json!({
        "scheduler_type": scheduler_type,
        "workers": workers,
        "target_tps": global.target_tps,
        "online_players": health.players.len(),
        "load_rate": phases.load_rate_per_sec,
        "gen_rate": phases.gen_rate_per_sec,
        "global": {
            "tps_5s": tps_5s, "mspt_5s": mspt_5s, "util_5s": util_5s,
            "tps_15s": tps_15s, "mspt_15s": mspt_15s, "util_15s": util_15s,
            "tps_1m": tps_1m, "mspt_1m": mspt_1m, "util_1m": util_1m,
            "sprinting": global.global_sprinting,
            "frozen": global.global_frozen,
            "ticks": global.stats.global_ticks,
        },
        "phases": {
            "ticks": phases.ticks,
            "region_ticks": phases.region_ticks,
            "avg_region_tasks_ms": phases.region_average_ms(phases.region_tasks_ns),
            "avg_total_ms": phases.average_ms(phases.total_tick_ns),
            "max_total_ms": phases.max_tick_ns as f64 / 1e6,
            "avg_tasks_ms": phases.average_ms(phases.tasks_ns),
            "avg_players_ms": phases.region_average_ms(phases.players_ns),
            "avg_chunks_ms": phases.region_average_ms(phases.chunks_ns),
            "avg_entities_ms": phases.region_average_ms(phases.entities_ns),
            "avg_block_entities_ms": phases.region_average_ms(phases.block_entities_ns),
            "avg_autosave_ms": phases.average_ms(phases.autosave_ns),
            "avg_jvm_bridge_ms": phases.average_ms(phases.jvm_bridge_ns),
            "stream_q_fg": health.stream_q_fg,
            "stream_q_bg": health.stream_q_bg,
            "gen_fg": health.gen_fg,
            "gen_bg": health.gen_bg,
        },
        "worlds": worlds,
        "player_regions": player_regions,
    }))
}

/// Copy a single published column into a caller-owned snapshot buffer.
///
/// # Safety
/// `output` must point to `length` writable bytes for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rustolia_live_chunk_snapshot(
    dimension: i32,
    x: i32,
    z: i32,
    flags: i32,
    output: *mut u8,
    length: i32,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let world = live.dimension(dimension)?;
        let dimension = world.dimension();
        let heights = dimension.build_range();
        let cells = heights.len() * 256;
        let biomes = flags & 1 != 0;
        let light = flags & 2 != 0;
        let expected =
            4 * cells + if biomes { cells / 16 } else { 0 } + if light { cells } else { 0 };
        if output.is_null() || usize::try_from(length).ok()? != expected {
            return None;
        }
        let pos = ChunkPos::new(x, z);
        let chunk = FRAME
            .with_borrow(|frame| {
                let frame = frame.as_ref()?;
                if frame.dimension() != i32::from(dimensions::code(dimension)) {
                    return None;
                }
                match &frame.chunks {
                    Snapshots::Single(_, chunk) => (chunk.pos() == pos).then(|| chunk.clone()),
                    Snapshots::Multiple(_, chunks) => chunks.get(&pos).cloned(),
                }
            })
            .or_else(|| world.owned_chunk(pos))
            .or_else(|| {
                use rustolia::scheduler::{GuardError, TickGuard};
                if !matches!(
                    TickGuard::guard_chunk(
                        &world.scheduler(),
                        pos,
                        rustolia::config::GuardSeverity::Throw,
                        "chunk snapshot"
                    ),
                    Err(GuardError::NotTickThread(_))
                ) {
                    return None;
                }
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                let access = world.clone();
                world
                    .load_chunk_async(pos, true, true, move |ready| {
                        let _ = tx.send(ready.then(|| access.owned_chunk(pos)).flatten());
                    })
                    .ok()?;
                rx.recv_timeout(std::time::Duration::from_secs(10)).ok()?
            })?;
        // SAFETY: the Java caller owns this buffer throughout the downcall.
        let out = unsafe { std::slice::from_raw_parts_mut(output, expected) };
        let air = live.registry.block_id(&BlockState::new("minecraft:air"))?;
        let mut index = 0;
        for y in heights.clone() {
            for dz in 0..16 {
                for dx in 0..16 {
                    let x = (x << 4) + dx;
                    let z = (z << 4) + dz;
                    let id = chunk
                        .block(x, y, z)
                        .and_then(|state| live.registry.block_id(state))
                        .unwrap_or(air);
                    out[index * 4..index * 4 + 4].copy_from_slice(&id.to_be_bytes());
                    if light {
                        let sky = chunk.sky_light(x, y, z).unwrap_or(if dimension.skylight() {
                            15
                        } else {
                            0
                        });
                        out[4 * cells + index] =
                            (sky << 4) | chunk.block_light(x, y, z).unwrap_or(0);
                    }
                    index += 1;
                }
            }
        }
        if biomes {
            let mut offset = (4 + usize::from(light)) * cells;
            let fallback = match dimension {
                rustolia::level::BuiltinDimension::Overworld => "minecraft:plains",
                rustolia::level::BuiltinDimension::Nether => "minecraft:nether_wastes",
                rustolia::level::BuiltinDimension::End => "minecraft:the_end",
            };
            for y in heights.step_by(4) {
                for dz in (0..16).step_by(4) {
                    for dx in (0..16).step_by(4) {
                        let biome = chunk
                            .biome((x << 4) + dx, y, (z << 4) + dz)
                            .map(|name| name.to_string_lossy());
                        let id = live.registry.id(
                            "minecraft:worldgen/biome",
                            biome.as_deref().unwrap_or(fallback),
                        )?;
                        out[offset..offset + 4].copy_from_slice(&id.to_be_bytes());
                        offset += 4;
                    }
                }
            }
        }
        Some(1)
    })
}
