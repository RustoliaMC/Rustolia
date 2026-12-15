//! Blaze.BlazeAttackGoal and customServerAiStep. The attack timer survives
//! losing a target, while the volley number and charged flag do not.
use super::{Mob, Strike, aim_degrees};
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;

type Point = [f64; 3];
type Steering = ([f32; 2], bool, Option<Strike>);
pub(crate) struct Volley {
    pub pos: Point,
    pub direction: Point,
    pub rotation: [f32; 2],
}

fn turn(from: f32, to: f32, speed: f32) -> f32 {
    from + ((to - from + 180.).rem_euclid(360.) - 180.).clamp(-speed, speed)
}

impl Mob {
    pub(crate) fn blaze_attack(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[super::Target],
        filter: &super::TargetFilter<'_>,
    ) -> (Steering, Option<Volley>) {
        let target = self.blaze_target(registry, block, players, filter);
        let mut volley = None;
        let mut steering: Steering = ([0.; 2], false, None);
        if let Some((player, seen)) = target {
            self.brain.attack_delay = self.brain.attack_delay.saturating_sub(1);
            self.brain.blaze_last_seen = if seen {
                0
            } else {
                self.brain.blaze_last_seen.saturating_add(1)
            };
            let [x, y, z] = self.pose.pos;
            let [dx, dy, dz] = std::array::from_fn(|i| player.pos[i] - self.pose.pos[i]);
            let distance = dx * dx + dy * dy + dz * dz;
            let yaw = aim_degrees(dz, dx) - 90.;
            let mut approach = false;
            if distance < 4. {
                if seen {
                    if self.brain.attack_delay <= 0 {
                        self.brain.attack_delay = 20;
                        steering.2 = Some(Strike {
                            dimensions: self.dimensions(),
                            kind: self.kind,
                            damage: self.melee_damage(),
                            source: self.id,
                            target: player.id,
                            uuid: self.uuid,
                            pose: self.pose,
                            health: self.health,
                            burning: false,
                            armed: false,
                            trial_knockback: false,
                            baby_zombie: false,
                        });
                    }
                    approach = true;
                }
            } else if seen && distance < 48. * 48. {
                if self.brain.attack_delay <= 0 {
                    self.brain.blaze_step += 1;
                    match self.brain.blaze_step {
                        1 => {
                            self.brain.attack_delay = 60;
                            self.brain.blaze_charged = true;
                        }
                        2..=4 => {
                            self.brain.attack_delay = 6;
                            let mut random = self.brain.rng();
                            let spread = 2.297 * (distance.sqrt().sqrt() * 0.5);
                            let mid = y + self.dimensions()[1] * 0.5;
                            let target_mid = (player.body.min[1] + player.body.max[1]) * 0.5;
                            let direction = [
                                random.triangle(dx, spread),
                                target_mid - mid,
                                random.triangle(dz, spread),
                            ];
                            let length = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
                            volley = Some(Volley {
                                pos: [x, mid + 0.5, z],
                                direction: if length < f64::from(1e-5f32) {
                                    [0.; 3]
                                } else {
                                    direction.map(|v| v / length)
                                },
                                rotation: self.pose.rotation,
                            });
                            self.brain.random = random.state().seed;
                        }
                        _ => {
                            self.brain.attack_delay = 100;
                            self.brain.blaze_step = 0;
                            self.brain.blaze_charged = false;
                        }
                    }
                }
                self.brain.head_yaw = turn(self.brain.head_yaw, yaw, 10.);
                self.pose.rotation[0] = self.brain.head_yaw;
                self.pose.rotation[1] = turn(
                    self.pose.rotation[1],
                    -aim_degrees(player.eye - self.eyes()[1], dx.hypot(dz)),
                    10.,
                );
            } else if self.brain.blaze_last_seen < 5 {
                approach = true;
            }
            if approach && distance > 2.5e-7 {
                self.pose.rotation[0] = turn(self.pose.rotation[0], yaw, 90.);
                self.brain.head_yaw = self.pose.rotation[0];
                steering.0 = [0., 1.];
                steering.1 = dy > 0.6 && dx * dx + dz * dz < 1.;
            }
        } else {
            self.brain.blaze_step = 0;
            self.brain.blaze_last_seen = 0;
            self.brain.blaze_charged = false;
            steering = self.steer(registry, block, players, None);
        }

        self.brain.blaze_height_timer -= 1;
        if self.brain.blaze_height_timer <= 0 {
            self.brain.blaze_height_timer = 100;
            let mut random = self.brain.rng();
            self.brain.blaze_height = random.triangle(0.5, 6.891) as f32;
            self.brain.random = random.state().seed;
        }
        if target.is_some_and(|(player, _)| {
            player.eye > self.eyes()[1] + f64::from(self.brain.blaze_height)
        }) {
            let lift = f64::from(0.3f32);
            self.pose.motion[1] += (lift - self.pose.motion[1]) * lift;
            self.brain.impulse_revision = self.brain.impulse_revision.wrapping_add(1);
        }
        (steering, volley)
    }
}
