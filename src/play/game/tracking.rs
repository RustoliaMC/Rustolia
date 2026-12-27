mod attributes;
pub(super) mod boats;
mod boosts;
pub(super) mod bullets;
pub(super) mod cloud;
pub(super) mod crystals;
pub(super) mod cushions;
pub(super) mod displays;
pub(super) mod dragon;
pub(super) mod falling;
pub(super) mod fishing;
pub(super) mod frames;
mod ground;
pub(super) mod lightning;
mod locator;
pub(super) mod paintings;
mod particles;
pub(super) mod stands;
pub(super) mod thrown;
pub(super) mod tnt;
pub(super) use ground::GroundMovement;
pub(super) mod movement;
use super::*;
use crate::config::Visuals;
use crate::effects::Kind;
use crate::play::roster::{
    EffectAttributes, EffectParticles, EntityUpdate, Metadata, Peer, Pose, Slot, Stance, TabRoster,
};
use std::collections::BTreeMap;

pub(super) fn tab(conn: &mut Socket, profile: &Profile, mode: GameMode) -> io::Result<()> {
    tab_entry(conn, profile, mode, true, false)
}

fn tab_remove(conn: &mut Socket, uuid: [u8; 16]) -> io::Result<()> {
    let mut data = vec![1];
    data.extend(uuid);
    conn.send(70, &data)
}

// UPDATE_HAT carries the model-customization hat bit (bit 6) that the client
// reported in its options. It is the last action, serialized after list order.
fn tab_entry(
    conn: &mut Socket,
    profile: &Profile,
    mode: GameMode,
    listed: bool,
    hat: bool,
) -> io::Result<()> {
    let mut info = vec![0b1000_1101, 1]; // add, update game mode, list, hat
    info.extend(profile.id);
    put_string(&mut info, &profile.name);
    put_varint(&mut info, profile.properties.len());
    for property in &profile.properties {
        put_string(&mut info, &property.name);
        put_string(&mut info, &property.value);
        info.push(property.signature.is_some() as u8);
        if let Some(signature) = &property.signature {
            put_string(&mut info, signature);
        }
    }
    info.extend([mode.id(), listed as u8, hat as u8]);
    conn.send(71, &info)
}

// The hat bit follows the target's reported skin customization (bit 6).
fn hat_for(slot: &Slot, id: i32) -> bool {
    slot.roster
        .entities()
        .connection_info(id)
        .is_some_and(|info| info.skin_parts & 0x40 != 0)
}

pub(super) fn mode(conn: &mut Socket, profile: [u8; 16], mode: GameMode) -> io::Result<()> {
    let mut info = vec![4, 1];
    info.extend(profile);
    info.push(mode.id());
    conn.send(71, &info)
}

pub(super) fn physics_metadata(id: i32, silent: bool, no_gravity: bool) -> Vec<u8> {
    let mut packet = crate::drops::wire::header(id);
    packet.extend([4, 8, u8::from(silent), 5, 8, u8::from(no_gravity), 255]);
    packet
}

impl Player {
    pub(super) fn metadata(&self, visuals: &Visuals) -> Metadata {
        let invisible = self
            .invisibility_override
            .map_or(self.effect_invisible(), |(value, _)| value);
        // LivingEntity.updateGlowingStatus is independent of particle visibility.
        let glowing = self.life.glowing_tag || self.life.effects.get(Kind::Glowing).is_some();
        // Entity.baseTick masks only FLAG_ONFIRE. The duration and damage
        // rules are independent. ServerPlayer also treats spectators as invisible.
        let hide_flames = (visuals.hide_flames_on_entities_with_fire_resistance
            && self.life.effects.level(Kind::FireResistance) > 0)
            || (visuals.hide_flames_on_entities_with_invisibility
                && (invisible || self.abilities.mode == GameMode::Spectator));
        let flames = self.life.controls.visual_fire
            .unwrap_or(self.life.exposure.fire > 0 && !hide_flames);
        let sleeping_pos = self.sleeping_pos();
        Metadata {
            movement: self.attack.known_movement().map(f64::to_bits),
            flight_motion: self.flight_motion().map(f64::to_bits),
            vehicle: self.ride.as_ref().map(super::riding::Ride::vehicle_id),
            air: self.life.exposure.air,
            input: self.motion.input,
            flying: self.abilities.flying,
            on_fire: self.life.exposure.fire > 0,
            hero: self.life.effects.get(Kind::HeroOfTheVillage).is_some(),
            witch: crate::play::roster::WitchTarget {
                healthy: self.life.state.health >= 8.,
                slowed: self.life.effects.get(Kind::Slowness).is_some(),
                poisoned: self.life.effects.get(Kind::Poison).is_some(),
                weak: self.life.effects.get(Kind::Weakness).is_some(),
            },
            flags: self.motion.flags(flames)
                | (u8::from(invisible) << 5)
                | (u8::from(glowing) << 6),
            frozen: self.life.exposure.frozen,
            scale_bits: self.scale().to_bits(),
            stance: self.motion.fixed_pose.unwrap_or(self.motion.stance),
            living: self.life.flags,
            dead: self.dead(),
            arrow_count: self.life.arrow_count,
            stinger_count: self.life.stinger_count,
            particles: EffectParticles::of(self),
            attributes: EffectAttributes::of(self),
            blocking_sword: self.blocking_sword().map(|slot| u8::from(slot == 40)),
            sleeping_pos,
            absorption_bits: self.life.effects.absorption().to_bits(),
            shoulders: self.shoulders.variants(),
        }
    }

    pub(super) fn sync_sleep_metadata(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.resolve_stance(session)?;
        let next = self.metadata(&session.world.visual_settings());
        // Active-use flags are sent separately by the use handler.
        self.life.metadata.living = self.life.flags;
        self.life
            .metadata
            .sync(session.conn, session.slot.id, next)?;
        session.refresh(self)
    }
}

