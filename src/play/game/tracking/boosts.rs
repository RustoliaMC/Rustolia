//! Attached rockets follow the player tracker. A peer losing the player
//! (logout, transfer, visibility change) also loses every attached rocket.
use super::thrown::Flight;
use super::*;
use crate::drops::wire;
use crate::play::game::boost::Rocket;
use std::collections::btree_map::Entry;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    nearby: Vec<(i32, Arc<[Rocket]>)>,
    known: BTreeMap<i32, (bool, Flight<10>)>,
}

impl Tracker {
    pub(super) fn observe(&mut self, owner: i32, rockets: Arc<[Rocket]>) {
        self.nearby.push((owner, rockets));
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
        id: i32,
        player: &Player,
        settings: &PlaySettings,
        hidden: &std::collections::HashSet<[u8; 16]>,
    ) -> io::Result<()> {
        if self.known.is_empty() && self.nearby.is_empty() && player.life.rockets.is_empty() {
            return Ok(());
        }
        let range =
            (64 * settings.entity_broadcast_range_percentage.clamp(10, 1000) / 100).min(2 * 16);
        let active = self
            .nearby
            .iter()
            .map(|(owner, rockets)| (*owner, rockets.as_ref()))
            .chain(std::iter::once((id, player.life.rockets.as_slice())));
        for (owner, rockets) in active {
            for rocket in rockets {
                if hidden.contains(&rocket.uuid) {
                    continue;
                }
                let [x, _, z] = rocket.pose.pos;
                if owner != id
                    && (x - player.pose.pos[0]).powi(2) + (z - player.pose.pos[2]).powi(2)
                        > f64::from(range * range)
                {
                    continue;
                }
                let key = rocket.id;
                if rocket.exploded {
                    if self.known.remove(&key).is_some() {
                        conn.send(wire::REMOVE_ENTITIES, &wire::remove(key))?;
                    }
                    continue;
                }
                match self.known.entry(key) {
                    Entry::Vacant(entry) => {
                        pair(
                            conn,
                            registry,
                            owner,
                            rocket,
                            settings.strip_lore_from_entity_items,
                        )?;
                        entry.insert((true, Flight::new(rocket.pose, rocket.age, 0)));
                    }
                    Entry::Occupied(mut entry) => {
                        let (seen, flight) = entry.get_mut();
                        *seen = true;
                        flight.update(
                            key,
                            rocket.pose,
                            rocket.age,
                            0,
                            settings.filter_velocity_packet,
                            &mut |kind, data| conn.send(kind, data),
                        )?;
                    }
                }
            }
        }
        self.nearby.clear();
        for (id, _) in self
            .known
            .extract_if(.., |_, (seen, _)| !std::mem::take(seen))
        {
            conn.send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        Ok(())
    }
}

fn pair(
    conn: &mut Socket,
    registry: &RegistrySnapshot,
    owner: i32,
    rocket: &Rocket,
    strip_lore: bool,
) -> io::Result<()> {
    let kind = registry
        .id("minecraft:entity_type", "minecraft:firework_rocket")
        .ok_or_else(|| invalid("missing rocket type"))?;
    let mut data = wire::header(rocket.id);
    data.extend([8, 7]); // DATA_ID_FIREWORKS_ITEM
    crate::menu::write_stack_filtered(&mut data, registry, Some(rocket.item.as_ref()), strip_lore)?;
    data.extend([9, 19]); // DATA_ATTACHED_TO_TARGET, OPTIONAL_UNSIGNED_INT
    put_varint(&mut data, owner as usize + 1);
    data.push(0xff);
    let spawn = wire::spawn_with_data(rocket.id, rocket.uuid, rocket.pose, kind, 0, owner);
    conn.send(0, &[])?;
    conn.send(wire::ADD_ENTITY, &spawn)?;
    conn.send(wire::SET_ENTITY_DATA, &data)?;
    conn.send(0, &[])?;
    conn.send(
        wire::ENTITY_POSITION_SYNC,
        &wire::position(rocket.id, rocket.pose),
    )
}
