//! Easing curves, cubic Bézier interpolation, and tick-based animation.

fn square(x: f32) -> f32 {
    x * x
}
fn cube(x: f32) -> f32 {
    x * x * x
}
fn trig(x: f32, offset: f64) -> f32 {
    const SCALE: f64 = 10430.378350470453;
    let index = (f64::from(x) * SCALE + offset) as i64 & 65535;
    (index as f64 / SCALE).sin() as f32
}

macro_rules! easings {
    ($($variant:ident => $name:ident($x:ident) $body:block)*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum EasingType {
            $($variant,)*
            CubicBezier(CubicBezier),
        }

        impl EasingType {
            pub const SIMPLE: &'static [Self] = &[$(Self::$variant,)*];
            pub fn name(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => Some(stringify!($name)),)*
                    Self::CubicBezier(_) => None,
                }
            }
            pub fn from_name(name: &str) -> Option<Self> {
                Self::SIMPLE.iter().copied().find(|curve| curve.name() == Some(name))
            }
            pub fn apply(self, x: f32) -> f32 {
                match self {
                    $(Self::$variant => ease::$name(x),)*
                    Self::CubicBezier(curve) => curve.apply(x),
                }
            }
        }

        pub mod ease {
            use super::{cube, square, trig};
            use std::f32::consts::PI;
            $(pub fn $name($x: f32) -> f32 $body)*
        }
    };
}

easings! {
    Constant => constant(_x) { 0.0 }
    Linear => linear(x) { x }
    InBack => in_back(x) { square(x) * (2.70158 * x - 1.70158) }
    InBounce => in_bounce(x) { 1.0 - out_bounce(1.0 - x) }
    InCirc => in_circ(x) { -((1.0 - x * x) as f64).sqrt() as f32 + 1.0 }
    InCubic => in_cubic(x) { cube(x) }
    InElastic => in_elastic(x) {
        if x == 0.0 || x == 1.0 { return x + 0.0; }
        let x = f64::from(x);
        let period = (std::f64::consts::TAU / 3.0) as f32;
        (-2f64.powf(10.0 * x - 10.0) * ((x * 10.0 - 10.75) * f64::from(period)).sin()) as f32
    }
    InExpo => in_expo(x) { if x == 0.0 { 0.0 } else { 2f64.powf(10.0 * f64::from(x) - 10.0) as f32 } }
    InQuad => in_quad(x) { square(x) }
    InQuart => in_quart(x) { square(square(x)) }
    InQuint => in_quint(x) { square(square(x)) * x }
    InSine => in_sine(x) { 1.0 - trig(x * (PI / 2.0), 16384.0) }
    InOutBack => in_out_back(x) {
        if x < 0.5 { return 4.0 * x * x * (7.189819 * x - 2.5949094) / 2.0; }
        let dt = 2.0 * x - 2.0;
        (dt * dt * (3.5949094 * dt + 2.5949094) + 2.0) / 2.0
    }
    InOutBounce => in_out_bounce(x) {
        if x < 0.5 { (1.0 - out_bounce(1.0 - 2.0 * x)) / 2.0 }
        else { (1.0 + out_bounce(2.0 * x - 1.0)) / 2.0 }
    }
    InOutCirc => in_out_circ(x) {
        let x = f64::from(x);
        if x < 0.5 { ((1.0 - (1.0 - (2.0 * x).powi(2)).sqrt()) / 2.0) as f32 }
        else { (((1.0 - (-2.0 * x + 2.0).powi(2)).sqrt() + 1.0) / 2.0) as f32 }
    }
    InOutCubic => in_out_cubic(x) {
        if x < 0.5 { 4.0 * cube(x) } else { (1.0 - (-2.0 * f64::from(x) + 2.0).powi(3) / 2.0) as f32 }
    }
    InOutElastic => in_out_elastic(x) {
        if x == 0.0 || x == 1.0 { return x + 0.0; }
        let x = f64::from(x);
        let sin = ((20.0 * x - 11.125) * f64::from(PI) * 4.0 / 9.0).sin();
        if x < 0.5 { (-(2f64.powf(20.0 * x - 10.0) * sin) / 2.0) as f32 }
        else { (2f64.powf(-20.0 * x + 10.0) * sin / 2.0 + 1.0) as f32 }
    }
    InOutExpo => in_out_expo(x) {
        if x == 0.0 || x == 1.0 { return x + 0.0; }
        let x = f64::from(x);
        if x < 0.5 { (2f64.powf(20.0 * x - 10.0) / 2.0) as f32 }
        else { ((2.0 - 2f64.powf(-20.0 * x + 10.0)) / 2.0) as f32 }
    }
    InOutQuad => in_out_quad(x) {
        if x < 0.5 { 2.0 * square(x) } else { (1.0 - (-2.0 * f64::from(x) + 2.0).powi(2) / 2.0) as f32 }
    }
    InOutQuart => in_out_quart(x) {
        if x < 0.5 { 8.0 * square(square(x)) } else { (1.0 - (-2.0 * f64::from(x) + 2.0).powi(4) / 2.0) as f32 }
    }
    InOutQuint => in_out_quint(x) {
        if x < 0.5 { 16.0 * x * x * x * x * x } else { (1.0 - (-2.0 * f64::from(x) + 2.0).powi(5) / 2.0) as f32 }
    }
    InOutSine => in_out_sine(x) { -(trig(PI * x, 16384.0) - 1.0) / 2.0 }
    OutBack => out_back(x) { 1.0 + 2.70158 * cube(x - 1.0) + 1.70158 * square(x - 1.0) }
    OutBounce => out_bounce(x) {
        if x < 0.36363637 { 7.5625 * square(x) }
        else if x < 0.72727275 { 7.5625 * square(x - 0.54545456) + 0.75 }
        else if f64::from(x) < 0.9090909090909091 { 7.5625 * square(x - 0.8181818) + 0.9375 }
        else { 7.5625 * square(x - 0.95454544) + 0.984375 }
    }
    OutCirc => out_circ(x) { f64::from(1.0 - square(x - 1.0)).sqrt() as f32 }
    OutCubic => out_cubic(x) { 1.0 - cube(1.0 - x) }
    OutElastic => out_elastic(x) {
        if x == 0.0 || x == 1.0 { return x + 0.0; }
        let x = f64::from(x);
        let period = (std::f64::consts::TAU / 3.0) as f32;
        (2f64.powf(-10.0 * x) * ((x * 10.0 - 0.75) * f64::from(period)).sin() + 1.0) as f32
    }
    OutExpo => out_expo(x) { if x == 1.0 { 1.0 } else { 1.0 - 2f64.powf(-10.0 * f64::from(x)) as f32 } }
    OutQuad => out_quad(x) { 1.0 - square(1.0 - x) }
    OutQuart => out_quart(x) { 1.0 - square(square(1.0 - x)) }
    OutQuint => out_quint(x) { 1.0 - (1.0 - f64::from(x)).powi(5) as f32 }
    OutSine => out_sine(x) { trig(x * (PI / 2.0), 0.0) }
}

