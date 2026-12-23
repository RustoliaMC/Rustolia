//! Per-observer baselines for mobs in the current chunk view.
use super::*;
use crate::auxiliary::EntityPose;
use crate::chat::{Component, ComponentSerialization};
use crate::drops::wire;
use crate::entity_core::HumanoidArm;
use crate::entity_core::decoration::DEFAULT_MANNEQUIN_DESCRIPTION;
use crate::entity_core::player::PlayerModelPart;
use crate::mobs::{ChickenVariant, Kind, Mob};
use crate::nbt::{self, Compound, Tag};
use crate::player_data::Item;
use effects::{Appearance, Modifiers};
use std::collections::HashMap;
use tracking::movement::{delta, position_changed, relative};

mod effects;

pub(super) fn resend_mob(session: &mut Session<'_>, entity: i32) -> io::Result<()> {
    let groups = session.world.mob_snapshot(session.view.center);
    let hidden = session.slot.visibility.hidden_mobs();
    if let Some(mob) = groups
        .iter()
        .flat_map(|group| group.iter())
        .find(|mob| mob.id == entity)
        && !hidden.contains(&mob.uuid)
        && session.sent_chunk(mob.pose.chunk())
    {
        let data = Metadata::of(
            mob,
            &session.world.visual_settings(),
            Metadata::INITIAL,
            session.registry,
        );
        data.send(session.conn, mob, Metadata::INITIAL, session.registry)?;
    }
    Ok(())
}

pub(super) fn send_link(conn: &mut Socket, id: i32, holder: Option<i32>) -> io::Result<()> {
    // ClientboundSetEntityLinkPacket uses two signed ints.
    let mut body = [0; 8];
    body[..4].copy_from_slice(&id.to_be_bytes());
    body[4..].copy_from_slice(&holder.unwrap_or_default().to_be_bytes());
    conn.send(102, &body)
}

#[derive(Default)]
pub(super) struct Tracker {
    score: tracking::ScorePublisher,
    withers: crate::protocol::boss::Tracker,
    knots: BTreeMap<i32, [u8; 16]>,
    known: HashMap<i32, Observed>,
    player_passengers: BTreeMap<i32, Vec<i32>>,
    spawns: SpawnBudget,
    filter_velocity: bool,
    was_dead: bool,
}

struct Observed {
    kind: Kind,
    uuid: [u8; 16],
    base: EntityPose,
    in_cart: bool,
    mount: Option<i32>,
    head_yaw: u8,
    metadata: Metadata,
    mannequin: Option<Arc<crate::mobs::Mannequin>>,
    modifiers: Modifiers,
    command_attributes: Option<Vec<u8>>,
    worn: [Option<Box<crate::player_data::Item>>; 2],
    gear: crate::mobs::Gear,
    captain: bool,
    crossbow: Option<(u16, bool)>,
    carried_item: Option<Box<crate::player_data::Item>>,
    offhand: Option<Box<crate::player_data::Item>>,
    plugin_equipment: Option<Box<crate::mobs::PluginEquipment>>,
    plugin_teleports: u32,
    witch_particles: u32,
    passengers: Passengers,
    leash: Option<i32>,
    sent_leash: Option<i32>,
    damage_sequence: u32,
    resurrection_sequence: u32,
    protection_teleport: u32,
    graze_sequence: u32,
    rabbit_jumps: u32,
    armadillo_peeks: u32,
    lowering_head: bool,
    fox_chew: u32,
    treasure_sequence: u32,
    heart_sequence: u32,
    command_swing: u32,
    wolf_events: [u32; 3],
    villager_events: [u32; 3],
    golem_swings: u32,
    creaking_events: [u32; 2],
    boar_attacks: u32,
    ravager_events: [u32; 3],
    warden_events: [u32; 3],
    beam_sequence: u32,
    squid_sequence: u32,
    cure_sequence: u32,
    wolf_teleports: u32,
    teleports: u32,
    impulse_revision: u32,
    ticks: i32,
    clock: u64,
    delay: u64,
}

#[derive(Default)]
struct Passengers {
    current: [Option<i32>; 4],
    sent: [Option<i32>; 4],
}

impl Passengers {
    fn paired(mob: &Mob) -> Self {
        Self {
            current: mob.rider_ids(),
            ..Self::default()
        }
    }

    fn sync(
        &mut self,
        vehicle: i32,
        shown: impl Fn(i32) -> bool,
        send: impl FnOnce(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let riders = self.current.map(|rider| rider.filter(|id| shown(*id)));
        if riders != self.sent {
            let mut body = wire::header(vehicle);
            body.push(riders.iter().flatten().count() as u8);
            for id in riders.into_iter().flatten() {
                put_varint(&mut body, id as usize);
            }
            send(109, &body)?;
            self.sent = riders;
        }
        Ok(())
    }
}

impl Tracker {
    pub(super) fn shown(&self, id: i32) -> bool {
        self.known.contains_key(&id)
    }

    pub(super) fn leash_target(&self, id: i32) -> bool {
        self.shown(id) || self.knots.contains_key(&id)
    }

    // A passenger packet referencing a player before that player's pairing
    // would be ignored by the client. Also respect viewer-specific hiding.
    pub(super) fn passengers(
        &mut self,
        conn: &mut Socket,
        me: i32,
        peers: &tracking::Tracker,
        boats: &tracking::boats::Tracker,
    ) -> io::Result<()> {
        // A player can carry both players and mobs. Send a single complete
        // list only after both pairing passes, including on retracking.
        let mut passengers = BTreeMap::<i32, Vec<i32>>::new();
        let riders = self.known.iter().filter_map(|(&id, mob)| Some((id, mob.mount?)));
        for (rider, vehicle) in peers.player_riders(me).chain(riders) {
            if vehicle == me || peers.shown(vehicle) {
                passengers.entry(vehicle).or_default().push(rider);
            }
        }
        for &vehicle in self.player_passengers.keys() {
            if !passengers.contains_key(&vehicle) && (vehicle == me || peers.shown(vehicle)) {
                tracking::boats::passengers(conn, vehicle, &[])?;
            }
        }
        for (&vehicle, riders) in &mut passengers {
            riders.sort_unstable();
            if self.player_passengers.get(&vehicle) != Some(&*riders) {
                tracking::boats::passengers(conn, vehicle, riders)?;
            }
        }
        self.player_passengers = passengers;
        // Holder and follower can arrive in either order in the pairing pass.
        let holders: std::collections::BTreeSet<_> = self
            .known
            .values()
            .flat_map(|seen| {
                seen.passengers
                    .current
                    .into_iter()
                    .flatten()
                    .chain(seen.leash)
            })
            .filter(|id| self.known.contains_key(id))
            .collect();
        for (&vehicle, seen) in &mut self.known {
            let holder = seen.leash.filter(|id| {
                *id == me
                    || peers.shown(*id)
                    || boats.shown(*id)
                    || self.knots.contains_key(id)
                    || holders.contains(id)
            });
            if holder != seen.sent_leash {
                send_link(conn, vehicle, holder)?;
                seen.sent_leash = holder;
            }
            seen.passengers.sync(
                vehicle,
                |id| id == me || peers.shown(id) || holders.contains(&id),
                |packet, body| conn.send(packet, body),
            )?;
        }
        Ok(())
    }

    pub(super) fn new(filter_velocity: bool) -> Self {
        Self {
            filter_velocity,
            ..Self::default()
        }
    }

