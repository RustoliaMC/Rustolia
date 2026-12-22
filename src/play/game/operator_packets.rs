//! Live dispatch for the operator editor and common play packets.
use super::command::canvas::help;
use super::{GameMode, Player, Session, invalid, world::OperatorUpdate};
use crate::chunk::operator::Edit;
use crate::nbt::Tag;
use crate::paper_server_runtime::connection::Phase;
use crate::protocol::custom::ClickHandler;
use crate::protocol_game::{
    ClientboundGamePacket, ServerboundConfigurationAcknowledgedPacket,
    ServerboundDebugSubscriptionRequestPacket, ServerboundJigsawGeneratePacket,
    ServerboundPongPacket, ServerboundSetCommandBlockPacket, ServerboundSetCommandMinecartPacket,
    ServerboundSetJigsawBlockPacket, ServerboundSetStructureBlockPacket,
    ServerboundSetTestBlockPacket, ServerboundTestInstanceBlockActionPacket, WireCodec,
};
use crate::region::ChunkPos;
use crate::util_runtime::debug::{
    DebugGameEventInfo, DebugPacket, DebugPoiInfo, DebugRegion, DebugSubscription as Sub,
    DebugTarget, DebugValue, DebugViewer, LevelDebugSynchronizers, ServerDebugSubscribers,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, Ordering},
    mpsc,
};

