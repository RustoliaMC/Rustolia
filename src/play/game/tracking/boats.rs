//! ServerEntity tracks boats, rafts and minecarts as hard-colliding vehicles. Pair
//! after the rider entities so the client can resolve both passenger IDs.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::drops::wire;
use crate::nbt::{Tag, write_network};
use crate::play::world::{Boat, CommandMetadata};
use std::collections::btree_map::Entry;

pub(in crate::play::game) struct Tracker {
    seen: BTreeMap<i32, Seen>,
    spawns: SpawnBudget,
    filter_velocity: bool,
    ready: bool,
}

struct Seen {
    uuid: [u8; 16],
    frame: i32,
    data: Vehicle,
    movement: [f64; 3],
    position: crate::auxiliary::EntityPose,
    last_absolute: i32,
    seats: Vec<i32>,
    bubble_event: u32,
    activations: u32,
    spawner_resets: u32,
    sent_leash: Option<i32>,
}

#[derive(PartialEq)]
struct Vehicle {
    name: Option<Tag>,
    name_visible: bool,
    burning: bool,
    hurt: i32,
    direction: i32,
    damage: f32,
    paddles: [bool; 2],
    bubble: i32,
    display: u32,
    display_offset: i32,
    fueled: bool,
    command: CommandMetadata,
}

impl Vehicle {
    const INITIAL: Self = Self {
        name: None,
        name_visible: false,
        burning: false,
        hurt: 0,
        direction: 1,
        damage: 0.,
        paddles: [false; 2],
        bubble: 0,
        display: 0,
        display_offset: 6,
        fueled: false,
        command: CommandMetadata {
            command: None,
            output: None,
            name: None,
        },
    };

    fn of(boat: &Boat, registry: &crate::registry::RegistrySnapshot) -> Self {
        Self {
            name: boat.name_tag(),
            name_visible: boat.name_visible,
            burning: boat.fire_ticks > 0,
            hurt: boat.hurt_time,
            direction: boat.hurt_dir,
            damage: boat.damage,
            paddles: boat.paddles,
            bubble: boat.bubble_time,
            display: boat
                .display
                .as_deref()
                .and_then(|s| registry.block_id(s))
                .unwrap_or(0),
            display_offset: boat.display_offset,
            fueled: boat.fueled(),
            command: boat.command_metadata(),
        }
    }

    fn send(&self, conn: &mut Socket, id: i32, last: &Self) -> io::Result<()> {
        if last == self {
            return Ok(());
        }
        conn.send(wire::SET_ENTITY_DATA, &self.metadata(id, last)?)
    }

    fn metadata(&self, id: i32, last: &Self) -> io::Result<Vec<u8>> {
        let mut data = wire::header(id);
        if self.burning != last.burning {
            data.extend([0, 0, u8::from(self.burning)]);
        }
        if self.command.name != last.command.name {
            data.extend([2, 6, u8::from(self.command.name.is_some())]);
            if let Some(name) = &self.command.name {
                data.extend_from_slice(name);
            }
        } else if self.name != last.name {
            data.extend([2, 6, u8::from(self.name.is_some())]);
            if let Some(name) = self.name.as_ref() {
                data.extend(write_network(name).map_err(|_| invalid("invalid vehicle name"))?);
            }
        }
        if self.name_visible != last.name_visible {
            data.extend([3, 8, u8::from(self.name_visible)]);
        }
        for (index, value, prior) in [
            (8, self.hurt, last.hurt),
            (9, self.direction, last.direction),
        ] {
            if value != prior {
                data.extend([index, 1]); // INT (hurt direction alternates +/-1)
                put_varint(&mut data, value as u32 as usize);
            }
        }
        if self.damage != last.damage {
            data.extend([10, 3]); // FLOAT
            data.extend(self.damage.to_be_bytes());
        }
        for (index, (&on, prior)) in self.paddles.iter().zip(last.paddles).enumerate() {
            if on != prior {
                data.extend([11 + index as u8, 8, u8::from(on)]); // BOOLEAN
            }
        }
        if self.bubble != last.bubble {
            data.extend([13, 1]);
            put_varint(&mut data, self.bubble as u32 as usize);
        }
        if self.display != last.display {
            data.extend([11, 15]); // OPTIONAL_BLOCK_STATE
            put_varint(&mut data, self.display as usize);
        }
        if self.display_offset != last.display_offset {
            data.extend([12, 1]);
            put_varint(&mut data, self.display_offset as u32 as usize);
        }
        if self.fueled != last.fueled {
            // MinecartFurnace adds DATA_ID_FUEL after the optional display
            // block and display offset. Only boats have bubble metadata.
            data.extend([13, 8, u8::from(self.fueled)]);
        }
        if self.command.command != last.command.command {
            data.extend([13, 4]);
            crate::protocol::put_string(&mut data, self.command.command.as_deref().unwrap_or(""));
        }
        if self.command.output != last.command.output {
            data.extend([14, 5]);
            // The non-optional component codec uses a zero-length string for EMPTY.
            data.extend_from_slice(self.command.output.as_deref().unwrap_or(&[8, 0, 0]));
        }
        data.push(0xff);
        Ok(data)
    }
}

