//! Per-viewer throwable tracking, including impacts between polls.
mod eyes;
mod fangs;
mod ominous;
mod splash;

use super::movement::{delta, position_changed, relative};
use super::*;
use crate::auxiliary::EntityPose;
use crate::brewing::Brewing;
use crate::drops::wire;
use crate::thrown::{Kind as ThrownKind, Thrown};
use std::collections::btree_map::Entry;

pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, Seen>,
    eyes: BTreeMap<i32, ([u8; 16], Flight<4>)>,
    fangs: BTreeMap<i32, ([u8; 16], bool)>,
    ominous: BTreeMap<i32, [u8; 16]>,
    ready: bool,
    filter_velocity: bool,
    strip_lore: bool,
    range: crate::config::TrackingRange,
}

impl crate::play::game::boost::Rocket {
    // Player boosts already publish a snapshot for viewers. The launch
    // random stream is seeded by UUID, so the same rolls recover the fuse.
    pub(in crate::play) fn checkpoint(
        &self,
        owner: i32,
        uuid: [u8; 16],
        local: impl FnOnce(crate::region::ChunkPos) -> bool,
    ) -> Option<Thrown> {
        if self.exploded || !local(self.pose.chunk()) {
            return None;
        }
        let lifetime = Thrown::boost_lifetime(self.uuid, &self.item);
        let mut shot = Thrown::firework(
            self.id,
            self.uuid,
            owner,
            (*self.item).clone(),
            self.pose,
            lifetime,
        )
        .ok()?;
        shot.ticks = self.age;
        shot.attached_to = Some(uuid);
        shot.attached_id = owner;
        Some(shot)
    }
}

struct Seen {
    uuid: [u8; 16],
    // None remembers a retired projectile only while the owner retains its hit.
    flight: Option<Flight<10>>,
    arrow: ArrowData,
    attached_id: i32,
}

pub(super) struct Flight<const INTERVAL: u32> {
    base: EntityPose,
    ticks: i32,
    delay: u32,
    impulse_revision: u32,
    track_deltas: bool,
}

impl Tracker {
    pub(in crate::play::game) fn shown(&self, id: i32) -> bool {
        self.known
            .get(&id)
            .is_some_and(|known| known.flight.is_some())
    }

