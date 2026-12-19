//! The level owns the transmitter set. Most mobs have zero transmit range.
//! Share one projection of the exceptional mobs across all receivers per tick.
use super::*;
use crate::attributes::Key;
use crate::commands::{data::Candidate, view::IconEdit};
use crate::play::roster::Slot;
use crate::protocol::waypoint::Icon;

pub(in crate::play) struct Source {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub name: Option<String>,
    pub icon: Icon,
    pub pose: EntityPose,
    pub range: f64,
}

#[derive(Default)]
pub(super) struct Catalog {
    possible: bool,
    current: Option<(i64, Arc<[Source]>)>,
}

impl Catalog {
    pub(super) fn changed(&mut self, transmitter: bool) {
        self.possible |= transmitter;
        self.current = None;
    }
}

impl World {
    pub(in crate::play) fn modify_waypoint(
        &self,
        target: Candidate,
        edit: IconEdit,
    ) -> io::Result<bool> {
        if self.staged_copy() {
            return Err(invalid("Cannot edit a copied world"));
        }
        if target.kind == "minecraft:ender_dragon" {
            return self.edit_dragon_waypoint(target, edit);
        }
        if target.kind != armor_stands::ID {
            if Kind::from_id(target.kind).is_none() {
                return Ok(false);
            }
            return self.access_living(target, true, move |m| {
                m.waypoint.apply(&edit);
                Ok(true)
            });
        }
        let key = EntityPose {
            pos: target.pos,
            ..Default::default()
        }
        .chunk();
        let live = self.live.clone();
        let mobs = self.mobs.clone();
        Slot::on_region(&self.live, key, move || {
            let Some(sim) = mobs.get() else { return false };
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|c| c.status == FullChunkStatus::EntityTicking)
            {
                return false;
            }
            let _guard = sim.rewards.read().unwrap();
            let mut stands = sim.stands.lock().unwrap();
            let Some(stand) = stands.get_mut(&key).and_then(|group| {
                group
                    .iter_mut()
                    .find(|s| s.id == target.id && s.uuid == target.uuid && s.health > 0.)
            }) else {
                return false;
            };
            stand.waypoint.apply(&edit);
            true
        })
    }

    pub(in crate::play) fn mob_waypoints(&self, listing: bool) -> Arc<[Source]> {
        let Some(sim) = self.mobs.get() else {
            return Arc::default();
        };
        let tick = sim.clock.game_time();
        let mut state = sim.state.lock().unwrap();
        if !listing {
            if !state.waypoints.possible {
                return Arc::default();
            }
            if let Some((at, sources)) = &state.waypoints.current
                && *at == tick
            {
                return sources.clone();
            }
        }
        let mut possible = false;
        let mut sources = Vec::new();
        for group in state.by_chunk.values() {
            for mob in group.iter() {
                let configured = mob.attributes.has(Key::Transmit);
                possible |= configured;
                let edited = listing && mob.waypoint.revision != 0;
                if (!configured && !edited) || mob.health <= 0. {
                    continue;
                }
                let range = mob
                    .native_attribute(Key::Transmit)
                    .map_or(0., |base| mob.attributes.value(Key::Transmit, &base));
                if range <= 0. && !edited {
                    continue;
                }
                sources.push(Source {
                    id: mob.id,
                    uuid: mob.uuid,
                    pose: mob.pose,
                    kind: mob.kind.id(),
                    name: mob.custom_name.clone(),
                    icon: mob.waypoint.clone(),
                    range,
                });
            }
        }
        state.waypoints.possible = possible;
        if !listing {
            let sources: Arc<[Source]> = sources.into();
            state.waypoints.current = Some((tick, sources.clone()));
            return sources;
        }
        drop(state);
        // WaypointCommand explicitly tracks edited living entities even if
        // their zero transmit range prevents a normal player connection.
        for group in sim.stands.lock().unwrap().values() {
            for stand in group
                .iter()
                .filter(|s| s.waypoint.revision != 0 && s.health > 0.)
            {
                sources.push(Source {
                    id: stand.id,
                    uuid: stand.uuid,
                    pose: stand.pose,
                    kind: armor_stands::ID,
                    name: stand.name.clone(),
                    icon: stand.waypoint.clone(),
                    range: 0.,
                });
            }
        }
        if let Some((actor, icon)) = self.dragon_waypoint() {
            sources.push(Source {
                id: actor.id,
                uuid: actor.uuid,
                pose: actor.pose,
                kind: "minecraft:ender_dragon",
                name: None,
                icon,
                range: 0.,
            });
        }
        sources.retain(|m| {
            self.live
                .chunk_state(m.pose.chunk())
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
        });
        sources.into()
    }
}
