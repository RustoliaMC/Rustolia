use super::*;

impl Goals<'_> {
    pub(super) fn vex(&self, mob: &mut Mob, prey: Option<Target>) -> Steering {
        let mut random = mob.brain.rng();
        let pos = mob.pose.pos;
        let mut strike = None;
        if select(mob) && mob.brain.target.is_none() {
            mob.brain.vex.charging = false;
            if let Some(t) = prey
                && random.next_bounded(4) == 0
                && distance(pos, t.pos) > 4.
            {
                mob.brain.target = Some(eye(t));
                mob.brain.vex.charging = true;
                self.sim
                    .play_sound("minecraft:entity.vex.charge", 5, pos, 1., 1.);
            } else if random.next_bounded(4) == 0 {
                let [x, y, z] = mob
                    .brain
                    .vex
                    .origin
                    .filter(|[a, _, c]| self.live.owns(ChunkPos::new(*a >> 4, *c >> 4)))
                    .unwrap_or_else(|| pos.map(|v| v.floor() as i32));
                for _ in 0..3 {
                    let a = x + random.next_bounded(15) - 7;
                    let b = y + random.next_bounded(11) - 5;
                    let c = z + random.next_bounded(15) - 7;
                    if (self.block)(a, b, c)
                        .and_then(|id| self.sim.registry.block_metadata(id))
                        .is_some_and(|m| m.is_air)
                    {
                        mob.brain.target =
                            Some([f64::from(a) + 0.5, f64::from(b) + 0.5, f64::from(c) + 0.5]);
                        break;
                    }
                }
            }
        }
        if mob.brain.vex.charging {
            if let Some(t) = prey {
                if mob.body(pos).intersects_entity(&t.body) {
                    strike = Some(Strike {
                        dimensions: mob.dimensions(),
                        kind: mob.kind,
                        damage: mob.melee_damage(),
                        source: mob.id,
                        target: t.id,
                        uuid: mob.uuid,
                        pose: mob.pose,
                        health: mob.health,
                        burning: false,
                        armed: true,
                        trial_knockback: false,
                        baby_zombie: false,
                    });
                    mob.brain.vex.charging = false;
                } else if distance(pos, t.pos) < 9. {
                    mob.brain.target = Some(eye(t));
                }
            } else {
                mob.brain.vex.charging = false;
            }
        }
        mob.brain.random = random.state().seed;
        if let Some(goal) = mob.brain.target {
            let length = distance(pos, goal).sqrt();
            let [w, h] = mob.dimensions();
            if length < (w + w + h) / 3. {
                mob.brain.target = None;
                mob.pose.motion = mob.pose.motion.map(|n| n * 0.5);
            } else {
                let scale = if mob.brain.vex.charging {
                    0.05
                } else {
                    0.25 * 0.05
                };
                for i in 0..3 {
                    mob.pose.motion[i] += (goal[i] - pos[i]) * (scale / length);
                }
                let [dx, dz] = prey.map_or([mob.pose.motion[0], mob.pose.motion[2]], |t| {
                    [t.pos[0] - pos[0], t.pos[2] - pos[2]]
                });
                let yaw = -crate::mobs::aim_degrees(dx, dz);
                mob.pose.rotation[0] = yaw;
                mob.brain.body_yaw = yaw;
                mob.brain.head_yaw = yaw;
            }
        }
        ([0.; 2], false, strike)
    }

    // Vex.tick temporarily sets noPhysics around LivingEntity travel.
    // Fly through shapes without crossing an unloaded region boundary.
    pub(in crate::play::world::mobs) fn fly(&self, mob: &mut Mob) {
        let [water, lava] = mob.immersion(&self.sim.registry, self.block);
        let pos = std::array::from_fn(|i| mob.pose.pos[i] + mob.pose.motion[i]);
        let [x, _, z] = pos.map(|n| n.floor() as i32);
        if !self.live.owns(ChunkPos::new(x >> 4, z >> 4)) {
            mob.brain.target = None;
            mob.pose.motion = [0.; 3];
            return;
        }
        mob.pose.pos = pos;
        mob.pose.grounded = false;
        let (xz, y) = if water > 0. {
            (0.8f32, 0.8f32)
        } else if lava > 0. {
            (0.5, 0.5)
        } else {
            (0.91, 0.98)
        };
        mob.pose.motion[0] *= f64::from(xz);
        mob.pose.motion[1] *= f64::from(y);
        mob.pose.motion[2] *= f64::from(xz);
    }
}