impl Metadata {
    pub(super) fn sync(&mut self, conn: &mut Socket, id: i32, next: Self) -> io::Result<()> {
        // Retain the published visual state without echoing observer fields
        // to the player receiving individual effect updates.
        self.particles = next.particles;
        self.sync_fields(conn, id, next, None)
    }

    fn sync_fields(
        &mut self,
        conn: &mut Socket,
        id: i32,
        next: Self,
        registry: Option<&RegistrySnapshot>,
    ) -> io::Result<()> {
        // Input, flight and equipment overlays are not entity data fields.
        self.blocking_sword = next.blocking_sword;
        self.movement = next.movement;
        self.flight_motion = next.flight_motion;
        self.vehicle = next.vehicle;
        self.input = next.input;
        self.flying = next.flying;
        self.on_fire = next.on_fire;
        self.hero = next.hero;
        self.witch = next.witch;
        self.dead = next.dead;
        self.attributes = next.attributes;
        self.scale_bits = next.scale_bits;
        if next != *self {
            conn.send(101, &self.delta(id, next, registry)?)?;
            *self = next;
        }
        Ok(())
    }

    fn delta(
        self,
        id: i32,
        next: Self,
        registry: Option<&RegistrySnapshot>,
    ) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        put_varint(&mut data, id as usize);
        if self.flags != next.flags {
            data.extend([0, 0, next.flags]);
        }
        if self.air != next.air {
            data.extend([1, 1]);
            put_varint(&mut data, next.air as u32 as usize);
        }
        if self.stance != next.stance {
            data.extend([6, 20, next.stance as u8]);
        }
        if self.frozen != next.frozen {
            data.extend([7, 1]);
            put_varint(&mut data, next.frozen as usize);
        }
        if self.living != next.living {
            data.extend([8, 0, next.living]);
        }
        if let Some(registry) = registry {
            next.particles.append(&mut data, self.particles, registry)?;
        }
        if self.arrow_count != next.arrow_count {
            data.extend([12, 1]);
            put_varint(&mut data, next.arrow_count as u32 as usize);
        }
        if self.stinger_count != next.stinger_count {
            data.extend([13, 1]);
            put_varint(&mut data, next.stinger_count as u32 as usize);
        }
        if self.sleeping_pos != next.sleeping_pos {
            // LivingEntity.SLEEPING_POS_ID uses OPTIONAL_BLOCK_POS.
            data.extend([14, 11, u8::from(next.sleeping_pos.is_some())]);
            if let Some(pos) = next.sleeping_pos {
                data.extend(crate::protocol::pack_position(pos).to_be_bytes());
            }
        }
        if self.absorption_bits != next.absorption_bits {
            data.extend(crate::effects::absorption_field(f32::from_bits(
                next.absorption_bits,
            )));
        }
        for (index, variant) in next.shoulders.into_iter().enumerate() {
            if variant != self.shoulders[index] {
                data.extend([19 + index as u8, 19, variant]);
            }
        }
        data.push(0xff);
        Ok(data)
    }
}

pub(super) fn sync_armor(
    conn: &mut Socket,
    registry: &RegistrySnapshot,
    id: i32,
    current: &mut crate::armor::ArmorStats,
    next: crate::armor::ArmorStats,
) -> io::Result<()> {
    if *current != next {
        conn.send(crate::armor::UPDATE_ATTRIBUTES, &next.packet(id, registry)?)?;
        *current = next;
    }
    Ok(())
}

pub(super) fn sync_passives(
    conn: &mut Socket,
    registry: &RegistrySnapshot,
    id: i32,
    current: &mut crate::enchantments::Passives,
    next: crate::enchantments::Passives,
) -> io::Result<()> {
    if *current != next {
        conn.send(crate::armor::UPDATE_ATTRIBUTES, &next.packet(id, registry)?)?;
        *current = next;
    }
    Ok(())
}

struct TabState {
    listed: bool,
    hat: bool,
    display: crate::play::roster::visibility::Display,
}

impl Default for TabState {
    fn default() -> Self {
        Self {
            listed: true,
            hat: false,
            display: Default::default(),
        }
    }
}

impl TabState {
    fn sync(
        &mut self,
        conn: &mut Socket,
        slot: &Slot,
        uuid: [u8; 16],
        visibility: &crate::play::roster::visibility::Visibility,
        hat: bool,
    ) -> io::Result<()> {
        let listed = slot.visibility.listed(uuid);
        let display = visibility.display();
        let mut flags = 0u8;
        if self.listed != listed {
            flags |= 8
        }
        if self.display.name != display.name {
            flags |= 32
        }
        if self.display.order != display.order {
            flags |= 64
        }
        if self.hat != hat {
            flags |= 0x80
        }
        if flags == 0 {
            return Ok(());
        }
        let mut data = vec![flags, 1];
        data.extend(uuid);
        if flags & 8 != 0 {
            data.push(listed as u8)
        }
        if flags & 32 != 0 {
            data.push(display.name.is_some() as u8);
            if let Some(component) = &display.name {
                data.extend_from_slice(component)
            }
        }
        if flags & 64 != 0 {
            put_varint(&mut data, display.order as usize)
        }
        if flags & 0x80 != 0 {
            data.push(hat as u8)
        }
        conn.send(71, &data)?;
        self.display = display;
        self.listed = listed;
        self.hat = hat;
        Ok(())
    }
}

struct TrackedTab {
    display_profile: Option<Arc<Profile>>,
    state: TabState,
    profile: [u8; 16],
    mode: GameMode,
}

// Player.DATA_SCORE_ID is the cumulative player score. Display-slot
// objectives (including below_name) have their own scoreboard packets.
// Login visibility is shared by the slot and all its peer snapshots. Keep
// the score available even when plugin inventory snapshots are disabled.
use crate::play::roster::visibility::Visibility;
use std::sync::{
    RwLock, Weak,
    atomic::{AtomicI32, Ordering},
};