pub(in crate::play::game) fn passengers(conn: &mut Socket, id: i32, seats: &[i32]) -> io::Result<()> {
    let mut data = wire::header(id);
    put_varint(&mut data, seats.len());
    for &rider in seats {
        put_varint(&mut data, rider as usize);
    }
    conn.send(109, &data)
}

impl Tracker {
    pub(in crate::play::game) fn shown(&self, id: i32) -> bool {
        self.seen.contains_key(&id)
    }

    pub(in crate::play::game) fn new(filter_velocity: bool) -> Self {
        Self {
            seen: BTreeMap::new(),
            spawns: Default::default(),
            filter_velocity,
            ready: false,
        }
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        peers: &super::Tracker,
        mobs: &crate::play::game::mobs::Tracker,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if !player.client_load.ready() {
            self.ready = false;
            return Ok(());
        }
        let view = session.tracking_view();
        let boats = session.world.boat_snapshot(view);
        let mut visible = BTreeMap::new();
        for boat in boats {
            if hidden.contains(&boat.uuid) || !view.visible(boat.pose.chunk()) {
                continue;
            }
            let mut seats = boat.passengers();
            let mut range = session.world.tracking.other;
            if !seats.is_empty() {
                range.horizontal = range
                    .horizontal
                    .max(session.world.tracking.player.horizontal);
            }
            if !range.contains(player.pose.pos, boat.pose.pos, session.send_distance()) {
                continue;
            }
            // Keep the owner's driver-first order. A hidden or not yet
            // paired peer will be reconsidered on the next viewer poll.
            seats.retain(|&id| id == session.slot.id || peers.shown(id) || mobs.shown(id));
            visible.insert(boat.id, (boat, seats));
        }
        let conn = &mut *session.conn;
        self.spawns.begin(session.slot.tick());
        let removed: Vec<_> = self
            .seen
            .extract_if(.., |id, seen| {
                !self.ready || visible.get(id).is_none_or(|(b, _)| b.uuid != seen.uuid)
            })
            .map(|(id, _)| id)
            .collect();
        remove_entities(conn, &removed)?;
        self.ready = true;
        // Both endpoints must be paired before an attachment can be sent.
        let mut links = Vec::new();
        for (id, (boat, seats)) in visible {
            if !self.seen.contains_key(&id) && !self.spawns.take() {
                continue;
            }
            let leash = boat.leash.and_then(|l| l.holder);
            if leash.is_some() || self.seen.get(&id).is_some_and(|s| s.sent_leash.is_some()) {
                links.push((id, leash));
            }
            let frame = boat.ticks.div_euclid(3);
            let data = Vehicle::of(&boat, session.registry);
            let pose = boat.pose;
            match self.seen.entry(id) {
                Entry::Vacant(slot) => {
                    let kind = session
                        .registry
                        .id("minecraft:entity_type", boat.kind)
                        .ok_or_else(|| invalid("missing vehicle entity type"))?;
                    conn.send(0, &[])?;
                    conn.send(wire::ADD_ENTITY, &wire::spawn(id, boat.uuid, pose, kind))?;
                    data.send(
                        conn,
                        id,
                        &Vehicle {
                            display_offset: Boat::default_offset(boat.kind),
                            ..Vehicle::INITIAL
                        },
                    )?;
                    if !seats.is_empty() {
                        passengers(conn, id, &seats)?;
                    }
                    conn.send(0, &[])?;
                    conn.send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
                    slot.insert(Seen {
                        uuid: boat.uuid,
                        frame,
                        data,
                        movement: pose.motion,
                        position: pose,
                        last_absolute: frame,
                        seats,
                        bubble_event: boat.bubble_event.0,
                        activations: boat.activations,
                        spawner_resets: boat.spawner_resets,
                        sent_leash: None,
                    });
                }
                Entry::Occupied(mut slot) => {
                    let seen = slot.get_mut();
                    if boat.kind == Boat::TNT_CART && seen.activations != boat.activations {
                        let mut event = id.to_be_bytes().to_vec();
                        event.push(70); // EntityEvent.TNT_PRIME
                        conn.send(crate::armor::ENTITY_EVENT, &event)?;
                        seen.activations = boat.activations;
                    }
                    if boat.spawner_resets != seen.spawner_resets {
                        let mut event = id.to_be_bytes().to_vec();
                        event.push(1); // BaseSpawner.EVENT_SPAWN
                        conn.send(crate::armor::ENTITY_EVENT, &event)?;
                        seen.spawner_resets = boat.spawner_resets;
                    }
                    if seats != seen.seats {
                        passengers(conn, id, &seats)?;
                        seen.seats = seats;
                    }
                    if seen.bubble_event != boat.bubble_event.0 {
                        let mut event = id.to_be_bytes().to_vec();
                        event.push(boat.bubble_event.1);
                        conn.send(crate::armor::ENTITY_EVENT, &event)?;
                        seen.bubble_event = boat.bubble_event.0;
                    }
                    if frame == seen.frame && data == seen.data {
                        continue;
                    }
                    seen.frame = frame;
                    let diff = seen
                        .movement
                        .into_iter()
                        .zip(pose.motion)
                        .map(|(a, b)| (a - b) * (a - b))
                        .sum::<f64>();
                    if diff > 1.0e-7 || (diff > 0. && pose.motion == [0.; 3]) {
                        seen.movement = pose.motion;
                        if !self.filter_velocity {
                            conn.send(wire::SET_ENTITY_MOTION, &wire::motion(id, pose.motion))?;
                        }
                    }
                    let delta = super::movement::delta(seen.position.pos, pose.pos);
                    if !session.world.send_full_position_for_hard_colliders
                        && frame.wrapping_sub(seen.last_absolute) < 133
                        && pose.grounded == seen.position.grounded
                        && let Some(delta) = delta
                    {
                        let rotation = pose
                            .rotation
                            .map(|v| (v * 256. / 360.).floor() as i32 as u8);
                        let (packet, bytes) = super::movement::relative(
                            id,
                            pose.grounded,
                            Some(delta),
                            Some(rotation),
                        );
                        conn.send(packet, &bytes)?;
                    } else {
                        conn.send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
                        seen.last_absolute = frame;
                    }
                    seen.position = pose;
                    data.send(conn, id, &seen.data)?;
                    if data.direction != seen.data.direction {
                        // VehicleEntity.hurtServer also marks syncVelocity,
                        // independently of Canvas's normal velocity filter.
                        conn.send(wire::SET_ENTITY_MOTION, &wire::motion(id, pose.motion))?;
                    }
                    seen.data = data;
                }
            }
        }
        for (id, leash) in links {
            let holder = leash.filter(|&h| {
                h == session.slot.id || peers.shown(h) || mobs.leash_target(h) || self.shown(h)
            });
            if let Some(seen) = self.seen.get_mut(&id)
                && holder != seen.sent_leash
            {
                crate::play::game::mobs::send_link(conn, id, holder)?;
                seen.sent_leash = holder;
            }
        }
        Ok(())
    }
}

#[test]
fn command_minecart_metadata_includes_display_command_and_output() -> io::Result<()> {
    let vehicle = Vehicle {
        display: 9,
        display_offset: 4,
        command: CommandMetadata {
            command: Some("say hello".into()),
            output: Some(Arc::from(&[8, 0, 2, b'o', b'k'][..])),
            name: None,
        },
        ..Vehicle::INITIAL
    };
    let mut expected = vec![42, 11, 15, 9, 12, 1, 4, 13, 4, 9];
    expected.extend(b"say hello");
    expected.extend([14, 5, 8, 0, 2, b'o', b'k', 255]);
    assert_eq!(vehicle.metadata(42, &Vehicle::INITIAL)?, expected);
    let cleared = Vehicle::INITIAL.metadata(42, &vehicle)?;
    assert_eq!(
        cleared,
        [42, 11, 15, 0, 12, 1, 6, 13, 4, 0, 14, 5, 8, 0, 0, 255]
    );
    Ok(())
}
