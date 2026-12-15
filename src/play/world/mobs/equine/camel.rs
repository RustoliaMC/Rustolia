//! Camel and CamelAi. The owner controls movement, dash eligibility and
//! posture. Standing and sitting are animated from a signed game-time stamp.
use super::*;

impl Simulation {
    pub(super) fn camel_action(&self, mob: &mut Mob, cue: Option<&str>) {
        if let Some(cue) = cue {
            self.voice(mob, cue);
        }
        self.mob_event(mob, "minecraft:entity_action");
    }

    fn change_pose(&self, mob: &mut Mob, chunks: &Chunks, sit: bool, instant: bool) {
        let now = self.clock.game_time();
        if mob.camel.sitting() != sit {
            if let Some(callback) = &self.horse_events {
                let pos = mob.pose.chunk();
                let Some(owner) = self.owner.upgrade() else {
                    return;
                };
                let Some(loaded) = chunks.get(&pos) else {
                    return;
                };
                if !owner.owns(pos) || !loaded.editable || loaded.copied {
                    return;
                }
                let chunk = loaded.chunk.read().unwrap().clone();
                if !callback(HorseEvent {
                    player: [0; 16],
                    entity: mob.id,
                    horse: HitMob {
                        uuid: mob.uuid,
                        kind: mob.kind.id(),
                        pose: mob.pose,
                        health: mob.health,
                    },
                    owner_uuid: mob.horse.owner,
                    tamed: true,
                    saddled: mob.saddle.is_some(),
                    temper: mob.horse.temper,
                    max_temper: mob.horse.max_domestication,
                    jump: None,
                    sit: Some(sit),
                    chunk,
                    owner,
                }) {
                    return;
                }
            }
        } else if !instant {
            return;
        }
        let cue = if instant {
            mob.camel.stand_at(now);
            None
        } else if sit {
            mob.camel.last_pose_tick = -now.max(1);
            Some("sit")
        } else {
            mob.camel.last_pose_tick = now.max(0);
            Some("stand")
        };
        mob.camel.locked = mob.camel.still(now);
        self.camel_action(mob, cue);
    }

    fn room_to_change(&self, mob: &Mob, block: &dyn Fn(i32, i32, i32) -> Option<u32>) -> bool {
        let mut bounds = mob.body(mob.pose.pos);
        let baby = mob.baby();
        let target: f32 = match (baby, mob.camel.sitting()) {
            (false, true) => 2.375,
            (true, true) => 1.4,
            (false, false) => 2.375 - 1.43,
            (true, false) => 0.425,
        };
        bounds.max[1] = bounds.min[1] + f64::from(target);
        let mut nearby = crate::drops::motion::Blocks {
            registry: &self.registry,
            block,
        };
        let [x0, y0, z0] = bounds.min.map(|n| n.floor() as i32);
        let [x1, _, z1] = bounds.max.map(|n| n.floor() as i32);
        if [x0, x1]
            .into_iter()
            .any(|x| [z0, z1].into_iter().any(|z| block(x, y0, z).is_none()))
        {
            return false;
        }
        nearby
            .obstacles(bounds)
            .is_ok_and(|shapes| !shapes.iter().any(|s| bounds.intersects(s)))
    }

    pub(in crate::play::world::mobs) fn camel_before_travel(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) {
        mob.promote_rider();
        let now = self.clock.game_time();
        mob.camel.animation_time = now;
        let pull = std::mem::take(&mut mob.camel.leash_pull);
        if std::mem::take(&mut mob.camel.startled) {
            self.change_pose(mob, chunks, false, true);
        } else if mob.camel.sitting() && !mob.camel.transitioning(now) {
            let forward = mob.saddle.is_some() && mob.ridden_input()[1] > 0.;
            // An explicit rider command stands the camel up directly.
            if forward || (pull && self.room_to_change(mob, block)) {
                self.change_pose(mob, chunks, false, false);
            }
        }
        mob.camel.locked = mob.camel.still(now);
    }

    pub(super) fn camel_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        goal: Option<([f64; 3], [f64; 3])>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        if mob.saddle.is_some() && mob.steer_rider() {
            let input = if mob.camel.locked {
                [0.; 2]
            } else {
                mob.ridden_input()
            };
            return (input, false, None);
        }
        mob.horse.jump_pending = 0.;
        let now = self.clock.game_time();
        // RandomSitting is the third of four equally weighted idle
        // activities. Keep the 20 second minimum between pose changes.
        mob.camel.rest_delay = mob.camel.rest_delay.saturating_sub(1);
        if goal.is_none()
            && mob.brain.path.is_empty()
            && !mob.has_leash()
            && mob.brain.panic == 0
            && mob.pose.grounded
            && mob.camel.elapsed(now) >= 400
            && mob.camel.rest_delay == 0
            && mob.immersion(&self.registry, block)[0] <= 0.
        {
            let mut rng = mob.brain.rng();
            let sit = rng.next_bounded(4) == 2;
            mob.camel.rest_delay = rng.next_int_inclusive(30, 60) as u8;
            mob.brain.random = rng.state().seed;
            if sit && self.room_to_change(mob, block) {
                let down = !mob.camel.sitting();
                self.change_pose(mob, chunks, down, false);
            }
        }
        if mob.camel.sitting()
            && goal.is_some()
            && !mob.has_leash()
            && !mob.camel.transitioning(now)
            && self.room_to_change(mob, block)
        {
            self.change_pose(mob, chunks, false, false);
        }
        if mob.camel.locked {
            mob.brain.path.clear();
            mob.brain.target = None;
            return ([0.; 2], false, None);
        }
        mob.steer(&self.registry, block, players, goal)
    }

    pub(in crate::play::world::mobs) fn camel_after_travel(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) {
        if mob.camel.sitting() || mob.camel.dashing {
            let [water, lava] = mob.immersion(&self.registry, block);
            if mob.camel.dashing
                && mob.camel.cooldown < 50
                && (mob.pose.grounded || water > 0. || lava > 0. || mob.brain.cart.is_some())
            {
                mob.camel.dashing = false;
            }
            if mob.camel.sitting() && water > 0. {
                self.change_pose(mob, chunks, false, true);
            }
        }
        if mob.camel.cooldown > 0 {
            mob.camel.cooldown -= 1;
            if mob.camel.cooldown == 0 {
                self.play_sound(
                    if mob.kind == Kind::CamelHusk {
                        "minecraft:entity.camel_husk.dash_ready"
                    } else {
                        "minecraft:entity.camel.dash_ready"
                    },
                    6,
                    mob.pose.pos.map(|v| v.floor() + 0.5),
                    1.,
                    1.,
                );
            }
        }
    }
}
