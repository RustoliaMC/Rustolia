//! Keep camera reads on the installed, immutable entity snapshots. Command
//! mutations revalidate the selected UUID under the matching chunk's owner.
use super::*;
use crate::commands::{data::Candidate, view::Animation};
use crate::play::{HitMob, roster::Slot};
use crate::registry::CollisionBox;

type Sample = (HitMob, f64, CollisionBox);

fn sample(
    kind: &'static str,
    uuid: [u8; 16],
    pose: EntityPose,
    health: f32,
    body: CollisionBox,
) -> Sample {
    let eye = (body.max[1] - body.min[1]) * 0.85;
    (
        HitMob {
            uuid,
            kind,
            pose,
            health,
        },
        eye,
        body,
    )
}

fn find<V, T>(
    groups: &HashMap<ChunkPos, V>,
    center: Option<ChunkPos>,
    mut visit: impl FnMut(&V) -> Option<T>,
) -> Option<T> {
    if let Some(center) = center {
        if let Some(value) = groups.get(&center).and_then(&mut visit) {
            return Some(value);
        }
        return grid(center)
            .filter(|&k| k != center)
            .filter_map(|k| groups.get(&k))
            .find_map(visit);
    }
    groups.values().find_map(visit)
}

impl World {
    pub(in crate::play) fn camera_entity(
        &self,
        center: Option<ChunkPos>,
        id: i32,
        uuid: Option<[u8; 16]>,
    ) -> Option<Sample> {
        let sim = self.mobs.get()?;
        let matches = |n: i32, u: [u8; 16]| n == id && uuid.is_none_or(|expected| u == expected);
        let mob = find(&sim.state.lock().unwrap().by_chunk, center, |group| {
            let m = group
                .iter()
                .find(|m| matches(m.id, m.uuid) && m.health > 0.)?;
            let mut data = sample(m.kind.id(), m.uuid, m.pose, m.health, m.body(m.pose.pos));
            data.1 = m.eyes()[1] - m.pose.pos[1];
            Some(data)
        });
        if mob.is_some() {
            return mob;
        }
        let stand = find(&sim.stands.lock().unwrap(), center, |group| {
            let stand = group
                .iter()
                .find(|s| matches(s.id, s.uuid) && s.health > 0.)?;
            Some(sample(
                armor_stands::ID,
                stand.uuid,
                stand.pose,
                stand.health,
                stand.body(),
            ))
        });
        if stand.is_some() {
            return stand;
        }
        let vehicle = find(&sim.boats.lock().unwrap(), center, |group| {
            let boat = group.iter().find(|b| matches(b.id, b.uuid))?;
            Some(sample(boat.kind, boat.uuid, boat.pose, 0., boat.body()))
        });
        if vehicle.is_some() {
            return vehicle;
        }
        let projectile = find(&sim.shots.lock().unwrap(), center, |group| {
            let shot = &group
                .iter()
                .find(|f| matches(f.shot.id, f.shot.uuid) && f.shot.hit.is_none())?
                .shot;
            Some(sample(
                shot.kind.id(),
                shot.uuid,
                shot.pose,
                0.,
                shot.body(),
            ))
        });
        if projectile.is_some() {
            return projectile;
        }
        if let Some(dragon) = self
            .dragon()
            .filter(|d| matches(d.id, d.uuid) && d.health > 0.)
        {
            let [x, y, z] = dragon.pose.pos;
            let body = CollisionBox {
                min: [x - 8., y, z - 8.],
                max: [x + 8., y + 8., z + 8.],
            };
            return Some(sample(
                "minecraft:ender_dragon",
                dragon.uuid,
                dragon.pose,
                dragon.health,
                body,
            ));
        }
        if let Some(crystal) = self.crystal(id).filter(|c| matches(c.id, c.uuid)) {
            return Some(sample(
                "minecraft:end_crystal",
                crystal.uuid,
                crystal.pose,
                0.,
                crystal.bounds(),
            ));
        }
        let (kind, uuid, pose) = self.ground.get()?.camera_ground(center, id, uuid)?;
        let half = if kind == "minecraft:item" {
            0.125
        } else {
            0.25
        };
        let [x, y, z] = pose.pos;
        let body = CollisionBox {
            min: [x - half, y, z - half],
            max: [x + half, y + 2. * half, z + half],
        };
        Some(sample(kind, uuid, pose, 0., body))
    }