enum Feedback {
    Translated(&'static str, Option<String>),
}

enum Action {
    Debug(ServerboundDebugSubscriptionRequestPacket),
    Edit(Edit),
    DisabledEditor(&'static str),
    Generate(ServerboundJigsawGeneratePacket),
    Pong,
    ConfigurationAcknowledged,
}

impl Action {
    fn decode(id: u32, body: &[u8]) -> io::Result<Option<Self>> {
        let action = match id {
            16 => {
                ServerboundConfigurationAcknowledgedPacket::decode(body)?;
                Self::ConfigurationAcknowledged
            }
            23 => Self::Debug(ServerboundDebugSubscriptionRequestPacket::decode(body)?),
            27 => Self::Generate(ServerboundJigsawGeneratePacket::decode(body)?),
            45 => {
                ServerboundPongPacket::decode(body)?;
                Self::Pong
            }
            55 => {
                ServerboundSetCommandBlockPacket::decode(body)?;
                Self::DisabledEditor("Command blocks are not enabled with region threading")
            }
            56 => {
                ServerboundSetCommandMinecartPacket::decode(body)?;
                Self::DisabledEditor(
                    "Command block minecarts are not enabled with region threading",
                )
            }
            59 => Self::Edit(Edit::Jigsaw(ServerboundSetJigsawBlockPacket::decode(body)?)),
            60 => Self::Edit(Edit::Structure(ServerboundSetStructureBlockPacket::decode(
                body,
            )?)),
            61 => Self::Edit(Edit::Test(ServerboundSetTestBlockPacket::decode(body)?)),
            65 => Self::Edit(Edit::TestInstance(Box::new(
                ServerboundTestInstanceBlockActionPacket::decode(body)?,
            ))),
            _ => return Ok(None),
        };
        Ok(Some(action))
    }
}

pub(in crate::play) fn acknowledge_configuration(
    connection: &mut crate::paper_server_runtime::connection::Connection,
    packet: &crate::protocol::Packet,
) -> io::Result<()> {
    if !matches!(
        Action::decode(packet.id, &packet.payload)?,
        Some(Action::ConfigurationAcknowledged)
    ) {
        return Err(invalid("expected configuration acknowledgement"));
    }
    connection
        .acknowledge_configuration()
        .map_err(|_| unexpected_ack())
}

fn unexpected_ack() -> io::Error {
    invalid("Client acknowledged reconfiguration when not reconfiguring")
}

fn can_edit(mode: GameMode, operator_level: Option<u8>) -> bool {
    mode == GameMode::Creative && operator_level.is_some_and(|level| level >= 2)
}

type PlayCallback = fn(&mut Session<'_>) -> io::Result<()>;
const PLAY_CLICKS: &[(&str, PlayCallback)] = &[(help::BACK, help::click)];

fn play_click(handler: &ClickHandler, body: &[u8]) -> io::Result<Option<PlayCallback>> {
    let click = handler.dispatch(Phase::Play, body)?;
    Ok(PLAY_CLICKS.iter().find_map(|&(name, callback)| {
        (click.key.as_str() == name && click.payload.is_none()).then_some(callback)
    }))
}

impl Player {
    pub(super) fn operator_packet(
        &mut self,
        session: &mut Session<'_>,
        id: u32,
        body: &[u8],
    ) -> io::Result<()> {
        if id == 68 {
            if let Some(callback) = play_click(&session.clicks, body)? {
                callback(session)?;
            }
            return Ok(());
        }
        let Some(action) = Action::decode(id, body)? else {
            return Ok(());
        };
        let feedback = match action {
            Action::ConfigurationAcknowledged => return Err(unexpected_ack()),
            Action::Pong => None,
            Action::Debug(packet) => {
                const REGISTRY: &str = "minecraft:debug_subscription";
                if session.registry.entries(REGISTRY).is_some()
                    && packet.subscriptions.iter().any(|subscription| {
                        session.registry.name(REGISTRY, subscription.id()).is_none()
                    })
                {
                    return Err(invalid("unknown debug subscription"));
                }
                // Keep the request across permission changes. Only sync_debug
                // may register a viewer with the destination's producers.
                if self.debug_subscriptions != packet.subscriptions {
                    self.debug_tracking = None;
                    self.debug_subscriptions = packet.subscriptions;
                }
                None
            }
            Action::DisabledEditor(message) => return session.message(message),
            Action::Edit(_) | Action::Generate(_) => {
                if self.waiting
                    || !self.client_load.ready()
                    || self.watching_credits()
                    || self.dead()
                    || self.life.sleeping.is_some()
                    || !can_edit(self.abilities.mode, session.slot.operator_level())
                {
                    return Ok(());
                }
                let update = match action {
                    Action::Edit(edit) => session.world.edit_operator_block(&session.view, edit)?,
                    Action::Generate(packet) => {
                        session.world.generate_jigsaw(&session.view, packet)?;
                        OperatorUpdate::None
                    }
                    _ => unreachable!(),
                };
                match update {
                    OperatorUpdate::None => None,
                    OperatorUpdate::Message(key, argument) => {
                        Some(Feedback::Translated(key, argument))
                    }
                    OperatorUpdate::TestStatus(status) => {
                        session
                            .conn
                            .send_game(&ClientboundGamePacket::TestInstanceBlockStatus(*status))?;
                        None
                    }
                }
            }
        };
        if let Some(feedback) = feedback {
            send_feedback(session, feedback)?;
        }
        Ok(())
    }
}

fn send_feedback(session: &mut Session<'_>, feedback: Feedback) -> io::Result<()> {
    match feedback {
        Feedback::Translated(key, argument) => {
            let mut tag = crate::nbt::Compound::new();
            tag.insert("translate", Tag::String(key.into()));
            if let Some(argument) = argument {
                tag.insert("with", Tag::List(vec![Tag::String(argument.into())]));
            }
            session.system_message(Tag::Compound(tag))
        }
    }
}

type Pos = [i32; 3];

fn column([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

// A region owner may only enqueue observations. Never wait for socket I/O
// or retain a chunk ticket on behalf of a debug viewer.
#[derive(Default)]
pub(in crate::play) struct DebugEvents {
    enabled: AtomicU8,
    viewers: Mutex<BTreeMap<i32, EventSink>>,
}

struct EventSink {
    mask: u8,
    chunks: BTreeSet<ChunkPos>,
    sender: mpsc::SyncSender<(Pos, DebugValue)>,
}

impl DebugEvents {
    const NEIGHBORS: u8 = 1;
    const GAMES: u8 = 2;
    const WIRES: u8 = 4;

    pub(in crate::play) fn orientation(&self, pos: Pos, index: u8) {
        if self.enabled.load(Ordering::Relaxed) & Self::WIRES != 0 {
            self.broadcast(
                Self::WIRES,
                pos,
                DebugValue::RedstoneWireOrientations(index),
            );
        }
    }

    pub(in crate::play) fn neighbors_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed) & Self::NEIGHBORS != 0
    }

    pub(in crate::play) fn games_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed) & Self::GAMES != 0
    }

