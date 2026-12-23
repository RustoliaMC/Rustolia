//! LivingEntity metadata followed by ArmorStand's flags and six Rotations.
use super::*;
use crate::drops::wire;
use crate::nbt::write_network;
use crate::play::world::ArmorStand;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    seen: BTreeMap<i32, ArmorStand>,
    spawns: SpawnBudget,
}

impl Tracker {
    pub(in crate::play::game) fn shown(&self, id: i32) -> bool {
        self.seen.contains_key(&id)
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        strip_lore: bool,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.seen.clear();
            return Ok(());
        }
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        let mut current: BTreeMap<_, _> = session
            .world
            .armor_stands(session.tracking_view())
            .into_iter()
            .filter(|s| !hidden.contains(&s.uuid))
            .filter(|s| range.contains(player.pose.pos, s.pose.pos, distance))
            .map(|s| (s.id, s))
            .collect();
        let removed: Vec<_> = self
            .seen
            .extract_if(.., |id, previous| {
                current.get(id).is_none_or(|s| s.uuid != previous.uuid)
            })
            .map(|(id, _)| id)
            .collect();
        remove_entities(session.conn, &removed)?;
        self.spawns.begin(session.slot.tick());
        current.retain(|id, _| self.seen.contains_key(id) || self.spawns.take());
        for (&id, stand) in &current {
            let old = self.seen.get(&id).filter(|s| s.uuid == stand.uuid);
            let conn = &mut *session.conn;
            if let Some(old) = old {
                if old.pose.pos != stand.pose.pos
                    || old.pose.grounded != stand.pose.grounded
                    || old.pose.motion != stand.pose.motion
                    || old.pose.rotation != stand.pose.rotation
                {
                    conn.send(wire::ENTITY_POSITION_SYNC, &wire::position(id, stand.pose))?;
                }
                if old.command_swing.sequence != stand.command_swing.sequence
                    && let Some(animation) = stand.command_swing.animation
                {
                    conn.send(123, &animation.body(id))?;
                }
                if old.wobble != stand.wobble {
                    let mut event = id.to_be_bytes().to_vec();
                    event.push(32);
                    conn.send(crate::armor::ENTITY_EVENT, &event)?;
                }
            } else {
                let kind = session
                    .registry
                    .id("minecraft:entity_type", "minecraft:armor_stand")
                    .ok_or_else(|| invalid("missing armor stand entity type"))?;
                conn.send(0, &[])?;
                conn.send(
                    wire::ADD_ENTITY,
                    &wire::spawn(id, stand.uuid, stand.pose, kind),
                )?;
            }
            let appearance = &stand.appearance;
            let previous = old.map(|s| s.appearance).unwrap_or_default();
            let shared = |s: &ArmorStand| {
                u8::from(s.fire_ticks > 0)
                    | u8::from(s.appearance.invisible) << 5
                    | u8::from(s.glowing) << 6
            };
            let flags_changed = old.map_or(0, shared) != shared(stand);
            let health_changed = old.is_none_or(|s| s.health != stand.health);
            let name = stand.name_tag();
            let rename = old.and_then(ArmorStand::name_tag) != name;
            let silence = old.is_some_and(|s| s.silent) != stand.silent;
            if flags_changed || health_changed || previous != *appearance || rename || silence {
                let mut data = wire::header(id);
                if flags_changed {
                    data.extend([0, 0, shared(stand)]);
                }
                if rename {
                    data.extend([2, 6, u8::from(name.is_some())]);
                    if let Some(name) = &name {
                        data.extend(
                            write_network(name).map_err(|_| invalid("invalid armor stand name"))?,
                        );
                    }
                }
                if previous.name_visible != appearance.name_visible {
                    data.extend([3, 8, u8::from(appearance.name_visible)]);
                }
                if silence {
                    data.extend([4, 8, u8::from(stand.silent)]);
                }
                if previous.no_gravity != appearance.no_gravity {
                    data.extend([5, 8, u8::from(appearance.no_gravity)]);
                }
                if health_changed {
                    data.extend([9, 3]);
                    data.extend(stand.health.to_be_bytes());
                }
                if previous.flags != appearance.flags {
                    data.extend([15, 0, appearance.flags]);
                }
                for (joint, rotation) in appearance.rotations.iter().enumerate() {
                    if previous.rotations[joint] != *rotation {
                        data.extend([16 + joint as u8, 9]);
                        for angle in rotation {
                            data.extend(angle.to_be_bytes());
                        }
                    }
                }
                data.push(255);
                conn.send(wire::SET_ENTITY_DATA, &data)?;
            }
            let mut changes = (0usize..6)
                .filter(|&slot| {
                    stand.equipment[slot].as_ref() != old.and_then(|s| s.equipment[slot].as_ref())
                })
                .peekable();
            if changes.peek().is_some() {
                let mut packet = wire::header(id);
                while let Some(slot) = changes.next() {
                    packet.push(slot as u8 | if changes.peek().is_some() { 0x80 } else { 0 });
                    crate::menu::write_stack_filtered(
                        &mut packet,
                        session.registry,
                        stand.equipment[slot].as_ref(),
                        strip_lore,
                    )?;
                }
                conn.send(104, &packet)?;
            }
            if old.is_none() {
                conn.send(0, &[])?;
            }
        }
        self.seen = current;
        Ok(())
    }
}