    pub(in crate::play::game) fn new(
        filter_velocity: bool,
        strip_lore: bool,
        range: crate::config::TrackingRange,
    ) -> Self {
        Self {
            known: BTreeMap::new(),
            eyes: BTreeMap::new(),
            fangs: BTreeMap::new(),
            ominous: BTreeMap::new(),
            ready: false,
            filter_velocity,
            strip_lore,
            range,
        }
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        shots: &[Thrown],
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.ready = false;
            return Ok(());
        }
        self.sync_eyes(session, player)?;
        self.sync_fangs(session, player)?;
        self.sync_ominous(session, player)?;
        self.sample(
            session.registry,
            session.world.brewing().map(Arc::as_ref),
            session.stream.tracking(
                session.view.anchor(),
                session.send_distance(),
                &session.revisions,
            ),
            (session.slot.id, player.pose.pos),
            shots,
            |shot| hidden.contains(&shot.uuid),
            |kind, data| session.conn.send(kind, data),
        )
    }

    fn sample<'a>(
        &mut self,
        registry: &RegistrySnapshot,
        brewing: Option<&Brewing>,
        area: impl Into<world::TrackingView<'a>>,
        (viewer, position): (i32, [f64; 3]),
        shots: &[Thrown],
        hidden: impl Fn(&Thrown) -> bool,
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let view = area.into();
        let visible = |shot: &Thrown| {
            !hidden(shot) && view.visible(shot.pose.chunk())
                && self
                    .range
                    .contains(position, shot.pose.pos, view.radius as u8)
        };
        let snapshot: BTreeMap<_, _> = shots
            .iter()
            // Level events have a larger audience than tracked entities.
            .filter(|s| visible(s) || (s.kind.has_level_event() && s.hit.is_some()))
            .map(|s| (s.id, s))
            .collect();
        let initial = !self.ready;
        self.ready = true;
        for (id, seen) in self.known.extract_if(.., |id, seen| {
            (initial && seen.flight.is_some())
                || snapshot.get(id).is_none_or(|s| s.uuid != seen.uuid || (seen.flight.is_some() && hidden(s)))
        }) {
            if seen.flight.is_some() {
                send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
            }
        }
        for (id, shot) in snapshot {
            let hit = shot.hit.is_some();
            let collector = match (shot.kind, shot.hit) {
                (ThrownKind::Arrow(arrow), Some(crate::thrown::Hit::Entity(player)))
                    if arrow.embedded || arrow.returning =>
                {
                    Some(player)
                }
                _ => None,
            };
            let (seen, fresh) = match self.known.entry(id) {
                Entry::Vacant(entry) => {
                    // Don't replay a stranger's old impact on login or respawn.
                    let stale = collector.is_some() || hit && initial && shot.owner != viewer;
                    let flight = if stale || !visible(shot) {
                        None
                    } else {
                        Some(Flight::pair(
                            registry,
                            shot,
                            brewing,
                            self.strip_lore,
                            &mut send,
                        )?)
                    };
                    let seen = entry.insert(Seen {
                        uuid: shot.uuid,
                        arrow: ArrowData::read(shot, brewing),
                        attached_id: shot.attached_id,
                        flight,
                    });
                    (seen, !stale)
                }
                Entry::Occupied(entry) => (entry.into_mut(), false),
            };
            if hit {
                let paired = seen.flight.take().is_some();
                if !paired && !fresh {
                    continue;
                }
                match shot.kind {
                    ThrownKind::Splash | ThrownKind::Lingering | ThrownKind::Experience => {
                        splash::impact(shot, brewing, position, &mut send)?;
                    }
                    ThrownKind::Firework { .. } => {
                        let mut body = id.to_be_bytes().to_vec();
                        body.push(17); // FIREWORKS_EXPLODE
                        send(crate::armor::ENTITY_EVENT, &body)?;
                    }
                    ThrownKind::Egg | ThrownKind::Snowball => {
                        // EntityEvent.DEATH makes the client emit item particles.
                        let mut body = id.to_be_bytes().to_vec();
                        body.push(3);
                        send(crate::armor::ENTITY_EVENT, &body)?;
                    }
                    // ThrownEnderpearl calls Level.addParticle for portals.
                    // On ServerLevel that method is empty. Only discard is sent.
                    // DragonFireball's level event is queued by the owner.
                    ThrownKind::Arrow(_)
                    | ThrownKind::Pearl
                    | ThrownKind::Spit
                    | ThrownKind::WindCharge
                    | ThrownKind::BreezeWindCharge
                    | ThrownKind::DragonFireball
                    | ThrownKind::LargeFireball { .. }
                    | ThrownKind::WitherSkull { .. }
                    | ThrownKind::SmallFireball { .. } => {}
                }
                if paired {
                    if let Some(player) = collector {
                        send(
                            crate::drops::TAKE_ITEM_ENTITY,
                            &wire::collect(id, player, 1),
                        )?;
                    }
                    send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
                }
            } else if let Some(flight) = &mut seen.flight {
                if matches!(shot.kind, ThrownKind::Arrow(_)) {
                    let arrow = ArrowData::read(shot, brewing);
                    if seen.arrow.coated && !arrow.coated {
                        let mut event = id.to_be_bytes().to_vec();
                        event.push(0); // Arrow.EVENT_POTION_PUFF
                        send(crate::armor::ENTITY_EVENT, &event)?;
                    }
                    flight.update_inner(
                        id,
                        shot.pose,
                        shot.ticks,
                        shot.impulse_revision,
                        (self.filter_velocity, Some(arrow != seen.arrow)),
                        &mut send,
                    )?;
                    let data = arrow.packet(id, seen.arrow);
                    if !data.is_empty() {
                        send(wire::SET_ENTITY_DATA, &data)?;
                    }
                    seen.arrow = arrow;
                    continue;
                }
                if seen.attached_id != shot.attached_id {
                    let mut data = wire::header(id);
                    data.extend([9, 19]);
                    crate::protocol::put_varint(
                        &mut data,
                        if shot.attached_id == 0 {
                            0
                        } else {
                            shot.attached_id as usize + 1
                        },
                    );
                    data.push(0xff);
                    send(wire::SET_ENTITY_DATA, &data)?;
                    seen.attached_id = shot.attached_id;
                }
                let hurting = shot.kind.hurting();
                if flight.ticks < 2 && burning(shot) {
                    send(wire::SET_ENTITY_DATA, &flames(shot.id))?;
                }
                flight.update(
                    id,
                    shot.pose,
                    shot.ticks,
                    shot.impulse_revision,
                    self.filter_velocity && !hurting,
                    &mut |kind, data| {
                        if hurting && kind == wire::SET_ENTITY_MOTION {
                            // ServerEntity bundles power with velocity before
                            // the Canvas velocity filter for hurting projectiles.
                            const PROJECTILE_POWER: u32 = 138;
                            let mut power = wire::header(id);
                            power.extend(shot.acceleration_power.to_be_bytes());
                            send(0, &[])?;
                            send(kind, data)?;
                            send(PROJECTILE_POWER, &power)?;
                            send(0, &[])
                        } else {
                            send(kind, data)
                        }
                    },
                )?;
            }
        }
        Ok(())
    }
}

