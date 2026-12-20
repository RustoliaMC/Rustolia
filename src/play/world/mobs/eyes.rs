//! EyeOfEnder is an Entity, not a Projectile. Its position integrates the
//! previous velocity and ignores intervening terrain on the way to the signal.
use super::*;
use crate::player_data::Item;
use crate::random::{LegacyRandomSource, RandomSource};

mod saved;

#[derive(Clone)]
pub(in crate::play) struct Eye {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub item: Item,
    pub ticks: i32,
    // EyeOfEnder.addAdditionalSaveData only writes the carried stack.
    target: Option<[f64; 3]>,
    life: u8,
    survives: bool,
}

impl Eye {
    fn signal(start: [f64; 3], target: [i32; 3]) -> [f64; 3] {
        let [x, y, z] = start;
        let end = target.map(f64::from);
        let dx = end[0] - x;
        let dz = end[2] - z;
        let distance = (dx * dx + dz * dz).sqrt();
        if distance > 12. {
            [x + dx / distance * 12., y + 8., z + dz / distance * 12.]
        } else {
            end
        }
    }

    fn step(&mut self) {
        let [vx, vy, vz] = self.pose.motion;
        self.pose.pos = std::array::from_fn(|i| self.pose.pos[i] + self.pose.motion[i]);
        if let Some([tx, ty, tz]) = self.target {
            let [x, y, z] = self.pose.pos;
            let dx = tx - x;
            let dz = tz - z;
            let distance = (dx * dx + dz * dz).sqrt();
            let speed = (vx * vx + vz * vz).sqrt();
            let mut wanted = speed + 0.0025 * (distance - speed);
            let mut vertical = vy;
            if distance < 1. {
                wanted *= 0.8;
                vertical *= 0.8;
            }
            // A player standing exactly above the locate position has no
            // horizontal direction. Never publish a non-finite entity pose.
            let scale = if distance == 0. {
                0.
            } else {
                wanted / distance
            };
            let vertical_target = if y - vy < ty { 1. } else { -1. };
            self.pose.motion = [
                dx * scale,
                vertical + (vertical_target - vertical) * 0.015,
                dz * scale,
            ];
        }
        self.ticks = self.ticks.saturating_add(1);
        self.life += 1;
    }
}

impl World {
    /// Compute the relocated rings outside the owner. Neither the search
    /// nor the flight takes a generation ticket on a stronghold.
    pub(in crate::play) fn eye_target(&self, pos: [i32; 3], now: i64) -> Option<[i32; 3]> {
        self.find_structure(&["minecraft:stronghold"], pos, now)
            .ok()?
            .map(|(_, target)| target)
    }

    pub(in crate::play) fn launch_eye(
        &self,
        view: &View,
        start: [f64; 3],
        target: [i32; 3],
        mut item: Item,
    ) -> io::Result<bool> {
        let pose = EntityPose {
            pos: start,
            ..Default::default()
        };
        pose.validate()?;
        let key = pose.chunk();
        if key != view.center || item.id != "minecraft:ender_eye" || item.count == 0 {
            return Ok(false);
        }
        item.count = 1;
        let Some(sim) = self.mobs.get() else {
            return Ok(false);
        };
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let mut rng = LegacyRandomSource::new(i64::from_be_bytes(uuid[..8].try_into().unwrap()));
        let eye = Eye {
            id: sim.allocate()?,
            uuid,
            pose,
            item,
            ticks: 0,
            life: 0,
            target: Some(Eye::signal(start, target)),
            survives: rng.next_bounded(5) > 0,
        };
        let residents = self.mobs.clone();
        self.call(key, move |chunks| {
            if !chunks
                .get(&key)
                .is_some_and(|loaded| loaded.editable && !loaded.copied)
            {
                return false;
            }
            let Some(sim) = residents.get() else {
                return false;
            };
            let mut eyes = sim.eyes.lock().unwrap();
            Arc::make_mut(eyes.entry(key).or_default()).push(eye);
            true
        })
    }

    pub(in crate::play) fn eye_snapshot<'a>(&self, area: impl Into<TrackingView<'a>>) -> Vec<Eye> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let eyes = sim.eyes.lock().unwrap();
        if eyes.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|pos| eyes.get(&pos))
            .flat_map(|group| group.iter().cloned())
            .collect()
    }
}

impl Simulation {
    pub(in crate::play::world) fn tick_eyes(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let groups = {
            let eyes = self.eyes.lock().unwrap();
            if eyes.is_empty() {
                return Ok(());
            }
            chunks
                .entity_ticking_keys()
                .iter()
                .filter(|key| chunks.contains_key(key))
                .filter_map(|key| eyes.get(key).map(|v| (*key, v.clone())))
                .collect::<Vec<_>>()
        };
        let mut next: HashMap<ChunkPos, Vec<Eye>> = HashMap::new();
        let mut advancing = Vec::new();
        let mut drops = Vec::new();
        let mut retired = Vec::new();
        for (key, group) in &groups {
            if !live
                .tick_readiness(*key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            advancing.push(*key);
            for old in group.iter() {
                let mut eye = old.clone();
                eye.step();
                eye.pose.validate()?;
                let to = eye.pose.chunk();
                if !live.owns(to)
                    || !chunks
                        .get(&to)
                        .is_some_and(|loaded| loaded.editable && !loaded.copied)
                {
                    next.entry(*key).or_default().push(old.clone());
                    continue;
                }
                if eye.life <= 80 {
                    next.entry(to).or_default().push(eye);
                    continue;
                }
                if eye.survives {
                    // new ItemEntity(...) has no pickup delay and does not
                    // check doEntityDrops. Preserve the carried components.
                    let mut batch = ground.prepare(
                        chunks,
                        ground::Source::Mob(eye.pose.pos),
                        vec![eye.item],
                    )?;
                    for item in &mut batch {
                        item.set_pickup_delay(0);
                    }
                    drops.extend(batch);
                }
                retired.push((eye.pose, eye.survives));
            }
        }
        if advancing.is_empty() {
            return Ok(());
        }
        {
            // The checkpoint must never capture both an eye and its drop.
            let _guard = self.rewards.read().unwrap();
            let mut eyes = self.eyes.lock().unwrap();
            for key in advancing {
                eyes.remove(&key);
            }
            for (key, group) in next {
                Arc::make_mut(eyes.entry(key).or_default()).extend(group);
            }
            drop(eyes);
            if !drops.is_empty() {
                ground.publish(drops);
            }
        }
        for (pose, survives) in retired {
            self.play_sound("minecraft:entity.ender_eye.death", 6, pose.pos, 1., 1.);
            if !survives {
                chunks[&pose.chunk()]
                    .effects
                    .level_event(pose.pos.map(|v| v.floor() as i32), 2003);
            }
        }
        Ok(())
    }
}
