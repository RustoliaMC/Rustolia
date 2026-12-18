//! Rotation controls for swimming mobs.
use super::util::minecraft_atan2;
use super::world::Vec3;

pub fn wrap_degrees(angle: f32) -> f32 {
    let angle = angle % 360.0;
    if angle >= 180.0 {
        angle - 360.0
    } else if angle < -180.0 {
        angle + 360.0
    } else {
        angle
    }
}

pub trait Control {
    fn rotate_towards(&self, from: f32, to: f32, max_rotation: f32) -> f32 {
        let limit = max_rotation.max(0.0);
        from + wrap_degrees(to - from).clamp(-limit, limit)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rotation {
    pub pitch: f32,
    pub head_yaw: f32,
    pub body_yaw: f32,
}

pub struct SmoothSwimmingLookControl {
    max_yaw_from_center: f32,
    target: Vec3,
    cooldown: u8,
    yaw_speed: f32,
    pitch_speed: f32,
}

impl Control for SmoothSwimmingLookControl {}

impl SmoothSwimmingLookControl {
    pub fn new(max_yaw_from_center: i32) -> Self {
        Self {
            max_yaw_from_center: max_yaw_from_center.max(0) as f32,
            target: [0.0; 3],
            cooldown: 0,
            yaw_speed: 0.0,
            pitch_speed: 0.0,
        }
    }

    pub fn set_look_at(&mut self, target: Vec3, yaw_speed: f32, pitch_speed: f32) {
        self.target = target;
        self.yaw_speed = yaw_speed;
        self.pitch_speed = pitch_speed;
        self.cooldown = 2;
    }

    pub fn tick(&mut self, eye: Vec3, navigation_done: bool, rotation: &mut Rotation) {
        if self.cooldown > 0 {
            self.cooldown -= 1;
            let [x, y, z] = std::array::from_fn(|i| self.target[i] - eye[i]);
            let horizontal = (x * x + z * z).sqrt();
            if x.abs() > f64::from(1.0e-5_f32) || z.abs() > f64::from(1.0e-5_f32) {
                let yaw = xz_yaw(x, z) + 20.0;
                rotation.head_yaw = self.rotate_towards(rotation.head_yaw, yaw, self.yaw_speed);
            }
            if y.abs() > f64::from(1.0e-5_f32) || horizontal.abs() > f64::from(1.0e-5_f32) {
                let pitch = (-(minecraft_atan2(y, horizontal) * 180.0
                    / f64::from(std::f32::consts::PI))) as f32
                    + 10.0;
                rotation.pitch = self.rotate_towards(rotation.pitch, pitch, self.pitch_speed);
            }
        } else {
            if navigation_done {
                rotation.pitch = self.rotate_towards(rotation.pitch, 0.0, 5.0);
            }
            rotation.head_yaw =
                self.rotate_towards(rotation.head_yaw, rotation.body_yaw, self.yaw_speed);
        }
        let difference = wrap_degrees(rotation.head_yaw - rotation.body_yaw);
        if difference < -self.max_yaw_from_center {
            rotation.body_yaw -= 4.0;
        } else if difference > self.max_yaw_from_center {
            rotation.body_yaw += 4.0;
        }
    }
}

fn xz_yaw(x: f64, z: f64) -> f32 {
    (minecraft_atan2(z, x) * 180.0 / f64::from(std::f32::consts::PI)) as f32 - 90.0
}