    pub(in crate::play) fn neighbor(&self, pos: Pos) {
        self.broadcast(Self::NEIGHBORS, pos, DebugValue::NeighborUpdates(pos));
    }

    pub(in crate::play) fn game(&self, pos: Pos, origin: [f64; 3], event: u32) {
        self.broadcast(
            Self::GAMES,
            pos,
            DebugValue::GameEvents(DebugGameEventInfo {
                event,
                pos: origin.into(),
            }),
        );
    }

    fn broadcast(&self, mask: u8, pos: Pos, value: DebugValue) {
        for sink in self.viewers.lock().unwrap().values() {
            if sink.mask & mask != 0 && sink.chunks.contains(&column(pos)) {
                let _ = sink.sender.try_send((pos, value.clone()));
            }
        }
    }
}

struct EventRegistration {
    events: Arc<DebugEvents>,
    id: i32,
    receiver: mpsc::Receiver<(Pos, DebugValue)>,
}

impl Drop for EventRegistration {
    fn drop(&mut self) {
        let mut viewers = self.events.viewers.lock().unwrap();
        viewers.remove(&self.id);
        let mask = viewers.values().fold(0, |mask, sink| mask | sink.mask);
        self.events.enabled.store(mask, Ordering::Relaxed);
    }
}

impl EventRegistration {
    fn new(session: &Session<'_>, subscriptions: &BTreeSet<Sub>) -> Option<Self> {
        let mask = (u8::from(subscriptions.contains(&Sub::NeighborUpdates))
            * DebugEvents::NEIGHBORS)
            | (u8::from(subscriptions.contains(&Sub::GameEvents)) * DebugEvents::GAMES)
            | (u8::from(subscriptions.contains(&Sub::RedstoneWireOrientations))
                * DebugEvents::WIRES);
        if mask == 0 {
            return None;
        }
        let events = session.world.debug_events()?;
        let id = session.slot.id;
        let (sender, receiver) = mpsc::sync_channel(1024);
        {
            let mut viewers = events.viewers.lock().unwrap();
            viewers.insert(
                id,
                EventSink {
                    mask,
                    chunks: BTreeSet::new(),
                    sender,
                },
            );
            events.enabled.fetch_or(mask, Ordering::Relaxed);
        }
        Some(Self {
            events,
            id,
            receiver,
        })
    }
}

#[derive(Default)]
struct RegionView {
    viewer: DebugViewer,
    pois: BTreeMap<ChunkPos, BTreeMap<Pos, DebugPoiInfo>>,
    occupied: BTreeSet<Pos>,
    values: BTreeMap<(DebugTarget, Sub), DebugValue>,
}

impl DebugRegion for RegionView {
    fn local_players(&self) -> &[DebugViewer] {
        std::slice::from_ref(&self.viewer)
    }

    fn register_existing(&self, sync: &mut LevelDebugSynchronizers) {
        for (&(target, _), value) in &self.values {
            register(sync, target, value.clone());
        }
    }

    fn pois_in_chunk(&self, chunk: ChunkPos) -> Vec<DebugPoiInfo> {
        self.pois
            .get(&chunk)
            .into_iter()
            .flat_map(|sites| sites.values().cloned())
            .collect()
    }

    fn poi(&self, pos: Pos) -> Option<DebugPoiInfo> {
        self.pois.get(&column(pos))?.get(&pos).cloned()
    }

