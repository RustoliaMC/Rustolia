use super::*;

/// Canvas GradientNoise / PerlinNoise, including the analytical derivative.
#[derive(Clone)]
pub struct PerlinNoise(GradientNoise);

fn wrap(x: f64) -> f64 {
    const PERIOD: f64 = 33_554_432.;
    const HALF: f64 = 16_777_216_f64.next_down();
    if (-HALF..HALF).contains(&x) {
        x
    } else {
        x - (x / PERIOD + 0.5).floor() * PERIOD
    }
}

fn smooth(x: f32) -> f32 {
    x * x * x * (x * (x * 6. - 15.) + 10.)
}
fn derivative(x: f32) -> f32 {
    30. * x * x * (x - 1.) * (x - 1.)
}
fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}
fn lerp2(x: f32, y: f32, [a, b, c, d]: [f32; 4]) -> f32 {
    lerp(y, lerp(x, a, b), lerp(x, c, d))
}
fn lerp3([x, y, z]: [f32; 3], [a, b, c, d, e, f, g, h]: [f32; 8]) -> f32 {
    lerp(z, lerp2(x, y, [a, b, c, d]), lerp2(x, y, [e, f, g, h]))
}

impl PerlinNoise {
    pub fn new(source: &mut impl RandomSource) -> Self {
        Self(GradientNoise::new(source, 256.))
    }

    /// Add the gradient to the caller's existing output and return the sample.
    pub fn noise_with_derivative(&self, x: f64, y: f64, z: f64, out: &mut [f32; 3]) -> f32 {
        self.sample([x, y, z], Some(out), None)
    }

    /// BlendedNoise offsets the gradient's local Y coordinate but retains
    /// the original smoothstep weights when mixing corners.
    pub(crate) fn smeared(&self, coords: [f64; 3], scale: f64) -> f32 {
        self.sample(coords, None, Some(scale))
    }

    #[inline]
    fn sample(
        &self,
        coords: [f64; 3],
        derivatives: Option<&mut [f32; 3]>,
        smear: Option<f64>,
    ) -> f32 {
        let g = &self.0;
        let pos: [f64; 3] = std::array::from_fn(|i| wrap(coords[i]) + g.offset[i]);
        let floor = pos.map(|n| n.floor() as i32);
        let rel: [f32; 3] = std::array::from_fn(|i| (pos[i] - f64::from(floor[i])) as f32);
        let [x, y, z] = floor.map(|n| n & 255);
        let [rx, mut ry, rz] = rel;
        if let Some(scale) = smear {
            let local = pos[1] - f64::from(floor[1]);
            let limit = if coords[1] >= 0. && coords[1] < local {
                coords[1]
            } else {
                local
            };
            let offset = (limit / scale + f64::from(1.0e-7_f32)).floor() * scale;
            ry = (local - offset) as f32;
        }
        let alpha = rel.map(smooth);
        // X is the low corner bit, Y the middle one, Z the high one.
        let xh = [g.p(x), g.p(x + 1)];
        let xy = [
            g.p(xh[0] + y),
            g.p(xh[1] + y),
            g.p(xh[0] + y + 1),
            g.p(xh[1] + y + 1),
        ];
        let gradients: [[f32; 3]; 8] = std::array::from_fn(|i| {
            let id = g.p(xy[i & 3] + z + (i >> 2) as i32) as usize;
            GRADIENTS[id & 15].map(f32::from)
        });
        let dots: [f32; 8] = std::array::from_fn(|i| {
            let [a, b, c] = gradients[i];
            a * (rx - (i & 1) as f32)
                + b * (ry - ((i >> 1) & 1) as f32)
                + c * (rz - (i >> 2) as f32)
        });
        if let Some(out) = derivatives {
            let [ax, ay, az] = alpha;
            let [a, b, c, d, e, f, g, h] = dots;
            let slopes = [
                lerp2(ay, az, [b - a, d - c, f - e, h - g]),
                lerp2(az, ax, [c - a, g - e, d - b, h - f]),
                lerp2(ax, ay, [e - a, f - b, g - c, h - d]),
            ];
            for i in 0..3 {
                let base = lerp3(alpha, gradients.map(|v| v[i]));
                out[i] += base + derivative(rel[i]) * slopes[i];
            }
        }
        lerp3(alpha, dots)
    }
}

impl Noise for PerlinNoise {
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.sample([x, y, z], None, None)
    }
    fn get_2d(&self, x: f64, z: f64) -> f32 {
        self.get(wrap(x), 0., wrap(z))
    }
}
