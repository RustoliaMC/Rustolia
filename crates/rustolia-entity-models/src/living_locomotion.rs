//! One tick of living entity motion. The caller resolves movement against the
//! world between input acceleration and drag. Use Motion::free for open space.
#![forbid(unsafe_code)]

pub type Vec3 = [f64; 3];
pub const AIR_DRAG: f64 = 0.91;
pub const VERTICAL_DRAG: f64 = 0.98;
pub const WATER_DRAG: f64 = 0.8;
pub const LAVA_DRAG: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct EffectiveGravity {
    pub base: f64,
    pub slow_falling: bool,
    pub no_gravity: bool,
}

impl Default for EffectiveGravity {
    fn default() -> Self {
        Self {
            base: 0.08,
            slow_falling: false,
            no_gravity: false,
        }
    }
}

impl EffectiveGravity {
    pub fn at(self, vy: f64) -> f64 {
        if self.no_gravity {
            0.0
        } else if self.slow_falling && vy <= 0.0 {
            self.base.min(0.01)
        } else {
            self.base
        }
    }
}

pub fn slipperiness(block: &str) -> f64 {
    match block.strip_prefix("minecraft:").unwrap_or(block) {
        "ice" | "packed_ice" | "frosted_ice" => 0.98,
        "blue_ice" => 0.989,
        "slime_block" => 0.8,
        _ => 0.6,
    }
}

