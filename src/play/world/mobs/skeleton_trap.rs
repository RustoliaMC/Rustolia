//! SkeletonTrapGoal. New pairs join the same publication as the triggering
//! horse so neither the tracker nor a checkpoint can see half a mount.
use super::*;
use crate::mobs::{SpawnOrigin, Target};
use crate::random::RandomSource;

impl Simulation {
    pub(super) fn skeleton_trap(
        &self,
        chunks: &Chunks,
        horse: &mut Mob,
        players: &[Target],
        arrivals: &mut Vec<Mob>,
    ) -> io::Result<bool> {
        // SkeletonHorse.aiStep increments only an untriggered, nonpersistent
        // trap, even while the goal keeps being vetoed.
        if !horse.no_ai
            && horse.mob_passenger().is_none()
            && horse.passenger().is_none()
            && horse.brain.cart.is_none()
            && horse.brain.mob_mount.is_none()
            && let Some(loaded) = chunks
                .get(&horse.pose.chunk())
                .filter(|c| c.editable && !c.copied)
            && let Some(owner) = self.owner.upgrade()
        {
            let [x, y, z] = horse.pose.pos;
            let nearby: Vec<_> = players
                .iter()
                .filter_map(|target| {
                    let [a, b, c] = target.pos;
                    ((a - x).powi(2) + (b - y).powi(2) + (c - z).powi(2) < 100.
                        && self.players.shot_player(target.id, &owner).is_some())
                    .then_some(target.id)
                })
                .collect();
            if !nearby.is_empty()
                && self.skeleton_trap_events.as_ref().is_none_or(|handler| {
                    let chunk = loaded.chunk.read().unwrap().clone();
                    handler(events::SkeletonTrapEvent {
                        entity: horse.id,
                        horse: events::HitMob {
                            kind: horse.kind.id(),
                            uuid: horse.uuid,
                            pose: horse.pose,
                            health: horse.health,
                        },
                        trap_time: horse.horse.trap_time,
                        players: nearby,
                        chunk,
                        owner,
                    })
                })
            {
                horse.horse.trap = false;
                horse.horse.tamed = true;
                horse.age = 0;
                self.strike_lightning(chunks, horse.pose.pos, LightningAction::Trap)?;
                let chunk = || loaded.chunk.read().unwrap().clone();
                let first = self.trap_rider(horse, SpawnOrigin::Trap)?;
                if self.approve_creature(&first, events::CreatureSpawnReason::Trap, chunk) {
                    arrivals.push(first);
                } else {
                    horse.set_mob_passenger(None);
                }
                let mut random = horse.brain.rng();
                for _ in 0..3 {
                    let mut other = self.spawn(Kind::SkeletonHorse, horse.pose.pos, true)?;
                    let mut rng = other.brain.rng();
                    other.roll_horse(&mut rng, None);
                    other.brain.random = rng.state().seed;
                    other.arm_horseman();
                    other.horse.tamed = true;
                    other.spawn_origin = Some(SpawnOrigin::Jockey);
                    let rider = self.trap_rider(&mut other, SpawnOrigin::Jockey)?;
                    other.pose.motion[0] = random.triangle(0., 1.1485);
                    other.pose.motion[2] = random.triangle(0., 1.1485);
                    if !self.approve_creature(&other, events::CreatureSpawnReason::Jockey, chunk) {
                        continue;
                    }
                    if self.approve_creature(&rider, events::CreatureSpawnReason::Jockey, chunk) {
                        arrivals.push(rider);
                    } else {
                        other.set_mob_passenger(None);
                    }
                    arrivals.push(other);
                }
                horse.brain.random = random.state().seed;
            }
        }
        if horse.horse.trap && !horse.persistent {
            if horse.horse.trap_time >= 18_000 {
                return Ok(false);
            }
            horse.horse.trap_time += 1;
        }
        Ok(true)
    }

    fn trap_rider(&self, horse: &mut Mob, origin: SpawnOrigin) -> io::Result<Mob> {
        let mut rider = self.spawn(Kind::Skeleton, horse.pose.pos, true)?;
        let mut rng = rider.brain.rng();
        self.equip(&mut rider, &mut rng, None);
        rider.brain.random = rng.state().seed;
        rider.arm_horseman();
        rider.spawn_origin = Some(origin);
        if !horse.mount_jockey(&mut rider) {
            return Err(invalid("occupied skeleton trap seat"));
        }
        Ok(rider)
    }
}