    // The server may observe a nonliving entity in a multi-target swing.
    // Return false for it, just as the command tracker omits its result.
    pub(in crate::play) fn animate_entity(
        &self,
        target: Candidate,
        action: Animation,
    ) -> io::Result<bool> {
        if self.staged_copy() {
            return Err(invalid("Cannot modify copied entity data"));
        }
        if target.kind == "minecraft:ender_dragon" {
            return self.animate_dragon(target, action);
        }
        let key = EntityPose {
            pos: target.pos,
            ..Default::default()
        }
        .chunk();
        let live = self.live.clone();
        let mobs = self.mobs.clone();
        let ground = self.ground.clone();
        Slot::on_region(&self.live, key, move || {
            if !live.owns(key)
                || !live
                    .chunk_state(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                return false;
            }
            let Some(sim) = mobs.get() else { return false };
            let _guard = sim.rewards.read().unwrap();
            let same = |id: i32, uuid: [u8; 16]| id == target.id && uuid == target.uuid;
            if Kind::from_id(target.kind).is_some() {
                let mut state = sim.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    return false;
                };
                let Some(i) = group
                    .iter()
                    .position(|m| same(m.id, m.uuid) && m.health > 0.)
                else {
                    return false;
                };
                let m = &mut Arc::make_mut(group)[i];
                match action {
                    Animation::Rotate(turn) => {
                        m.pose.rotation = turn.rotation(m.pose.pos, m.pose.rotation);
                        m.brain.head_yaw = m.pose.rotation[0];
                        m.brain.last_head_yaw = m.brain.head_yaw;
                    }
                    Animation::Swing(swing) => m.brain.command_swing.start(
                        m.ticks,
                        swing,
                        m.effects.swing_duration(swing.duration),
                    ),
                }
                return true;
            }
            if target.kind == armor_stands::ID {
                let mut groups = sim.stands.lock().unwrap();
                let Some(stand) = groups
                    .get_mut(&key)
                    .and_then(|g| g.iter_mut().find(|s| same(s.id, s.uuid) && s.health > 0.))
                else {
                    return false;
                };
                match action {
                    Animation::Rotate(turn) => {
                        stand.pose.rotation = turn.rotation(stand.pose.pos, stand.pose.rotation)
                    }
                    Animation::Swing(swing) => {
                        stand
                            .command_swing
                            .start(stand.ticks, swing, swing.duration)
                    }
                }
                return true;
            }
            let Animation::Rotate(turn) = action else {
                return false;
            };
            if matches!(target.kind, "minecraft:item" | "minecraft:experience_orb") {
                return ground
                    .get()
                    .is_some_and(|g| g.turn_ground(key, target, turn));
            }
            if let Some(boat) = sim
                .boats
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|g| g.iter_mut().find(|b| same(b.id, b.uuid)))
            {
                boat.pose.rotation = turn.rotation(boat.pose.pos, boat.pose.rotation);
                return true;
            }
            let mut shots = sim.shots.lock().unwrap();
            let Some(group) = shots.get_mut(&key) else {
                return false;
            };
            let Some(i) = group
                .iter()
                .position(|f| same(f.shot.id, f.shot.uuid) && f.shot.hit.is_none())
            else {
                return false;
            };
            let shot = &mut Arc::make_mut(group)[i].shot;
            shot.pose.rotation = turn.rotation(shot.pose.pos, shot.pose.rotation);
            true
        })
    }
}