// AbstractHurtingProjectile ignites after baseTick. The shared fire flag
// is then synchronized on the following tick. Fireball's fire charge is
// already the default entity-data value, unlike ThrowableItemProjectile.
fn burning(shot: &Thrown) -> bool {
    matches!(
        shot.kind,
        ThrownKind::SmallFireball { .. } | ThrownKind::LargeFireball { .. }
    ) && shot.ticks >= 2
}

fn flames(id: i32) -> Vec<u8> {
    let mut data = wire::header(id);
    data.extend([0, 0, 1, 0xff]);
    data
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ArrowData {
    burning: bool,
    embedded: bool,
    flags: u8,
    pierce: u8,
    loyalty: u8,
    foil: bool,
    color: Option<i32>,
    coated: bool,
}

impl ArrowData {
    fn read(shot: &Thrown, brewing: Option<&Brewing>) -> Self {
        let ThrownKind::Arrow(arrow) = shot.kind else {
            return Self::default();
        };
        Self {
            burning: arrow.fire > 0,
            embedded: arrow.embedded,
            flags: u8::from(arrow.critical) | (u8::from(arrow.returning) << 1),
            pierce: arrow.pierce,
            loyalty: shot.loyalty(),
            foil: arrow.trident
                && matches!(shot.item.components().get(crate::enchantments::ACTIVE), Some(crate::nbt::Tag::Compound(levels)) if !levels.is_empty()),
            color: crate::thrown::coating::color(
                &shot.item,
                arrow.stray,
                arrow.bogged,
                arrow.parched,
                brewing,
            ),
            coated: crate::thrown::coating::decays(
                &shot.item,
                arrow.stray || arrow.bogged || arrow.parched,
            ),
        }
    }

    fn packet(self, id: i32, previous: Self) -> Vec<u8> {
        if self == previous {
            return Vec::new();
        }
        let mut data = wire::header(id);
        let start = data.len();
        if self.burning != previous.burning {
            data.extend([0, 0, self.burning.into()]);
        }
        if self.flags != previous.flags {
            data.extend([8, 0, self.flags]);
        }
        if self.pierce != previous.pierce {
            data.extend([9, 0, self.pierce]);
        }
        if self.embedded != previous.embedded {
            data.extend([10, 8, self.embedded.into()]);
        }
        if self.loyalty != previous.loyalty {
            data.extend([11, 0, self.loyalty]);
        }
        if self.foil != previous.foil {
            data.extend([12, 8, u8::from(self.foil)]);
        }
        if self.color != previous.color {
            data.extend([11, 1]);
            crate::protocol::put_varint(&mut data, self.color.unwrap_or(-1) as u32 as usize);
        }
        if data.len() == start {
            return Vec::new();
        }
        data.push(0xff);
        data
    }
}

impl Flight<10> {
    fn pair(
        registry: &RegistrySnapshot,
        shot: &Thrown,
        brewing: Option<&Brewing>,
        strip_lore: bool,
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<Self> {
        let kind = registry
            .id("minecraft:entity_type", shot.kind.id())
            .ok_or_else(|| invalid("missing thrown entity type"))?;
        let spawn = wire::spawn_with_data(shot.id, shot.uuid, shot.pose, kind, 0, shot.owner);
        // ThrowableItemProjectile.setItem stores a fresh one-item copy, even
        // for the default item. Blue and brown eggs share the egg entity ID.
        let mut data = Vec::new();
        if matches!(shot.kind, ThrownKind::Arrow(_)) {
            data = ArrowData::read(shot, brewing).packet(shot.id, ArrowData::default());
        } else if matches!(shot.kind, ThrownKind::WitherSkull { dangerous: true }) {
            data = wire::header(shot.id);
            data.extend([8, 8, 1, 0xff]); // WitherSkull.DATA_DANGEROUS, BOOLEAN
        } else if shot.kind.has_fireball_item() {
            let custom = shot.item.id != "minecraft:fire_charge" || shot.item.has_components();
            if custom || burning(shot) {
                data = wire::header(shot.id);
                if burning(shot) {
                    data.extend([0, 0, 1]);
                }
                if custom {
                    data.extend([8, 7]); // Fireball.DATA_ITEM_STACK, ITEM_STACK
                    crate::menu::write_stack_filtered(
                        &mut data,
                        registry,
                        Some(&shot.item),
                        strip_lore,
                    )?;
                }
                data.push(0xff);
            }
        } else if !shot.kind.hurting() && shot.kind != ThrownKind::Spit {
            data = wire::header(shot.id);
            data.extend([8, 7]); // DATA_ITEM_STACK, ITEM_STACK
            crate::menu::write_stack_filtered(&mut data, registry, Some(&shot.item), strip_lore)?;
            if shot.attached_id > 0 {
                data.extend([9, 19]); // DATA_ATTACHED_TO_TARGET, OPTIONAL_UNSIGNED_INT
                crate::protocol::put_varint(&mut data, shot.attached_id as usize + 1);
            }
            if shot.shot_at_angle {
                data.extend([10, 8, 1]); // FireworkRocketEntity.DATA_SHOT_AT_ANGLE
            }
            data.push(0xff);
        }
        send(0, &[])?;
        send(wire::ADD_ENTITY, &spawn)?;
        if !data.is_empty() {
            send(wire::SET_ENTITY_DATA, &data)?;
        }
        send(0, &[])?;
        send(
            wire::ENTITY_POSITION_SYNC,
            &wire::position(shot.id, shot.pose),
        )?;
        Ok(Self::projectile(
            shot.kind,
            shot.pose,
            shot.ticks,
            shot.impulse_revision,
        ))
    }

    fn projectile(kind: ThrownKind, pose: EntityPose, ticks: i32, revision: u32) -> Self {
        // EntityTypes.LLAMA_SPIT has updateInterval(10).dontTrackDeltas().
        Self {
            track_deltas: kind != ThrownKind::Spit,
            ..Self::new(pose, ticks, revision)
        }
    }
}

// Both throwable and falling entities use ServerEntity's ordinary
// non-passenger movement path with different EntityType update intervals.
impl<const INTERVAL: u32> Flight<INTERVAL> {
    pub(super) fn new(base: EntityPose, ticks: i32, impulse_revision: u32) -> Self {
        Self {
            base,
            ticks,
            impulse_revision,
            delay: 0,
            track_deltas: true,
        }
    }

    pub(super) fn update(
        &mut self,
        id: i32,
        pose: EntityPose,
        ticks: i32,
        impulse_revision: u32,
        filter: bool,
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.update_inner(id, pose, ticks, impulse_revision, (filter, None), send)
    }

    fn update_inner(
        &mut self,
        id: i32,
        pose: EntityPose,
        ticks: i32,
        impulse_revision: u32,
        (filter, arrow_dirty): (bool, Option<bool>),
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        // AbstractArrow has a 20-tick interval. ServerEntity sends both
        // position and rotation for every arrow update, even while embedded.
        let arrow = arrow_dirty.is_some();
        let interval = if arrow { 20 } else { INTERVAL };
        let frame = ticks as u32 / interval;
        let previous = self.ticks as u32 / interval;
        if frame <= previous
            && self.impulse_revision == impulse_revision
            && arrow_dirty != Some(true)
        {
            return Ok(());
        }
        // A push forces one early tracker pass, even within the same
        // ten-tick interval. The normal movement filter still applies.
        let sync_motion = self.track_deltas || self.impulse_revision != impulse_revision;
        self.impulse_revision = impulse_revision;
        self.ticks = ticks;
        self.delay += frame.saturating_sub(previous).max(1);
        let diff = self
            .base
            .motion
            .into_iter()
            .zip(pose.motion)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>();
        if sync_motion && (diff > 1.0e-7 || (diff > 0. && pose.motion == [0.; 3])) {
            self.base.motion = pose.motion;
            if !filter {
                send(wire::SET_ENTITY_MOTION, &wire::motion(id, pose.motion))?;
            }
        }
        let absolute = self.delay > 400 || pose.grounded != self.base.grounded;
        let moved = arrow
            || frame / (60 / INTERVAL) != previous / (60 / INTERVAL)
            || position_changed(self.base.pos, pose.pos);
        let angles = wire::angles(pose);
        let rotated = arrow || angles != wire::angles(self.base);
        let axes = moved.then(|| delta(self.base.pos, pose.pos)).flatten();
        if absolute || (moved && axes.is_none()) {
            send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
            self.base.pos = pose.pos;
            self.base.rotation = pose.rotation;
            self.base.grounded = pose.grounded;
            if absolute {
                self.delay = 0;
            }
        } else if moved || rotated {
            let (kind, data) = relative(id, pose.grounded, axes, rotated.then_some(angles));
            send(kind, &data)?;
            if moved {
                self.base.pos = pose.pos;
            }
            if rotated {
                self.base.rotation = pose.rotation;
            }
        }
        Ok(())
    }
}

#[test]
fn wind_charge_synchronizes_thrown_motion_once_before_the_next_interval() -> io::Result<()> {
    for filter in [false, true] {
        let mut pose = EntityPose::default();
        let mut flight = Flight::<10> {
            base: pose,
            ticks: 3,
            delay: 0,
            track_deltas: true,
            impulse_revision: 0,
        };
        let mut packets = Vec::new();
        let mut send = |kind, body: &[u8]| {
            packets.push((kind, body.to_vec()));
            Ok(())
        };
        pose.motion = [0.25, 0.35, -0.1];
        flight.update(1, pose, 4, 1, filter, &mut send)?;
        pose.motion[1] -= 0.03;
        flight.update(1, pose, 5, 1, filter, &mut send)?;
        assert_eq!(packets.len(), usize::from(!filter));
        if !filter {
            assert_eq!(
                packets[0],
                (wire::SET_ENTITY_MOTION, wire::motion(1, [0.25, 0.35, -0.1]))
            );
        }
        assert_eq!(flight.delay, 1);
    }
    Ok(())
}

#[test]
fn thrown_velocity_precedes_ten_tick_movement_and_respects_filtering() {
    for filter in [false, true] {
        let mut pose = EntityPose::default();
        let mut flight = Flight::<10> {
            base: pose,
            ticks: 0,
            impulse_revision: 0,
            delay: 0,
            track_deltas: true,
        };
        let mut packets = Vec::new();
        let mut send = |kind, _: &[u8]| {
            packets.push(kind);
            Ok(())
        };
        pose.motion[2] = 1.;
        pose.pos[2] = 4.;
        pose.rotation[1] = 12.;
        flight.update(1, pose, 9, 0, filter, &mut send).unwrap();
        assert_eq!(flight.base, EntityPose::default());
        flight.update(1, pose, 10, 0, filter, &mut send).unwrap();
        pose.pos[2] = 15.;
        flight.update(1, pose, 20, 0, filter, &mut send).unwrap();
        assert_eq!(flight.base, pose);
        if filter {
            assert_eq!(packets, [55, 35]);
        } else {
            assert_eq!(packets, [103, 55, 35]);
        }
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn short_throws_pair_once_with_owner_and_item_before_impact() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut rng = crate::random::XoroshiroRandomSource::new(19);
    let pose = EntityPose::default();
    for item in [
        "minecraft:snowball",
        "minecraft:egg",
        "minecraft:blue_egg",
        "minecraft:ender_pearl",
    ] {
        let mut tracker = Tracker::new(
            false,
            false,
            crate::config::TrackingRange {
                horizontal: 100,
                vertical: None,
            },
        );
        let mut shot = Thrown::launch(42, 300, Item::new(item, 1)?, pose, 1.62, &mut rng)?;
        shot.hit = Some(crate::thrown::Hit::Block([0, 1, 1], 2));
        let mut packets = Vec::new();
        let mut poll = |shots: &[Thrown]| {
            tracker.sample(
                &registry,
                None,
                pose.chunk(),
                (301, pose.pos),
                shots,
                |_| false,
                |kind, body| {
                    packets.push((kind, body.to_vec()));
                    Ok(())
                },
            )
        };
        poll(&[])?;
        poll(std::slice::from_ref(&shot))?;
        poll(std::slice::from_ref(&shot))?;
        poll(&[])?;
        let ids = packets.iter().map(|p| p.0).collect::<Vec<_>>();
        if item == "minecraft:ender_pearl" {
            assert_eq!(ids, [0, 1, 101, 0, 35, 78]);
            let mut entity = vec![42];
            entity.extend(shot.uuid);
            put_varint(
                &mut entity,
                registry.id("minecraft:entity_type", item).unwrap() as usize,
            );
            assert!(packets[1].1.starts_with(&entity));
        } else {
            assert_eq!(ids, [0, 1, 101, 0, 35, 34, 78]);
            assert_eq!(packets[5].1, [0, 0, 0, 42, 3]);
        }
        assert!(packets[1].1.ends_with(&[0, 0xac, 2]));
        let mut expected = vec![42, 8, 7, 1];
        put_varint(
            &mut expected,
            registry.id("minecraft:item", item).unwrap() as usize,
        );
        expected.extend([0, 0, 0xff]);
        assert_eq!(packets[2].1, expected);
        assert_eq!(packets.last().unwrap().1, [1, 42]);
    }
    Ok(())
}

#[test]
fn llama_spit_updates_position_at_ten_ticks_without_velocity_deltas() -> io::Result<()> {
    let mut tracker = Flight::<10>::projectile(ThrownKind::Spit, EntityPose::default(), 0, 0);
    let pose = EntityPose {
        pos: [1., 0., 0.],
        motion: [0.5, 0., 0.],
        ..Default::default()
    };
    let mut packets = Vec::new();
    for ticks in [9, 10] {
        tracker.update(1, pose, ticks, 0, false, &mut |kind, _| {
            packets.push(kind);
            Ok(())
        })?;
        assert_eq!(packets.len(), usize::from(ticks == 10));
    }
    assert_ne!(packets[0], wire::SET_ENTITY_MOTION);
    // ServerEntity.needsSync still publishes an explicit impulse.
    tracker.update(1, pose, 11, 1, false, &mut |kind, _| {
        packets.push(kind);
        Ok(())
    })?;
    assert_eq!(packets[1], wire::SET_ENTITY_MOTION);
    Ok(())
}

#[test]
fn customized_dispensed_fireball_roundtrips_and_pairs_with_flames() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    use crate::player_data::Item;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut stack = Compound::new();
    stack.insert("id", Tag::String("minecraft:fire_charge".into()));
    stack.insert("count", Tag::Int(1));
    let mut components = Compound::new();
    components.insert("minecraft:custom_model_data", Tag::Compound({
        let mut model = Compound::new();
        model.insert("floats", Tag::List(vec![Tag::Float(42_f32.to_bits())]));
        model
    }));
    stack.insert("components", Tag::Compound(components));
    let item = Item::parse(&stack)?;
    let mut shot = Thrown::dispense(
        1,
        [40, 94, 40],
        5,
        [1., 0., 0.],
        item.clone(),
        &mut crate::random::LegacyRandomSource::new(5),
    )?;
    shot.ticks = 2;
    let (shot, _) = Thrown::load(1, &shot.save([0; 16])?)?;
    assert_eq!(shot.item, item);
    let mut expected = wire::header(shot.id);
    expected.extend([0, 0, 1, 8, 7]);
    crate::menu::write_stack_filtered(&mut expected, &registry, Some(&item), false)?;
    expected.push(0xff);
    let mut metadata = Vec::new();
    Flight::<10>::pair(&registry, &shot, None, false, &mut |kind, body| {
        if kind == wire::SET_ENTITY_DATA {
            metadata.push(body.to_vec());
        }
        Ok(())
    })?;
    assert_eq!(metadata, vec![expected]);
    Ok(())
}