    pub(super) fn sync(&mut self, session: &mut Session<'_>, player: &Player) -> io::Result<()> {
        self.score
            .publish(&session.slot.visibility, player.experience.score);
        let center = session.view.center;
        let ranges = session.world.tracking;
        let distance = session.send_distance();
        let blocks = ranges
            .monster
            .horizontal
            .max(ranges.animal.horizontal)
            .min(i32::from(distance) * 16);
        let groups = session
            .world
            .tracked_mobs(center, blocks, |p| session.sent_chunk(p));
        let hidden = session.slot.visibility.hidden_mobs();
        let tick = session.slot.tick();
        self.spawns.begin(tick);
        let mut snapshot = HashMap::with_capacity(groups.iter().map(|g| g.len()).sum());
        for mob in groups.iter().flat_map(|g| g.iter()) {
            if hidden.is_empty() || !hidden.contains(&mob.uuid) {
                snapshot.insert(mob.id, mob);
            }
        }
        let in_range = |kind: Kind, pos: [f64; 3]| {
            let policy = if kind.hostile() {
                ranges.monster
            } else {
                ranges.animal
            };
            policy.contains(player.pose.pos, pos, distance)
        };
        let respawn = self.was_dead && !player.dead();
        self.was_dead = player.dead();
        let mut knots = BTreeMap::new();
        for knot in snapshot
            .values()
            .filter_map(|mob| mob.leash.and_then(crate::mobs::Leash::knot))
            .chain(session.world.boat_knots(session.tracking_view()))
        {
            let [x, _, z] = knot.pos;
            if !session.sent_chunk(ChunkPos::new(x >> 4, z >> 4))
                || knots.insert(knot.entity, knot.uuid).is_some()
            {
                continue;
            }
            if respawn || self.knots.get(&knot.entity) != Some(&knot.uuid) {
                let kind = session
                    .registry
                    .id("minecraft:entity_type", "minecraft:leash_knot")
                    .ok_or_else(|| invalid("missing leash knot type"))?;
                // LeashFenceKnotEntity#getAddEntityPacket uses its integer block position.
                let pose = EntityPose {
                    pos: knot.pos.map(f64::from),
                    rotation: [0.; 2],
                    motion: [0.; 3],
                    grounded: false,
                };
                session.conn.send(0, &[])?;
                session.conn.send(
                    wire::ADD_ENTITY,
                    &wire::spawn(knot.entity, knot.uuid, pose, kind),
                )?;
                session.conn.send(0, &[])?;
            }
        }
        let mut removed: Vec<_> = self
            .knots
            .keys()
            .copied()
            .filter(|id| !knots.contains_key(id))
            .collect();
        self.knots = knots;
        // Re-pair even overlapping chunks when the client reloads its view.
        for (id, mut seen) in self.known.extract_if(|id, seen| {
            respawn
                || snapshot.get(id).is_none_or(|mob| {
                    mob.uuid != seen.uuid
                        || mob.kind.id() != seen.kind.id()
                        || !in_range(mob.kind, mob.pose.pos)
                })
        }) {
            if !respawn
                && !hidden.contains(&seen.uuid)
                && !snapshot.contains_key(&id)
                && session.sent_chunk(seen.base.chunk())
                && in_range(seen.kind, seen.base.pos)
            {
                // With removeRedDeathAnimation the owner can retire the mob
                // on the first dying tick, between two observer snapshots.
                if seen.metadata.health > 0.
                    && let Some(dead) = session.world.removed_mob(id)
                    && dead.uuid == seen.uuid
                    && dead.health <= 0.
                    && session.sent_chunk(dead.pose.chunk())
                    && in_range(dead.kind, dead.pose.pos)
                {
                    seen.update(session, &dead, self.filter_velocity, false)?;
                }
                if seen.metadata.health <= 0. {
                    // Canvas checks disableDeathParticles in handleEntityEvent.
                    // The server still broadcasts POOF before removing the mob.
                    event(session.conn, id, 60)?;
                }
            }
            removed.push(id);
            session.slot.visibility.untrack(id, seen.uuid);
        }
        remove_entities(session.conn, &removed)?;
        let dense = self.known.len() > 64;
        let mut pending = if self.spawns.remaining == 0 {
            Vec::new()
        } else {
            Vec::with_capacity(snapshot.len().saturating_sub(self.known.len()))
        };
        let mut bars = Vec::new();
        for (id, mob) in snapshot {
            if let Some(seen) = self.known.get_mut(&id) {
                seen.update(session, mob, self.filter_velocity, dense)?;
                if mob.wither.is_some() {
                    bars.push(mob);
                }
            } else if self.spawns.remaining > 0 && in_range(mob.kind, mob.pose.pos) {
                pending.push(mob);
            }
        }
        let budget = self.spawns.admit(pending.len());
        if pending.len() > budget {
            let distance = |mob: &Mob| {
                let [x, y, z] = mob.pose.pos;
                let [px, py, pz] = player.pose.pos;
                (x - px).powi(2) + (y - py).powi(2) + (z - pz).powi(2)
            };
            pending.select_nth_unstable_by(budget, |a, b| {
                distance(a).total_cmp(&distance(b)).then(a.id.cmp(&b.id))
            });
            pending.truncate(budget);
        }
        // Preserve deterministic pairing for small groups and equal distances.
        pending.sort_unstable_by_key(|m| m.id);
        self.known.reserve(pending.len());
        for mob in pending {
            if !session.slot.visibility.track(mob.id, mob.uuid) {
                continue;
            }
            self.known.insert(mob.id, Observed::pair(session, mob)?);
            if mob.wither.is_some() {
                bars.push(mob);
            }
        }
        bars.sort_unstable_by_key(|m| m.id);
        let mut active = Vec::with_capacity(bars.len());
        for mob in bars {
            if let Some(state) = &mob.wither {
                use crate::nbt::Tag;
                use crate::protocol::boss::{Bar, Color};
                let title = mob.custom_name.as_ref().map_or_else(
                    || {
                        Tag::Compound(
                            [("translate", Tag::String("entity.minecraft.wither".into()))]
                                .into_iter()
                                .collect(),
                        )
                    },
                    |name| Tag::String(name.as_str().into()),
                );
                let mut id = mob.uuid;
                id[15] ^= 0x80;
                let mut bar = Bar::new(id, title);
                bar.color = Color::Purple;
                bar.darken = true;
                bar.progress = if state.invulnerable > 0 {
                    1. - state.invulnerable as f32 / 220.
                } else {
                    mob.health / mob.max_health()
                }
                .clamp(0., 1.);
                active.push(bar);
            }
        }
        self.withers
            .sync(&active, |id, body| session.conn.send(id, body))
    }
}

fn long_metadata(data: &mut Vec<u8>, index: u8, value: i64) {
    data.extend([index, 2]);
    // VarLong, including the ten-byte -1 sentinel on expiry.
    let mut bits = value as u64;
    while bits >= 128 {
        data.push((bits as u8) | 128);
        bits >>= 7;
    }
    data.push(bits as u8);
}

#[derive(Clone, Copy, PartialEq)]
struct WolfData {
    parrot: Option<u8>,
    nautilus: Option<(bool, u8)>,
    cat: bool,
    lying: bool,
    relaxing: bool,
    owner: Option<[u8; 16]>,
    seated: bool,
    interested: bool,
    collar: u8,
    anger_end: i64,
    coat: &'static str,
    sound: &'static str,
}

impl WolfData {
    const INITIAL: Self = Self {
        parrot: None,
        nautilus: None,
        cat: false,
        lying: false,
        relaxing: false,
        owner: None,
        seated: false,
        interested: false,
        collar: 14,
        anger_end: -1,
        coat: "minecraft:pale",
        sound: "minecraft:classic",
    };
    fn of(mob: &Mob) -> Self {
        let wolf = &mob.wolf;
        let cat = mob.kind == Kind::Cat;
        Self {
            parrot: (mob.kind == Kind::Parrot).then_some(mob.parrot_variant),
            nautilus: mob
                .kind
                .nautilus()
                .then_some((mob.nautilus.dash >= 34, mob.nautilus.variant)),
            cat,
            lying: mob.cat.rest.as_ref().is_some_and(|r| r.lying),
            relaxing: mob.cat.rest.as_ref().is_some_and(|r| r.relaxing),
            owner: if mob.kind.nautilus() {
                mob.horse.owner
            } else {
                wolf.owner
            },
            seated: wolf.seated,
            interested: wolf.interested,
            collar: wolf.collar,
            anger_end: wolf.anger_end,
            coat: if cat { mob.cat.variant } else { wolf.variant },
            sound: if cat { mob.cat.sound } else { wolf.sound },
        }
    }