static SCORES: RwLock<BTreeMap<usize, Weak<AtomicI32>>> = RwLock::new(BTreeMap::new());

#[derive(Default)]
pub(super) struct ScorePublisher(Option<(usize, Arc<AtomicI32>)>);

impl ScorePublisher {
    pub(super) fn publish(&mut self, login: &Visibility, score: i32) {
        let (_, value) = self.0.get_or_insert_with(|| {
            let key = std::ptr::from_ref(login).addr();
            let value = Arc::new(AtomicI32::new(score));
            SCORES.write().unwrap().insert(key, Arc::downgrade(&value));
            (key, value)
        });
        value.store(score, Ordering::Relaxed);
    }
}

impl Drop for ScorePublisher {
    fn drop(&mut self) {
        if let Some((key, value)) = &self.0 {
            let mut scores = SCORES.write().unwrap();
            if scores
                .get(key)
                .is_some_and(|v| std::ptr::eq(v.as_ptr(), Arc::as_ptr(value)))
            {
                scores.remove(key);
            }
        }
    }
}

#[derive(Default)]
struct ObserverScore {
    source: Weak<AtomicI32>,
    sent: i32,
}

impl ObserverScore {
    fn sync(&mut self, conn: &mut Socket, id: i32, login: &Visibility) -> io::Result<()> {
        let source = self.source.upgrade().or_else(|| {
            let key = std::ptr::from_ref(login).addr();
            self.source = SCORES.read().unwrap().get(&key)?.clone();
            self.source.upgrade()
        });
        let Some(source) = source else { return Ok(()) };
        let score = source.load(Ordering::Relaxed);
        if self.sent != score {
            let mut data = crate::drops::wire::header(id);
            data.extend([18, 1]); // INT (VarInt)
            put_varint(&mut data, score as u32 as usize);
            data.push(0xff);
            conn.send(crate::drops::wire::SET_ENTITY_DATA, &data)?;
            self.sent = score;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Tracked {
    score: ObserverScore,
    waypoint: Option<locator::Waypoint>,
    passives: crate::enchantments::Passives,
    armor: crate::armor::ArmorStats,
    profile: [u8; 16],
    shown: Option<movement::Movement>,
    equipment: super::roster::Equipment,
    command_attributes: Option<std::sync::Arc<[u8]>>,
    metadata: Metadata,
}

impl Tracked {
    fn unpair(&mut self, conn: &mut Socket, slot: &Slot, id: i32) -> io::Result<()> {
        if self.shown.take().is_some() {
            self.equipment = Default::default();
            self.command_attributes = None;
            self.metadata = Metadata::default();
            self.score = ObserverScore::default();
            self.armor = Default::default();
            self.passives = Default::default();
            remove(conn, id)?;
            slot.visibility.untrack(id, self.profile);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Tracker {
    own_tab: TabState,
    own_profile: Option<Arc<Profile>>,
    tab_roster: Option<Arc<TabRoster>>,
    tab_peers: BTreeMap<i32, TrackedTab>,
    peers: BTreeMap<i32, Tracked>,
    own_vehicle: Option<i32>,
    pub(super) boosts: boosts::Tracker,
    hide_players: bool,
    legacy_attack: bool,
    receiver: Option<locator::Receiver>,
    mob_waypoints: BTreeMap<[u8; 16], locator::Waypoint>,
}

fn spawn(
    conn: &mut Socket,
    registry: &RegistrySnapshot,
    id: i32,
    profile: [u8; 16],
    pose: Pose,
    motion: [f64; 3],
) -> io::Result<()> {
    let kind = registry
        .id("minecraft:entity_type", "minecraft:player")
        .ok_or_else(|| invalid("missing player type"))?;
    let entity = crate::auxiliary::EntityPose {
        pos: pose.pos,
        rotation: pose.rotation,
        grounded: pose.grounded,
        motion,
    };
    let data =
        crate::drops::wire::spawn_with_head(id, profile, entity, kind, movement::angles(pose)[0]);
    conn.send(1, &data)
}

fn remove(conn: &mut Socket, id: i32) -> io::Result<()> {
    let mut data = vec![1];
    put_varint(&mut data, id as usize);
    conn.send(78, &data)
}

impl Session<'_> {
    // Sweeps and partial blocks both set needsSync, but only a fresh,
    // unblocked hit calls markHurt and requires velocity for trackers and self.
    pub(super) fn tracked_motion(
        &mut self,
        velocity: [f64; 3],
        sync_velocity: bool,
    ) -> io::Result<()> {
        use crate::drops::wire;
        let packet = wire::motion(self.slot.id, velocity);
        self.slot.knockback(
            self.view.center,
            velocity,
            self.filter_velocity_packet,
            &packet,
            sync_velocity,
        );
        if sync_velocity {
            self.conn.send(wire::SET_ENTITY_MOTION, &packet)?;
        }
        Ok(())
    }

    pub(super) fn wake_animation(&mut self) -> io::Result<()> {
        // ServerPlayer.stopSleepInBed notifies trackers and self before
        // clearing the sleeping pose and teleporting out of bed.
        let mut data = Vec::with_capacity(6);
        put_varint(&mut data, self.slot.id as usize);
        data.push(0); // ClientboundAnimatePacket.WAKE_UP
        self.entity_event(2, &data)
    }

    pub(super) fn entity_event(&mut self, packet: u32, data: &[u8]) -> io::Result<()> {
        self.slot.entity_event(self.view.center, packet, data);
        self.conn.send(packet, data)
    }
}

impl Tracker {
    pub(super) fn shown(&self, id: i32) -> bool {
        self.peers.get(&id).is_some_and(|peer| peer.shown.is_some())
    }

    pub(super) fn player_riders(&self, me: i32) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.peers.iter()
            .filter(|(_, peer)| peer.shown.is_some())
            .filter_map(|(&id, peer)| Some((id, peer.metadata.vehicle?)))
            .chain(self.own_vehicle.map(|vehicle| (me, vehicle)))
    }

    pub(super) fn changed_world(&mut self, world: &World) {
        self.hide_players = world
            .visual_settings()
            .dont_track_players_in_entity_tracking;
        self.legacy_attack = world.combat_settings().restore_old_attack_delay_mechanics;
        self.receiver = None;
        self.mob_waypoints.clear();
        self.boosts = Default::default();
        self.peers.clear();
        self.own_vehicle = None;
    }

    pub(super) fn new(visuals: &Visuals, legacy_attack: bool) -> Self {
        Self {
            hide_players: visuals.dont_track_players_in_entity_tracking,
            legacy_attack,
            ..Self::default()
        }
    }

    pub(super) fn refresh_own_profile(
        &mut self,
        session: &mut Session<'_>,
        player: &mut Player,
    ) -> io::Result<()> {
        let profile = session.slot.display_profile();
        if self.own_profile == profile {
            return Ok(());
        }
        let listed = session.slot.visibility.listed(session.slot.profile_id);
        if let Some(profile) = &profile {
            tab_remove(session.conn, profile.id)?;
            let hat = hat_for(session.slot, session.slot.id);
            tab_entry(session.conn, profile, player.abilities.mode, listed, hat)?;
            self.own_tab = TabState {
                listed,
                hat,
                ..Default::default()
            };
            player.refresh_after_profile_change(session)?;
        }
        self.own_profile = profile;
        Ok(())
    }

    fn sync_tab(
        &mut self,
        conn: &mut Socket,
        slot: &Slot,
        chat: &mut chat::Chat<'_>,
        tab: Arc<TabRoster>,
    ) -> io::Result<()> {
        let changed = self
            .tab_roster
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &tab));
        for (id, old) in self.tab_peers.extract_if(.., |&id, old| {
            tab.get(&id).is_none_or(|peer| {
                !slot.sees_peer(id, &peer.visibility) || old.display_profile != peer.display_profile
            })
        }) {
            if tab.get(&id).is_some_and(|peer| peer.display_profile != old.display_profile)
                && let Some(tracked) = self.peers.get_mut(&id)
            {
                tracked.unpair(conn, slot, id)?;
            }
            tab_remove(conn, old.profile)?;
            chat.forget(old.profile);
        }
        for (&id, peer) in tab.iter() {
            if id == slot.id {
                continue;
            }
            let uuid = peer.profile.id;
            let (tracked, added) = match self.tab_peers.entry(id) {
                std::collections::btree_map::Entry::Occupied(entry) => (entry.into_mut(), false),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    if !slot.sees_peer(id, &peer.visibility) {
                        continue;
                    }
                    let listed = slot.visibility.listed(uuid);
                    let profile = peer.display_profile.as_deref().unwrap_or(&peer.profile);
                    let hat = hat_for(slot, id);
                    tab_entry(conn, profile, peer.mode, listed, hat)?;
                    (
                        entry.insert(TrackedTab {
                            display_profile: peer.display_profile.clone(),
                            state: TabState {
                                listed,
                                hat,
                                ..Default::default()
                            },
                            profile: uuid,
                            mode: peer.mode,
                        }),
                        true,
                    )
                }
            };
            if (changed || added)
                && let Some(key) = &peer.chat_session
            {
                chat.show_key(conn, uuid, key)?;
            }
            let hat = hat_for(slot, id);
            tracked.state.sync(conn, slot, uuid, &peer.visibility, hat)?;
            if tracked.mode != peer.mode {
                mode(conn, uuid, peer.mode)?;
                tracked.mode = peer.mode;
            }
        }
        self.tab_roster = Some(tab);
        Ok(())
    }

    pub(super) fn sync(
        &mut self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
        slot: &Slot,
        chat: &mut chat::Chat<'_>,
        visible: impl Fn(Pose) -> bool,
        armor: Option<&crate::armor::Armor>,
    ) -> io::Result<()> {
        let own_hat = hat_for(slot, slot.id);
        self.own_tab
            .sync(conn, slot, slot.profile_id, &slot.visibility, own_hat)?;
        if let Some(header) = slot.visibility.take_header() {
            conn.send(125, &header)?;
        }
        let hide_players = self.hide_players;
        let spectator = slot.spectator_view();
        // Pairing follows the viewer's camera and loaded chunk window.
        // Waypoints can still reach same-level players outside that window.
        let track_entity = |peer: &Peer, pose| {
            let watching = if spectator {
                peer.camera.is_some()
            } else {
                peer.mode == GameMode::Spectator
            };
            !hide_players && !watching && visible(pose)
        };
        let (tab, peers, updates) = slot.tracking_updates(track_entity, self.receiver.is_some());
        let mut events = Vec::new();
        // An owner edit can be followed by thawing or another write before
        // this viewer samples the roster. Deliver its metadata first and
        // use the resulting cache as the base for the current snapshot.
        for event in updates {
            match event.update {
                EntityUpdate::Metadata(change) => {
                    if let Some(peer) = self
                        .peers
                        .get_mut(&event.source)
                        .filter(|peer| peer.shown.is_some() && peers.contains_key(&event.source))
                    {
                        let mut next = peer.metadata;
                        change.apply(&mut next);
                        peer.metadata
                            .sync_fields(conn, event.source, next, Some(registry))?;
                    }
                }
                EntityUpdate::Packet(packet, data, knockback) => {
                    events.push((event.source, packet, data, knockback));
                }
            }
        }
        for (id, old) in self.peers.extract_if(.., |id, _| !peers.contains_key(id)) {
            if old.waypoint.is_some() {
                locator::disconnect(conn, old.profile)?;
            }
            if old.shown.is_some() {
                remove(conn, id)?;
                slot.visibility.untrack(id, old.profile);
            }
        }
        self.sync_tab(conn, slot, chat, tab)?;
        for (id, peer) in peers {
            let (pose, _) = peer.pose.expect("published tracking pose");
            let paired = self.tab_peers.contains_key(&id) && track_entity(&peer, pose);
            let tracked = self.peers.entry(id).or_insert_with(|| Tracked {
                profile: peer.profile.id,
                ..Default::default()
            });
            locator::sync(
                conn,
                self.receiver
                    .as_mut()
                    .filter(|_| self.tab_peers.contains_key(&id)),
                &mut tracked.waypoint,
                &peer,
                pose,
            )?;
            if !paired {
                tracked.unpair(conn, slot, id)?;
            } else {
                let previous = &mut tracked.shown;
                if previous.is_none() {
                    if !slot.visibility.track(id, tracked.profile) {
                        continue;
                    }
                    spawn(
                        conn,
                        registry,
                        id,
                        peer.profile.id,
                        pose,
                        peer.metadata.flight_motion.map(f64::from_bits),
                    )?;
                    if let Some((silent, no_gravity)) = slot.roster.entities().paired_physics(id)
                        && (silent || no_gravity)
                    {
                        conn.send(101, &physics_metadata(id, silent, no_gravity))?;
                    }
                }
                previous
                    .get_or_insert_with(|| movement::Movement::new(pose, peer.pose_tick))
                    .sync(id, pose, peer.pose_tick, |kind, data| conn.send(kind, data))?;
                if let Some(rockets) = peer.rockets {
                    self.boosts.observe(id, rockets);
                }
                let previous_block = tracked.metadata.blocking_sword;
                let old_attributes = tracked.metadata.attributes;
                let blocking = peer.metadata.blocking_sword;
                let mut next = peer.metadata;
                if peer.mode == GameMode::Spectator {
                    next.flags |= 1 << 5;
                }
                if let Some(body) = next.attributes.delta(
                    old_attributes,
                    id,
                    registry,
                    self.legacy_attack,
                    [tracked.equipment[0].as_ref(), peer.equipment[0].as_ref()],
                )? {
                    conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)?;
                    tracked.command_attributes = None;
                }
                if tracked.equipment != peer.equipment || previous_block != blocking {
                    // Ordinary equipment sends replace complete attributes.
                    // Replay any command bases after the gear modifiers.
                    tracked.command_attributes = None;
                    let mut data = Vec::new();
                    put_varint(&mut data, id as usize);
                    let mut changes = peer
                        .equipment
                        .iter()
                        .enumerate()
                        .filter(|(index, slot)| {
                            let hand = Some(*index as u8);
                            tracked.equipment[*index] != **slot
                                || (previous_block == hand) != (blocking == hand)
                        })
                        .peekable();
                    while let Some((slot, item)) = changes.next() {
                        let more = if changes.peek().is_some() { 0x80 } else { 0 };
                        data.push(slot as u8 | more);
                        crate::menu::write_hand_stack(
                            &mut data,
                            registry,
                            item.as_ref(),
                            blocking == Some(slot as u8),
                        )?;
                    }
                    conn.send(104, &data)?;
                    let mut inv: crate::menu::Inventory = std::array::from_fn(|_| None);
                    inv[0].clone_from(&peer.equipment[0]);
                    inv[36..40].clone_from_slice(&peer.equipment[2..]);
                    let effects = crate::enchantments::Passives::from_inventory(&inv, 0);
                    sync_passives(conn, registry, id, &mut tracked.passives, effects)?;
                    if let Some(tables) = armor
                        && tracked.equipment[2..] != peer.equipment[2..]
                    {
                        let next = tables.stats(&inv, registry)?;
                        sync_armor(conn, registry, id, &mut tracked.armor, next)?;
                    }
                    tracked.equipment = peer.equipment;
                }
                // The client reads the stack in the selected hand when it
                // receives the use bit. Pair equipment before living flags.
                tracked
                    .metadata
                    .sync_fields(conn, id, next, Some(registry))?;
                tracked.score.sync(conn, id, &peer.visibility)?;
                if let Some(packet) = peer.command_attributes
                    && !tracked
                        .command_attributes
                        .as_ref()
                        .is_some_and(|old| std::sync::Arc::ptr_eq(old, &packet))
                {
                    conn.send(crate::armor::UPDATE_ATTRIBUTES, &packet)?;
                    tracked.command_attributes = Some(packet);
                }
            }
        }
        self.own_vehicle = slot.current_vehicle();
        for (source, packet, data, knockback) in events {
            let Some(movement) = self
                .peers
                .get_mut(&source)
                .and_then(|peer| peer.shown.as_mut())
            else {
                continue;
            };
            if let Some(update) = knockback {
                // A newer owner tick can arrive while synchronizing other
                // peers. Read after dequeue so a delayed hit cannot rewind it.
                if let Some((pose, tick)) = slot.tracked_pose(source)
                    && visible(pose)
                {
                    movement.knockback(source, pose, tick, update, &data, |kind, data| {
                        conn.send(kind, data)
                    })?;
                }
            } else {
                conn.send(packet, &data)?;
            }
        }
        Ok(())
    }
}

