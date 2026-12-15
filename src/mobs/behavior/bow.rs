//! AbstractSkeleton.reassessWeaponGoal and RangedBowAttackGoal. Time in
//! sight and bow use count game ticks, not target-selector passes.
use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct BowGoal {
    pub unarmed: bool,
    pub drawing: u8,
    // Zero denotes Java's idle -1. The first strafing tick is one.
    pub strafing: u8,
    clockwise: bool,
    backwards: bool,
    sight: i32,
    cooldown: u8,
}

impl Mob {
    pub(crate) fn armed_archer(&self) -> bool {
        matches!(
            self.kind,
            Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched
        ) && !self.brain.bow.unarmed
    }

    pub(crate) fn bow_attack(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        hard: bool,
        filter: &TargetFilter<'_>,
    ) -> (([f32; 2], bool, Option<Strike>), Option<Target>) {
        let select = self.ticks <= 1 || self.ticks.wrapping_add(self.id) & 1 == 0;
        let Some((target, seen)) = self.ranged_target(registry, block, players, select, filter)
        else {
            self.brain.bow.drawing = 0;
            self.brain.bow.strafing = 0;
            self.brain.bow.sight = 0;
            self.brain.bow.cooldown = 0;
            self.brain.pursuing = false;
            return (self.steer(registry, block, players, None), None);
        };
        self.brain.pursuing = true;
        self.brain.looking_around = false;
        self.brain.look_target = Some(target.eyes());
        self.brain.look_ticks = 2;
        let distance = distance_sq(self.pose.pos, target.pos);
        let mut random = self.brain.rng();
        let goal = &mut self.brain.bow;
        if seen != (goal.sight > 0) {
            goal.sight = 0;
        }
        goal.sight = goal.sight.saturating_add(if seen { 1 } else { -1 });
        const RADIUS_SQ: f64 = 15. * 15.;
        if distance <= RADIUS_SQ && goal.sight >= 20 {
            self.brain.path.clear();
            self.brain.target = None;
            goal.strafing += 1;
        } else {
            goal.strafing = 0;
        }
        if goal.strafing > 20 {
            if random.next_float() < 0.3 {
                goal.clockwise = !goal.clockwise;
            }
            if random.next_float() < 0.3 {
                goal.backwards = !goal.backwards;
            }
            goal.strafing = 1;
        }
        self.brain.random = random.state().seed;
        let mut release = None;
        if goal.drawing > 0 {
            if goal.sight < -60 {
                goal.drawing = 0;
            } else if seen && goal.drawing >= 20 {
                goal.drawing = 0;
                goal.cooldown = match (self.kind, hard) {
                    (Kind::Bogged | Kind::Parched, true) => 50,
                    (Kind::Bogged | Kind::Parched, false) => 70,
                    (_, true) => 20,
                    (_, false) => 40,
                };
                release = Some(target);
            } else {
                goal.drawing = goal.drawing.saturating_add(1);
            }
        } else {
            goal.cooldown = goal.cooldown.saturating_sub(1);
            if goal.cooldown == 0 && goal.sight >= -60 {
                goal.drawing = 1;
            }
        }
        if goal.strafing == 0 {
            let navigation =
                self.steer(registry, block, players, Some((target.pos, target.eyes())));
            return (navigation, release);
        }
        if distance > RADIUS_SQ * 0.75 {
            goal.backwards = false;
        } else if distance < RADIUS_SQ * 0.25 {
            goal.backwards = true;
        }
        let forward = if goal.backwards { -0.5 } else { 0.5 };
        let right = if goal.clockwise { 0.5 } else { -0.5 };
        let [x, y, z] = self.eyes();
        let (dx, dz) = (target.pos[0] - x, target.pos[2] - z);
        let yaw = aim_degrees(dz, dx) - 90.;
        let pitch = -aim_degrees(target.eye - y, dx.hypot(dz));
        self.pose.rotation[0] += turn_delta(self.pose.rotation[0], yaw, 30.);
        // While strafing Mob.lookAt rotates the body, then LookControl
        // normally resets pitch unless the Canvas fix supplies a target.
        if self.brain.mc121706 {
            self.pose.rotation[1] += turn_delta(self.pose.rotation[1], pitch, 30.);
        } else {
            self.pose.rotation[1] = 0.;
            self.brain.look_ticks = 0;
            self.brain.look_target = None;
        }
        self.brain.head_yaw += turn_delta(self.brain.head_yaw, yaw, 30.);
        // MoveControl.STRAFE probes the next walkable cell and falls
        // back to straight ahead. Travel still checks real block shapes.
        let terrain = Terrain::for_mob(self, registry, block);
        let speed = self.movement_speed();
        let (sin, cos) = crate::physics::sin_cos_degrees(self.pose.rotation[0]);
        let point = [
            x + f64::from(speed * (forward * cos - right * sin)),
            self.pose.pos[1],
            z + f64::from(speed * (right * cos + forward * sin)),
        ]
        .map(|v| v.floor() as i32);
        let input = if terrain.support(point) && terrain.clear(point) {
            [right, forward]
        } else {
            [0., 1.]
        };
        ((input, false, None), release)
    }

    pub(crate) fn bow_pitch(&mut self) -> f32 {
        let mut random = self.brain.rng();
        let pitch = 1. / (random.next_float() * 0.4 + 0.8);
        self.brain.random = random.state().seed;
        pitch
    }
}
