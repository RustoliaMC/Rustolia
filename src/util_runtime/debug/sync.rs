use super::{
    ChunkPos, DebugEvent, DebugPoiInfo, DebugSubscription, DebugSubscriptions, DebugUpdate,
    DebugValue, PlayerId, ServerDebugSubscribers,
};
use crate::phys::BlockPos;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DebugTarget {
    Chunk(ChunkPos),
    Block(BlockPos),
    Entity(EntityDebugKey),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EntityDebugKey {
    pub uuid: [u8; 16],
    pub network_id: i32,
}

fn containing([x, _, z]: BlockPos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl DebugTarget {
    fn in_chunk(self, chunk: ChunkPos) -> bool {
        match self {
            Self::Chunk(pos) => pos == chunk,
            Self::Block(pos) => containing(pos) == chunk,
            Self::Entity(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DebugPacket {
    Chunk(ChunkPos, DebugUpdate),
    Block(BlockPos, DebugUpdate),
    Entity(i32, DebugUpdate),
    Event(DebugEvent),
}

impl DebugPacket {
    fn update(target: DebugTarget, update: DebugUpdate) -> Self {
        match target {
            DebugTarget::Chunk(pos) => Self::Chunk(pos, update),
            DebugTarget::Block(pos) => Self::Block(pos, update),
            DebugTarget::Entity(entity) => Self::Entity(entity.network_id, update),
        }
    }
}

pub trait DebugValueAccess {
    fn for_each_chunk(
        &self,
        subscription: DebugSubscription,
        visitor: impl FnMut(ChunkPos, &DebugValue),
    );
    fn get_chunk_value(
        &self,
        subscription: DebugSubscription,
        pos: ChunkPos,
    ) -> Option<&DebugValue>;
    fn for_each_block(
        &self,
        subscription: DebugSubscription,
        visitor: impl FnMut(BlockPos, &DebugValue),
    );
    fn get_block_value(
        &self,
        subscription: DebugSubscription,
        pos: BlockPos,
    ) -> Option<&DebugValue>;
    fn for_each_entity(
        &self,
        subscription: DebugSubscription,
        visitor: impl FnMut(EntityDebugKey, &DebugValue),
    );
    fn get_entity_value(
        &self,
        subscription: DebugSubscription,
        entity: EntityDebugKey,
    ) -> Option<&DebugValue>;
    fn for_each_event(
        &self,
        subscription: DebugSubscription,
        visitor: impl FnMut(&DebugValue, u32, u32),
    );
}

pub type ValueGetter = Arc<dyn Fn() -> Option<DebugValue> + Send + Sync>;

pub trait DebugValueSource {
    fn register_debug_values(&self, register: &mut dyn FnMut(DebugSubscription, ValueGetter));
}

#[derive(Default)]
pub struct DebugViewer {
    pub id: PlayerId,
    pub subscriptions: BTreeSet<DebugSubscription>,
    /// Only chunks already sent to this player.
    pub chunks: BTreeSet<ChunkPos>,
    /// Only entities already seen by this player.
    pub entities: BTreeSet<EntityDebugKey>,
}

impl DebugViewer {
    fn tracks(&self, target: DebugTarget) -> bool {
        match target {
            DebugTarget::Chunk(pos) => self.chunks.contains(&pos),
            DebugTarget::Block(pos) => self.chunks.contains(&containing(pos)),
            DebugTarget::Entity(entity) => self.entities.contains(&entity),
        }
    }
}

/// Supplies data for one currently owned region. The owner drives all calls.
pub trait DebugRegion {
    fn local_players(&self) -> &[DebugViewer];

    /// Register the region's chunks, block entities and entities tracked by at least one player.
    fn register_existing(&self, synchronizers: &mut LevelDebugSynchronizers);

    fn pois_in_chunk(&self, chunk: ChunkPos) -> Vec<DebugPoiInfo>;

    fn poi(&self, pos: BlockPos) -> Option<DebugPoiInfo>;

    fn is_village(&self, section_center: BlockPos) -> bool;
}

type PacketSink<'a> = dyn FnMut(PlayerId, DebugPacket) + 'a;

struct ValueSource {
    getter: ValueGetter,
    last: Option<DebugValue>,
}

impl ValueSource {
    fn poll_update(&mut self, subscription: DebugSubscription) -> Option<DebugUpdate> {
        let next = (self.getter)();
        if next == self.last {
            return None;
        }
        self.last.clone_from(&next);
        Some(subscription.pack_update(next))
    }
}

pub struct TrackingDebugSynchronizer {
    subscription: DebugSubscription,
    subscribed: BTreeSet<PlayerId>,
    sources: BTreeMap<DebugTarget, ValueSource>,
}

impl TrackingDebugSynchronizer {
    pub fn new(subscription: DebugSubscription) -> Self {
        assert!(subscription.has_value_codec());
        Self {
            subscription,
            subscribed: BTreeSet::new(),
            sources: BTreeMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }

    pub fn register(&mut self, target: DebugTarget, getter: ValueGetter) {
        self.sources
            .insert(target, ValueSource { getter, last: None });
    }

    pub fn drop_chunk(&mut self, chunk: ChunkPos) {
        self.sources.retain(|target, _| !target.in_chunk(chunk));
    }

    pub fn drop_entity(&mut self, entity: EntityDebugKey) {
        self.sources.remove(&DebugTarget::Entity(entity));
    }

    pub fn drop_block_entity(
        &mut self,
        pos: BlockPos,
        players: &[DebugViewer],
        send: &mut PacketSink<'_>,
    ) {
        let target = DebugTarget::Block(pos);
        if self.sources.remove(&target).is_some() {
            self.send_update(players, target, self.subscription.empty_update(), send);
        }
    }

    pub fn tick(&mut self, region: &impl DebugRegion, send: &mut PacketSink<'_>) {
        let players = region.local_players();
        for player in refresh_subscribers(&mut self.subscribed, self.subscription, players) {
            for &chunk in &player.chunks {
                self.start_tracking_chunk(player.id, chunk, send);
            }
            for &entity in &player.entities {
                self.start_tracking_entity(player.id, entity, send);
            }
        }

        if !self.subscribed.is_empty() {
            for (&target, source) in &mut self.sources {
                if let Some(update) = source.poll_update(self.subscription) {
                    send_to_tracking(
                        players,
                        target,
                        |player| self.subscribed.contains(&player.id),
                        DebugPacket::update(target, update),
                        send,
                    );
                }
            }
        }
    }

    fn send_update(
        &self,
        players: &[DebugViewer],
        target: DebugTarget,
        update: DebugUpdate,
        send: &mut PacketSink<'_>,
    ) {
        send_to_tracking(
            players,
            target,
            |player| self.subscribed.contains(&player.id),
            DebugPacket::update(target, update),
            send,
        );
    }

    pub fn start_tracking_chunk(
        &self,
        player: PlayerId,
        chunk: ChunkPos,
        send: &mut PacketSink<'_>,
    ) {
        if self.subscribed.contains(&player) {
            for (&target, source) in self
                .sources
                .iter()
                .filter(|(target, _)| target.in_chunk(chunk))
            {
                self.send_initial(player, target, source, send);
            }
        }
    }

    pub fn start_tracking_entity(
        &self,
        player: PlayerId,
        entity: EntityDebugKey,
        send: &mut PacketSink<'_>,
    ) {
        let target = DebugTarget::Entity(entity);
        if self.subscribed.contains(&player)
            && let Some(source) = self.sources.get(&target)
        {
            self.send_initial(player, target, source, send);
        }
    }

    fn send_initial(
        &self,
        player: PlayerId,
        target: DebugTarget,
        source: &ValueSource,
        send: &mut PacketSink<'_>,
    ) {
        if let Some(value) = &source.last {
            let update = self.subscription.pack_update(Some(value.clone()));
            send(player, DebugPacket::update(target, update));
        }
    }
}

fn refresh_subscribers<'a>(
    subscribed: &mut BTreeSet<PlayerId>,
    subscription: DebugSubscription,
    players: &'a [DebugViewer],
) -> Vec<&'a DebugViewer> {
    let next: BTreeSet<_> = players
        .iter()
        .filter(|player| player.subscriptions.contains(&subscription))
        .map(|player| player.id)
        .collect();
    let added = players
        .iter()
        .filter(|player| next.contains(&player.id) && !subscribed.contains(&player.id))
        .collect();
    *subscribed = next;
    added
}

fn send_to_tracking(
    players: &[DebugViewer],
    target: DebugTarget,
    subscribed: impl Fn(&DebugViewer) -> bool,
    packet: DebugPacket,
    send: &mut PacketSink<'_>,
) {
    for player in players {
        if subscribed(player) && player.tracks(target) {
            send(player.id, packet.clone());
        }
    }
}

struct PoiSynchronizer {
    tracking: TrackingDebugSynchronizer,
}

impl PoiSynchronizer {
    fn initial_chunk(
        &self,
        player: PlayerId,
        chunk: ChunkPos,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        if self.tracking.subscribed.contains(&player) {
            for poi in region.pois_in_chunk(chunk) {
                let pos = poi.pos;
                let update = self
                    .tracking
                    .subscription
                    .pack_update(Some(DebugValue::Pois(poi)));
                send(player, DebugPacket::Block(pos, update));
            }
        }
    }

    fn update(
        &self,
        pos: BlockPos,
        poi: Option<DebugPoiInfo>,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        self.tracking.send_update(
            region.local_players(),
            DebugTarget::Block(pos),
            self.tracking
                .subscription
                .pack_update(poi.map(DebugValue::Pois)),
            send,
        );
    }
}

struct VillageSectionSynchronizer {
    tracking: TrackingDebugSynchronizer,
}

impl VillageSectionSynchronizer {
    fn initial_chunk(
        &self,
        player: PlayerId,
        chunk: ChunkPos,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        if self.tracking.subscribed.contains(&player) {
            for poi in region.pois_in_chunk(chunk) {
                self.for_each_update(poi.pos, region, |pos, update| {
                    send(player, DebugPacket::Block(pos, update))
                });
            }
        }
    }

    fn update(&self, pos: BlockPos, region: &impl DebugRegion, send: &mut PacketSink<'_>) {
        self.for_each_update(pos, region, |pos, update| {
            self.tracking.send_update(
                region.local_players(),
                DebugTarget::Block(pos),
                update,
                send,
            );
        });
    }

    fn for_each_update(
        &self,
        [x, y, z]: BlockPos,
        region: &impl DebugRegion,
        mut update: impl FnMut(BlockPos, DebugUpdate),
    ) {
        let [x, y, z] = [x, y, z].map(|coord| (coord & !15) + 8);
        for dz in [-16, 0, 16] {
            for dx in [-16, 0, 16] {
                for dy in [-16, 0, 16] {
                    let pos = [x.wrapping_add(dx), y.wrapping_add(dy), z.wrapping_add(dz)];
                    let value = region
                        .is_village(pos)
                        .then_some(DebugValue::VillageSections);
                    update(pos, self.tracking.subscription.pack_update(value));
                }
            }
        }
    }
}

pub struct LevelDebugSynchronizers {
    sources: BTreeMap<DebugSubscription, TrackingDebugSynchronizer>,
    poi: PoiSynchronizer,
    village: VillageSectionSynchronizer,
    sleeping: bool,
    enabled: BTreeSet<DebugSubscription>,
}

impl Default for LevelDebugSynchronizers {
    fn default() -> Self {
        Self {
            sources: DebugSubscriptions::ALL
                .into_iter()
                .filter(|sub| sub.has_value_codec())
                .map(|sub| (sub, TrackingDebugSynchronizer::new(sub)))
                .collect(),
            poi: PoiSynchronizer {
                tracking: TrackingDebugSynchronizer::new(DebugSubscription::Pois),
            },
            village: VillageSectionSynchronizer {
                tracking: TrackingDebugSynchronizer::new(DebugSubscription::VillageSections),
            },
            sleeping: true,
            enabled: BTreeSet::new(),
        }
    }
}

impl LevelDebugSynchronizers {
    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    pub fn start_sleeping(&mut self) {
        if !self.sleeping {
            self.sleeping = true;
            for synchronizer in self.sources.values_mut() {
                synchronizer.clear();
            }
        }
    }

    pub fn tick(
        &mut self,
        subscribers: &ServerDebugSubscribers,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        self.enabled = subscribers.enabled_subscriptions();
        if self.enabled.is_empty() {
            self.start_sleeping();
            return;
        }
        if self.sleeping {
            self.sleeping = false;
            region.register_existing(self);
        }
        for synchronizer in self.sources.values_mut() {
            synchronizer.tick(region, send);
        }
        let players = region.local_players();
        for player in refresh_subscribers(
            &mut self.poi.tracking.subscribed,
            DebugSubscription::Pois,
            players,
        ) {
            for &chunk in &player.chunks {
                self.poi.initial_chunk(player.id, chunk, region, send);
            }
        }
        for player in refresh_subscribers(
            &mut self.village.tracking.subscribed,
            DebugSubscription::VillageSections,
            players,
        ) {
            for &chunk in &player.chunks {
                self.village.initial_chunk(player.id, chunk, region, send);
            }
        }
    }

    pub fn register_source(&mut self, target: DebugTarget, source: &impl DebugValueSource) {
        if !self.sleeping {
            source.register_debug_values(&mut |subscription, getter| {
                self.register(target, subscription, getter)
            });
        }
    }

    pub fn register(
        &mut self,
        target: DebugTarget,
        subscription: DebugSubscription,
        getter: ValueGetter,
    ) {
        if !self.sleeping {
            self.sources
                .get_mut(&subscription)
                .expect("Debug source needs a value codec")
                .register(target, getter);
        }
    }

    pub fn drop_chunk(&mut self, chunk: ChunkPos) {
        if !self.sleeping {
            for synchronizer in self.sources.values_mut() {
                synchronizer.drop_chunk(chunk);
            }
        }
    }

    pub fn drop_block_entity(
        &mut self,
        pos: BlockPos,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        if !self.sleeping {
            for synchronizer in self.sources.values_mut() {
                synchronizer.drop_block_entity(pos, region.local_players(), send);
            }
        }
    }

    pub fn drop_entity(&mut self, entity: EntityDebugKey) {
        if !self.sleeping {
            for synchronizer in self.sources.values_mut() {
                synchronizer.drop_entity(entity);
            }
        }
    }

    pub fn start_tracking_chunk(
        &self,
        player: PlayerId,
        chunk: ChunkPos,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        if !self.sleeping {
            for synchronizer in self.sources.values() {
                synchronizer.start_tracking_chunk(player, chunk, send);
            }
            self.poi.initial_chunk(player, chunk, region, send);
            self.village.initial_chunk(player, chunk, region, send);
        }
    }

    pub fn start_tracking_entity(
        &self,
        player: PlayerId,
        entity: EntityDebugKey,
        send: &mut PacketSink<'_>,
    ) {
        if !self.sleeping {
            for synchronizer in self.sources.values() {
                synchronizer.start_tracking_entity(player, entity, send);
            }
        }
    }

    pub fn register_poi(
        &self,
        poi: DebugPoiInfo,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        if !self.sleeping {
            let pos = poi.pos;
            self.poi.update(pos, Some(poi), region, send);
            self.village.update(pos, region, send);
        }
    }

    pub fn update_poi(&self, pos: BlockPos, region: &impl DebugRegion, send: &mut PacketSink<'_>) {
        if !self.sleeping {
            self.poi.update(pos, region.poi(pos), region, send);
        }
    }

    pub fn drop_poi(&self, pos: BlockPos, region: &impl DebugRegion, send: &mut PacketSink<'_>) {
        if !self.sleeping {
            self.poi.update(pos, None, region, send);
            self.village.update(pos, region, send);
        }
    }

    pub fn has_any_subscriber_for(&self, subscription: DebugSubscription) -> bool {
        self.enabled.contains(&subscription)
    }

    pub fn send_value(
        &self,
        target: DebugTarget,
        value: DebugValue,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        let subscription = value.subscription();
        if self.has_any_subscriber_for(subscription) {
            let packet = DebugPacket::update(target, subscription.pack_update(Some(value)));
            send_to_tracking(
                region.local_players(),
                target,
                |player| player.subscriptions.contains(&subscription),
                packet,
                send,
            );
        }
    }

    pub fn clear_value(
        &self,
        target: DebugTarget,
        subscription: DebugSubscription,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        if self.has_any_subscriber_for(subscription) {
            let packet = DebugPacket::update(target, subscription.empty_update());
            send_to_tracking(
                region.local_players(),
                target,
                |player| player.subscriptions.contains(&subscription),
                packet,
                send,
            );
        }
    }

    pub fn broadcast_event_to_tracking(
        &self,
        pos: BlockPos,
        value: DebugValue,
        region: &impl DebugRegion,
        send: &mut PacketSink<'_>,
    ) {
        let subscription = value.subscription();
        if self.has_any_subscriber_for(subscription) {
            let packet = DebugPacket::Event(subscription.pack_event(value));
            send_to_tracking(
                region.local_players(),
                DebugTarget::Block(pos),
                |player| player.subscriptions.contains(&subscription),
                packet,
                send,
            );
        }
    }
}