    fn append(self, old: Self, data: &mut Vec<u8>, registry: &RegistrySnapshot) -> io::Result<()> {
        if self == old {
            return Ok(());
        }
        let flags = |v: Self| u8::from(v.seated) | (u8::from(v.owner.is_some()) << 2);
        if flags(self) != flags(old) {
            data.extend([18, 0, flags(self)]);
        }
        if self.owner != old.owner {
            data.extend([19, 13, u8::from(self.owner.is_some())]); // optional EntityReference
            if let Some(owner) = self.owner {
                data.extend(owner);
            }
        }
        if let Some((dash, variant)) = self.nautilus {
            let (old_dash, old_variant) = old.nautilus.unwrap_or_default();
            if dash != old_dash {
                data.extend([20, 8, u8::from(dash)]);
            }
            if variant != old_variant {
                let name = if variant == 1 {
                    "minecraft:warm"
                } else {
                    "minecraft:temperate"
                };
                let id = registry
                    .id("minecraft:zombie_nautilus_variant", name)
                    .ok_or_else(|| invalid("missing zombie nautilus variant"))?;
                data.extend([21, 32]);
                put_varint(data, id as usize);
            }
            return Ok(());
        }
        if let Some(variant) = self.parrot {
            if variant != old.parrot.unwrap_or_default() {
                data.extend([20, 1, variant]);
            }
            return Ok(());
        }
        if self.cat {
            let previous = if old.cat { old.coat } else { "minecraft:black" };
            if self.coat != previous {
                let id = registry
                    .id("minecraft:cat_variant", self.coat)
                    .ok_or_else(|| invalid("missing cat variant"))?;
                data.extend([20, 21]);
                put_varint(data, id as usize);
            }
            if self.lying != old.lying {
                data.extend([21, 8, u8::from(self.lying)]);
            }
            if self.relaxing != old.relaxing {
                data.extend([22, 8, u8::from(self.relaxing)]);
            }
            if self.collar != old.collar {
                data.extend([23, 1, self.collar]);
            }
            if self.sound != old.sound {
                let id = registry
                    .id("minecraft:cat_sound_variant", self.sound)
                    .ok_or_else(|| invalid("missing cat sound variant"))?;
                data.extend([24, 22]);
                put_varint(data, id as usize);
            }
            return Ok(());
        }
        if self.interested != old.interested {
            data.extend([20, 8, u8::from(self.interested)]);
        }
        if self.collar != old.collar {
            data.extend([21, 1, self.collar]);
        }
        if self.anger_end != old.anger_end {
            long_metadata(data, 22, self.anger_end);
        }
        for (slot, serializer, table, new, previous) in [
            (23, 25, "minecraft:wolf_variant", self.coat, old.coat),
            (
                24,
                26,
                "minecraft:wolf_sound_variant",
                self.sound,
                old.sound,
            ),
        ] {
            if new != previous {
                let id = registry
                    .id(table, new)
                    .ok_or_else(|| invalid("missing wolf variant"))?;
                data.extend([slot, serializer]);
                put_varint(data, id as usize);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
struct VillagerData {
    kind: &'static str,
    profession: &'static str,
    level: i32,
    unhappy: i32,
}

impl VillagerData {
    fn append(self, previous: Option<Self>, data: &mut Vec<u8>, zombie: bool) -> io::Result<()> {
        use crate::mobs::Villager;
        let old = previous.unwrap_or(Self {
            kind: "minecraft:plains",
            profession: "minecraft:none",
            level: 1,
            unhappy: 0,
        });
        if self.unhappy != old.unhappy {
            data.extend([18, 1]); // AbstractVillager.DATA_UNHAPPY_COUNTER
            put_varint(data, self.unhappy as usize);
        }
        // ZombieVillager defines a randomly selected initial profession on both sides.
        if zombie && previous.is_none()
            || self.kind != old.kind
            || self.profession != old.profession
            || self.level != old.level
        {
            // VillagerData.STREAM_CODEC uses the two static registries, then a VarInt.
            let biome = Villager::TYPES
                .iter()
                .position(|&name| name == self.kind)
                .ok_or_else(|| invalid("unknown villager type"))?;
            let job = Villager::JOBS
                .iter()
                .position(|&name| name == self.profession)
                .ok_or_else(|| invalid("unknown villager profession"))?;
            data.extend([19 + u8::from(zombie), 18]);
            put_varint(data, biome);
            put_varint(data, job);
            put_varint(data, self.level as usize);
        }
        if previous.is_none() {
            data.extend([20 + u8::from(zombie), 8, 1]);
        } // DATA_VILLAGER_DATA_FINALIZED
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Metadata {
    effects: Appearance,
    air: i16,
    frozen: i32,
    health: f32,
    arrows: u32,
    baby: bool,
    age_locked: bool,
    nether: [bool; 3],
    carried: u32,
    wool: u8,
    bogged_sheared: bool,
    pumpkin: bool,
    copper: [u8; 2],
    slime_size: u8,
    mooshroom_variant: Option<u8>,
    sniffer: Option<(u8, i32)>,
    sulfur_cube: Option<(u8, i32, bool)>,
    phantom_size: u8,
    charging: bool,
    hand_flags: u8,
    swell_dir: i32,
    powered: bool,
    ignited: bool,
    shulker_face: u8,
    creepy: bool,
    stared: bool,
    wither: [i32; 4],
    creaking: [bool; 3],
    creaking_home: Option<[i32; 3]>,
    peek: u8,
    farm_variant: ChickenVariant,
    farm_sound: &'static str,
    converting: bool,
    cold: bool,
    boost: u16,
    species_flags: u8,
    guardian: (bool, i32),
    celebrating: bool,
    drinking: bool,
    fish_bucket: bool,
    turtle_eggs: [bool; 2],
    got_fish: bool,
    moisture: i32,
    named: bool,
    name_revision: u32,
    name_visible: bool,
    silent: bool,
    no_gravity: bool,
    no_ai: bool,
    fish_variant: Option<i32>,
    playing_dead: bool,
    frog_variant: &'static str,
    rabbit_variant: u8,
    animal_pose: bool,
    shell: u8,
    goat: [bool; 3],
    fox: (bool, u8, [Option<[u8; 16]>; 2]),
    panda: ([i32; 3], [u8; 3]),
    tongue: Option<i32>,
    spell: u8,
    vex: bool,
    ghast_charging: bool,
    ghast_holder: bool,
    ghast_still: bool,
    allay: (bool, bool),
    crouching: bool,
    aggressive: bool,
    left_handed: bool,
    mannequin: bool,
    wolf: WolfData,
    villager: Option<VillagerData>,
    special_pose: u8,
    warden_anger: i32,
    sleeping: Option<[i32; 3]>,
    bee_flags: u8,
    bee_anger: i64,
    horse_flags: u8,
    horse_variant: i32,
    camel_dash: bool,
    camel_pose: i64,
    llama: [u8; 2],
    chest: bool,
}

impl Metadata {
    // Entity and LivingEntity defaults before the constructor sets health.
    const INITIAL: Self = Self {
        effects: Appearance::INITIAL,
        air: 300,
        frozen: 0,
        health: 1.,
        arrows: 0,
        baby: false,
        age_locked: false,
        nether: [false; 3],
        carried: 0,
        wool: 0,
        bogged_sheared: false,
        pumpkin: true,
        copper: [0; 2],
        slime_size: 1,
        mooshroom_variant: None,
        sniffer: None,
        sulfur_cube: None,
        phantom_size: 0,
        charging: false,
        hand_flags: 0,
        swell_dir: -1,
        powered: false,
        ignited: false,
        shulker_face: 0,
        creepy: false,
        stared: false,
        wither: [0; 4],
        creaking: [true, false, false],
        creaking_home: None,
        peek: 0,
        farm_variant: ChickenVariant::Temperate,
        farm_sound: Kind::CLASSIC_SOUND,
        converting: false,
        cold: false,
        boost: 0,
        species_flags: 0,
        guardian: (false, 0),
        celebrating: false,
        drinking: false,
        fish_bucket: false,
        turtle_eggs: [false; 2],
        got_fish: false,
        moisture: 2400,
        named: false,
        name_revision: 0,
        name_visible: false,
        silent: false,
        no_gravity: false,
        no_ai: false,
        fish_variant: None,
        playing_dead: false,
        frog_variant: "minecraft:temperate",
        rabbit_variant: 0,
        animal_pose: false,
        shell: 0,
        goat: [false, true, true],
        fox: (false, 0, [None; 2]),
        panda: ([0; 3], [0; 3]),
        tongue: None,
        spell: 0,
        vex: false,
        ghast_charging: false,
        ghast_holder: false,
        ghast_still: false,
        allay: (false, true),
        crouching: false,
        aggressive: false,
        left_handed: false,
        mannequin: false,
        wolf: WolfData::INITIAL,
        villager: None,
        special_pose: 0,
        warden_anger: 0,
        sleeping: None,
        bee_flags: 0,
        bee_anger: -1,
        horse_flags: 0,
        horse_variant: 0,
        camel_dash: false,
        camel_pose: 0,
        llama: [0; 2],
        chest: false,
    };

    fn of(
        mob: &Mob,
        visuals: &crate::config::Visuals,
        previous: Self,
        registry: &RegistrySnapshot,
    ) -> Self {
        use crate::chunk_wire::ChunkIds;
        let mut effects = Appearance::of(mob, visuals, previous.effects);
        if mob.brain.drowned.swimming {
            effects.flags |= 16;
        }
        if (mob.cat.fleeing || mob.kind == Kind::Ocelot && mob.brain.pursuing)
            && mob.cat.running
            && !mob.brain.path.is_empty()
        {
            effects.flags |= 8;
        }
        Self {
            effects,
            crouching: matches!(mob.kind, Kind::Cat | Kind::Ocelot)
                && (mob.brain.tempted.is_some() || mob.cat.stalking)
                && !mob.brain.path.is_empty(),
            air: mob.air,
            frozen: mob.frozen,
            health: mob.health,
            arrows: mob.brain.arrows,
            baby: mob.baby(),
            age_locked: mob.age_locked,
            nether: mob
                .nether
                .as_ref()
                .map_or([false; 3], |n| [n.immune, n.charging, n.dancing > 0]),
            converting: mob.conversion_time.is_some(),
            cold: mob.brain.cold,
            boost: mob.brain.boost_total,
            guardian: (mob.brain.guardian.moving, mob.brain.guardian.target),
            celebrating: mob.brain.raid.is_some()
                && mob.brain.march.as_ref().is_some_and(|g| g.celebrating),
            drinking: mob.witch_drinking(),
            // Tadpole.fromBucket() always returns true, but overrides the
            // setter and leaves AbstractFish's synchronized field untouched.
            fish_bucket: mob.fish.from_bucket && mob.kind != Kind::Tadpole,
            turtle_eggs: mob
                .turtle
                .as_ref()
                .map_or([false; 2], |t| [t.has_egg, t.digging > 0]),
            got_fish: mob.dolphin.as_ref().is_some_and(|d| d.got_fish),
            moisture: mob.dolphin.as_ref().map_or(2400, |d| d.moistness),
            frog_variant: mob
                .frog
                .as_ref()
                .map_or("minecraft:temperate", |f| f.variant),
            rabbit_variant: mob.rabbit.variant,
            animal_pose: mob.bear_standing || mob.cat.trusting,
            shell: mob.armadillo.as_ref().map_or(0, |a| a.state as u8),
            goat: mob.goat.as_ref().map_or([false, true, true], |g| {
                [g.screaming, g.horns[0], g.horns[1]]
            }),
            fox: mob
                .fox
                .as_ref()
                .map_or((false, 0, [None; 2]), |f| (f.snow, f.flags, f.trusted)),
            panda: mob.panda.as_ref().map_or(([0; 3], [0; 3]), |p| {
                (
                    [p.unhappy, p.sneeze, p.eat],
                    [p.genes[0], p.genes[1], p.flags],
                )
            }),
            tongue: mob.frog.as_ref().and_then(|f| f.tongue),
            named: mob.custom_name.is_some(),
            name_revision: mob.name_revision,
            name_visible: mob.name_visible,
            silent: mob.silent,
            no_gravity: mob.no_gravity || (mob.kind == Kind::Vex && mob.ticks > 0),
            no_ai: mob.no_ai,
            playing_dead: mob.fish.playing_dead != 0,
            fish_variant: match mob.kind {
                Kind::Axolotl if mob.fish.axolotl != 0 => Some(mob.fish.axolotl.into()),
                Kind::GlowSquid => mob
                    .squid
                    .as_ref()
                    .filter(|s| s.dark != 0)
                    .map(|s| s.dark.into()),
                Kind::Salmon if mob.fish.salmon != 1 => Some(i32::from(mob.fish.salmon)),
                Kind::TropicalFish if mob.fish.tropical != 0 => Some(mob.fish.tropical),
                Kind::Pufferfish if mob.fish.puff != 0 => Some(i32::from(mob.fish.puff)),
                _ => None,
            },
            spell: mob.brain.casting.spell,
            vex: mob.brain.vex.charging,
            ghast_charging: mob.kind == Kind::Ghast && mob.brain.ghast.charge > 10,
            ghast_holder: mob.brain.ghast.holder_ticks > 0,
            ghast_still: mob.brain.ghast.still > 0,
            allay: (mob.allay.dancing, mob.allay.cooldown == 0),
            species_flags: match mob.kind {
                Kind::Bat => mob.bat_flags as u8,
                Kind::Spider | Kind::CaveSpider => u8::from(mob.brain.climbing),
                Kind::Blaze => u8::from(mob.brain.blaze_charged),
                Kind::IronGolem => u8::from(mob.golem.player_created),
                _ => 0,
            },
            left_handed: mob.gear.left,
            mannequin: mob.mannequin.is_some(),
            wolf: WolfData::of(mob),
            villager: matches!(mob.kind, Kind::Villager | Kind::ZombieVillager).then_some(
                VillagerData {
                    kind: mob.villager.biome,
                    profession: mob.villager.profession,
                    level: mob.villager.level,
                    unhappy: mob.villager.unhappy_ticks,
                },
            ),
            special_pose: if let Some(mannequin) = &mob.mannequin {
                mannequin.pose()
            } else if mob.goat.as_ref().is_some_and(|g| g.airborne) {
                6
            } else {
                mob.warden.as_ref().map_or_else(
                    || {
                        mob.frog
                            .as_ref()
                            .map_or_else(|| mob.breeze_pose(), |f| f.pose)
                    },
                    |w| w.pose,
                )
            },
            warden_anger: mob.warden.as_ref().map_or(0, |w| w.anger),
            sleeping: mob.villager.ai.sleeping,
            bee_flags: mob.bee.flags(),
            bee_anger: mob.bee.anger_end,
            // Camel.isTamed is always true, but the inherited tame bit is
            // only set by AbstractHorse.readAdditionalSaveData on reload.
            horse_flags: if mob.kind.camel() && !mob.camel.synced_tame {
                mob.horse.flags() & !2
            } else {
                mob.horse.flags()
            },
            camel_dash: mob.camel.dashing,
            camel_pose: mob.camel.last_pose_tick,
            horse_variant: if mob.kind == Kind::Horse {
                mob.horse.variant
            } else {
                0
            },
            llama: if mob.kind.llama() {
                [mob.horse.strength, mob.horse.variant as u8]
            } else {
                [0; 2]
            },
            chest: mob.horse.chested,
            aggressive: mob.aggressive(),
            farm_variant: match mob.kind {
                Kind::Chicken => mob.chicken_variant,
                Kind::Cow | Kind::Pig => mob.land_variant,
                _ => ChickenVariant::Temperate,
            },
            farm_sound: mob.sound_variant,
            shulker_face: mob.brain.shulker_face,
            creepy: mob.kind == Kind::Enderman && mob.brain.prey.is_some(),
            stared: mob.brain.enderman.stared_at,
            creaking: [
                !mob.brain.creaking.frozen,
                mob.brain.creaking.active,
                mob.brain.creaking.tearing,
            ],
            wither: mob.wither.as_ref().map_or([0; 4], |state| state.data()),
            creaking_home: mob.creaking_home,
            peek: mob.brain.peek,
            slime_size: mob.kind.cube_size().unwrap_or(1),
            mooshroom_variant: (mob.kind == Kind::Mooshroom).then_some(mob.mooshroom_variant.id()),
            sniffer: mob
                .sniffer
                .as_ref()
                .map(|sniffer| (sniffer.state().id(), sniffer.seed_drop_tick())),
            sulfur_cube: mob
                .sulfur_cube
                .map(|cube| (cube.size, cube.fuse, cube.from_bucket)),
            phantom_size: if let Kind::Phantom(size) = mob.kind {
                size
            } else {
                0
            },
            charging: mob.charging_crossbow(),
            hand_flags: if mob.brain.bow.drawing != 0
                && mob.health > 0.
                && mob.bow_hand() == Some(1)
            {
                3
            } else {
                u8::from(
                    mob.using_spear()
                        || mob.charging_crossbow()
                        || mob.nether.as_ref().is_some_and(|n| n.charging)
                        || (mob.brain.drowned.aiming
                            || mob.brain.bow.drawing != 0 && mob.armed_archer())
                            && mob.health > 0.,
                )
            },
            swell_dir: mob.swell_dir,
            powered: mob.powered,
            ignited: mob.ignited,
            carried: mob
                .carried_block
                .as_ref()
                .and_then(|block| registry.block_id(block))
                .unwrap_or(0),
            bogged_sheared: mob.kind == Kind::Bogged && mob.sheared,
            pumpkin: mob.kind != Kind::SnowGolem || !mob.sheared,
            copper: mob
                .copper
                .as_ref()
                .map_or([0; 2], |c| [c.weather, c.action]),
            wool: if mob.kind == Kind::Sheep {
                (mob.wool_color & 15) | (u8::from(mob.sheared) << 4)
            } else {
                0
            },
        }
    }

    fn send(
        self,
        conn: &mut Socket,
        mob: &Mob,
        previous: Self,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self == previous {
            return Ok(());
        }
        let mut data = wire::header(mob.id);
        if self.effects.flags != previous.effects.flags {
            data.extend([0, 0, self.effects.flags]); // DATA_SHARED_FLAGS_ID, BYTE
        }
        if self.air != previous.air {
            data.extend([1, 1]); // DATA_AIR_SUPPLY_ID, INT
            put_varint(&mut data, self.air as u32 as usize);
        }
        if previous.named != self.named || previous.name_revision != self.name_revision {
            data.extend([2, 6, u8::from(self.named)]);
            if let Some(name) = mob.name_tag() {
                data.extend(
                    crate::nbt::write_network(&name).map_err(|_| invalid("invalid mob name"))?,
                );
            }
        }
        for (index, old, new) in [
            (3, previous.name_visible, self.name_visible),
            (4, previous.silent, self.silent),
            (5, previous.no_gravity, self.no_gravity),
        ] {
            if old != new {
                data.extend([index, 8, u8::from(new)]);
            }
        }
        let pose = |v: Self| {
            if v.health <= 0. {
                7
            } else if v.camel_pose < 0 {
                10 // Pose.SITTING
            } else if v.special_pose != 0 {
                v.special_pose
            } else if v.sleeping.is_some() {
                2
            } else if v.crouching {
                5
            } else {
                0
            }
        };
        if pose(self) != pose(previous) {
            data.extend([6, 20, pose(self)]);
        }
        if self.frozen != previous.frozen {
            data.extend([7, 1]); // DATA_TICKS_FROZEN, INT
            put_varint(&mut data, self.frozen as usize);
        }
        if self.charging != previous.charging {
            data.extend([17, 8, u8::from(self.charging)]);
        }
        if self.hand_flags != previous.hand_flags {
            // LivingEntity.DATA_LIVING_ENTITY_FLAGS, use item and offhand bits.
            data.extend([8, 0, self.hand_flags]);
        }
        if self.health != previous.health {
            data.extend([9, 3]); // LivingEntity.DATA_HEALTH_ID, FLOAT
            data.extend(self.health.to_be_bytes());
        }
        if self.arrows != previous.arrows {
            data.extend([12, 1]); // LivingEntity.DATA_ARROW_COUNT_ID, INT
            put_varint(&mut data, self.arrows as usize);
        }
        self.effects
            .append(&mut data, previous.effects, mob, registry)?;
        if self.sleeping != previous.sleeping {
            data.extend([14, 11, u8::from(self.sleeping.is_some())]);
            if let Some(pos) = self.sleeping {
                data.extend(crate::protocol::pack_position(pos).to_be_bytes());
            }
        }
        if self.mannequin {
            if !previous.mannequin {
                mannequin_appearance(&mut data, mob)?;
            }
        } else if self.aggressive != previous.aggressive
            || self.left_handed != previous.left_handed
            || self.no_ai != previous.no_ai
        {
            data.extend([
                15,
                0,
                (u8::from(self.aggressive) << 2)
                    | (u8::from(self.left_handed) << 1)
                    | u8::from(self.no_ai),
            ]); // Mob.DATA_MOB_FLAGS_ID
        }
        if self.warden_anger != previous.warden_anger {
            data.extend([16, 1]); // Warden.CLIENT_ANGER_LEVEL, INT
            put_varint(&mut data, self.warden_anger as usize);
        }
        if self.vex != previous.vex {
            data.extend([16, 0, u8::from(self.vex)]);
        }
        if self.ghast_holder != previous.ghast_holder {
            data.extend([18, 8, u8::from(self.ghast_holder)]);
        }
        if self.ghast_still != previous.ghast_still {
            data.extend([19, 8, u8::from(self.ghast_still)]);
        }
        if self.ghast_charging != previous.ghast_charging {
            data.extend([16, 8, u8::from(self.ghast_charging)]);
        }
        if self.celebrating != previous.celebrating {
            data.extend([16, 8, u8::from(self.celebrating)]);
        }
        if self.drinking != previous.drinking {
            data.extend([17, 8, u8::from(self.drinking)]);
        }
        if self.fish_bucket != previous.fish_bucket && mob.kind.fish() {
            data.extend([16, 8, u8::from(self.fish_bucket)]);
        }
        // Salmon's default size is medium. Its wire default differs from
        // the packed variant of tropical fish and the deflated puff state.
        if self.fish_variant != previous.fish_variant && mob.kind.fish() {
            let variant = self
                .fish_variant
                .unwrap_or(i32::from(mob.kind == Kind::Salmon));
            data.extend([17, 1]);
            put_varint(&mut data, variant as usize);
        }
        if self.spell != previous.spell {
            data.extend([17, 0, self.spell]); // Raider.DATA_CELEBRATING precedes this byte
        }
        if self.allay.0 != previous.allay.0 {
            data.extend([16, 8, u8::from(self.allay.0)]);
        }
        if self.allay.1 != previous.allay.1 {
            data.extend([17, 8, u8::from(self.allay.1)]);
        }
        if self.guardian.0 != previous.guardian.0 {
            data.extend([16, 8, u8::from(self.guardian.0)]);
        }
        if self.guardian.1 != previous.guardian.1 {
            data.extend([17, 1]);
            put_varint(&mut data, self.guardian.1 as usize);
        }
        if self.carried != previous.carried {
            data.extend([16, 15]); // Enderman.DATA_CARRY_STATE, OPTIONAL_BLOCK_STATE
            put_varint(&mut data, self.carried as usize);
        }
        // These are distinct subclasses sharing the first data index after Mob.
        if self.nether[0] != previous.nether[0] && mob.kind != Kind::Hoglin {
            data.extend([16, 8, u8::from(self.nether[0])]);
        }
        if self.baby != previous.baby {
            let index = if mob.kind == Kind::Piglin { 17 } else { 16 };
            data.extend([index, 8, u8::from(self.baby)]);
        }
        if self.rabbit_variant != previous.rabbit_variant {
            data.extend([18, 1, self.rabbit_variant]);
        }
        // PolarBear.DATA_STANDING_ID and Ocelot.DATA_TRUSTING
        // both follow the two age fields (16 = DATA_BABY_ID, 17 = AGE_LOCKED).
        if self.animal_pose != previous.animal_pose {
            data.extend([18, 8, u8::from(self.animal_pose)]);
        }
        if self.shell != previous.shell {
            data.extend([18, 36, self.shell]);
        }
        for (i, flag) in self.goat.iter().enumerate() {
            if *flag != previous.goat[i] {
                data.extend([18 + i as u8, 8, u8::from(*flag)]);
            }
        }
        if self.fox != previous.fox {
            if self.fox.0 != previous.fox.0 {
                data.extend([18, 1, self.fox.0.into()]);
            }
            if self.fox.1 != previous.fox.1 {
                data.extend([19, 0, self.fox.1]);
            }
            for (i, uuid) in self.fox.2.into_iter().enumerate() {
                if uuid != previous.fox.2[i] {
                    data.extend([20 + i as u8, 13, u8::from(uuid.is_some())]);
                    if let Some(id) = uuid {
                        data.extend(id);
                    }
                }
            }
        }
        if self.panda != previous.panda {
            for (i, n) in self.panda.0.into_iter().enumerate() {
                if n != previous.panda.0[i] {
                    data.extend([18 + i as u8, 1]);
                    put_varint(&mut data, n as usize);
                }
            }
            for (i, n) in self.panda.1.into_iter().enumerate() {
                if n != previous.panda.1[i] {
                    data.extend([21 + i as u8, 0, n]);
                }
            }
        }
        if self.converting != previous.converting {
            if mob.kind == Kind::ZombieVillager {
                data.extend([19, 8]);
            } else {
                data.extend(mob.kind.conversion().expect("conversion metadata").metadata);
            }
            data.push(u8::from(self.converting));
        } else if self.species_flags != previous.species_flags {
            data.extend([16, 0, self.species_flags]); // Species DATA_FLAGS_ID, BYTE
        }
        if self.shulker_face != previous.shulker_face {
            data.extend([16, 12, self.shulker_face]); // Shulker.DATA_ATTACH_FACE_ID, DIRECTION
        }
        if self.creepy != previous.creepy {
            data.extend([17, 8, u8::from(self.creepy)]);
        }
        if mob.kind == Kind::Wither {
            for (index, value) in self.wither.into_iter().enumerate() {
                if value != previous.wither[index] {
                    data.extend([16 + index as u8, 1]);
                    put_varint(&mut data, value as u32 as usize);
                }
            }
        }
        if mob.kind == Kind::Creaking {
            for (index, value) in self.creaking.into_iter().enumerate() {
                if value != previous.creaking[index] {
                    data.extend([16 + index as u8, 8, u8::from(value)]);
                }
            }
            if self.creaking_home != previous.creaking_home {
                data.extend([19, 11, u8::from(self.creaking_home.is_some())]);
                if let Some(pos) = self.creaking_home {
                    data.extend(crate::protocol::pack_position(pos).to_be_bytes());
                }
            }
        }
        if self.stared != previous.stared {
            data.extend([18, 8, u8::from(self.stared)]);
        }
        if self.peek != previous.peek {
            data.extend([17, 0, self.peek]); // Shulker.DATA_PEEK_ID, BYTE
        }
        if self.age_locked != previous.age_locked {
            data.extend([17, 8, u8::from(self.age_locked)]); // AgeableMob.AGE_LOCKED, BOOLEAN
        }
        if mob.kind == Kind::Hoglin && self.nether[0] != previous.nether[0] {
            data.extend([18, 8, u8::from(self.nether[0])]);
        }
        for (index, field) in [(18, 1), (19, 2)] {
            if self.nether[field] != previous.nether[field] {
                data.extend([index, 8, u8::from(self.nether[field])]);
            }
        }
        if self.frog_variant != previous.frog_variant {
            let id = registry
                .id("minecraft:frog_variant", self.frog_variant)
                .ok_or_else(|| invalid("missing frog variant"))?;
            data.extend([18, 27]);
            put_varint(&mut data, id as usize);
        }
        if self.tongue != previous.tongue {
            data.extend([19, 19]);
            put_varint(&mut data, self.tongue.map_or(0, |id| id as usize + 1));
        }
        for i in 0..2 {
            if self.turtle_eggs[i] != previous.turtle_eggs[i] {
                data.extend([18 + i as u8, 8, u8::from(self.turtle_eggs[i])]);
            }
        }
        if self.got_fish != previous.got_fish {
            data.extend([18, 8, self.got_fish.into()]);
        }
        if self.moisture != previous.moisture {
            data.extend([19, 1]);
            put_varint(&mut data, self.moisture as u32 as usize);
        }
        // AgeableMob uses two fields before GlowSquid's dark countdown
        // and Axolotl's variant, play-dead pose and bucket origin.
        if self.fish_variant != previous.fish_variant && !mob.kind.fish() {
            data.extend([18, 1]);
            put_varint(&mut data, self.fish_variant.unwrap_or(0) as usize);
        }
        if self.playing_dead != previous.playing_dead {
            data.extend([19, 8, self.playing_dead.into()]);
        }
        if self.fish_bucket != previous.fish_bucket && mob.kind == Kind::Axolotl {
            data.extend([20, 8, self.fish_bucket.into()]);
        }
        if let Some(v) = self.villager {
            v.append(
                previous.villager,
                &mut data,
                mob.kind == Kind::ZombieVillager,
            )?;
        }
        self.wolf.append(previous.wolf, &mut data, registry)?;
        if self.bee_flags != previous.bee_flags {
            data.extend([18, 0, self.bee_flags]);
        }
        if self.bee_anger != previous.bee_anger {
            long_metadata(&mut data, 19, self.bee_anger);
        }
        if self.horse_flags != previous.horse_flags {
            data.extend([18, 0, self.horse_flags]); // AbstractHorse.DATA_ID_FLAGS
        }
        if self.camel_dash != previous.camel_dash {
            data.extend([19, 8, u8::from(self.camel_dash)]);
        }
        if self.camel_pose != previous.camel_pose {
            long_metadata(&mut data, 20, self.camel_pose);
        }
        if self.horse_variant != previous.horse_variant {
            data.extend([19, 1]); // Horse.DATA_ID_TYPE_VARIANT
            put_varint(&mut data, self.horse_variant as usize);
        } else if self.chest != previous.chest {
            data.extend([19, 8, u8::from(self.chest)]); // AbstractChestedHorse.DATA_ID_CHEST
        }
        // Llama strength (1..=5) and coat (0..=3) are single-byte VarInts.
        for (i, value) in self.llama.into_iter().enumerate() {
            if value != previous.llama[i] {
                data.extend([20 + i as u8, 1, value]);
            }
        }
        if self.swell_dir != previous.swell_dir {
            data.extend([16, 1]);
            crate::protocol::put_varint(&mut data, self.swell_dir as u32 as usize);
        }
        if self.powered != previous.powered {
            data.extend([17, 8, u8::from(self.powered)]);
        }
        if self.ignited != previous.ignited {
            data.extend([18, 8, u8::from(self.ignited)]);
        }
        if self.slime_size != previous.slime_size {
            data.extend([18, 1, self.slime_size]); // AbstractCubeMob.ID_SIZE, INT
        }
        if let Some(variant) = self.mooshroom_variant
            && Some(variant) != previous.mooshroom_variant
        {
            data.extend([18, 1, variant]); // MushroomCow.DATA_TYPE, INT
        }
        if let Some((state, drop_tick)) = self.sniffer {
            if previous.sniffer.is_none_or(|old| old.0 != state) {
                data.extend([18, 35, state]); // Sniffer.DATA_STATE, SNIFFER_STATE
            }
            if previous.sniffer.is_none_or(|old| old.1 != drop_tick) {
                data.extend([19, 1]); // Sniffer.DATA_DROP_SEED_AT_TICK, INT
                put_varint(&mut data, drop_tick as u32 as usize);
            }
        }
        if let Some((size, fuse, from_bucket)) = self.sulfur_cube {
            if previous.sulfur_cube.is_none_or(|old| old.0 != size) {
                data.extend([18, 1, size]); // AbstractCubeMob.ID_SIZE, INT
            }
            if previous.sulfur_cube.is_none_or(|old| old.1 != fuse) {
                data.extend([19, 1]); // SulfurCube.MAX_FUSE, INT
                put_varint(&mut data, fuse as u32 as usize);
            }
            if previous.sulfur_cube.is_none_or(|old| old.2 != from_bucket) {
                data.extend([20, 8, u8::from(from_bucket)]); // SulfurCube.FROM_BUCKET, BOOLEAN
            }
        }
        if self.phantom_size != previous.phantom_size {
            data.extend([16, 1, self.phantom_size]); // Phantom.ID_SIZE, 0..64
        }
        if self.bogged_sheared != previous.bogged_sheared {
            data.extend([16, 8, u8::from(self.bogged_sheared)]);
        }
        if self.pumpkin != previous.pumpkin {
            data.extend([16, 0, u8::from(self.pumpkin) << 4]);
        }
        if self.copper[0] != previous.copper[0] {
            data.extend([16, 38, self.copper[0]]);
        }
        if self.copper[1] != previous.copper[1] {
            data.extend([17, 37, self.copper[1]]);
        }
        if self.wool != previous.wool {
            // AgeableMob uses 16 and 17 for baby and age lock in protocol 777.
            data.extend([18, 0, self.wool]); // Sheep.DATA_WOOL_ID, BYTE
        }
        if self.boost != previous.boost {
            data.extend([18, 1]); // Pig and Strider DATA_BOOST_TIME, INT
            put_varint(&mut data, usize::from(self.boost));
        }
        // Protocol 777 fields follow AgeableMob; Pig declares boost first.
        let farm_metadata = match mob.kind {
            Kind::Cow => Some((
                18,
                23,
                "minecraft:cow_variant",
                "minecraft:cow_sound_variant",
            )),
            Kind::Pig => Some((
                19,
                28,
                "minecraft:pig_variant",
                "minecraft:pig_sound_variant",
            )),
            Kind::Chicken => Some((
                18,
                30,
                "minecraft:chicken_variant",
                "minecraft:chicken_sound_variant",
            )),
            _ => None,
        };
        if let Some((slot, serializer, variant_registry, sound_registry)) = farm_metadata {
            if self.farm_variant != previous.farm_variant {
                let variant = registry
                    .id(variant_registry, self.farm_variant.id())
                    .ok_or_else(|| invalid("missing farm animal variant"))?;
                data.extend([slot, serializer]);
                put_varint(&mut data, variant as usize);
            }
            if self.farm_sound != previous.farm_sound {
                let sound = registry
                    .id(sound_registry, self.farm_sound)
                    .ok_or_else(|| invalid("missing farm animal sound variant"))?;
                data.extend([slot + 1, serializer + 1]);
                put_varint(&mut data, sound as usize);
            }
        }
        if self.cold != previous.cold {
            data.extend([19, 8, u8::from(self.cold)]); // Strider.DATA_SUFFOCATING
        }
        data.push(0xff);
        conn.send(wire::SET_ENTITY_DATA, &data)
    }
}

fn mannequin_appearance(data: &mut Vec<u8>, mob: &Mob) -> io::Result<()> {
    let fields = mob.save();
    let hand = match fields.get("main_hand") {
        Some(Tag::String(hand)) if *hand == "left" => HumanoidArm::Left,
        _ => HumanoidArm::Right,
    };
    let mut layers = 0x7f;
    if let Some(Tag::List(hidden)) = fields.get("hidden_layers") {
        for part in PlayerModelPart::ALL {
            if hidden
                .iter()
                .any(|name| matches!(name, Tag::String(name) if *name == part.name()))
            {
                layers &= !part.mask();
            }
        }
    }
    // Avatar owns indices 15 and 16. Mannequin appends 17 through 19.
    data.extend([15, 42, hand.id(), 16, 0, layers, 17, 41]);
    let empty_profile = Tag::Compound(Compound::new());
    Item::write_profile_component(data, fields.get("profile").unwrap_or(&empty_profile))?;
    let immovable = mob
        .mannequin
        .as_ref()
        .is_some_and(|state| state.immovable());
    data.extend([18, 8, u8::from(immovable), 19, 6]);
    if matches!(fields.get("hide_description"), Some(Tag::Byte(1))) {
        data.push(0);
        return Ok(());
    }
    let default_description;
    let description = if let Some(description) = fields.get("description") {
        description
    } else {
        default_description = ComponentSerialization::to_nbt(&Component::translatable(
            DEFAULT_MANNEQUIN_DESCRIPTION,
            Vec::new(),
        ))
        .map_err(|_| invalid("invalid default mannequin description"))?;
        &default_description
    };
    data.push(1);
    data.extend(
        nbt::write_network(description).map_err(|_| invalid("invalid mannequin description"))?,
    );
    Ok(())
}

fn event(conn: &mut Socket, id: i32, event: u8) -> io::Result<()> {
    let mut body = id.to_be_bytes().to_vec();
    body.push(event);
    conn.send(34, &body)
}

fn damage(session: &mut Session<'_>, mob: &Mob) -> io::Result<()> {
    let kind = session
        .registry
        .id("minecraft:damage_type", mob.damage_type)
        .ok_or_else(|| invalid("missing mob damage type"))?;
    let mut data = wire::header(mob.id);
    put_varint(&mut data, kind as usize);
    for entity in [mob.attacker, mob.damage_projectile.or(mob.attacker)] {
        put_varint(&mut data, entity.map_or(0, |id| id as usize + 1));
    }
    data.push(0); // No separate source position for an entity hit.
    session.conn.send(25, &data)
}

fn equipment_slots(mob: &Mob) -> [Option<&crate::player_data::Item>; 2] {
    if mob.health <= 0. {
        return [None, None];
    }
    [
        mob.sulfur_body_item()
            .or(mob.horse.armor.as_ref())
            .or(mob.wolf.armor.as_ref()),
        mob.saddle.as_ref(),
    ]
}

fn mount_gear(
    conn: &mut Socket,
    registry: &RegistrySnapshot,
    mob: &Mob,
    prior: &mut [Option<Box<crate::player_data::Item>>; 2],
) -> io::Result<()> {
    let next = equipment_slots(mob);
    let changed = [0usize, 1].map(|i| prior[i].as_deref() != next[i]);
    if !changed.contains(&true) {
        return Ok(());
    }
    let mut data = wire::header(mob.id);
    if changed[0] {
        data.push(if changed[1] { 0x86 } else { 6 }); // BODY
        crate::menu::write_stack(&mut data, registry, next[0])?;
    }
    if changed[1] {
        data.push(7); // SADDLE
        crate::menu::write_stack(&mut data, registry, next[1])?;
    }
    conn.send(104, &data)?;
    *prior = next.map(|item| item.cloned().map(Box::new));
    Ok(())
}

// ClientboundSetEquipmentPacket uses ordinal slots and a continuation
// bit on each entry except the last.
fn equipment(
    conn: &mut Socket,
    registry: &RegistrySnapshot,
    id: i32,
    entries: impl IntoIterator<Item = (usize, Option<crate::player_data::Item>)>,
) -> io::Result<()> {
    let mut entries = entries.into_iter().peekable();
    if entries.peek().is_none() {
        return Ok(());
    }
    let mut data = wire::header(id);
    while let Some((slot, item)) = entries.next() {
        data.push(slot as u8 | if entries.peek().is_some() { 0x80 } else { 0 });
        crate::menu::write_stack(&mut data, registry, item.as_ref())?;
    }
    conn.send(104, &data)
}

impl Observed {
    fn pair(session: &mut Session<'_>, mob: &Mob) -> io::Result<Self> {
        let kind = session
            .registry
            .id("minecraft:entity_type", mob.kind.id())
            .ok_or_else(|| invalid("missing mob entity type"))?;
        let head_yaw = wire::pack_degrees(mob.brain.head_yaw);
        let emerging = mob.warden.as_ref().is_some_and(|w| w.pose == 13);
        let spawn = wire::spawn_with_data(
            mob.id,
            mob.uuid,
            mob.pose,
            kind,
            head_yaw,
            i32::from(emerging),
        );
        let modifiers = Modifiers::of(mob);
        let attributes = modifiers.packet(mob, session.registry, None)?;
        let command_attributes = mob.attribute_packet(session.registry)?;
        let metadata = Metadata::of(
            mob,
            &session.world.visual_settings(),
            Metadata::INITIAL,
            session.registry,
        );
        let conn = &mut *session.conn;
        conn.send(0, &[])?; // ClientboundBundleDelimiterPacket
        conn.send(wire::ADD_ENTITY, &spawn)?;
        metadata.send(conn, mob, Metadata::INITIAL, session.registry)?;
        conn.send(crate::armor::UPDATE_ATTRIBUTES, &attributes)?;
        if let Some(data) = &command_attributes {
            conn.send(crate::armor::UPDATE_ATTRIBUTES, data)?;
        }
        let mut worn = [None, None];
        let mount_equipment = equipment_slots(mob).iter().any(Option::is_some);
        if mount_equipment {
            mount_gear(conn, session.registry, mob, &mut worn)?;
        }
        equipment(
            conn,
            session.registry,
            mob.id,
            (0..6).filter_map(|slot| {
                if !mount_equipment
                    || mob.protectors.is_some()
                    || mob.plugin_equipment_slot(slot).is_some()
                {
                    mob.equipped_item(slot).map(|item| (slot, Some(item)))
                } else {
                    None
                }
            }),
        )?;
        conn.send(0, &[])?;
        // Paper forces an absolute baseline when adding an observer.
        conn.send(
            wire::ENTITY_POSITION_SYNC,
            &wire::position(mob.id, mob.pose),
        )?;
        if mob.kind == Kind::Villager && mob.ticks == 0 && mob.villager.ai.hearts != 0 {
            event(session.conn, mob.id, 12)?;
        }
        if mob.brain.creaking.poof {
            event(session.conn, mob.id, 60)?;
        }
        if mob.brain.spawn_animation {
            // Mob.spawnAnim sends SILVERFISH_MERGE_ANIM after the level
            // event. Wait for pairing so the client can resolve the id.
            session.flush_effects(false)?;
            event(session.conn, mob.id, 20)?;
        }
        Ok(Self {
            uuid: mob.uuid,
            kind: mob.kind,
            base: mob.pose,
            mount: mob.brain.mob_mount,
            in_cart: mob.brain.cart.is_some() || mob.brain.mob_mount.is_some(),
            head_yaw,
            metadata,
            mannequin: mob.mannequin.clone(),
            modifiers,
            command_attributes,
            worn,
            gear: mob.gear,
            captain: mob.captain(),
            crossbow: mob.crossbow_state(),
            carried_item: mob.hand_item(0).cloned().map(Box::new),
            offhand: mob.hand_item(1).cloned().map(Box::new),
            plugin_equipment: mob.plugin_equipment.clone(),
            plugin_teleports: mob.plugin_teleports,
            witch_particles: mob.brain.witch.as_deref().map_or(0, |w| w.particles),
            passengers: Passengers::paired(mob),
            leash: mob.leash_holder(),
            sent_leash: None,
            damage_sequence: mob.damage_sequence,
            resurrection_sequence: mob.brain.resurrection_sequence,
            protection_teleport: mob.brain.protection_teleport,
            graze_sequence: mob.brain.graze_sequence,
            rabbit_jumps: mob.rabbit.jumps,
            fox_chew: mob.fox.as_ref().map_or(0, |f| f.chew),
            armadillo_peeks: mob.armadillo.as_ref().map_or(0, |a| a.peeks),
            lowering_head: mob.goat.as_ref().is_some_and(|g| g.lower_head()),
            treasure_sequence: mob.dolphin.as_ref().map_or(0, |d| d.treasure_sequence),
            // Pairing sends persistent state only, never earlier feed or birth events.
            heart_sequence: mob.brain.heart_sequence,
            command_swing: mob.brain.command_swing.sequence,
            wolf_teleports: mob.wolf.teleports,
            villager_events: [
                mob.villager.ai.hearts,
                mob.villager.ai.unhappy,
                mob.villager.ai.happy,
            ],
            golem_swings: mob.golem.swings,
            creaking_events: [mob.brain.creaking.attacks, mob.brain.creaking.shakes],
            boar_attacks: mob.nether.as_ref().map_or(0, |n| n.attacks),
            ravager_events: mob.ravager.as_ref().map_or([0; 3], |r| r.events),
            warden_events: mob.warden.as_ref().map_or([0; 3], |w| w.events),
            beam_sequence: mob.brain.guardian.beam_sequence,
            squid_sequence: mob.squid.as_ref().map_or(0, |s| s.sync),
            cure_sequence: mob.villager.cure_sequence,
            wolf_events: [
                mob.wolf.tame_sequence,
                mob.wolf.smoke_sequence,
                mob.wolf.broken_sequence,
            ],
            teleports: mob.brain.enderman.teleports,
            impulse_revision: mob.brain.impulse_revision,
            ticks: mob.ticks,
            clock: 0,
            delay: 0,
        })
    }

    fn update(
        &mut self,
        session: &mut Session<'_>,
        mob: &Mob,
        filter_velocity: bool,
        dense: bool,
    ) -> io::Result<()> {
        let metadata = Metadata::of(
            mob,
            &session.world.visual_settings(),
            self.metadata,
            session.registry,
        );
        let modifiers = Modifiers::of(mob);
        // A stronger hit during the damage cooldown can change health
        // without another ClientboundDamageEventPacket.
        let hit = mob.damage_sequence != self.damage_sequence;
        self.damage_sequence = mob.damage_sequence;
        if let Some(a) = &mob.armadillo
            && self.armadillo_peeks != a.peeks
        {
            event(session.conn, mob.id, 64)?;
            self.armadillo_peeks = a.peeks;
        }
        if let Some(goat) = &mob.goat
            && self.lowering_head != goat.lower_head()
        {
            self.lowering_head = goat.lower_head();
            event(
                session.conn,
                mob.id,
                if self.lowering_head { 58 } else { 59 },
            )?;
        }
        if let Some(fox) = &mob.fox
            && self.fox_chew != fox.chew
        {
            self.fox_chew = fox.chew;
            event(session.conn, mob.id, 45)?; // EntityEvent.FOX_EAT
        }
        if self.rabbit_jumps != mob.rabbit.jumps {
            event(session.conn, mob.id, 1)?; // EntityEvent.JUMP
            self.rabbit_jumps = mob.rabbit.jumps;
        }
        if self.graze_sequence != mob.brain.graze_sequence {
            event(session.conn, mob.id, 10)?; // EntityEvent.EAT_GRASS
            self.graze_sequence = mob.brain.graze_sequence;
        }
        if let Some(dolphin) = &mob.dolphin
            && self.treasure_sequence != dolphin.treasure_sequence
        {
            event(session.conn, mob.id, 38)?;
            self.treasure_sequence = dolphin.treasure_sequence;
        }
        if self.heart_sequence != mob.brain.heart_sequence {
            event(session.conn, mob.id, 18)?; // EntityEvent.IN_LOVE_HEARTS
            self.heart_sequence = mob.brain.heart_sequence;
        }
        let swing = mob.brain.command_swing;
        if swing.sequence != self.command_swing {
            self.command_swing = swing.sequence;
            if let Some(animation) = swing.animation {
                session.conn.send(123, &animation.body(mob.id))?;
            }
        }
        if matches!(
            mob.kind,
            Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Parrot
        ) || mob.kind.nautilus()
        {
            let ocelot = mob.kind == Kind::Ocelot;
            for (index, (revision, code)) in [
                (mob.wolf.tame_sequence, if ocelot { 41 } else { 7 }),
                (mob.wolf.smoke_sequence, if ocelot { 40 } else { 6 }),
                (mob.wolf.broken_sequence, 65),
            ]
            .into_iter()
            .enumerate()
            {
                if self.wolf_events[index] != revision {
                    event(session.conn, mob.id, code)?;
                    self.wolf_events[index] = revision;
                }
            }
        }
        if mob.kind == Kind::Villager {
            for (i, n) in [
                mob.villager.ai.hearts,
                mob.villager.ai.unhappy,
                mob.villager.ai.happy,
            ]
            .into_iter()
            .enumerate()
            {
                if self.villager_events[i] != n {
                    event(session.conn, mob.id, 12 + i as u8)?;
                    self.villager_events[i] = n;
                }
            }
        }
        if self.cure_sequence != mob.villager.cure_sequence {
            event(session.conn, mob.id, 16)?; // EntityEvent.ZOMBIE_CONVERTING
            self.cure_sequence = mob.villager.cure_sequence;
        }
        if let Some(squid) = &mob.squid
            && self.squid_sequence != squid.sync
        {
            event(session.conn, mob.id, 19)?; // EntityEvent.SQUID_ANIM_SYNCH
            self.squid_sequence = squid.sync;
        }
        if self.beam_sequence != mob.brain.guardian.beam_sequence {
            event(session.conn, mob.id, 21)?; // GUARDIAN_ATTACK_SOUND
            self.beam_sequence = mob.brain.guardian.beam_sequence;
        }
        if let Some(warden) = &mob.warden {
            // TENDRILS_SHIVER, START_ATTACKING, SONIC_CHARGE
            for (i, code) in [61, 4, 62].into_iter().enumerate() {
                if self.warden_events[i] != warden.events[i] {
                    event(session.conn, mob.id, code)?;
                }
            }
            self.warden_events = warden.events;
        }
        if let Some(ravager) = &mob.ravager {
            for (i, code) in [4, 39, 69].into_iter().enumerate() {
                if self.ravager_events[i] != ravager.events[i] {
                    event(session.conn, mob.id, code)?;
                }
            }
            self.ravager_events = ravager.events;
        }
        if mob.kind == Kind::Creaking {
            let current = [mob.brain.creaking.attacks, mob.brain.creaking.shakes];
            for (index, event_id) in [4, 66].into_iter().enumerate() {
                if current[index] != self.creaking_events[index] {
                    event(session.conn, mob.id, event_id)?;
                }
            }
            self.creaking_events = current;
        }
        if self.golem_swings != mob.golem.swings {
            event(session.conn, mob.id, 4)?;
            self.golem_swings = mob.golem.swings;
        }
        if let Some(state) = &mob.nether
            && self.boar_attacks != state.attacks
        {
            event(session.conn, mob.id, 4)?;
            self.boar_attacks = state.attacks;
        }
        let enderman_teleported = self.teleports != mob.brain.enderman.teleports;
        let teleported = enderman_teleported
            || self.wolf_teleports != mob.wolf.teleports
            || self.protection_teleport != mob.brain.protection_teleport
            || self.plugin_teleports != mob.plugin_teleports;
        self.plugin_teleports = mob.plugin_teleports;
        self.wolf_teleports = mob.wolf.teleports;
        if enderman_teleported {
            event(session.conn, mob.id, 46)?; // EntityEvent.TELEPORT
            self.teleports = mob.brain.enderman.teleports;
        }
        let interval = match mob.kind {
            Kind::Allay | Kind::Mannequin => 2,
            _ => 3,
        };
        if let Some(w) = mob.brain.witch.as_deref()
            && self.witch_particles != w.particles
        {
            event(session.conn, mob.id, 15)?; // WITCH_HAT_MAGIC
            self.witch_particles = w.particles;
        }
        let offhand = mob.hand_item(1);
        if mob.plugin_equipment_slot(1).is_none() && self.offhand.as_deref() != offhand {
            let mut body = wire::header(mob.id);
            body.push(1);
            crate::menu::write_stack(&mut body, session.registry, offhand)?;
            session.conn.send(104, &body)?;
            self.offhand = offhand.cloned().map(Box::new);
        }
        if mob.plugin_equipment_slot(0).is_none()
            && self.carried_item.as_deref() != mob.hand_item(0)
        {
            let mut body = wire::header(mob.id);
            body.push(0);
            crate::menu::write_stack(&mut body, session.registry, mob.hand_item(0))?;
            session.conn.send(104, &body)?;
            self.carried_item = mob.hand_item(0).cloned().map(Box::new);
        }
        if self.captain != mob.captain() {
            equipment(
                session.conn,
                session.registry,
                mob.id,
                [(5, mob.equipped_item(5))],
            )?;
            self.captain = mob.captain();
        }
        if self.plugin_equipment != mob.plugin_equipment {
            equipment(
                session.conn,
                session.registry,
                mob.id,
                (0..6).filter_map(|slot| {
                    let item = mob.plugin_equipment_slot(slot)?;
                    let previous = self
                        .plugin_equipment
                        .as_ref()
                        .and_then(|gear| gear[slot].as_ref());
                    (previous != Some(item)).then(|| (slot, item.clone()))
                }),
            )?;
            self.plugin_equipment.clone_from(&mob.plugin_equipment);
        }
        let previous = self.clock;
        self.clock += u64::from(mob.ticks.wrapping_sub(self.ticks) as u32);
        self.ticks = mob.ticks;
        // Shift the existing interval, rather than adding a second gate.
        // Crossing a boundary also catches up after skipped observer polls.
        let periods = if dense {
            let phase = (mob.id as u64).wrapping_add(mob.ticks as u64) % interval;
            (self.clock - previous + interval - 1 - phase) / interval
        } else {
            self.clock / interval - previous / interval
        };
        self.passengers.current = mob.rider_ids();
        self.mount = mob.brain.mob_mount;
        self.leash = mob.leash_holder();
        let pushed = self.impulse_revision != mob.brain.impulse_revision;
        self.impulse_revision = mob.brain.impulse_revision;
        let in_cart = mob.brain.cart.is_some() || mob.brain.mob_mount.is_some();
        let exited = self.in_cart && !in_cart;
        self.in_cart = in_cart;
        let command_attributes = mob.attribute_packet(session.registry)?;
        if !exited
            && metadata == self.metadata
            && self.mannequin == mob.mannequin
            && modifiers == self.modifiers
            && command_attributes == self.command_attributes
            && self.worn.each_ref().map(|item| item.as_deref()) == equipment_slots(mob)
            && self.gear == mob.gear
            && self.crossbow == mob.crossbow_state()
            && !hit
            && self.resurrection_sequence == mob.brain.resurrection_sequence
            && !pushed
            && !teleported
            && periods == 0
        {
            return Ok(());
        }
        if hit {
            damage(session, mob)?;
        }
        if self.protection_teleport != mob.brain.protection_teleport {
            self.protection_teleport = mob.brain.protection_teleport;
            event(session.conn, mob.id, crate::consumption::chorus::TELEPORT)?;
        }
        if self.resurrection_sequence != mob.brain.resurrection_sequence {
            self.resurrection_sequence = mob.brain.resurrection_sequence;
            event(session.conn, mob.id, 35)?;
        }
        if mob.health <= 0. && self.metadata.health > 0. {
            event(session.conn, mob.id, 3)?; // EntityEvent.DEATH
        }

        let movement = !dense || periods != 0 || exited || pushed || teleported || hit;
        if movement {
            self.delay += periods.max(1);
        }
        let pose = mob.pose;
        let force = teleported
            || session.world.send_full_position_for_hard_colliders
                && matches!(mob.kind, Kind::Shulker | Kind::HappyGhast)
            || self.delay > 400
            || self.base.grounded != pose.grounded
            || (mob.kind == Kind::HappyGhast
                && mob.brain.ghast.still > 0
                && (!self.metadata.ghast_still || self.base.pos != pose.pos));
        // The client positions passengers from their vehicle. On release
        // restart with an absolute baseline before ordinary relative moves.
        let moved = movement
            && !in_cart
            && (self.clock / 60 != previous / 60 || position_changed(self.base.pos, pose.pos));
        let before = wire::angles(self.base);
        let after = wire::angles(pose);
        let rotated = movement && before != after;
        let axes = moved.then(|| delta(self.base.pos, pose.pos)).flatten();
        let absolute = exited || (movement && !in_cart && (force || (moved && axes.is_none())));

        // EntityTypes.WITHER and BAT opt out of routine movement deltas.
        // ServerEntity handles explicit markHurt velocity separately below.
        let conn = &mut *session.conn;
        if movement && !in_cart && !filter_velocity && !matches!(mob.kind, Kind::Bat | Kind::Wither)
        {
            let diff = self
                .base
                .motion
                .into_iter()
                .zip(pose.motion)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f64>();
            if diff > 1.0e-7 || (diff > 0. && pose.motion == [0.; 3]) {
                self.base.motion = pose.motion;
                conn.send(wire::SET_ENTITY_MOTION, &wire::motion(mob.id, pose.motion))?;
            }
        }
        if absolute {
            conn.send(wire::ENTITY_POSITION_SYNC, &wire::position(mob.id, pose))?;
            if force {
                self.delay = 0;
            }
        } else if moved || rotated {
            let (kind, body) = relative(mob.id, pose.grounded, axes, rotated.then_some(after));
            conn.send(kind, &body)?;
        }
        let mut previous_metadata = self.metadata;
        if self.mannequin != mob.mannequin {
            previous_metadata.mannequin = false;
            self.mannequin.clone_from(&mob.mannequin);
        }
        metadata.send(conn, mob, previous_metadata, session.registry)?;
        self.metadata = metadata;
        mount_gear(conn, session.registry, mob, &mut self.worn)?;
        if self.crossbow != mob.crossbow_state() {
            if mob.plugin_equipment_slot(0).is_none() {
                equipment(conn, session.registry, mob.id, [(0, mob.main_hand())])?;
            }
            self.crossbow = mob.crossbow_state();
        }
        if self.gear != mob.gear {
            if mob.plugin_equipment_slot(5).is_none() {
                if self.gear.helmet() && !mob.gear.helmet() {
                    event(conn, mob.id, 49)?; // BREAK_HEAD
                }
                equipment(conn, session.registry, mob.id, [(5, mob.gear.piece(3))])?;
            }
            self.gear = mob.gear;
        }
        let modifiers_changed = self.modifiers != modifiers;
        if modifiers_changed {
            let attributes = modifiers.packet(mob, session.registry, Some(self.modifiers))?;
            conn.send(crate::armor::UPDATE_ATTRIBUTES, &attributes)?;
            self.modifiers = modifiers;
        }
        if modifiers_changed || self.command_attributes != command_attributes {
            if let Some(data) = &command_attributes {
                conn.send(crate::armor::UPDATE_ATTRIBUTES, data)?;
            }
            self.command_attributes = command_attributes;
        }
        let head_yaw = wire::pack_degrees(mob.brain.head_yaw);
        if movement && head_yaw != self.head_yaw {
            let mut head = wire::header(mob.id);
            head.push(head_yaw);
            conn.send(85, &head)?;
            self.head_yaw = head_yaw;
        }
        // markHurt sets syncVelocity on a full hit outside #no_impact (drown).
        // ServerEntity flushes it after the independently filtered pass.
        if hit && mob.damage_type != "minecraft:drown" {
            conn.send(wire::SET_ENTITY_MOTION, &wire::motion(mob.id, pose.motion))?;
        }
        if absolute || moved || in_cart {
            self.base.pos = pose.pos;
        }
        if absolute || rotated {
            self.base.rotation = pose.rotation;
        }
        if movement {
            self.base.grounded = pose.grounded;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sulfur_cube_swallowed_item_uses_body_equipment_slot() -> io::Result<()> {
        let mut cube = Mob::new(3, Kind::SulfurCube, EntityPose::default(), false)?;
        assert_eq!(equipment_slots(&cube), [None, None]);
        let swallowed = Item::new("minecraft:stone", 1)?;
        cube.mouth = Some(Box::new(swallowed.clone()));
        assert_eq!(equipment_slots(&cube), [Some(&swallowed), None]);
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn dense_movement_staggers_without_delaying_health_or_death() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let roster = Roster::default();
        let profile = Profile {
            name: "Alex".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let (view, _) = world.watch(CENTER)?;
        let settings = PlaySettings::default();
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut mob = Mob::new(3, Kind::Cow, EntityPose::default(), false)?;
        let mut seen = Observed::pair(&mut session, &mob)?;
        mob.ticks = 1;
        mob.health = 7.;
        mob.pose.pos[0] = 1.;
        mob.brain.head_yaw = 90.;
        seen.update(&mut session, &mob, false, true)?;
        assert_eq!(seen.metadata.health, 7.);
        assert_eq!(seen.base.pos[0], 0.);
        assert_eq!(seen.head_yaw, 0);
        mob.ticks = 3;
        seen.update(&mut session, &mob, false, true)?;
        assert_eq!(seen.base.pos[0], 1.);
        assert_eq!(seen.head_yaw, wire::pack_degrees(90.));
        mob.ticks = 4;
        mob.health = 0.;
        seen.update(&mut session, &mob, false, true)?;
        assert_eq!(seen.metadata.health, 0.);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn wither_velocity_deltas_and_mannequin_update_interval() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let roster = Roster::default();
        let profile = Profile {
            name: "Observer".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let settings = PlaySettings::default();
        for (kind, dense) in [
            (Kind::Wither, false),
            (Kind::Mannequin, false),
            (Kind::Cow, false),
            (Kind::Mannequin, true),
            (Kind::Cow, true),
        ] {
            let (view, _) = world.watch(CENTER)?;
            let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
            let mut session =
                Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
            let mut mob = Mob::new(6, kind, EntityPose::default(), false)?;
            let mut seen = Observed::pair(&mut session, &mob)?;
            let transport::Transport::Memory(bytes) = session.conn.stream() else {
                unreachable!()
            };
            let start = bytes.get_ref().len();
            mob.pose.motion = [0.5, 0., 0.];
            mob.pose.pos[0] = 1.;
            for tick in 1..=3 {
                mob.ticks = tick;
                seen.update(&mut session, &mob, false, dense)?;
                assert_eq!(
                    seen.base.pos[0] == 1.,
                    tick >= if kind == Kind::Mannequin { 2 } else { 3 }
                );
            }
            let transport::Transport::Memory(bytes) = session.conn.stream() else {
                unreachable!()
            };
            let mut packets = Connection::new(io::Cursor::new(bytes.get_ref()[start..].to_vec()));
            let mut ids = Vec::new();
            while let Ok(packet) = packets.receive() {
                ids.push(packet.id);
            }
            assert_eq!(ids.contains(&wire::SET_ENTITY_MOTION), kind != Kind::Wither);
            assert!(ids.iter().any(|id| *id != wire::SET_ENTITY_MOTION));
        }
        executor.shutdown().unwrap();
        Ok(())
    }

    fn metadata_packet(
        mob: &Mob,
        previous: Metadata,
        registry: &RegistrySnapshot,
    ) -> io::Result<Packet> {
        let visuals = crate::config::Visuals::default();
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        Metadata::of(mob, &visuals, previous, registry).send(&mut conn, mob, previous, registry)?;
        let transport::Transport::Memory(bytes) = conn.stream() else {
            unreachable!();
        };
        Connection::new(io::Cursor::new(bytes.get_ref().clone())).receive()
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn farm_animal_variants_use_exact_protocol_777_metadata() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let visuals = crate::config::Visuals::default();
        for (kind, slot, serializer, sound, sound_id, classic_id) in [
            (Kind::Cow, 18, 23, "minecraft:moody", 1, 0),
            (Kind::Pig, 19, 28, "minecraft:big", 0, 1),
            (Kind::Pig, 19, 28, "minecraft:mini", 2, 1),
            (Kind::Chicken, 18, 30, "minecraft:picky", 1, 0),
        ] {
            let mut mob = Mob::new(5, kind, EntityPose::default(), false)?;
            let previous = Metadata::of(&mob, &visuals, Metadata::INITIAL, &registry);
            mob.chicken_variant = ChickenVariant::Warm;
            mob.land_variant = ChickenVariant::Warm;
            mob.sound_variant = sound;
            let packet = metadata_packet(&mob, previous, &registry)?;
            assert_eq!(packet.id, wire::SET_ENTITY_DATA);
            assert_eq!(
                packet.payload,
                [
                    5,
                    slot,
                    serializer,
                    2,
                    slot + 1,
                    serializer + 1,
                    sound_id,
                    0xff
                ]
            );
            let previous = Metadata::of(&mob, &visuals, previous, &registry);
            mob.sound_variant = Kind::CLASSIC_SOUND;
            assert_eq!(
                metadata_packet(&mob, previous, &registry)?.payload,
                [5, slot + 1, serializer + 1, classic_id, 0xff]
            );
        }
        Ok(())
    }

    #[test]
    fn final_living_entities_protocol_777_metadata() -> io::Result<()> {
        use crate::entity_animals_variants::cow::MushroomVariant;

        let registry = crate::registry::terrain_registry(&[]);
        let visuals = crate::config::Visuals::default();
        let mut mooshroom = Mob::new(5, Kind::Mooshroom, EntityPose::default(), false)?;
        let previous = Metadata::of(&mooshroom, &visuals, Metadata::INITIAL, &registry);
        mooshroom.mooshroom_variant = MushroomVariant::Brown;
        assert_eq!(
            metadata_packet(&mooshroom, previous, &registry)?.payload,
            [5, 18, 1, 1, 255]
        );
        let previous = Metadata::of(&mooshroom, &visuals, previous, &registry);
        mooshroom.mooshroom_variant = MushroomVariant::Red;
        assert_eq!(
            metadata_packet(&mooshroom, previous, &registry)?.payload,
            [5, 18, 1, 0, 255]
        );

        for (kind, expected) in [
            (Kind::Sniffer, &[18, 35, 0, 19, 1, 0, 255][..]),
            (Kind::SulfurCube, &[18, 1, 2, 19, 1, 40, 20, 8, 1, 255][..]),
        ] {
            let mut mob = Mob::new(5, kind, EntityPose::default(), false)?;
            let mut previous = Metadata::of(&mob, &visuals, Metadata::INITIAL, &registry);
            previous.sniffer = None;
            previous.sulfur_cube = None;
            if let Some(cube) = &mut mob.sulfur_cube {
                cube.size = 2;
                cube.fuse = 40;
                cube.from_bucket = true;
            }
            let packet = metadata_packet(&mob, previous, &registry)?;
            assert_eq!(packet.id, wire::SET_ENTITY_DATA);
            assert_eq!(packet.payload[0], 5);
            assert_eq!(&packet.payload[1..], expected);
        }
        Ok(())
    }

    #[test]
    fn mannequin_protocol_777_metadata_encodes_avatar_and_description() -> io::Result<()> {
        let registry = crate::registry::terrain_registry(&[]);
        let base = Mob::new(5, Kind::Mannequin, EntityPose::default(), false)?;
        let mut previous = Metadata::of(
            &base,
            &crate::config::Visuals::default(),
            Metadata::INITIAL,
            &registry,
        );
        previous.mannequin = false;
        let mut fields = base.save();
        fields.insert("pose", Tag::String("crouching".into()));
        fields.insert("main_hand", Tag::String("left".into()));
        fields.insert("hidden_layers", Tag::List(vec![Tag::String("hat".into())]));
        fields.insert("profile", Tag::String("Alex".into()));
        fields.insert("immovable", Tag::Byte(1));
        fields.insert("description", Tag::String("Guide".into()));
        let prefix = [
            5, 6, 20, 5, // Entity ID and crouching pose
            15, 42, 0, 16, 0, 0x3f, // Left hand and visible layers
            17, 41, 0, 1, 4, b'A', b'l', b'e', b'x', 0, 0, 0, 0, 0, 0, // Profile
            18, 8, 1, 19, 6, // Immovable and optional description header
        ];
        let mut expected = prefix.to_vec();
        expected.extend([1, 8, 0, 5, b'G', b'u', b'i', b'd', b'e', 0xff]);
        let packet = metadata_packet(&Mob::load(5, &fields)?, previous, &registry)?;
        assert_eq!(packet.id, 101);
        assert_eq!(packet.payload, expected);

        fields.insert("hide_description", Tag::Byte(1));
        let packet = metadata_packet(&Mob::load(5, &fields)?, previous, &registry)?;
        let mut expected = prefix.to_vec();
        expected.extend([0, 0xff]);
        assert_eq!(packet.payload, expected);
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn illusioner_protocol_777_metadata_tracks_bow_and_spell_poses() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let visuals = crate::config::Visuals::default();
        let mut mob = Mob::new(5, Kind::Illusioner, EntityPose::default(), false)?;
        let idle = Metadata::of(&mob, &visuals, Metadata::INITIAL, &registry);
        mob.brain.pursuing = true;
        mob.brain.bow.drawing = 1;
        let drawing = Metadata::of(&mob, &visuals, idle, &registry);
        let packet = metadata_packet(&mob, idle, &registry)?;
        assert_eq!(packet.id, 101);
        assert_eq!(packet.payload, [5, 8, 0, 1, 15, 0, 4, 0xff]);

        mob.reset_bow();
        mob.brain.casting.spell = 4;
        let packet = metadata_packet(&mob, drawing, &registry)?;
        assert_eq!(packet.payload, [5, 8, 0, 0, 15, 0, 0, 17, 0, 4, 0xff]);
        Ok(())
    }

    #[test]
    fn zombie_raises_arms_after_five_ticks_during_second_half_of_cooldown() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut mob = Mob::new(5, Kind::Zombie, EntityPose::default(), false)?;
        let metadata = |mob: &Mob| {
            Metadata::of(
                mob,
                &crate::config::Visuals::default(),
                Metadata::INITIAL,
                &registry,
            )
        };
        mob.brain.pursuing = true;
        mob.brain.raise_arm_ticks = 4;
        assert!(!metadata(&mob).aggressive);
        mob.brain.raise_arm_ticks = 5;
        mob.brain.attack_delay = 10;
        let idle = metadata(&mob);
        assert!(!idle.aggressive);
        mob.brain.attack_delay = 9;
        assert_eq!(
            metadata_packet(&mob, idle, &registry)?.payload,
            [5, 15, 0, 4, 0xff]
        );
        mob.brain.pursuing = false;
        assert!(!metadata(&mob).aggressive);
        Ok(())
    }

    #[test]
    fn paired_mob_resends_its_player_passenger_after_retracking() -> io::Result<()> {
        use std::sync::Arc;

        let mut mob = Mob::new(5, Kind::Pig, EntityPose::default(), false)?;
        let seat = Arc::new(crate::mobs::Seat::new(mob.id, 300, [1; 16]));
        mob.brain.rider = Arc::downgrade(&seat);
        assert_eq!(mob.passenger(), Some(seat.player));

        let mut passengers = Passengers::paired(&mob);
        passengers.sync(mob.id, |_| false, |_, _| panic!("rider is hidden"))?;
        let send = |packet, body: &[u8]| {
            assert_eq!(packet, 109);
            assert_eq!(body, &[5, 1, 0xac, 2]);
            Ok(())
        };
        passengers.sync(mob.id, |id| id == 300, send)?;
        passengers.sync(mob.id, |_| true, |_, _| panic!("rider is unchanged"))?;

        let origin = mob.pose.chunk();
        let mut moved = mob.clone();
        moved.pose.pos[0] += 512.;
        assert_ne!(moved.pose.chunk(), origin);
        passengers.current = moved.rider_ids();
        passengers.sync(moved.id, |_| true, |_, _| panic!("rider stayed in view"))?;

        // A new pairing constructs a fresh baseline, even with the same IDs.
        let mut passengers = Passengers::paired(&moved);
        passengers.sync(moved.id, |id| id == 300, send)?;
        drop(seat);
        passengers.current = moved.rider_ids();
        passengers.sync(
            moved.id,
            |_| true,
            |packet, body| {
                assert_eq!(packet, 109);
                assert_eq!(body, &[5, 0]);
                Ok(())
            },
        )
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn ageable_subclass_metadata_follows_age_locked() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let visuals = crate::config::Visuals::default();
        for kind in [
            Kind::Rabbit,
            Kind::HappyGhast,
            Kind::PolarBear,
            Kind::Ocelot,
            Kind::Armadillo,
            Kind::Goat,
            Kind::Fox,
            Kind::Panda,
        ] {
            let mut mob = Mob::new(5, kind, EntityPose::default(), false)?;
            let old = Metadata::of(&mob, &visuals, Metadata::INITIAL, &registry);
            let mut expected = vec![5]; // Entity ID
            match kind {
                Kind::Rabbit => {
                    mob.rabbit.variant = 4;
                    expected.extend([18, 1, 4]);
                }
                Kind::HappyGhast => {
                    mob.brain.ghast.holder_ticks = 1;
                    mob.brain.ghast.still = 1;
                    expected.extend([18, 8, 1, 19, 8, 1]);
                }
                Kind::PolarBear => {
                    mob.bear_standing = true;
                    expected.extend([18, 8, 1]);
                }
                Kind::Ocelot => {
                    mob.cat.trusting = true;
                    expected.extend([18, 8, 1]);
                }
                Kind::Armadillo => {
                    mob.armadillo
                        .as_mut()
                        .unwrap()
                        .switch(crate::mobs::Shell::Scared);
                    expected.extend([18, 36, 2]);
                }
                Kind::Goat => {
                    let goat = mob.goat.as_mut().unwrap();
                    goat.screaming = !goat.screaming;
                    goat.horns = goat.horns.map(|horn| !horn);
                    expected.extend([
                        18,
                        8,
                        u8::from(goat.screaming),
                        19,
                        8,
                        u8::from(goat.horns[0]),
                        20,
                        8,
                        u8::from(goat.horns[1]),
                    ]);
                }
                Kind::Fox => {
                    let fox = mob.fox.as_mut().unwrap();
                    fox.snow = !fox.snow;
                    fox.flags ^= 32;
                    fox.trusted = [Some([1; 16]), Some([2; 16])];
                    expected.extend([18, 1, u8::from(fox.snow), 19, 0, fox.flags]);
                    expected.extend([20, 13, 1]);
                    expected.extend([1; 16]);
                    expected.extend([21, 13, 1]);
                    expected.extend([2; 16]);
                }
                Kind::Panda => {
                    let panda = mob.panda.as_mut().unwrap();
                    panda.unhappy = 128;
                    panda.sneeze = 2;
                    panda.eat = 3;
                    panda.genes = panda.genes.map(|gene| (gene + 1) % 7);
                    panda.flags ^= 2;
                    expected.extend([
                        18,
                        1,
                        128,
                        1,
                        19,
                        1,
                        2,
                        20,
                        1,
                        3,
                        21,
                        0,
                        panda.genes[0],
                        22,
                        0,
                        panda.genes[1],
                        23,
                        0,
                        panda.flags,
                    ]);
                }
                _ => unreachable!(),
            }
            mob.age_locked = !mob.age_locked;
            expected.extend([17, 8, u8::from(mob.age_locked), 0xff]);
            let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
            Metadata::of(&mob, &visuals, old, &registry).send(&mut conn, &mob, old, &registry)?;
            let transport::Transport::Memory(bytes) = conn.stream() else {
                unreachable!();
            };
            let packet = Connection::new(io::Cursor::new(bytes.get_ref().clone())).receive()?;
            assert_eq!(packet.id, wire::SET_ENTITY_DATA, "{kind:?}");
            assert_eq!(packet.payload, expected, "{kind:?}");
        }
        Ok(())
    }
}