impl Default for EasingType {
    fn default() -> Self {
        Self::Linear
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

#[derive(Clone, Copy)]
struct Curve {
    a: f32,
    b: f32,
    c: f32,
}

impl Curve {
    fn new(v1: f32, v2: f32) -> Self {
        Self {
            a: 3.0 * v1 - 3.0 * v2 + 1.0,
            b: -6.0 * v1 + 3.0 * v2,
            c: 3.0 * v1,
        }
    }
    fn sample(self, t: f32) -> f32 {
        ((self.a * t + self.b) * t + self.c) * t
    }
    fn gradient(self, t: f32) -> f32 {
        (3.0 * self.a * t + 2.0 * self.b) * t + self.c
    }
}

impl CubicBezier {
    pub fn checked(x1: f32, y1: f32, x2: f32, y2: f32) -> Option<Self> {
        ((0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2)).then_some(Self { x1, y1, x2, y2 })
    }
    pub fn symmetric(x1: f32, y1: f32) -> Self {
        Self {
            x1,
            y1,
            x2: 1.0 - x1,
            y2: 1.0 - y1,
        }
    }
    pub fn apply(self, x: f32) -> f32 {
        let horizontal = Curve::new(self.x1, self.x2);
        let vertical = Curve::new(self.y1, self.y2);
        let mut t = x;
        for _ in 0..4 {
            let error = horizontal.sample(t) - x;
            if error.abs() < 1e-5 {
                return vertical.sample(t);
            }
            let gradient = horizontal.gradient(t);
            if gradient < 1e-5 {
                break;
            }
            t -= (error / gradient).clamp(-0.25, 0.25);
        }
        let (mut low, mut high) = (0.0, 1.0);
        while low < high {
            let error = horizontal.sample(t) - x;
            if error.abs() < 1e-5 {
                break;
            }
            if error < 0.0 {
                low = t;
            } else {
                high = t;
            }
            let next = (high + low) / 2.0;
            if next == t {
                break;
            }
            t = next;
        }
        vertical.sample(t)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe<T> {
    pub ticks: i32,
    pub value: T,
}

impl<T> Keyframe<T> {
    pub fn checked(ticks: i32, value: T) -> Option<Self> {
        (ticks >= 0).then_some(Self { ticks, value })
    }
}

#[derive(Clone, Debug)]
pub struct BinaryAnimator {
    length: i32,
    easing: EasingType,
    ticks: i32,
    old_ticks: i32,
}

impl BinaryAnimator {
    pub fn new(length: i32) -> Self {
        Self::with_easing(length, EasingType::Linear)
    }
    pub fn with_easing(length: i32, easing: EasingType) -> Self {
        Self {
            length,
            easing,
            ticks: 0,
            old_ticks: 0,
        }
    }
    pub fn tick(&mut self, active: bool) {
        self.old_ticks = self.ticks;
        if active && self.ticks < self.length {
            self.ticks += 1;
        }
        if !active && self.ticks > 0 {
            self.ticks -= 1;
        }
    }
    pub fn factor(&self, partial_ticks: f32) -> f32 {
        self.easing.apply(
            (self.old_ticks as f32 + partial_ticks * (self.ticks - self.old_ticks) as f32)
                / self.length as f32,
        )
    }
}
