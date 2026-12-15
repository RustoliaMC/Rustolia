//! SquidRandomMovementGoal, SquidFleeGoal and the server tentacle clock.
use super::{Brain, Kind, Mob, aim_radians};
use crate::auxiliary::EntityPose;
use crate::physics::{sin_cos_degrees, sin_cos_radians};
use crate::random::RandomSource;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug, Default)]
pub(crate) struct Squid {
    pub dark: u8,
    pub sync: u32,
    pub attacker: Option<i32>,
    memory: u8,
    phase: f32,
    speed: f32,
    vector: [f64; 3],
    pitch: f32,
    old: [f32; 2],
}

impl Squid {
    pub(super) fn new(brain: &mut Brain) -> Self {
        let mut random = brain.rng();
        let speed = 1. / (random.next_float() + 1.) * 0.2;
        brain.random = random.state().seed;
        Self {
            speed,
            ..Self::default()
        }
    }

    pub(super) fn hurt(&mut self, kind: Kind, source: Option<i32>) {
        if source.is_some() {
            self.attacker = source;
            self.memory = 100;
        }
        if self.attacker.is_some() && kind == Kind::GlowSquid {
            self.dark = 100;
        }
    }

    /// Vec3.xRot(xBodyRotO).yRot(-yBodyRotO).
    pub fn rotate(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let (sin, cos) = sin_cos_degrees(self.old[0]);
        let (sin, cos) = (f64::from(sin), f64::from(cos));
        let (y, z) = (y * cos + z * sin, z * cos - y * sin);
        let (sin, cos) = sin_cos_degrees(-self.old[1]);
        let (sin, cos) = (f64::from(sin), f64::from(cos));
        [x * cos + z * sin, y, z * cos - x * sin]
    }
}

impl Mob {
    pub(crate) fn swim_squid(&mut self, select: bool, water: bool, flee: Option<([f64; 3], bool)>) {
        let Some(squid) = &mut self.squid else { return };
        if select {
            let mut random = self.brain.rng();
            if self.brain.no_action_time > 100 {
                squid.vector = [0.; 3];
            } else if random.next_bounded(25) == 0
                || !water
                || squid.vector.iter().map(|v| v * v).sum::<f64>() <= f64::from(1.0e-5f32)
            {
                let (sin, cos) = sin_cos_radians(random.next_float() * TAU);
                squid.vector =
                    [cos * 0.2, random.next_float() * 0.2 - 0.1, sin * 0.2].map(f64::from);
            }
            self.brain.random = random.state().seed;
        }
        if let Some((away, air)) = flee {
            // The pin discards the immutable return value of Vec3.normalize.
            let len = away.iter().map(|v| v * v).sum::<f64>().sqrt();
            let scale = 3. - (len - 5.).max(0.) / 5.;
            squid.vector = away.map(|v| v * scale / 20.);
            if air {
                squid.vector[1] = 0.;
            }
        }
    }

    /// Squid.travel moves at the existing velocity. The acceleration phase
    /// from aiStep starts only after that displacement has been clipped.
    pub(super) fn finish_squid(
        &mut self,
        pose: &mut EntityPose,
        water: bool,
        lift: i32,
        gravity: f64,
    ) {
        let Some(squid) = &mut self.squid else { return };
        squid.memory = squid.memory.saturating_sub(1);
        if squid.memory == 0 {
            squid.attacker = None;
        }
        squid.old = [squid.pitch, self.brain.body_yaw];
        squid.phase += squid.speed;
        let mut random = self.brain.rng();
        if f64::from(squid.phase) > std::f64::consts::TAU {
            squid.phase -= TAU;
            if random.next_bounded(10) == 0 {
                squid.speed = 1. / (random.next_float() + 1.) * 0.2;
            }
            squid.sync = squid.sync.wrapping_add(1);
        }
        if water {
            if squid.phase >= PI {
                pose.motion = pose.motion.map(|n| n * 0.9);
            } else if squid.phase / PI > 0.75 {
                pose.motion = squid.vector;
            }
            let [x, y, z] = pose.motion;
            let yaw = -aim_radians(x, z) as f32 * (180. / PI);
            let pitch = -aim_radians((x * x + z * z).sqrt(), y) as f32 * (180. / PI);
            self.brain.body_yaw += (yaw - self.brain.body_yaw) * 0.1;
            pose.rotation[0] = self.brain.body_yaw;
            squid.pitch += (pitch - squid.pitch) * 0.1;
        } else {
            let dy = if lift > 0 {
                0.05 * f64::from(lift)
            } else {
                pose.motion[1] - gravity
            };
            pose.motion = [0., dy * f64::from(0.98f32), 0.];
            squid.pitch += (-90. - squid.pitch) * 0.02;
        }
        if self.kind == Kind::GlowSquid {
            squid.dark = squid.dark.saturating_sub(1);
            // GlowSquid.aiStep samples the position of the client glow.
            for _ in 0..3 {
                random.next_double();
            }
        }
        self.brain.random = random.state().seed;
    }
}
