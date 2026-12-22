//! ShulkerAttackGoal and ShulkerPeekGoal. Sentries are stationary and
//! survive peaceful difficulty, where they may peek but never acquire prey.
use super::*;
use crate::mobs::{Target, aim_degrees};
use crate::random::RandomSource;

const HOSTILE: u8 = 5;

mod lids;
pub(super) use lids::Lids;

fn attack_range(from: [f64; 3], to: [f64; 3]) -> bool {
    (0..3).map(|i| (from[i] - to[i]).powi(2)).sum::<f64>() < 400.
}

fn face(mob: &mut Mob, target: Target) {
    let [x, y, z] = mob.eyes();
    let (dx, dy, dz) = (
        (target.pos[0] - x) as f32,
        (target.eye - y) as f32,
        (target.pos[2] - z) as f32,
    );
    // ShulkerLookControl projects the target onto the plane of attachment.
    let (right, forward) = match mob.brain.shulker_face {
        0 => (dx, dz),
        1 => (dx, -dz),
        2 => (dx, -dy),
        3 => (-dx, -dy),
        4 => (-dz, -dy),
        _ => (dz, -dy),
    };
    if right.abs() > 1.0e-5 || forward.abs() > 1.0e-5 {
        mob.brain.head_yaw = aim_degrees(f64::from(-right), f64::from(forward));
    }
    mob.pose.rotation[1] = 0.;
}

impl Simulation {
    fn peek(&self, mob: &mut Mob, amount: u8) {
        mob.brain.peek = amount;
        mob.brain.covered = amount == 0;
        self.play_sound(
            if amount == 0 {
                "minecraft:entity.shulker.close"
            } else {
                "minecraft:entity.shulker.open"
            },
            HOSTILE,
            mob.pose.pos,
            1.,
            1.,
        );
    }

    pub(super) fn shulker_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        peaceful: bool,
        decisions: &targeting::Decisions<'_>,
    ) -> io::Result<()> {
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let target = if peaceful {
            mob.brain.prey = None;
            None
        } else {
            mob.shulker_target(
                &self.registry,
                block,
                players,
                select,
                &|mob, old, next, reason| decisions.decide(mob, old, next, reason),
                &|mob, id, rng| decisions.prey(mob, id, rng, block),
            )
        };
        if let Some(target) = target {
            if !attack_range(mob.pose.pos, target.pos) {
                mob.brain.prey = None;
                mob.brain.attack_delay = 0;
                if mob.brain.peek != 0 {
                    self.peek(mob, 0);
                }
                return Ok(());
            }
            if mob.brain.attack_delay <= 0 {
                mob.brain.attack_delay = 20;
                mob.brain.look_ticks = 0;
                self.peek(mob, 100);
            }
            face(mob, target);
            mob.brain.attack_delay -= 1;
            if mob.brain.attack_delay == 0 {
                let mut random = mob.brain.rng();
                mob.brain.attack_delay = 20 + random.next_bounded(10) * 10;
                mob.brain.random = random.state().seed;
                self.fire_shulker(mob, &target, chunks)?;
                let mut random = mob.brain.rng();
                let pitch = 1. + (random.next_float() - random.next_float()) * 0.2;
                mob.brain.random = random.state().seed;
                self.play_sound(
                    "minecraft:entity.shulker.shoot",
                    HOSTILE,
                    mob.pose.pos,
                    2.,
                    pitch,
                );
            }
        } else if select {
            if mob.brain.attack_delay > 0 || (mob.brain.peek != 0 && mob.brain.look_ticks == 0) {
                mob.brain.attack_delay = 0;
                self.peek(mob, 0);
            }
            // This goal is not flagged requiresUpdateEveryTick. The full
            // selector tick uses reducedTickDelay(40) and halved durations.
            if mob.brain.look_ticks == 0 {
                let mut random = mob.brain.rng();
                if random.next_bounded(20) == 0 && self.can_peek(mob, chunks) {
                    mob.brain.look_ticks = 10 * (1 + random.next_bounded(3));
                    self.peek(mob, 30);
                }
                mob.brain.random = random.state().seed;
            }
            mob.brain.look_ticks = mob.brain.look_ticks.saturating_sub(1).max(0);
        }
        Ok(())
    }
}