    fn is_village(&self, center: Pos) -> bool {
        self.occupied
            .iter()
            .any(|site| (0..3).all(|i| (site[i] >> 4).abs_diff(center[i] >> 4) <= 1))
    }
}

fn register(sync: &mut LevelDebugSynchronizers, target: DebugTarget, value: DebugValue) {
    sync.register(
        target,
        value.subscription(),
        Arc::new(move || Some(value.clone())),
    );
}

// One connection owns its delivery baseline. Region snapshots are shared,
// but pairing, hidden entities and delivered columns are per viewer.
#[derive(Default)]
pub(super) struct DebugTracking {
    subscribers: ServerDebugSubscribers,
    sync: LevelDebugSynchronizers,
    events: Option<EventRegistration>,
    previous: RegionView,
    columns: BTreeMap<ChunkPos, DebugColumn>,
    tick: Option<i64>,
    sample: Option<i64>,
}

impl Player {
    pub(super) fn sync_debug(
        &mut self,
        session: &mut Session<'_>,
        mobs: &super::mobs::Tracker,
        players: &super::tracking::Tracker,
    ) -> io::Result<()> {
        if self.debug_subscriptions.is_empty() {
            return Ok(());
        }
        if !session.slot.is_operator() || self.waiting || self.dead() || self.watching_credits() {
            self.debug_tracking = None;
            return Ok(());
        }
        let body = self.geometry().body(self.pose.pos);
        let subscriptions = &self.debug_subscriptions;
        let debug = self.debug_tracking.get_or_insert_with(|| {
            Box::new(DebugTracking {
                events: EventRegistration::new(session, subscriptions),
                ..Default::default()
            })
        });
        let tick = session.slot.tick();
        if debug.tick == Some(tick) {
            return Ok(());
        }
        debug.tick = Some(tick);
        let id = session.slot.profile_id;
        debug.subscribers.tick([(id, subscriptions)]);
        if subscriptions.contains(&Sub::DedicatedServerTickTime)
            && let Some(control) = session.world.live.control(session.view.center)
            && let Some(sample) = control.tick_times().completed
            && let Some(end) = sample.end_ns
            && debug.sample != Some(sample.start_ns)
            && session.slot.is_operator()
        {
            debug.sample = Some(sample.start_ns);
            // The region publishes full tick duration. It does not split
            // out scheduled tasks or idle time from that duration.
            let elapsed = end.saturating_sub(sample.start_ns).max(0);
            session.conn.send_game(&ClientboundGamePacket::DebugSample(
                crate::protocol_game::ClientboundDebugSamplePacket {
                    sample: vec![elapsed, elapsed, 0, 0],
                    sample_type: crate::protocol_game::RemoteDebugSampleType::TickTime,
                },
            ))?;
        }
        if !subscriptions.iter().any(|sub| sub.has_value_codec()) {
            return Ok(());
        }
        let mut region = RegionView::default();
        region.viewer.id = id;
        region.viewer.subscriptions.clone_from(subscriptions);
        region.viewer.chunks.extend(
            session
                .tracking_view()
                .grid()
                .filter(|&p| session.sent_chunk(p)),
        );
        let mut packets = Vec::new();
        let mut send = |_, packet| packets.push(packet);
        if let Some(events) = &debug.events
            && debug.previous.viewer.chunks != region.viewer.chunks
            && let Some(sink) = events.events.viewers.lock().unwrap().get_mut(&events.id)
        {
            sink.chunks.clone_from(&region.viewer.chunks);
        }
        let visibility = session.slot.visibility.hidden_mobs();
        region.collect(session, mobs, players, &mut debug.columns);
        let sync = &mut debug.sync;
        if !sync.is_sleeping() {
            region.changes(&debug.previous, sync, &mut send);
        }
        sync.tick(&debug.subscribers, &region, &mut send);
        if subscriptions.contains(&Sub::EntityBlockIntersections) {
            region.intersections(session, body, sync, &mut send);
        }
        if let Some(events) = &debug.events {
            for (pos, value) in events.receiver.try_iter().take(1024) {
                if matches!(value, DebugValue::RedstoneWireOrientations(_)) {
                    sync.send_value(DebugTarget::Block(pos), value, &region, &mut send);
                } else {
                    sync.broadcast_event_to_tracking(pos, value, &region, &mut send);
                }
            }
        }
        debug.previous = region;
        for packet in packets {
            // A plugin can hide a mob while earlier packets are in flight.
            // Rebuild the baseline on the next tick if visibility changed.
            if !session.slot.is_operator()
                || (matches!(packet, DebugPacket::Entity(..))
                    && !Arc::ptr_eq(&visibility, &session.slot.visibility.hidden_mobs()))
            {
                self.debug_tracking = None;
                break;
            }
            use crate::protocol_game as wire;
            let packet = match packet {
                DebugPacket::Block(block_pos, update) if session.sent_chunk(column(block_pos)) => {
                    ClientboundGamePacket::DebugBlockValue(wire::ClientboundDebugBlockValuePacket {
                        block_pos,
                        update,
                    })
                }
                DebugPacket::Chunk(chunk_pos, update) if session.sent_chunk(chunk_pos) => {
                    ClientboundGamePacket::DebugChunkValue(wire::ClientboundDebugChunkValuePacket {
                        chunk_pos,
                        update,
                    })
                }
                DebugPacket::Entity(entity_id, update) if mobs.shown(entity_id) => {
                    ClientboundGamePacket::DebugEntityValue(
                        wire::ClientboundDebugEntityValuePacket { entity_id, update },
                    )
                }
                DebugPacket::Event(event) => {
                    ClientboundGamePacket::DebugEvent(wire::ClientboundDebugEventPacket { event })
                }
                _ => continue,
            };
            session.conn.send_game(&packet)?;
        }
        Ok(())
    }
}

impl RegionView {
    fn intersections(
        &self,
        session: &Session<'_>,
        body: crate::registry::CollisionBox,
        sync: &LevelDebugSynchronizers,
        send: &mut dyn FnMut([u8; 16], DebugPacket),
    ) {
        use crate::util_runtime::debug::DebugEntityBlockIntersection::*;
        let [x0, y0, z0] = body.min.map(|n| (n + 1e-5).floor() as i32);
        let [x1, y1, z1] = body.max.map(|n| (n - 1e-5).floor() as i32);
        for x in x0..=x1 {
            for z in z0..=z1 {
                for y in y0..=y1 {
                    let pos = [x, y, z];
                    let Some(state) = session.view.block(pos) else {
                        continue;
                    };
                    let Some(meta) = session.registry.chunk_metadata(&state) else {
                        continue;
                    };
                    let kind = if meta.has_fluid {
                        InFluid
                    } else if meta.is_air {
                        InAir
                    } else {
                        InBlock
                    };
                    sync.send_value(
                        DebugTarget::Block(pos),
                        DebugValue::EntityBlockIntersections(kind),
                        self,
                        send,
                    );
                }
            }
        }
    }

