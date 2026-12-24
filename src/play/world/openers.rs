//! ContainerOpenersCounter. The region owns the counters, menus own the
//! leases. A disconnected player cannot leave a strong lease in the world.
use super::*;
use crate::chunk::ChestPair;
use crate::protocol::{Packet, pack_position, sound};
use crate::random::{LegacyRandomSource, RandomSource};
use std::sync::{OnceLock, atomic::AtomicI32};

mod shulker;

type Pos = [i32; 3];
const INTERVAL: u8 = 5;

struct Randoms {
    pitch: LegacyRandomSource,
    seed: LegacyRandomSource,
}

/// A weak roster avoids retaining players or their tickets after shutdown.
pub(in crate::play) struct Effects {
    pub(in crate::play) recipients: OnceLock<PlayerEntities>,
    random: Mutex<Randoms>,
    shulkers: Arc<shulker::Shapes>,
    pub(super) pistons: Arc<circuit::PistonShapes>,
}

impl Effects {
    pub(super) fn new() -> io::Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        Ok(Self::seeded(
            i64::from_le_bytes(random[..8].try_into().unwrap()),
            i64::from_le_bytes(random[8..].try_into().unwrap()),
        ))
    }

    fn seeded(pitch: i64, seed: i64) -> Self {
        Self {
            recipients: OnceLock::new(),
            shulkers: Arc::default(),
            pistons: Arc::default(),
            random: Mutex::new(Randoms {
                pitch: LegacyRandomSource::new(pitch),
                seed: LegacyRandomSource::new(seed),
            }),
        }
    }

    pub(in crate::play) fn attach(&self, players: PlayerEntities) -> io::Result<()> {
        self.recipients
            .set(players)
            .map_err(|_| invalid("world already has a player list"))
    }

    fn sound(&self, cue: Cue, open: bool) {
        if let Some(players) = self.recipients.get() {
            let packet = cue.packet(open, &mut self.random.lock().unwrap());
            players.broadcast(cue.origin, 16., packet);
        }
    }

    pub(in crate::play) fn dispose_bottle(
        &self,
        bottle: crate::consumption::ominous::OminousBottle,
        pos: [f64; 3],
    ) {
        if let Some(players) = self.recipients.get() {
            let seed = self.random.lock().unwrap().seed.next_long();
            let (origin, packet) = bottle.disposal(pos, seed);
            players.broadcast(origin, 16., packet);
        }
    }

    pub(super) fn block_event(
        &self,
        registry: &RegistrySnapshot,
        pos: Pos,
        name: &str,
        event: u8,
        dir: usize,
    ) {
        if let Some(players) = self.recipients.get()
            && let Some(block) = registry.id("minecraft:block", name)
        {
            let mut payload = pack_position(pos).to_be_bytes().to_vec();
            payload.extend([event, dir as u8]);
            put_varint(&mut payload, block as usize);
            players.broadcast(
                pos.map(|v| f64::from(v) + 0.5),
                64.,
                Packet { id: 7, payload },
            );
        }
    }

    pub(super) fn bell(&self, registry: &RegistrySnapshot, pos: Pos, face: usize) {
        if let Some(players) = self.recipients.get()
            && let Some(sound) = registry.id("minecraft:sound_event", "minecraft:block.bell.use")
        {
            let origin = pos.map(|n| f64::from(n) + 0.5);
            let seed = self.random.lock().unwrap().seed.next_long();
            let payload = sound::packet(sound, sound::BLOCKS, origin, 2., 1., seed);
            players.broadcast(
                origin,
                32.,
                Packet {
                    id: sound::SOUND,
                    payload,
                },
            );
        }
        self.block_event(registry, pos, "minecraft:bell", 1, face);
    }

    pub(super) fn piston(
        &self,
        registry: &RegistrySnapshot,
        pos: Pos,
        name: &str,
        event: u8,
        dir: usize,
    ) {
        self.block_event(registry, pos, name, event, dir);
        let (cue, scale) = if event == 0 {
            ("minecraft:block.piston.extend", 0.25)
        } else {
            ("minecraft:block.piston.contract", 0.15)
        };
        if let Some(id) = registry.id("minecraft:sound_event", cue) {
            let pitch = self.random.lock().unwrap().pitch.next_float() * scale + 0.6;
            self.block_sound(pos, id, 0.5, pitch, None);
        }
    }

    pub(super) fn tripwire_detach(&self, pos: Pos, id: u32) {
        let pitch = 1.2 / (self.random.lock().unwrap().pitch.next_float() * 0.2 + 0.9);
        self.block_sound(pos, id, 0.4, pitch, None);
    }

    pub(super) fn trapdoor_sound(&self, pos: Pos, id: u32, except: Option<i32>) {
        let pitch = self.random.lock().unwrap().pitch.next_float() * 0.1 + 0.9;
        self.block_sound(pos, id, 1., pitch, except);
    }

    pub(in crate::play) fn block_sound(
        &self,
        pos: Pos,
        id: u32,
        volume: f32,
        pitch: f32,
        except: Option<i32>,
    ) {
        let origin = pos.map(|v| f64::from(v) + 0.5);
        self.sound_at(origin, id, sound::BLOCKS, volume, pitch, except);
    }

    /// BottleItem.use plays at the player's feet. The user already played
    /// the sound locally, unlike a cauldron's block sound.
    pub(in crate::play) fn bottle_fill(&self, origin: [f64; 3], id: u32, player: i32) {
        const NEUTRAL: u8 = 6; // SoundSource.NEUTRAL
        self.sound_at(origin, id, NEUTRAL, 1., 1., Some(player));
    }

    pub(in crate::play) fn player_source_sound(&self, origin: [f64; 3], id: u32, entity: i32) {
        self.entity_sound(origin, id, entity, sound::PLAYERS, 1., None);
    }

    pub(in crate::play) fn horn(&self, origin: [f64; 3], id: u32, entity: i32) {
        const RECORDS: u8 = 2;
        self.entity_sound(origin, id, entity, RECORDS, 16., Some(entity));
    }

    fn entity_sound(
        &self,
        origin: [f64; 3],
        id: u32,
        entity: i32,
        category: u8,
        volume: f32,
        except: Option<i32>,
    ) {
        if let Some(players) = self.recipients.get() {
            let seed = self.random.lock().unwrap().seed.next_long();
            let mut payload = Vec::with_capacity(28);
            crate::protocol::put_varint(&mut payload, id as usize + 1);
            payload.push(category);
            crate::protocol::put_varint(&mut payload, entity as usize);
            payload.extend(volume.to_be_bytes());
            payload.extend(1f32.to_be_bytes());
            payload.extend(seed.to_be_bytes());
            players.broadcast_except(
                origin,
                16. * f64::from(volume),
                Packet { id: 118, payload },
                except,
            );
        }
    }

    // The teleport confirmation has not published the new player pose
    // yet. Address the moving listener separately, with the same seed.
    pub(in crate::play) fn teleport_sound(
        &self,
        origin: [f64; 3],
        id: u32,
        player: i32,
    ) -> Vec<u8> {
        let seed = self.random.lock().unwrap().seed.next_long();
        let payload = sound::packet(id, sound::PLAYERS, origin, 1., 1., seed);
        if let Some(players) = self.recipients.get() {
            players.broadcast_except(
                origin,
                16.,
                Packet {
                    id: sound::SOUND,
                    payload: payload.clone(),
                },
                Some(player),
            );
        }
        payload
    }

    pub(in crate::play) fn sound_at(
        &self,
        origin: [f64; 3],
        id: u32,
        category: u8,
        volume: f32,
        pitch: f32,
        except: Option<i32>,
    ) {
        if let Some(players) = self.recipients.get() {
            let seed = self.random.lock().unwrap().seed.next_long();
            let packet = Packet {
                id: sound::SOUND,
                payload: sound::packet(id, category, origin, volume, pitch, seed),
            };
            players.broadcast_except(origin, f64::from(volume.max(1.)) * 16., packet, except);
        }
    }

    pub(in crate::play) fn level_event(&self, pos: Pos, kind: i32) {
        self.level_event_data(pos, kind, 0);
    }

    pub(super) fn level_event_data(&self, pos: Pos, kind: i32, data: u32) {
        self.level_event_except(pos, kind, data, None);
    }

    pub(in crate::play) fn level_event_except(
        &self,
        pos: Pos,
        kind: i32,
        data: u32,
        except: Option<i32>,
    ) {
        if let Some(players) = self.recipients.get() {
            let mut payload = kind.to_be_bytes().to_vec();
            payload.extend(pack_position(pos).to_be_bytes());
            payload.extend(data.to_be_bytes());
            payload.push(0);
            players.broadcast_except(pos.map(f64::from), 64., Packet { id: 47, payload }, except);
        }
    }

    fn lid(&self, target: Lid, count: u8) {
        if let Some(players) = self.recipients.get() {
            players.broadcast(target.pos.map(f64::from), 64., target.packet(count));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Cue {
    origin: [f64; 3],
    open: u32,
    close: u32,
}

impl Cue {
    fn new(registry: &RegistrySnapshot, origin: [f64; 3], name: &str) -> io::Result<Self> {
        let id = |action| {
            registry
                .id(
                    "minecraft:sound_event",
                    &format!("minecraft:block.{name}.{action}"),
                )
                .ok_or_else(|| invalid("missing container sound"))
        };
        Ok(Self {
            origin,
            open: id("open")?,
            close: id("close")?,
        })
    }

    pub(super) fn barrel(
        registry: &RegistrySnapshot,
        pos: Pos,
        state: &BlockState,
    ) -> io::Result<Self> {
        let direction = match state
            .property("facing")
            .map(|s| s.to_string_lossy())
            .as_deref()
        {
            Some("down") => [0, -1, 0],
            Some("up") => [0, 1, 0],
            Some("north") | None => [0, 0, -1],
            Some("south") => [0, 0, 1],
            Some("west") => [-1, 0, 0],
            Some("east") => [1, 0, 0],
            _ => return Err(invalid("invalid barrel facing")),
        };
        Self::new(
            registry,
            std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(direction[i]) / 2.),
            "barrel",
        )
    }

    fn packet(&self, open: bool, random: &mut Randoms) -> Packet {
        let pitch = random.pitch.next_float() * 0.1 + 0.9;
        Packet {
            id: sound::SOUND,
            payload: sound::packet(
                if open { self.open } else { self.close },
                sound::BLOCKS,
                self.origin,
                0.5,
                pitch,
                random.seed.next_long(),
            ),
        }
    }

    pub(super) fn play(self, effects: &Effects, open: bool) {
        effects.sound(self, open);
    }
}

#[derive(Clone, Copy)]
struct Lid {
    pos: Pos,
    trapped: bool,
    block: u32,
    cue: Option<Cue>,
}

impl Lid {
    fn new(registry: &RegistrySnapshot, pos: Pos, state: &BlockState) -> io::Result<Self> {
        let name = state.name().to_string_lossy();
        let block = registry
            .id("minecraft:block", &name)
            .ok_or_else(|| invalid("unknown lid block"))?;
        let center = pos.map(|c| f64::from(c) + 0.5);
        let cue = match name.as_ref() {
            "minecraft:ender_chest" => Some(Cue::new(registry, center, "ender_chest")?),
            id if crate::player_data::Item::shulker_box_id(id) => {
                Some(Cue::new(registry, center, "shulker_box")?)
            }
            id => {
                let hinge = ChestPair::hinge(id).ok_or_else(|| invalid("unexpected lid block"))?;
                match ChestPair::from_half(pos, state) {
                    None => Some(Cue::new(registry, center, hinge)?),
                    Some(pair) if pair.positions()[0] == pos => {
                        let other = pair.positions()[1];
                        let origin =
                            std::array::from_fn(|i| center[i] + 0.5 * f64::from(other[i] - pos[i]));
                        Some(Cue::new(registry, origin, hinge)?)
                    }
                    Some(_) => None, // the right half plays the sound for both
                }
            }
        };
        Ok(Self {
            pos,
            block,
            cue,
            trapped: name == "minecraft:trapped_chest",
        })
    }

    fn packet(self, count: u8) -> Packet {
        let mut payload = pack_position(self.pos).to_be_bytes().to_vec();
        payload.extend([1, count]); // EVENT_SET_OPEN_COUNT
        put_varint(&mut payload, self.block as usize);
        Packet { id: 7, payload }
    }
}

pub(super) struct Counter {
    target: Lid,
    circuit_events: bool,
    animation: Option<shulker::Animation>,
    handles: Weak<AtomicBool>,
    // Shulker and Ender Chest close events retain the last viewer.
    closer: Option<Arc<AtomicI32>>,
    // Paper defers decrements. A player can reopen before the next tick,
    // so this is not bounded by the instantaneous player count.
    count: usize,
    remaining: u8,
}

fn current(count: usize) -> u8 {
    count.min(15) as u8
}

pub(super) fn power(chunks: &Chunks, pos: Pos) -> u8 {
    chunks
        .get(&ChunkPos::new(pos[0] >> 4, pos[2] >> 4))
        .and_then(|chunk| chunk.lids.get(&pos))
        .filter(|counter| counter.target.trapped)
        .map_or(0, |counter| current(counter.count))
}

/// CopperGolemAi starts the same ContainerOpenersCounter as a viewer.
/// The outer Arc is one lease even while multiple mob snapshots exist.
pub(super) fn open_for_golem(
    chunks: &mut Chunks,
    registry: &RegistrySnapshot,
    positions: &[Pos],
) -> io::Result<Arc<[Arc<AtomicBool>]>> {
    let key = |[x, _, z]: Pos| ChunkPos::new(x >> 4, z >> 4);
    let mut targets = Vec::new();
    for pos @ [x, y, z] in positions.iter().copied() {
        let data = chunks[&key(pos)].chunk.read().unwrap();
        let state = data
            .block(x, y, z)
            .ok_or_else(|| invalid("missing golem chest"))?;
        targets.push(Lid::new(registry, pos, state)?);
    }
    let mut tokens = Vec::new();
    for target in targets {
        let loaded = chunks.get_mut(&key(target.pos)).unwrap();
        let counter = loaded
            .lids
            .entry(target.pos)
            .or_insert_with(|| Counter::new(target));
        counter.circuit_events = true;
        let old = current(counter.count);
        tokens.push(counter.enter(&loaded.effects));
        if target.trapped {
            loaded
                .circuit
                .lids
                .push(LidChange::Trapped(target.pos, old, current(counter.count)));
        }
        if old == 0 {
            loaded.circuit.lids.push(LidChange::Open(target.pos, None));
        }
    }
    Ok(tokens.into())
}

pub(super) fn has_viewers(chunks: &Chunks, pos: Pos) -> bool {
    chunks
        .get(&ChunkPos::new(pos[0] >> 4, pos[2] >> 4))
        .and_then(|c| c.lids.get(&pos))
        .is_some_and(|counter| counter.handles.strong_count() != 0)
}

impl Counter {
    fn new(target: Lid) -> Self {
        Self {
            target,
            circuit_events: false,
            handles: Weak::new(),
            closer: None,
            animation: None,
            count: 0,
            remaining: INTERVAL,
        }
    }

    fn enter(&mut self, effects: &Effects) -> Arc<AtomicBool> {
        let handle = self.handles.upgrade().unwrap_or_else(|| {
            let first = Arc::new(AtomicBool::new(false));
            self.handles = Arc::downgrade(&first);
            first
        });
        if self.count == 0
            && let Some(cue) = self.target.cue
        {
            effects.sound(cue, true);
        }
        self.count += 1;
        if let Some(animation) = &self.animation {
            animation.viewers(self.target, self.count);
        }
        effects.lid(self.target, self.count as u8);
        handle
    }

    fn tick(&mut self, effects: &Effects) -> bool {
        let current = self.handles.strong_count();
        if let Some(animation) = &mut self.animation {
            // ShulkerBoxBlockEntity uses direct count transitions, not
            // ContainerOpenersCounter's repeating chest block event.
            if current != self.count {
                self.count = current;
                if current == 0
                    && let Some(cue) = self.target.cue
                {
                    effects.sound(cue, false);
                }
                animation.viewers(self.target, current);
                effects.lid(self.target, current as u8);
            }
            return animation.tick(self.target, current);
        }
        self.remaining -= 1;
        // A released lease schedules a check for the next owner tick.
        // Otherwise even an unchanged count is re-sent every five ticks.
        if current == self.count && self.remaining > 0 {
            return true;
        }
        self.remaining = INTERVAL;
        self.count = current;
        if current == 0
            && let Some(cue) = self.target.cue
        {
            effects.sound(cue, false);
        }
        effects.lid(self.target, self.count as u8);
        current > 0
    }
}

// One handle per block entity. The counter of a surviving half still
// observes the last viewer leave when the other half is broken.
pub(in crate::play) struct LidViewer {
    first: Arc<AtomicBool>,
    second: Option<Arc<AtomicBool>>,
    closer: Option<(Arc<AtomicI32>, i32)>,
}

impl Drop for LidViewer {
    fn drop(&mut self) {
        if let Some((last, id)) = &self.closer {
            last.store(*id, Ordering::Release);
        }
    }
}

impl LidViewer {
    pub(in crate::play) fn removed(&self) -> bool {
        self.first.load(Ordering::Acquire)
            || self
                .second
                .as_ref()
                .is_some_and(|v| v.load(Ordering::Acquire))
    }
}

impl Loaded {
    pub(super) fn forget_lid(&mut self, pos: Pos) {
        if let Some(counter) = self.lids.remove(&pos)
            && let Some(alive) = counter.handles.upgrade()
        {
            alive.store(true, Ordering::Release);
        }
    }

    /// A surviving block entity changes role when joining or splitting
    /// a double chest. Clear its old client count and retire both the
    /// leases and the sound position before another viewer can enter.
    pub(super) fn reshape_lid(&mut self, pos: Pos) {
        if let Some(counter) = self.lids.get(&pos) {
            self.effects.lid(counter.target, 0);
            if counter.target.trapped && counter.count > 0 && counter.circuit_events {
                self.circuit
                    .lids
                    .push(LidChange::Trapped(pos, current(counter.count), 0));
            }
        }
        self.forget_lid(pos);
    }

    pub(super) fn recheck_lids(&mut self, key: ChunkPos, live: &TickWorld) {
        if self.lids.is_empty() {
            return;
        }
        let mut notify = Vec::new();
        self.lids.retain(|&pos, counter| {
            let previous = counter.count;
            let keep = counter.tick(&self.effects);
            if counter.target.trapped && previous != counter.count && counter.circuit_events {
                self.circuit.lids.push(LidChange::Trapped(
                    pos,
                    current(previous),
                    current(counter.count),
                ));
            }
            if previous > 0 && counter.count == 0 && counter.circuit_events {
                let player = counter
                    .closer
                    .as_ref()
                    .map(|last| last.load(Ordering::Acquire))
                    .filter(|id| *id >= 0);
                self.circuit.lids.push(LidChange::Close(pos, player));
            }
            if let Some(animation) = &counter.animation {
                if animation.notify {
                    notify.push(pos);
                }
                if let Some((strip, delta)) = animation.push
                    && let Some(players) = self.effects.recipients.get()
                {
                    players.shulker_push(live, key, strip, delta);
                }
            }
            keep
        });
        for pos in notify {
            self.container_shape_changed(pos);
        }
    }
}

pub(super) enum LidChange {
    Trapped(Pos, u8, u8),
    Open(Pos, Option<i32>),
    Close(Pos, Option<i32>),
}

/// Non-player users open the same inventory without an entity source.
pub(in crate::play) struct Opening<'a> {
    pub(super) view: &'a View,
    pub(super) player: Option<i32>,
}