fn snapshot(mob: &Mob) -> events::ShulkerSnapshot {
    events::ShulkerSnapshot {
        id: mob.id,
        uuid: mob.uuid,
        pose: mob.pose,
        health: mob.health,
        face: mob.brain.shulker_face,
        peek: mob.brain.peek,
    }
}

impl Simulation {
    /// Shulker.hurtServer runs the low-health roll before the projectile
    /// branch. A successful roll excludes duplication, even on a failed move.
    pub(super) fn publish_shulker_hit(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        impact: Impact,
    ) -> io::Result<()> {
        let Impact {
            pos,
            index,
            mut mob,
            sequence,
        } = impact;
        let mut silverfish = Vec::new();
        self.hurt_effects(chunks, &mut mob, sequence, &mut silverfish)?;
        let duplicate = if std::mem::take(&mut mob.brain.shulker_teleport) {
            self.teleport_shulker(&mut mob, chunks, live);
            None
        } else {
            self.duplicate_shulker(chunks, live, &mut mob)?
        };
        // Publish the move (possibly across a chunk boundary) and the
        // optional new resident under the same snapshot lock.
        let mut state = self.state.lock().unwrap();
        let group = Arc::make_mut(state.by_chunk.get_mut(&pos).unwrap());
        if mob.pose.chunk() == pos {
            group[index] = mob;
        } else {
            group.remove(index);
            if group.is_empty() {
                state.by_chunk.remove(&pos);
            }
            state.insert(mob);
        }
        if let Some(child) = duplicate {
            state.insert(child);
        }
        self.publish_silverfish(state, silverfish);
        Ok(())
    }

    fn duplicate_shulker(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        parent: &mut Mob,
    ) -> io::Result<Option<Mob>> {
        if parent.brain.peek == 0 {
            return Ok(None);
        }
        let old = parent.pose;
        let mut area = parent.body(old.pos);
        if !self.teleport_shulker(parent, chunks, live) {
            return Ok(None);
        }
        for axis in 0..3 {
            area.min[axis] -= 8.;
            area.max[axis] += 8.;
        }
        // Java counts the relocated parent only when it still intersects
        // the old inflated box. A plugin may redirect the teleport farther.
        let nearby = |other: &Mob| {
            other.kind == Kind::Shulker
                && other.health > 0.
                && area.intersects_entity(&other.body(other.pose.pos))
        };
        let count = {
            let state = self.state.lock().unwrap();
            grid(old.chunk())
                .filter(|key| chunks.contains_key(key))
                .filter_map(|key| state.by_chunk.get(&key))
                .flat_map(|group| group.iter())
                .filter(|other| other.id != parent.id && nearby(other))
                .count()
                + usize::from(nearby(parent))
        };
        let chance = (count as f32 - 1.) / 5.;
        let roll = farming::precipitation::with_level_random(|rng| Ok(rng.next_float()))?;
        if roll < chance {
            return Ok(None);
        }
        let mut child = self.spawn(Kind::Shulker, old.pos, false)?;
        child.set_shulker_color(parent.shulker_color());
        if let Some(listener) = &self.shulker_duplicate_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(None);
            };
            let snapshots = grid(old.chunk())
                .chain([parent.pose.chunk()])
                .filter_map(|p| {
                    let loaded = chunks.get(&p)?;
                    (loaded.editable && live.owns(p))
                        .then(|| (p, loaded.chunk.read().unwrap().clone()))
                })
                .collect();
            if !listener(events::ShulkerDuplicateEvent {
                parent: snapshot(parent),
                child: snapshot(&child),
                chunks: snapshots,
                owner,
            }) {
                return Ok(None);
            }
        }
        Ok(Some(child))
    }
}

#[test]
fn shulker_attack_stops_at_twenty_even_with_longer_tracking() {
    assert!(attack_range([0.; 3], [0., 19.99, 0.]));
    assert!(!attack_range([0.; 3], [12., 16., 0.]));
}