    fn changes(
        &self,
        old: &Self,
        sync: &mut LevelDebugSynchronizers,
        send: &mut dyn FnMut([u8; 16], DebugPacket),
    ) {
        for &pos in old.viewer.chunks.difference(&self.viewer.chunks) {
            sync.drop_chunk(pos);
        }
        for &entity in old.viewer.entities.difference(&self.viewer.entities) {
            sync.drop_entity(entity);
        }
        for &(target, sub) in old.values.keys() {
            if !self.values.contains_key(&(target, sub)) {
                if let DebugTarget::Block(pos) = target {
                    sync.drop_block_entity(pos, self, send);
                } else {
                    sync.clear_value(target, sub, self, send);
                }
            }
        }
        for (&(target, sub), value) in &self.values {
            if old.values.get(&(target, sub)) != Some(value) {
                register(sync, target, value.clone());
            }
        }
        for sites in old.pois.values() {
            for &pos in sites.keys() {
                if self.poi(pos).is_none() {
                    sync.drop_poi(pos, self, send);
                }
            }
        }
        for sites in self.pois.values() {
            for (&pos, poi) in sites {
                if old.poi(pos).as_ref() != Some(poi) {
                    sync.register_poi(poi.clone(), self, send);
                }
            }
        }
    }
}

impl RegionView {
    fn collect(
        &mut self,
        session: &Session<'_>,
        mobs: &super::mobs::Tracker,
        players: &super::tracking::Tracker,
        columns: &mut BTreeMap<ChunkPos, DebugColumn>,
    ) {
        let tickets = self.collect_mobs(session, mobs, players);
        let enabled = |sub| self.viewer.subscriptions.contains(&sub);
        let sites = enabled(Sub::Pois) || enabled(Sub::VillageSections);
        if enabled(Sub::Raids) {
            let mut centers = BTreeMap::<ChunkPos, Vec<Pos>>::new();
            for (_, pos, _) in session.world.access().raid_registry() {
                centers.entry(column(pos)).or_default().push(pos);
            }
            for &pos in &self.viewer.chunks {
                self.values.insert(
                    (DebugTarget::Chunk(pos), Sub::Raids),
                    DebugValue::Raids(centers.remove(&pos).unwrap_or_default()),
                );
            }
        }
        if !sites
            && !enabled(Sub::BeeHives)
            && !enabled(Sub::Structures)
            && !enabled(Sub::GameEventListeners)
        {
            return;
        }
        columns.retain(|pos, _| self.viewer.chunks.contains(pos));
        for &pos in &self.viewer.chunks {
            let Some(chunk) = session
                .view
                .chunk(pos)
                .or_else(|| session.world.resident_column(pos))
            else {
                continue;
            };
            let column = columns.entry(pos).or_default();
            if !column.source.ptr_eq(&Arc::downgrade(&chunk)) {
                *column = DebugColumn::scan(session, &chunk, &self.viewer.subscriptions);
            }
            for poi in &column.pois {
                let mut poi = poi.clone();
                if let Some(used) = tickets.get(&poi.pos) {
                    self.occupied.insert(poi.pos);
                    poi.free_ticket_count = (poi.free_ticket_count - used).max(0);
                }
                self.pois.entry(pos).or_default().insert(poi.pos, poi);
            }
            self.values
                .extend(column.values.iter().map(|(&key, val)| (key, val.clone())));
        }
    }

