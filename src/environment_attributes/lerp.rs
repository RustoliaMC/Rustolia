/// Interpolation primitives used by attributes and modifier arguments.
pub struct LerpFunction;

impl LerpFunction {
    pub fn float(alpha: f32, from: f32, to: f32) -> f32 {
        from + alpha * (to - from)
    }

    pub fn integer(alpha: f32, from: i32, to: i32) -> i32 {
        from.wrapping_add((alpha * to.wrapping_sub(from) as f32).floor() as i32)
    }

    pub fn degrees(alpha: f32, from: f32, to: f32, max_delta: f32) -> f32 {
        let mut delta = (to - from) % 360.0;
        if delta >= 180.0 {
            delta -= 360.0;
        }
        if delta < -180.0 {
            delta += 360.0;
        }
        if delta.abs() >= max_delta {
            to
        } else {
            from + alpha * delta
        }
    }

    pub fn step<T>(alpha: f32, from: T, to: T, threshold: f32) -> T {
        if alpha >= threshold { to } else { from }
    }

    pub fn constant<T>(alpha: f32, from: T, to: T) -> T {
        Self::step(alpha, from, to, 1.0)
    }

    pub fn color(alpha: f32, from: u32, to: u32) -> u32 {
        let interpolate = |shift| {
            (Self::integer(
                alpha,
                channel(from, shift).into(),
                channel(to, shift).into(),
            ) as u32
                & 255)
                << shift
        };
        interpolate(24) | interpolate(16) | interpolate(8) | interpolate(0)
    }

    /// Interpolates sRGB components directly, including alpha when present.
    pub fn color_components<const N: usize>(alpha: f32, from: [f32; N], to: [f32; N]) -> [f32; N] {
        std::array::from_fn(|index| Self::float(alpha, from[index], to[index]))
    }

    pub fn list_cross_fade<T>(
        alpha: f32,
        from: Vec<T>,
        to: Vec<T>,
        scale: impl Fn(T, f32) -> T,
    ) -> Vec<T> {
        if alpha == 0.0 {
            return from;
        }
        if alpha == 1.0 {
            return to;
        }
        let mut result = Vec::with_capacity(from.len() + to.len());
        result.extend(from.into_iter().map(|item| scale(item, 1.0 - alpha)));
        result.extend(to.into_iter().map(|item| scale(item, alpha)));
        result
    }
}

const fn channel(color: u32, shift: u32) -> u8 {
    (color >> shift) as u8
}

pub const fn rgb_from_packed(color: u32) -> [f32; 3] {
    [
        channel(color, 16) as f32 / 255.0,
        channel(color, 8) as f32 / 255.0,
        channel(color, 0) as f32 / 255.0,
    ]
}

/// Packed ARGB uses RGBA vector component order.
pub const fn argb_from_packed(color: u32) -> [f32; 4] {
    let [red, green, blue] = rgb_from_packed(color);
    [red, green, blue, channel(color, 24) as f32 / 255.0]
}

pub fn pack_argb([red, green, blue, alpha]: [f32; 4]) -> u32 {
    let pack = |value: f32| (value * 255.0).floor() as i32 as u32 & 255;
    pack(alpha) << 24 | pack(red) << 16 | pack(green) << 8 | pack(blue)
}
