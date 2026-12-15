//! AbstractHorse and RunAroundLikeCrazyGoal on the animal's region owner.
use super::*;
use crate::mobs::{Seat, Strike, Target};
use crate::protocol::Packet;
use crate::random::RandomSource;

mod camel;
mod gait;

impl Simulation {
    pub(super) fn make_mad(&self, mob: &mut Mob) {
        if !mob.horse.standing {
            if !mob.kind.llama() {
                mob.horse.rear();
            }
            self.voice(mob, "angry");
        }
    }

    fn allow_horse(&self, chunks: &Chunks, mob: &Mob, seat: &Seat, jump: Option<f32>) -> bool {
        let key = mob.pose.chunk();
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let Some(loaded) = chunks.get(&key) else {
            return false;
        };
        if loaded.copied
            || !loaded.editable
            || !owner.owns(key)
            || self.players.shot_player(seat.player, &owner) != Some(seat.uuid)
        {
            return false;
        }
        let Some(callback) = &self.horse_events else {
            return true;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        callback(HorseEvent {
            player: seat.uuid,
            entity: mob.id,
            horse: HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            owner_uuid: mob.horse.owner,
            tamed: mob.horse.tamed,
            saddled: mob.saddle.is_some(),
            temper: mob.horse.temper,
            max_temper: mob.horse.max_domestication,
            jump,
            sit: None,
            chunk,
            owner,
        })
    }

    fn tame_attempt(&self, chunks: &Chunks, mob: &mut Mob, seat: &Seat) {
        let mut random = mob.brain.rng();
        if random.next_bounded(25) != 0 {
            mob.brain.random = random.state().seed;
            return;
        }
        let max = mob.horse.max_domestication;
        let success = max > 0 && random.next_bounded(max) < mob.horse.temper;
        mob.brain.random = random.state().seed;
        let tamed = success && self.allow_horse(chunks, mob, seat, None);
        if tamed {
            mob.horse.owner = Some(seat.uuid);
            mob.horse.tamed = true;
            self.players.tamed(seat.uuid, mob);
        } else {
            // A cancelled EntityTameEvent counts as a failed attempt.
            mob.horse.temper = mob.horse.temper.saturating_add(5).clamp(0, max.max(0));
            if husbandry::ride::Hook::from_sim(self, seat)
                .is_none_or(|hook| hook.fire(chunks, mob, false, true))
            {
                mob.brain.rider = Default::default();
            }
            self.make_mad(mob);
        }
        let mut payload = mob.id.to_be_bytes().to_vec();
        payload.push(if tamed { 7 } else { 6 });
        self.players.broadcast(
            mob.pose.pos,
            64.,
            Packet {
                id: crate::armor::ENTITY_EVENT,
                payload,
            },
        );
    }

    pub(super) fn equine_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        mut goal: Option<([f64; 3], [f64; 3])>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        mob.brain.controlled = false;
        if mob.kind.camel() {
            return self.camel_ai(mob, chunks, block, players, goal);
        }
        let steering = if mob.saddle.is_some() && mob.steer_rider() {
            let input = mob.ridden_input();
            if input[1] <= 0. {
                mob.horse.gallop = 0;
            }
            (input, false, None)
        } else {
            mob.horse.jump_pending = 0.;
            if !mob.kind.llama() {
                self.random_stand(mob);
            }
            let wild_rider = mob.brain.rider.upgrade().filter(|_| !mob.horse.tamed);
            if wild_rider.is_some() {
                mob.brain.tempted = None;
                mob.brain.mate = None;
                goal = None;
            }
            let movement = mob.steer(&self.registry, block, players, goal);
            if let Some(seat) = wild_rider
                && !mob.brain.path.is_empty()
                && (mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0)
            {
                self.tame_attempt(chunks, mob, &seat);
            }
            if mob.horse.eating || mob.horse.standing {
                ([0.; 2], false, None)
            } else {
                movement
            }
        };
        mob.horse.stand_ticks = mob.horse.stand_ticks.saturating_sub(1);
        if mob.horse.stand_ticks == 0 {
            mob.horse.standing = false;
        }
        // Attachment uses the previous animation value even after rearing stops.
        let old = mob.horse.stand_anim[1];
        let new = if mob.horse.standing {
            (old + ((1. - old) * 0.4 + 0.05)).min(1.)
        } else {
            (old + ((0.8 * old * old * old - old) * 0.6 - 0.05)).max(0.)
        };
        mob.horse.stand_anim = [old, new];
        steering
    }
}