#[test]
fn active_hand_metadata_tracks_mainhand_use_and_offhand_shield_release() -> io::Result<()> {
    use crate::consumption::Hand;

    let visuals = Visuals::default();
    let mut player = Player::default();
    for (hand, using, stopped) in [(Hand::Main, 0x01, 0), (Hand::Off, 0x03, 0x02)] {
        // Preserve the spin bit alongside item use.
        player.life.flags = 0x04;
        let idle = player.metadata(&visuals);
        player.life.flags = hand.living_flags(player.life.flags, true);
        let active = player.metadata(&visuals);
        assert_eq!(active.blocking_sword, None);
        assert_eq!(idle.delta(5, active, None)?, [5, 8, 0, using | 4, 0xff]);

        player.life.flags = hand.living_flags(player.life.flags, false);
        let released = player.metadata(&visuals);
        assert_eq!(
            active.delta(5, released, None)?,
            [5, 8, 0, stopped | 4, 0xff]
        );
    }
    Ok(())
}

#[test]
fn crawling_metadata_uses_swimming_pose_without_the_swimming_flag() -> io::Result<()> {
    let visuals = Visuals::default();
    let mut player = Player::default();
    let standing = player.metadata(&visuals);
    player.motion.stance = Stance::Swimming;
    let crawling = player.metadata(&visuals);
    assert_eq!(standing.delta(5, crawling, None)?, [5, 6, 20, 3, 0xff]);
    player.motion.swimming = true;
    let swimming = player.metadata(&visuals);
    assert_eq!(crawling.delta(5, swimming, None)?, [5, 0, 0, 0x10, 0xff]);
    assert_eq!(crawling.delta(5, standing, None)?, [5, 6, 20, 0, 0xff]);
    Ok(())
}