impl<'a> From<&'a View> for Opening<'a> {
    fn from(view: &'a View) -> Self {
        Self { view, player: None }
    }
}

impl<'a> From<(&'a View, i32)> for Opening<'a> {
    fn from((view, player): (&'a View, i32)) -> Self {
        Self {
            view,
            player: Some(player),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::play) enum OpenLid {
    Single(Pos),
    Variant(Pos, &'static str),
    Double(ChestPair),
    Ender(Pos),
    Shulker(Pos),
}

impl World {
    /// A closed shulker lid sweeps half a block along its facing.
    /// Once the opening animation starts it accepts additional viewers.
    pub(in crate::play) fn shulker_access(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
    ) -> io::Result<bool> {
        let Some(registry) = self.registry.clone() else {
            return Ok(false);
        };
        let key = |[x, _, z]: Pos| ChunkPos::new(x >> 4, z >> 4);
        if !visible(view.center, key(pos)) {
            return Ok(false);
        }
        let owner = self.live.clone();
        let range = self.dimension().build_range();
        self.call(view.center, move |chunks| {
            let Some(loaded) = chunks.get(&key(pos)) else {
                return false;
            };
            if loaded.lids.contains_key(&pos) {
                return true;
            }
            let direction = {
                let data = loaded.chunk.read().unwrap();
                let Some(state) = data.block(x, y, z) else {
                    return false;
                };
                if !crate::player_data::Item::shulker_box_id(&state.name().to_string_lossy()) {
                    return false;
                }
                shulker::facing(state)
            };
            if loaded.effects.shulkers.blocks(pos, direction) {
                return false;
            }
            let adjacent @ [a, b, c] = crate::redstone::offset(pos, direction);
            if !range.contains(&b) {
                return true;
            }
            let Some(other) = chunks
                .get(&key(adjacent))
                .filter(|_| owner.owns(key(adjacent)))
            else {
                return false;
            };
            let data = other.chunk.read().unwrap();
            let Some(meta) = data.block(a, b, c).and_then(|s| registry.chunk_metadata(s)) else {
                return false;
            };
            !meta.collision.iter().any(|shape| {
                (0..3).all(|i| {
                    let (min, max) = match adjacent[i] - pos[i] {
                        1 => (0., 0.5),
                        -1 => (0.5, 1.),
                        _ => (0., 1.),
                    };
                    shape.max[i] > min + 1e-6 && shape.min[i] < max - 1e-6
                })
            })
        })
    }

    pub(in crate::play) fn open_lid<'a>(
        &self,
        source_view: impl Into<Opening<'a>>,
        source: OpenLid,
    ) -> io::Result<Option<LidViewer>> {
        self.open_lid_with_reaction(source_view.into(), source, true)
    }

    pub(in crate::play) fn open_ender_lid(
        &self,
        view: &View,
        pos: Pos,
        player: i32,
        anger_piglins: bool,
    ) -> io::Result<Option<LidViewer>> {
        self.open_lid_with_reaction((view, player).into(), OpenLid::Ender(pos), anger_piglins)
    }

    fn open_lid_with_reaction(
        &self,
        Opening { view, player }: Opening<'_>,
        source: OpenLid,
        anger_piglins: bool,
    ) -> io::Result<Option<LidViewer>> {
        let (first, second) = match source {
            OpenLid::Single(pos)
            | OpenLid::Variant(pos, _)
            | OpenLid::Shulker(pos)
            | OpenLid::Ender(pos) => (pos, None),
            OpenLid::Double(pair) => {
                let [a, b] = pair.positions();
                (a, Some(b))
            }
        };
        let key = |[x, _, z]: Pos| ChunkPos::new(x >> 4, z >> 4);
        if !visible(view.center, key(first))
            || second.is_some_and(|p| !visible(view.center, key(p)))
        {
            return Ok(None);
        }
        let Some(registry) = self.registry.clone() else {
            return Ok(None);
        };
        let circuits = self.circuit.clone();
        let ground = self.ground.clone();
        let mobs = self.mobs.clone();
        self.call(view.center, move |chunks| {
            // Check both halves against the same owner snapshot before the
            // first increment. A stale request must not open just one half.
            let check = |pos: Pos| {
                let loaded = chunks.get(&key(pos))?;
                if !loaded.editable {
                    return None;
                }
                let data = loaded.chunk.read().unwrap();
                let [x, y, z] = pos;
                let state = data.block(x, y, z)?;
                match source {
                    OpenLid::Ender(_) => {
                        if loaded.copied && !data.accepts_copied_ender(pos, &registry) {
                            return None;
                        }
                        data.ender_chest(x, y, z).ok()?;
                    }
                    OpenLid::Single(_)
                    | OpenLid::Variant(_, _)
                    | OpenLid::Double(_)
                    | OpenLid::Shulker(_) => {
                        let grid = match source {
                            OpenLid::Double(pair) if ChestPair::from_half(pos, state)? == pair => {
                                pair.grid(true)
                            }
                            OpenLid::Single(_) if *state.name() == "minecraft:chest" => {
                                StorageGrid::SINGLE_CHEST
                            }
                            OpenLid::Variant(_, id) if *state.name() == id => {
                                StorageGrid::for_block(state, 0).filter(|grid| !grid.is_half())?
                            }
                            OpenLid::Shulker(_) => StorageGrid::SHULKER_BOX,
                            _ => return None,
                        };
                        if loaded.copied && !grid.accepts_copy(&data, pos, &registry) {
                            return None;
                        }
                        grid.read(&data, pos, &registry).ok()?;
                    }
                }
                Some(Lid::new(&registry, pos, state))
            };
            let Some(first) = check(first) else {
                return Ok(None);
            };
            let second = if let Some(pos) = second {
                let Some(other) = check(pos) else {
                    return Ok(None);
                };
                Some(other?)
            } else {
                None
            };
            let mut closer = None;
            let mut flush = false;
            let circuit = circuits.get().zip(ground.get());
            let mut open = |target: Lid| {
                let loaded = chunks.get_mut(&key(target.pos)).unwrap();
                let counter = loaded.lids.entry(target.pos).or_insert_with(|| {
                    let mut counter = Counter::new(target);
                    if matches!(source, OpenLid::Shulker(_)) {
                        let [x, y, z] = target.pos;
                        let data = loaded.chunk.read().unwrap();
                        let state = data.block(x, y, z).expect("validated lid");
                        counter.animation =
                            Some(shulker::Animation::new(target.pos, state, &loaded.effects));
                    }
                    if matches!(source, OpenLid::Shulker(_) | OpenLid::Ender(_)) {
                        counter.closer = Some(Arc::new(AtomicI32::new(-1)));
                    }
                    counter
                });
                counter.circuit_events = circuit.is_some();
                let old = current(counter.count);
                let token = counter.enter(&loaded.effects);
                if let Some(id) = &counter.closer {
                    closer = Some((id.clone(), player.unwrap_or(-1)));
                }
                if target.trapped && counter.circuit_events {
                    loaded.circuit.lids.push(LidChange::Trapped(
                        target.pos,
                        old,
                        current(counter.count),
                    ));
                    flush = true;
                }
                if old == 0 && counter.circuit_events {
                    loaded
                        .circuit
                        .lids
                        .push(LidChange::Open(target.pos, player));
                    flush = true;
                }
                token
            };
            let first = first?;
            let viewer = LidViewer {
                first: open(first),
                second: second.map(open),
                closer,
            };
            if flush && let Some((power, ground)) = circuit {
                power.flush_container_changes(chunks, ground)?;
            }
            // ChestBlock, ShulkerBoxBlock and EnderChestBlock notify
            // piglins for each successful open, even with the lid already up.
            if anger_piglins && let (Some(sim), Some(actor)) = (mobs.get(), player) {
                sim.anger_piglins(chunks, actor, true);
            }
            Ok(Some(viewer))
        })?
    }
}

#[cfg(test)]
mod tests;

impl World {
    /// Read a published block even outside the player's view, without taking a ticket.
    pub(in crate::play) fn loaded_block(&self, [x, y, z]: Pos) -> Option<BlockState> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let column = self.index.lock().unwrap().get(&key)?.upgrade()?;
        if self
            .live
            .chunk_state(key)
            .is_none_or(|state| state.unloading || state.status == FullChunkStatus::Inaccessible)
        {
            return None;
        }
        column.read().unwrap().block(x, y, z).cloned()
    }

    /// Stage both sides before saving or publishing either block change.
    pub(in crate::play) fn move_dragon_egg(
        &self,
        view: &View,
        from: Pos,
        to: Pos,
        egg: &BlockState,
    ) -> io::Result<bool> {
        use crate::chunk_wire::ChunkIds;

        let key = |[x, _, z]: Pos| ChunkPos::new(x >> 4, z >> 4);
        let cells = [key(from), key(to)];
        let range = self.dimension().build_range();
        let Some(registry) = self.registry.clone() else {
            return Ok(false);
        };
        let border = self.border_at(self.time.as_ref().map_or(0, |time| time.game_time()));
        let half = border.size * 0.5;
        let owner = self.live.owner(view.center);
        if crate::blocks_extra::mechanics::DragonEggBlock::pack_difference(from, to).is_none()
            || from == to
            || *egg.name() != "minecraft:dragon_egg"
            || !range.contains(&from[1])
            || !range.contains(&to[1])
            || !(border.center_x - half..border.center_x + half).contains(&f64::from(to[0]))
            || !(border.center_z - half..border.center_z + half).contains(&f64::from(to[2]))
            || owner.is_none()
            || cells
                .iter()
                .any(|&cell| self.live.owner(cell) != owner || view.chunk(cell).is_none())
        {
            return Ok(false);
        }
        let mut stripes = cells.map(stripe);
        stripes.sort_unstable();
        let _first = self.files[stripes[0]].lock().unwrap();
        let _second = (stripes[0] != stripes[1]).then(|| self.files[stripes[1]].lock().unwrap());
        let (owner, egg) = (self.live.clone(), egg.clone());
        let changes = self.call(view.center, move |chunks| -> io::Result<_> {
            if !owner.owns_full_columns(cells.into_iter()) {
                return Ok(None);
            }
            let mut columns = Vec::with_capacity(2);
            let mut changes = Vec::with_capacity(2);
            let air = BlockState::new("minecraft:air");
            for (cell, pos @ [x, y, z], replacement) in
                [(cells[0], from, air), (cells[1], to, egg.clone())]
            {
                if columns.last().is_none_or(|(key, _)| *key != cell) {
                    let Some(loaded) = chunks.get(&cell) else {
                        return Ok(None);
                    };
                    if !loaded.editable || loaded.writing.strong_count() != 0 {
                        return Ok(None);
                    }
                    columns.push((cell, loaded.chunk.read().unwrap().as_ref().clone()));
                }
                let data = &mut columns.last_mut().unwrap().1;
                let Some(old) = data.block(x, y, z) else {
                    return Ok(None);
                };
                if (pos == from && old != &egg)
                    || (pos == to
                        && (!registry.is_air(old)
                            || data
                                .block(x, y - 1, z)
                                .is_none_or(|below| registry.is_air(below))))
                {
                    return Ok(None);
                }
                if data
                    .block_entities()
                    .map_err(io::Error::other)?
                    .iter()
                    .any(|entry| {
                        let crate::nbt::Tag::Compound(fields) = entry else {
                            return true;
                        };
                        [("x", x), ("y", y), ("z", z)]
                            .into_iter()
                            .all(|(axis, coord)| {
                                fields.get(axis) == Some(&crate::nbt::Tag::Int(coord))
                            })
                    })
                {
                    return Ok(None);
                }
                let old = data
                    .set_block(x, y, z, replacement.clone())
                    .map_err(io::Error::other)?;
                changes.push((cell, pos, old, replacement, data.block_revision()));
            }
            let tokens = columns
                .iter()
                .map(|(cell, _)| chunks.get_mut(cell).unwrap().begin_write())
                .collect::<Vec<_>>();
            Ok(Some((columns, changes, tokens)))
        })??;
        let Some((columns, changes, _tokens)) = changes else {
            return Ok(false);
        };
        let records = columns.iter().map(|(_, data)| data).collect::<Vec<_>>();
        let receipt = self.save.stage_edit(&records)?;
        let (circuit, ground, liquid) = (
            self.circuit.clone(),
            self.ground.clone(),
            self.liquid.clone(),
        );
        receipt.commit(
            self,
            view.center,
            move |chunks, installed| -> io::Result<()> {
                for (cell, data) in columns {
                    chunks.get_mut(&cell).unwrap().replace(Arc::new(data));
                }
                let mut publication = watchers::Publication::bulk(changes.len(), false);
                for (cell, pos, old, state, revision) in &changes {
                    publication.push(
                        chunks.get_mut(cell).unwrap(),
                        *pos,
                        old,
                        state,
                        false,
                        *revision,
                    );
                }
                publication.finish();
                installed.done();
                if let Some(ground) = ground.get() {
                    for (_, pos, old, _, _) in changes {
                        if let Some(flow) = liquid.get() {
                            flow.notify(chunks, ground, pos)?;
                        }
                        if let Some(power) = circuit.get() {
                            power.notify(chunks, ground, pos, ground.registry.block_id(&old))?;
                        }
                    }
                }
                Ok(())
            },
        )??;
        Ok(true)
    }
}

#[test]
fn ender_chest_open_and_close_emit_vibrations_and_open_angers_piglins() -> io::Result<()> {
    use crate::mobs::Kind;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::open(root.path(), TickRate::new(80.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let center = ChunkPos::new(2, 2);
    let (view, _) = world.watch(center)?;
    let chest = [40, 64, 40];
    let sensor = [43, 64, 40];
    assert!(
        world.set_block(
            &view,
            chest,
            BlockState::new("minecraft:ender_chest")
                .with_property("facing", "north")
                .with_property("waterlogged", "false")
        )?
    );
    let slot = roster
        .reserve(
            &world,
            &Profile {
                id: [9; 16],
                name: "Viewer".into(),
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.move_to(center)?;
    let pose = roster::Pose {
        pos: [39.5, 64., 40.5],
        ..Default::default()
    };
    let mut equipment = roster::Equipment::default();
    equipment[5] = Some(crate::player_data::Item::new("golden_helmet", 1)?);
    slot.stage(pose, equipment, GameMode::Survival, Default::default());
    slot.set_mob_active(true);
    let piglin = world.summon(&view, Kind::Piglin.id(), [38.5, 64., 40.5])?;
    let angry_at = || {
        world
            .mob_snapshot(center)
            .iter()
            .flat_map(|mobs| mobs.iter())
            .find(|mob| mob.id == piglin)
            .unwrap()
            .nether
            .as_ref()
            .unwrap()
            .angry_at
    };
    let quiet = world.open_ender_lid(&view, chest, slot.id, false)?.unwrap();
    assert_eq!(angry_at(), None);
    drop(quiet);
    world.call(center, |_| ())?;
    assert!(
        world.set_block(
            &view,
            sensor,
            BlockState::new("minecraft:sculk_sensor")
                .with_property("sculk_sensor_phase", "inactive")
                .with_property("power", "0")
                .with_property("waterlogged", "false")
        )?
    );
    let viewer = world.open_ender_lid(&view, chest, slot.id, true)?.unwrap();
    assert_eq!(angry_at(), Some(slot.profile_id));
    let wait = |phase: &str| -> io::Result<()> {
        for _ in 0..80 {
            world.call(center, |_| ())?;
            if view
                .block(sensor)
                .and_then(|state| {
                    state
                        .property("sculk_sensor_phase")
                        .map(|value| value.to_string_lossy())
                })
                .as_deref()
                == Some(phase)
            {
                return Ok(());
            }
        }
        Err(io::Error::other(format!(
            "sensor did not enter phase {phase}"
        )))
    };
    let frequency = || {
        view.chunk(center)
            .unwrap()
            .sensor_frequency(sensor, "minecraft:sculk_sensor")
    };
    wait("active")?;
    assert_eq!(frequency()?, 10);
    wait("inactive")?;
    drop(viewer);
    wait("active")?;
    assert_eq!(frequency()?, 9);
    executor.shutdown().unwrap();
    Ok(())
}