impl World {
    pub(in crate::play) fn horse_jump(
        &self,
        view: &View,
        seat: &Arc<Seat>,
        amount: i32,
        origin: [f64; 3],
    ) -> io::Result<()> {
        let simulation = self.mobs.clone();
        let center = view.center;
        let rider = Arc::downgrade(seat);
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else { return };
            let Some(seat) = rider.upgrade() else { return };
            let Some((pos, index, mut mob)) = sim.target(chunks, center, seat.entity, origin, 6.)
            else {
                return;
            };
            mob.promote_rider();
            if !(mob.kind.equine() || mob.kind.nautilus())
                || mob.saddle.is_none()
                || !mob.brain.rider.ptr_eq(&rider)
                || amount <= 0
            {
                return;
            }
            let power = if amount >= 90 {
                1.
            } else {
                0.4 + 0.4 * amount as f32 / 90.
            };
            if mob.kind.nautilus() {
                if mob.nautilus.dash != 0 || mob.horse.jump_pending > 0. {
                    return;
                }
                mob.horse.jump_pending = power;
                if !mob.silent {
                    let cue = match (mob.kind, mob.brain.eyes_in_water) {
                        (Kind::ZombieNautilus, true) => "minecraft:entity.zombie_nautilus.dash",
                        (Kind::ZombieNautilus, false) => {
                            "minecraft:entity.zombie_nautilus.dash_land"
                        }
                        (_, true) => "minecraft:entity.nautilus.dash",
                        (_, false) => "minecraft:entity.nautilus.dash_land",
                    };
                    sim.play_sound(
                        cue,
                        if mob.kind.hostile() { 5 } else { 6 },
                        mob.pose.pos,
                        1.,
                        1.,
                    );
                }
                sim.mob_event(&mob, "minecraft:entity_action");
            } else if mob.kind.camel() {
                // Camel.handleStartJump overrides AbstractHorse's event.
                if mob.camel.cooldown != 0
                    || mob.camel.still(sim.clock.game_time())
                    || !mob.pose.grounded
                    || mob.horse.jump_pending > 0.
                {
                    return;
                }
                mob.horse.jump_pending = power;
                mob.camel.dashing = true;
                mob.camel.cooldown = 55;
                sim.camel_action(&mut mob, Some("dash"));
            } else {
                if !sim.allow_horse(chunks, &mob, &seat, Some(power)) {
                    return;
                }
                mob.horse.rear();
                if mob.pose.grounded {
                    mob.horse.jump_pending = power;
                }
                let block = |x: i32, y: i32, z: i32| {
                    let data = chunks
                        .get(&ChunkPos::new(x >> 4, z >> 4))?
                        .chunk
                        .read()
                        .unwrap();
                    sim.registry.block_id(data.block(x, y, z)?)
                };
                let cue = if mob.kind == Kind::SkeletonHorse
                    && mob.immersion(&sim.registry, &block)[0] > 0.
                {
                    "minecraft:entity.skeleton_horse.jump_water"
                } else {
                    "minecraft:entity.horse.jump"
                };
                sim.play_sound(cue, 6, mob.pose.pos, 0.4, 1.);
            }
            let mut state = sim.state.lock().unwrap();
            Arc::make_mut(state.by_chunk.get_mut(&pos).unwrap())[index] = mob;
        })
    }
}