#[test]
fn sleeping_metadata_encodes_the_head_and_clears_it_on_wake() {
    let awake = Metadata::default();
    let asleep = Metadata {
        stance: Stance::Sleeping,
        sleeping_pos: Some([42, 64, 40]),
        ..awake
    };
    assert_eq!(
        awake.delta(300, asleep, None).unwrap(),
        [
            0xac, 2, 6, 20, 2, 14, 11, 1, 0, 0, 10, 128, 0, 2, 128, 64, 0xff
        ]
    );
    assert_eq!(
        asleep.delta(300, awake, None).unwrap(),
        [0xac, 2, 6, 20, 0, 14, 11, 0, 0xff]
    );
}

#[test]
fn player_visual_fire_does_not_ignite_and_physics_metadata_can_clear() {
    let mut player = Player::default();
    let visuals = Visuals::default();
    player.life.controls.visual_fire = Some(true);
    let shown = player.metadata(&visuals);
    assert!(!shown.on_fire && shown.flags & 1 != 0);
    player.life.exposure.fire = 20;
    player.life.controls.visual_fire = Some(false);
    let hidden = player.metadata(&visuals);
    assert!(hidden.on_fire && hidden.flags & 1 == 0);
    assert_eq!(physics_metadata(1, true, true), [1, 4, 8, 1, 5, 8, 1, 255]);
    assert_eq!(physics_metadata(1, false, false), [1, 4, 8, 0, 5, 8, 0, 255]);
}