/// Add to movement speed while the Soul Speed modifier is active.
pub fn soul_speed_bonus(level: u8) -> f64 {
    if level == 0 {
        0.0
    } else {
        f64::from(0.0405f32 + 0.0105 * f32::from(level - 1))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    /// Velocity after collision resolution, before gravity and drag.
    pub velocity: Vec3,
    pub horizontal_collision: bool,
    /// The entity can hop into clear, liquid-free space at the surface.
    pub surface_exit: bool,
}

impl Motion {
    pub fn free(velocity: Vec3) -> Self {
        Self {
            velocity,
            ..Self::default()
        }
    }

    fn finish_fluid(self, mut velocity: Vec3) -> Vec3 {
        if self.horizontal_collision && self.surface_exit {
            velocity[1] = 0.3;
        }
        velocity
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Travel {
    pub velocity: Vec3,
    /// Movement input rotated into world axes.
    pub input: Vec3,
    pub land_speed: f64,
    /// None when airborne, otherwise the supporting block's slipperiness.
    pub ground: Option<f64>,
    pub gravity: EffectiveGravity,
    pub climbable: bool,
    pub sneaking: bool,
    pub jumping: bool,
    pub sprinting: bool,
}

impl Default for Travel {
    fn default() -> Self {
        Self {
            velocity: [0.; 3],
            input: [0.; 3],
            land_speed: 0.1,
            ground: None,
            gravity: EffectiveGravity::default(),
            climbable: false,
            sneaking: false,
            jumping: false,
            sprinting: false,
        }
    }
}

impl Travel {
    fn accelerate(self, speed: f64) -> Vec3 {
        let length_sq = self.input.iter().map(|v| v * v).sum::<f64>();
        if length_sq < 1e-7 {
            return self.velocity;
        }
        let scale = speed / length_sq.sqrt().max(1.);
        std::array::from_fn(|i| self.velocity[i] + self.input[i] * scale)
    }

    fn drag(self) -> f64 {
        self.ground.unwrap_or(1.) * AIR_DRAG
    }

    fn fluid_gravity(self, dy: f64, gravity: f64) -> f64 {
        if gravity == 0. || self.sprinting {
            return dy;
        }
        let next = dy - gravity / 16.;
        if self.velocity[1] <= 0. && (dy - 0.005).abs() >= 0.003 && next.abs() < 0.003 {
            -0.003
        } else {
            next
        }
    }
}

pub fn handle_on_climbable([x, y, z]: Vec3, sneaking: bool) -> Vec3 {
    [
        x.clamp(-0.15, 0.15),
        y.max(if sneaking { 0. } else { -0.15 }),
        z.clamp(-0.15, 0.15),
    ]
}

pub fn travel_in_air(t: Travel, move_by: impl FnOnce(Vec3) -> Motion) -> Vec3 {
    let speed = match t.ground {
        None => 0.02,
        Some(s) if s > 0.6 => t.land_speed * 0.216_000_02 / s.powi(3),
        Some(_) => t.land_speed,
    };
    let mut v = t.accelerate(speed);
    if t.climbable {
        v = handle_on_climbable(v, t.sneaking);
    }
    let moved = move_by(v);
    let [x, mut y, z] = moved.velocity;
    if t.climbable && (moved.horizontal_collision || t.jumping) {
        y = 0.2;
    }
    [
        x * t.drag(),
        (y - t.gravity.at(y)) * VERTICAL_DRAG,
        z * t.drag(),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Water {
    pub depth_strider: f64,
    pub dolphins_grace: bool,
}

pub fn travel_in_water(t: Travel, water: Water, move_by: impl FnOnce(Vec3) -> Motion) -> Vec3 {
    let mut efficiency = water.depth_strider.clamp(0., 3.) / 3.;
    if t.ground.is_none() {
        efficiency *= 0.5;
    }
    let mut drag = if t.sprinting { 0.9 } else { WATER_DRAG };
    drag += (0.546 - drag) * efficiency;
    if water.dolphins_grace {
        drag = 0.96;
    }
    let moved = move_by(t.accelerate(0.02 + (t.land_speed - 0.02) * efficiency));
    let [x, mut y, z] = moved.velocity;
    if moved.horizontal_collision && t.climbable {
        y = 0.2;
    }
    let gravity = t.gravity.at(t.velocity[1]);
    moved.finish_fluid([x * drag, t.fluid_gravity(y * WATER_DRAG, gravity), z * drag])
}

pub fn travel_in_lava(t: Travel, shallow: bool, move_by: impl FnOnce(Vec3) -> Motion) -> Vec3 {
    let gravity = t.gravity.at(t.velocity[1]);
    let moved = move_by(t.accelerate(0.02));
    let [x, y, z] = moved.velocity;
    let dy = if shallow {
        t.fluid_gravity(y * WATER_DRAG, gravity)
    } else {
        y * LAVA_DRAG
    };
    moved.finish_fluid([x * LAVA_DRAG, dy - gravity / 4., z * LAVA_DRAG])
}

pub fn travel_flying(t: Travel, speed: f64, move_by: impl FnOnce(Vec3) -> Motion) -> Vec3 {
    move_by(t.accelerate(speed)).velocity.map(|v| v * t.drag())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FluidBuoyancy {
    Water,
    Lava,
}

impl FluidBuoyancy {
    #[must_use]
    pub fn swim_up(self, mut velocity: Vec3) -> Vec3 {
        velocity[1] += 0.04;
        velocity
    }
}

// Evaluate just the requested entry of the game's 65536-sample sine table.
fn trig(angle: f32, phase: f64) -> f32 {
    const SCALE: f64 = 10430.378350470453;
    let index = (f64::from(angle) * SCALE + phase) as i64 & 65535;
    (index as f64 / SCALE).sin() as f32
}

/// Elytra rotation in degrees, positive pitch looking downward.
pub fn travel_gliding(
    [mut vx, mut vy, mut vz]: Vec3,
    [yaw, pitch]: [f32; 2],
    gravity: EffectiveGravity,
) -> Vec3 {
    let rad = std::f32::consts::PI / 180.;
    let pitch = pitch * rad;
    let yaw = -yaw * rad;
    let cos_pitch = trig(pitch, 16384.);
    let x = f64::from(trig(yaw, 0.) * cos_pitch);
    let z = f64::from(trig(yaw, 16384.) * cos_pitch);
    let horizontal = (x * x + z * z).sqrt();
    let speed = (vx * vx + vz * vz).sqrt();
    let lift = f64::from(pitch).cos().powi(2);
    vy += gravity.at(vy) * (-1. + lift * 0.75);
    if horizontal > 0. {
        if vy < 0. {
            let dive = -vy * 0.1 * lift;
            vx += x * dive / horizontal;
            vy += dive;
            vz += z * dive / horizontal;
        }
        if pitch < 0. {
            let climb = speed * -f64::from(trig(pitch, 0.)) * 0.04;
            vx -= x * climb / horizontal;
            vy += climb * 3.2;
            vz -= z * climb / horizontal;
        }
        vx += (x / horizontal * speed - vx) * 0.1;
        vz += (z / horizontal * speed - vz) * 0.1;
    }
    [
        vx * f64::from(0.99f32),
        vy * f64::from(0.98f32),
        vz * f64::from(0.99f32),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: Vec3, expected: Vec3) {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-10, "{actual:?} != {expected:?}");
        }
    }

    #[test]
    fn gravity_changes_at_apex_and_respects_lower_values() {
        let mut g = EffectiveGravity {
            slow_falling: true,
            ..Default::default()
        };
        assert_eq!(g.at(0.001), 0.08);
        assert_eq!(g.at(0.), 0.01);
        assert_eq!(g.at(-1.), 0.01);
        close(
            travel_in_air(
                Travel {
                    gravity: g,
                    ..Default::default()
                },
                Motion::free,
            ),
            [0., -0.0098, 0.],
        );
        g.base = 0.005;
        assert_eq!(g.at(-1.), 0.005);
        g.no_gravity = true;
        assert_eq!(g.at(1.), 0.);
        assert_eq!(g.at(-1.), 0.);
    }

    #[test]
    fn air_and_ground_friction_apply_after_movement() {
        let mut t = Travel {
            velocity: [1., 0., -1.],
            ..Default::default()
        };
        close(travel_in_air(t, Motion::free), [0.91, -0.0784, -0.91]);
        for (block, s) in [
            ("stone", 0.6),
            ("ice", 0.98),
            ("minecraft:packed_ice", 0.98),
            ("blue_ice", 0.989),
            ("slime_block", 0.8),
        ] {
            t.ground = Some(slipperiness(block));
            close(
                travel_in_air(t, Motion::free),
                [s * 0.91, -0.0784, -s * 0.91],
            );
        }
        t.ground = Some(0.98);
        t.input = [3., 0., 4.];
        travel_in_air(t, |v| {
            let speed = 0.1 * 0.216_000_02 / 0.98_f64.powi(3);
            close(v, [1. + 0.6 * speed, 0., -1. + 0.8 * speed]);
            Motion::free(v)
        });
        assert_eq!(soul_speed_bonus(0), 0.);
        assert!((soul_speed_bonus(3) - 0.0615).abs() < 1e-7);
    }

    #[test]
    fn ladder_and_scaffolding_clamp_before_climb_boost() {
        let mut t = Travel {
            velocity: [1., -1., -1.],
            climbable: true,
            ..Default::default()
        };
        close(handle_on_climbable(t.velocity, false), [0.15, -0.15, -0.15]);
        t.sneaking = true;
        let boost = [0.1365, 0.1176, -0.1365];
        close(
            travel_in_air(t, |v| {
                close(v, [0.15, 0., -0.15]);
                Motion {
                    horizontal_collision: true,
                    ..Motion::free(v)
                }
            }),
            boost,
        );
        t.jumping = true;
        close(travel_in_air(t, Motion::free), boost);
    }

    #[test]
    fn water_speed_drag_and_grace_order() {
        let mut t = Travel {
            velocity: [1., 0., 0.],
            input: [0., 0., 1.],
            ..Default::default()
        };
        close(
            travel_in_water(t, Water::default(), Motion::free),
            [0.8, -0.005, 0.016],
        );
        t.sprinting = true;
        close(
            travel_in_water(t, Water::default(), Motion::free),
            [0.9, 0., 0.018],
        );
        t.sprinting = false;
        let mut water = Water {
            depth_strider: 4.,
            dolphins_grace: false,
        };
        close(
            travel_in_water(t, water, Motion::free),
            [0.673, -0.005, 0.04038],
        );
        t.ground = Some(0.6);
        close(
            travel_in_water(t, water, Motion::free),
            [0.546, -0.005, 0.0546],
        );
        water.dolphins_grace = true;
        close(
            travel_in_water(t, water, Motion::free),
            [0.96, -0.005, 0.096],
        );
    }

    #[test]
    fn fluids_sink_swim_and_require_clear_exit() {
        let mut t = Travel::default();
        t.gravity.base = 0.016;
        close(
            travel_in_water(t, Water::default(), Motion::free),
            [0., -0.003, 0.],
        );
        t.gravity.base = 0.08;
        t.velocity = [1., -1., 2.];
        close(travel_in_lava(t, false, Motion::free), [0.5, -0.52, 1.]);
        close(travel_in_lava(t, true, Motion::free), [0.5, -0.825, 1.]);
        for fluid in [FluidBuoyancy::Water, FluidBuoyancy::Lava] {
            close(fluid.swim_up(t.velocity), [1., -0.96, 2.]);
        }
        for (horizontal_collision, surface_exit) in [(true, true), (true, false), (false, true)] {
            let resolve = |velocity| Motion {
                velocity,
                horizontal_collision,
                surface_exit,
            };
            let hop = horizontal_collision && surface_exit;
            assert_eq!(travel_in_water(t, Water::default(), resolve)[1] == 0.3, hop);
            assert_eq!(travel_in_lava(t, false, resolve)[1] == 0.3, hop);
        }
    }

    #[test]
    fn flight_ignores_gravity_and_damps_all_axes() {
        let mut t = Travel {
            velocity: [1., 1., -1.],
            ..Default::default()
        };
        close(travel_flying(t, 0.1, Motion::free), [0.91, 0.91, -0.91]);
        t.ground = Some(0.6);
        close(travel_flying(t, 0.1, Motion::free), [0.546, 0.546, -0.546]);
    }

    #[test]
    fn glide_converts_descent_steers_and_trades_speed_for_altitude() {
        let g = EffectiveGravity::default();
        let h = f64::from(0.99f32);
        let v = f64::from(0.98f32);
        close(
            travel_gliding([1., 0., 0.], [0., 0.], g),
            [0.9 * h, -0.018 * v, 0.1018 * h],
        );
        let no_gravity = EffectiveGravity {
            no_gravity: true,
            ..g
        };
        let climb = f64::from(std::f32::consts::FRAC_1_SQRT_2) * 0.04;
        close(
            travel_gliding([0., 0., 1.], [0., -45.], no_gravity),
            [0., climb * 3.2 * v, (1. - climb * 0.9) * h],
        );
        close(
            travel_gliding([0., 0., 1.], [90., 0.], no_gravity),
            [-0.1 * h, 0., 0.9 * h],
        );
        close(travel_gliding([0.; 3], [0., 90.], g), [0., -0.08 * v, 0.]);
    }
}