    fn collect_mobs(
        &mut self,
        session: &Session<'_>,
        mobs: &super::mobs::Tracker,
        players: &super::tracking::Tracker,
    ) -> BTreeMap<Pos, i32> {
        use crate::mobs::Kind;
        use crate::util_runtime::debug::*;
        let enabled = |sub| self.viewer.subscriptions.contains(&sub);
        let mut tickets = BTreeMap::<Pos, i32>::new();
        let sites = enabled(Sub::Pois) || enabled(Sub::VillageSections);
        if sites
            || [
                Sub::Bees,
                Sub::Breezes,
                Sub::Brains,
                Sub::EntityPaths,
                Sub::GoalSelectors,
            ]
            .into_iter()
            .any(enabled)
        {
            let hidden = session.slot.visibility.hidden_mobs();
            let groups = session.world.tracked_mobs(
                session.view.center,
                i32::from(session.send_distance()) * 16,
                |p| self.viewer.chunks.contains(&p),
            );
            for mob in groups.iter().flat_map(|group| group.iter()) {
                if !mobs.shown(mob.id)
                    || hidden.contains(&mob.uuid)
                    || !self.viewer.chunks.contains(&mob.pose.chunk())
                {
                    continue;
                }
                let key = EntityDebugKey {
                    uuid: mob.uuid,
                    network_id: mob.id,
                };
                self.viewer.entities.insert(key);
                let target = DebugTarget::Entity(key);
                let mut add = |value: DebugValue| {
                    self.values.insert((target, value.subscription()), value);
                };
                let villager = &mob.villager;
                let memories = [
                    ("home", villager.home),
                    ("meeting_point", villager.meeting),
                    ("job_site", villager.job),
                    ("potential_job_site", villager.potential_job),
                ];
                if sites && mob.kind == Kind::Villager {
                    for (_, site) in memories {
                        if let Some(pos) = site {
                            *tickets.entry(pos).or_default() += 1;
                        }
                    }
                }
                if enabled(Sub::Bees) && mob.kind == Kind::Bee {
                    add(DebugValue::Bees(DebugBeeInfo {
                        hive_pos: mob.bee.hive,
                        flower_pos: mob.bee.flower,
                        travel_ticks: i32::from(mob.bee.travelling),
                        blacklisted_hives: mob.bee.excluded.clone(),
                    }));
                }
                if enabled(Sub::Breezes) && mob.kind == Kind::Breeze {
                    add(DebugValue::Breezes(DebugBreezeInfo {
                        attack_target: mob.brain.prey.filter(|&id| {
                            id == session.slot.id || players.shown(id) || mobs.shown(id)
                        }),
                        jump_target: mob
                            .brain
                            .target
                            .map(|point| point.map(|n| n.floor() as i32)),
                    }));
                }
                if enabled(Sub::Brains) {
                    let source = BrainDumpSource {
                        name: mob.kind.id().to_owned(),
                        villager: (mob.kind == Kind::Villager).then(|| VillagerBrainDebug {
                            profession: villager.profession.into(),
                            xp: villager.xp,
                            wants_golem: false,
                            gossips: Vec::new(),
                        }),
                        health: mob.health,
                        max_health: mob.max_health(),
                        inventory: villager
                            .inventory
                            .iter()
                            .flatten()
                            .map(|item| format!("{} {}", item.count, item.id))
                            .collect::<Vec<_>>()
                            .join(", "),
                        anger_level: None,
                        activities: Vec::new(),
                        behaviors: Vec::new(),
                        memories: memories
                            .into_iter()
                            .filter_map(|(key, pos)| {
                                Some(BrainDebugMemory {
                                    key: key.into(),
                                    value: Some(BrainDebugValue::Position(pos?)),
                                    expiring: false,
                                })
                            })
                            .collect(),
                    };
                    add(DebugValue::Brains(Box::new(
                        DebugBrainDump::take_brain_dump(
                            source,
                            session.level_time.game_time(),
                            |_| None,
                        ),
                    )));
                }
                if enabled(Sub::GoalSelectors) {
                    let goals = [
                        ("Attack", mob.brain.prey.is_some()),
                        ("Move", !mob.brain.path.is_empty()),
                        ("Breed", mob.brain.mate.is_some()),
                    ]
                    .into_iter()
                    .enumerate()
                    .filter(|(_, (_, running))| *running)
                    .map(|(priority, (name, _))| DebugGoal {
                        priority: priority as i32,
                        is_running: true,
                        name: name.into(),
                    })
                    .collect();
                    add(DebugValue::GoalSelectors(DebugGoalInfo { goals }));
                }
                if enabled(Sub::EntityPaths)
                    && let Some(&end) = mob.brain.path.last()
                {
                    static EMPTY: std::sync::LazyLock<Arc<DebugPathData>> =
                        std::sync::LazyLock::new(|| {
                            Arc::new(DebugPathData {
                                open_set: vec![],
                                closed_set: vec![],
                                target_nodes: vec![],
                            })
                        });
                    let target = mob
                        .brain
                        .target
                        .map(|p| p.map(|n| n.floor() as i32))
                        .unwrap_or(end);
                    // The native navigator retains the route, not the search frontier.
                    let mut distance = 0.;
                    let mut last = mob.brain.path[0];
                    let nodes = mob
                        .brain
                        .path
                        .iter()
                        .map(|&pos| {
                            distance += (0..3)
                                .map(|i| (pos[i] as f32 - last[i] as f32).powi(2))
                                .sum::<f32>()
                                .sqrt();
                            last = pos;
                            DebugPathNode {
                                pos,
                                walked_distance: distance,
                                cost_malus: 0.,
                                closed: false,
                                path_type: 2,
                                f: 0.,
                            }
                        })
                        .collect();
                    add(DebugValue::EntityPaths(DebugPathInfo {
                        path: DebugPath {
                            reached: target == end,
                            next_node_index: 0,
                            target,
                            nodes,
                            debug_data: EMPTY.clone(),
                        },
                        max_node_distance: (mob.kind.dimensions()[0] * 0.5) as f32,
                    }));
                }
            }
        }
        tickets
    }
}

// Rescan palettes, block entities and structure starts only when the owner
// publishes a different immutable column. A weak reference cannot pin terrain.
#[derive(Default)]
struct DebugColumn {
    source: std::sync::Weak<crate::chunk::ChunkData>,
    pois: Vec<DebugPoiInfo>,
    values: BTreeMap<(DebugTarget, Sub), DebugValue>,
}

impl DebugColumn {
    fn scan(
        session: &Session<'_>,
        chunk: &Arc<crate::chunk::ChunkData>,
        subscriptions: &BTreeSet<Sub>,
    ) -> Self {
        use crate::util_runtime::debug::*;
        let enabled = |sub| subscriptions.contains(&sub);
        let sites = enabled(Sub::Pois) || enabled(Sub::VillageSections);
        let pos = chunk.pos();
        let mut column = Self {
            source: Arc::downgrade(chunk),
            ..Default::default()
        };
        if enabled(Sub::Structures) {
            let mut structures = Vec::new();
            for name in session
                .registry
                .entries("minecraft:worldgen/structure")
                .unwrap_or_default()
            {
                let Some(boxes) = chunk.structure_start_boxes(name) else {
                    continue;
                };
                if boxes.is_empty() {
                    continue;
                }
                let mut bounds = DebugBoundingBox {
                    min: [i32::MAX; 3],
                    max: [i32::MIN; 3],
                };
                let mut pieces = Vec::new();
                for [x, y, z, u, v, w] in boxes {
                    let bb = DebugBoundingBox {
                        min: [x, y, z],
                        max: [u, v, w],
                    };
                    for i in 0..3 {
                        bounds.min[i] = bounds.min[i].min(bb.min[i]);
                        bounds.max[i] = bounds.max[i].max(bb.max[i]);
                    }
                    pieces.push(DebugStructurePiece {
                        bounding_box: bb,
                        is_start: pieces.is_empty(),
                    });
                }
                structures.push(DebugStructureInfo {
                    bounding_box: bounds,
                    pieces,
                });
            }
            if !structures.is_empty() {
                column.values.insert(
                    (DebugTarget::Chunk(pos), Sub::Structures),
                    DebugValue::Structures(structures),
                );
            }
        }
        if sites || enabled(Sub::BeeHives) {
            crate::auxiliary::PoiType::visit(chunk, false, |at @ [x, y, z], kind, _| {
                if sites
                    && let Some(poi_type) = session
                        .registry
                        .id("minecraft:point_of_interest_type", kind.id)
                {
                    column.pois.push(DebugPoiInfo {
                        pos: at,
                        poi_type,
                        free_ticket_count: kind.max_tickets,
                    });
                }
                if enabled(Sub::BeeHives)
                    && crate::chunk::Hive::is_hive(kind.id)
                    && let Some(block_type) = session.registry.id("minecraft:block", kind.id)
                    && let Ok(hive) = chunk.hive(x, y, z)
                    && let Some(state) = chunk.block(x, y, z)
                {
                    let honey_level = state
                        .property("honey_level")
                        .and_then(|n| n.to_string_lossy().parse().ok())
                        .unwrap_or(0);
                    let sedated = (1..=5).any(|dy| {
                        chunk.block(x, y - dy, z).is_some_and(|state| {
                            (*state.name() == "minecraft:campfire"
                                || *state.name() == "minecraft:soul_campfire")
                                && state.property("lit").is_none_or(|lit| *lit == "true")
                        })
                    });
                    column.values.insert(
                        (DebugTarget::Block(at), Sub::BeeHives),
                        DebugValue::BeeHives(DebugHiveInfo {
                            block_type,
                            occupant_count: hive.bees.len() as i32,
                            honey_level,
                            sedated,
                        }),
                    );
                }
            });
        }
        if enabled(Sub::GameEventListeners) {
            for entry in chunk.block_entities().unwrap_or_default() {
                let Tag::Compound(block) = entry else {
                    continue;
                };
                let (
                    Some(Tag::String(id)),
                    Some(&Tag::Int(x)),
                    Some(&Tag::Int(y)),
                    Some(&Tag::Int(z)),
                ) = (
                    block.get("id"),
                    block.get("x"),
                    block.get("y"),
                    block.get("z"),
                )
                else {
                    continue;
                };
                let listener_radius = match id.to_string_lossy().as_str() {
                    "minecraft:sculk_sensor" | "minecraft:sculk_shrieker" => 8,
                    "minecraft:calibrated_sculk_sensor" => 16,
                    _ => continue,
                };
                column.values.insert(
                    (DebugTarget::Block([x, y, z]), Sub::GameEventListeners),
                    DebugValue::GameEventListeners(DebugGameEventListenerInfo { listener_radius }),
                );
            }
        }
        column
    }
}

#[cfg(test)]
mod tests;