#[test]
fn visual_options_mask_only_the_matching_effects_fire_flag() {
    let resistant = Visuals {
        hide_flames_on_entities_with_fire_resistance: true,
        ..Default::default()
    };
    let invisible = Visuals {
        hide_flames_on_entities_with_invisibility: true,
        ..Default::default()
    };
    for (kind, hide, show, flags) in [
        (Kind::FireResistance, &resistant, &invisible, 8),
        (Kind::Invisibility, &invisible, &resistant, 8 | 32),
    ] {
        let mut player = Player::default();
        player.motion.sprint = true;
        player.life.exposure.fire = 40;
        player
            .life
            .effects
            .drink(&[crate::brewing::Effect {
                effect: kind.name().into(),
                duration: 100,
                amplifier: 0,
                ambient: false,
                visible: true,
                icon: true,
                instant: false,
            }])
            .unwrap();
        assert_eq!(player.metadata(hide).flags, flags);
        assert_eq!(player.metadata(show).flags, flags | 1);
        assert_eq!(player.life.exposure.fire, 40);
    }
}

#[test]
fn hidden_glowing_expires_independently_of_darkness_after_login() -> io::Result<()> {
    use crate::effects::{Details, Event};
    use crate::player_data::{PlayerData, PlayerPose};
    let mut p = Player::default();
    let hidden = Details {
        duration: 1,
        amplifier: 0,
        ambient: false,
        visible: false,
        icon: false,
    };
    p.life.effects.give(Kind::Glowing, hidden)?;
    p.life.effects.give(
        Kind::Darkness,
        Details {
            duration: 40,
            ..hidden
        },
    )?;
    let mut save = PlayerData::new_creative("Glow", [1; 16], PlayerPose::default())?;
    save.set_active_effects(&p.life.effects)?;
    assert!(save.as_nbt().get("Glowing").is_none());
    p.life.effects = save.active_effects()?;
    p.motion.sprint = true;
    let visuals = Visuals::default();
    let both = p.metadata(&visuals);
    assert_eq!(both.flags, 8 | 64);
    assert!(both.particles.kinds[0].is_none());
    assert_eq!(p.life.effects.tick(1), [Event::Removed(Kind::Glowing)]);
    assert!(!p.life.effects.mobility_restricted());
    assert_eq!(p.life.effects.level(Kind::Darkness), 1);
    let after = p.metadata(&visuals);
    assert_eq!(both.delta(4, after, None)?, [4, 0, 0, 8, 0xff]);
    Ok(())
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn darkness_blends_on_add_and_observers_get_particles() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut p = Player::default();
    p.life.effects.give(
        Kind::Darkness,
        crate::effects::Details {
            duration: 40,
            amplifier: 1,
            ambient: false,
            visible: true,
            icon: true,
        },
    )?;
    let effect = p.life.effects.get(Kind::Darkness).unwrap();
    // The client handles Darkness's 22-tick blend. A restore/update skips it.
    assert_eq!(effect.packet(4, &registry, true)?.last(), Some(&14));
    assert_eq!(effect.packet(4, &registry, false)?.last(), Some(&6));
    let meta = p.metadata(&Visuals::default());
    let mut expected = vec![4, 10, 17, 1];
    let particle = registry
        .id("minecraft:particle_type", "minecraft:entity_effect")
        .unwrap();
    put_varint(&mut expected, particle as usize);
    expected.extend((2696993u32 | 255 << 24).to_be_bytes());
    expected.push(0xff);
    assert_eq!(
        Metadata::default().delta(4, meta, Some(&registry))?,
        expected
    );
    Ok(())
}

