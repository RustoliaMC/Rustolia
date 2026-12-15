use super::Vec3;

#[derive(Debug, Clone, Copy)]
pub struct AnimationState {
    start_tick: i32,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self {
            start_tick: i32::MIN,
        }
    }
}

impl AnimationState {
    pub fn start(&mut self, tick: i32) {
        self.start_tick = tick;
    }
    pub fn start_if_stopped(&mut self, tick: i32) {
        if !self.is_started() {
            self.start(tick);
        }
    }
    pub fn animate_when(&mut self, condition: bool, tick: i32) {
        if condition {
            self.start_if_stopped(tick);
        } else {
            self.stop();
        }
    }
    pub fn stop(&mut self) {
        self.start_tick = i32::MIN;
    }
    pub fn is_started(&self) -> bool {
        self.start_tick != i32::MIN
    }
    pub fn if_started(&self, callback: impl FnOnce(&Self)) {
        if self.is_started() {
            callback(self);
        }
    }
    pub fn fast_forward(&mut self, ticks: i32, time_scale: f32) {
        if self.is_started() {
            self.start_tick = self
                .start_tick
                .wrapping_sub((ticks as f32 * time_scale) as i32);
        }
    }
    pub fn time_in_millis(&self, age_in_ticks: f32) -> i64 {
        ((age_in_ticks - self.start_tick as f32) * 50.0) as i64
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WalkAnimationState {
    speed_old: f32,
    speed: f32,
    position: f32,
    position_scale: f32,
}

impl Default for WalkAnimationState {
    fn default() -> Self {
        Self {
            speed_old: 0.0,
            speed: 0.0,
            position: 0.0,
            position_scale: 1.0,
        }
    }
}

impl WalkAnimationState {
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
    }
    pub fn update(&mut self, target_speed: f32, factor: f32, position_scale: f32) {
        self.speed_old = self.speed;
        self.speed += (target_speed - self.speed) * factor;
        self.position += self.speed;
        self.position_scale = position_scale;
    }
    pub fn stop(&mut self) {
        self.speed_old = 0.0;
        self.speed = 0.0;
        self.position = 0.0;
    }
    pub fn speed(&self) -> f32 {
        self.speed
    }
    pub fn interpolated_speed(&self, partial_ticks: f32) -> f32 {
        let speed = self.speed_old + partial_ticks * (self.speed - self.speed_old);
        if speed > 1.0 { 1.0 } else { speed }
    }
    pub fn position(&self) -> f32 {
        self.position * self.position_scale
    }
    pub fn interpolated_position(&self, partial_ticks: f32) -> f32 {
        (self.position - self.speed * (1.0 - partial_ticks)) * self.position_scale
    }
    pub fn is_moving(&self) -> bool {
        self.speed > 1.0e-5
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ElytraAnimationState {
    old: [f32; 3],
    current: [f32; 3],
}

impl ElytraAnimationState {
    pub fn tick(&mut self, fall_flying: bool, crouching: bool, velocity: Vec3) {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let rest = PI / 12.0;
        let target = if fall_flying {
            let ratio = if velocity.y < 0.0 {
                1.0 - (-velocity.normalize().y).powf(1.5) as f32
            } else {
                1.0
            };
            [
                rest + ratio * (PI / 9.0 - rest),
                0.0,
                -rest + ratio * (rest - FRAC_PI_2),
            ]
        } else if crouching {
            [PI * 2.0 / 9.0, 0.08726646, -FRAC_PI_4]
        } else {
            [rest, 0.0, -rest]
        };
        self.old = self.current;
        for (angle, target) in self.current.iter_mut().zip(target) {
            *angle += (target - *angle) * 0.3;
        }
    }

    pub fn rotation(&self, partial_ticks: f32) -> [f32; 3] {
        std::array::from_fn(|i| self.old[i] + partial_ticks * (self.current[i] - self.old[i]))
    }
}
