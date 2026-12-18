use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0., 0., 0.);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    pub fn horizontal(self) -> Self {
        Self::new(self.x, 0., self.z)
    }

    pub fn multiply(self, rhs: Self) -> Self {
        Self::new(self.x * rhs.x, self.y * rhs.y, self.z * rhs.z)
    }

    pub fn normalized(self) -> Self {
        let length = self.length();
        if length < f64::from(1.0e-5_f32) || !length.is_finite() {
            Self::ZERO
        } else {
            Self::new(self.x / length, self.y / length, self.z / length)
        }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub fn lerp(self, to: Self, alpha: f64) -> Self {
        self + (to - self) * alpha
    }
}

impl Add for Vec3 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct BlockPos(pub i32, pub i32, pub i32);

impl BlockPos {
    pub fn containing(pos: Vec3) -> Self {
        Self(
            pos.x.floor() as i32,
            pos.y.floor() as i32,
            pos.z.floor() as i32,
        )
    }

    pub fn offset(self, x: i32, y: i32, z: i32) -> Self {
        Self(
            self.0.wrapping_add(x),
            self.1.wrapping_add(y),
            self.2.wrapping_add(z),
        )
    }

    pub fn bottom_center(self) -> Vec3 {
        Vec3::new(
            f64::from(self.0) + 0.5,
            f64::from(self.1),
            f64::from(self.2) + 0.5,
        )
    }

    pub fn center(self) -> Vec3 {
        self.bottom_center() + Vec3::new(0., 0.5, 0.)
    }
}

pub(super) fn rot_lerp(alpha: f32, from: f32, to: f32) -> f32 {
    let mut delta = (to - from) % 360.;
    if delta >= 180. {
        delta -= 360.;
    }
    if delta < -180. {
        delta += 360.;
    }
    from + alpha * delta
}