#[test]
fn player_glowing_tag_survives_clearing_active_effects() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::player_data::{PlayerData, PlayerPose};
    let mut tag = PlayerData::new_creative("Glow", [1; 16], PlayerPose::default())?.into_nbt();
    tag.insert("Glowing", Tag::Byte(1));
    let mut data = PlayerData::from_nbt(tag, [1; 16])?;
    let mut player = Player::default();
    player.life.glowing_tag = data.glowing_tag()?;
    player.life.effects.give(
        Kind::Glowing,
        crate::effects::Details {
            duration: 20,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        },
    )?;
    player.life.effects.clear();
    data.set_active_effects(&player.life.effects)?;
    data.set_glowing_tag(player.life.glowing_tag);
    assert_eq!(data.as_nbt().get("Glowing"), Some(&Tag::Byte(1)));
    assert_eq!(player.metadata(&Visuals::default()).flags, 64);
    data.set_glowing_tag(false);
    assert!(data.as_nbt().get("Glowing").is_none());
    let mut invalid = data.into_nbt();
    invalid.insert("Glowing", Tag::Int(1));
    assert!(
        PlayerData::from_nbt(invalid, [1; 16])?
            .glowing_tag()
            .is_err()
    );
    Ok(())
}

#[test]
fn player_observer_score_pairs_changes_resets_and_re_pairs() -> io::Result<()> {
    let login = Visibility::default();
    let mut publisher = ScorePublisher::default();
    let mut observer = ObserverScore::default();
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut player = Player::default();
    player.experience.give(155);
    for score in [player.experience.score, 155, -1, 0, 42] {
        publisher.publish(&login, score);
        observer.sync(&mut conn, 5, &login)?;
    }
    ObserverScore::default().sync(&mut conn, 5, &login)?;
    let transport::Transport::Memory(bytes) = conn.stream() else {
        unreachable!()
    };
    let mut input = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    for value in [
        &[0x9b, 1][..],
        &[255, 255, 255, 255, 15],
        &[0],
        &[42],
        &[42],
    ] {
        let packet = input.receive()?;
        assert_eq!(packet.id, crate::drops::wire::SET_ENTITY_DATA);
        assert_eq!(packet.payload, [&[5, 18, 1][..], value, &[255]].concat());
    }
    assert!(input.receive().is_err());
    drop(publisher);
    assert!(observer.source.upgrade().is_none());
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn player_score_reaches_paired_observers_without_plugin_details() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let roster = Roster::default();
    let login = |name: &str, n| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: [n; 16],
                    properties: vec![],
                },
            )
            .map(Option::unwrap)
    };
    let actor = login("Actor", 1)?;
    let observer = login("Observer", 2)?;
    let settings = PlaySettings::default();
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let (view, _) = world.watch(CENTER)?;
    let mut source = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut session = Session::new(
        &mut source,
        &registry,
        &world,
        &actor,
        &time,
        &settings,
        view,
    );
    let mut player = Player::default();
    let mut mobs = super::mobs::Tracker::default();
    player.experience.score = 32;
    session.publish(&player);
    mobs.sync(&mut session, &player)?;
    let start = std::time::Instant::now();
    while observer.tracked_pose(actor.id).is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(roster.entities().details(actor.id).is_none());
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut tracker = Tracker::default();
    let mut chat = chat::Chat::new(&settings);
    for (visible, score) in [
        (true, 32),
        (true, 32),
        (true, 49),
        (false, 55),
        (true, 55),
        (true, 0),
    ] {
        player.experience.score = score;
        mobs.sync(&mut session, &player)?;
        tracker.sync(
            &mut conn,
            &registry,
            &observer,
            &mut chat,
            |_| visible,
            None,
        )?;
    }
    let transport::Transport::Memory(bytes) = conn.stream() else {
        unreachable!()
    };
    let mut input = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    let mut header = crate::drops::wire::header(actor.id);
    header.extend([18, 1]);
    let mut seen = Vec::new();
    while let Ok(packet) = input.receive() {
        if packet.id == crate::drops::wire::SET_ENTITY_DATA && packet.payload.starts_with(&header) {
            seen.push(packet.payload[header.len()]);
        }
    }
    assert_eq!(seen, [32, 49, 55, 0]);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn tracking_veto_suppresses_player_spawn_until_allowed() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let veto = Arc::new(AtomicBool::new(true));
    let mut roster = Roster::default();
    roster.player_notice_events = Some(Arc::new({
        let veto = veto.clone();
        move |_, notice| {
            if veto.load(Ordering::Relaxed) {
                notice.cancel_tracking();
            }
        }
    }));
    let login = |name, uuid| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: String::from(name),
                    id: [uuid; 16],
                    properties: vec![],
                },
            )
            .map(Option::unwrap)
    };
    let actor = login("Actor", 1)?;
    let viewer = login("Viewer", 2)?;
    actor.stage(
        world.spawn(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while viewer.tracked_pose(actor.id).is_none() {
        assert!(Instant::now() < deadline, "actor did not publish its pose");
        std::thread::sleep(Duration::from_millis(5));
    }

    let mut tracker = Tracker::default();
    let settings = PlaySettings::default();
    let mut chat = chat::Chat::new(&settings);
    let entities = roster.entities();
    let header = crate::drops::wire::header(actor.id);
    for allowed in [false, true] {
        veto.store(!allowed, Ordering::Relaxed);
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        tracker.sync(&mut conn, &registry, &viewer, &mut chat, |_| true, None)?;
        let transport::Transport::Memory(bytes) = conn.stream() else {
            unreachable!()
        };
        let mut input = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
        let mut spawned = false;
        while let Ok(packet) = input.receive() {
            spawned |=
                packet.id == crate::drops::wire::ADD_ENTITY && packet.payload.starts_with(&header);
        }
        assert_eq!(spawned, allowed);
        assert_eq!(
            entities.tracks(viewer.id, actor.id, actor.profile_id),
            allowed
        );
    }
    drop((viewer, actor));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn live_profile_replacement_resends_player_info_and_pairs_only_visible_viewers() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let roster = Roster::default();
    let login = |name: &str, id| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: [id; 16],
                    properties: vec![],
                },
            )
            .map(Option::unwrap)
    };
    let actor = login("Actor", 1)?;
    let viewer = login("Viewer", 2)?;
    let hidden = login("Hidden", 3)?;
    actor.stage(
        world.spawn(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while viewer.tracked_pose(actor.id).is_none() {
        assert!(Instant::now() < deadline, "actor did not publish its pose");
        std::thread::sleep(Duration::from_millis(5));
    }
    let entities = roster.entities();
    assert!(entities.set_visibility_inverted(hidden.id, actor.id, true));
    let settings = PlaySettings::default();
    let mut tracker = Tracker::default();
    let mut hidden_tracker = Tracker::default();
    let mut chat = chat::Chat::new(&settings);
    let mut hidden_chat = chat::Chat::new(&settings);
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    tracker.sync(&mut conn, &registry, &viewer, &mut chat, |_| true, None)?;
    hidden_tracker.sync(
        &mut conn,
        &registry,
        &hidden,
        &mut hidden_chat,
        |_| true,
        None,
    )?;
    assert!(entities.tracks(viewer.id, actor.id, actor.profile_id));
    assert!(!entities.tracks(hidden.id, actor.id, actor.profile_id));

    let profile = Profile {
        name: "Replacement".into(),
        id: [4; 16],
        properties: vec![crate::protocol::online::ProfileProperty {
            name: "textures".into(),
            value: "replacement-value".into(),
            signature: Some("replacement-signature".into()),
        }],
    };
    assert!(entities.set_display_profile(actor.id, profile.clone()));
    let mut expected_profile = profile;
    expected_profile.id = actor.profile_id;
    assert_eq!(actor.display_profile().as_deref(), Some(&expected_profile));

    let mut expected = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    tab_entry(&mut expected, &expected_profile, GameMode::Survival, true, false)?;
    let transport::Transport::Memory(bytes) = expected.stream() else {
        unreachable!()
    };
    let expected_info = Connection::new(io::Cursor::new(bytes.get_ref().clone())).receive()?;
    for (slot, tracker, chat, paired) in [
        (&viewer, &mut tracker, &mut chat, true),
        (&hidden, &mut hidden_tracker, &mut hidden_chat, false),
    ] {
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        tracker.sync(&mut conn, &registry, slot, chat, |_| true, None)?;
        let transport::Transport::Memory(bytes) = conn.stream() else {
            unreachable!()
        };
        let mut packets = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
        let mut entity = crate::drops::wire::header(actor.id);
        let mut entity_removal = vec![1];
        entity_removal.extend(&entity);
        entity.extend(actor.profile_id);
        let mut profile_removal = vec![1];
        profile_removal.extend(actor.profile_id);
        let mut events = Vec::new();
        while let Ok(packet) = packets.receive() {
            if (packet.id == 78 && packet.payload == entity_removal)
                || (packet.id == 70 && packet.payload == profile_removal)
                || (packet.id == expected_info.id && packet.payload == expected_info.payload)
                || (packet.id == crate::drops::wire::ADD_ENTITY
                    && packet.payload.starts_with(&entity))
            {
                events.push(packet.id);
            }
        }
        if paired {
            assert_eq!(
                events,
                [78, 70, expected_info.id, crate::drops::wire::ADD_ENTITY]
            );
        } else {
            assert!(events.is_empty());
        }
        assert_eq!(entities.tracks(slot.id, actor.id, actor.profile_id), paired);
    }
    drop((viewer, hidden, actor));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn initial_tab_entry_includes_hat_bit_in_action_order() -> io::Result<()> {
    let profile = Profile {
        name: "Hatter".into(),
        id: [7; 16],
        properties: Vec::new(),
    };
    for hat in [false, true] {
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        tab_entry(&mut conn, &profile, GameMode::Survival, true, hat)?;
        let transport::Transport::Memory(bytes) = conn.stream() else {
            unreachable!()
        };
        let packet = Connection::new(io::Cursor::new(bytes.get_ref().clone())).receive()?;
        assert_eq!(packet.id, 71);
        // Mask carries UPDATE_HAT (bit 7) alongside add/game-mode/listed.
        assert_eq!(packet.payload[0], 0b1000_1101);
        assert_eq!(packet.payload[1], 1);
        // UPDATE_HAT is the last action, serialized after list order.
        assert_eq!(packet.payload.last(), Some(&(hat as u8)));
    }
    Ok(())
}

#[test]
fn tab_sync_emits_hat_only_update_on_change() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let mut roster = Roster::default();
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Hatter".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let uuid = slot.profile_id;
    let mut state = TabState::default();
    for (hat, expected) in [
        (true, Some([0x80, 1][..].to_vec())),
        (true, None),
        (false, Some([0x80, 1][..].to_vec())),
    ] {
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        state.sync(&mut conn, &slot, uuid, &slot.visibility, hat)?;
        let transport::Transport::Memory(bytes) = conn.stream() else {
            unreachable!()
        };
        let mut input = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
        match expected {
            Some(flags) => {
                let packet = input.receive()?;
                assert_eq!(packet.id, 71);
                let body = [flags.as_slice(), &uuid[..], &[hat as u8]].concat();
                assert_eq!(packet.payload, body);
                assert!(input.receive().is_err());
            }
            None => assert!(input.receive().is_err()),
        }
    }
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
