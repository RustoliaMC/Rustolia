use super::*;

#[derive(Clone)]
pub struct SimplexNoise(GradientNoise);

fn corner(index: i32, x: f64, y: f64, z: f64, base: f64) -> f64 {
    let falloff = base - x * x - y * y - z * z;
    if falloff < 0. {
        return 0.;
    }
    let [gx, gy, gz] = GRADIENTS[index as usize % 12].map(f64::from);
    let squared = falloff * falloff;
    squared * squared * (gx * x + gy * y + gz * z)
}

impl SimplexNoise {
    pub fn new(source: &mut impl RandomSource) -> Self {
        Self::with_discarded_offset(source, false)
    }

    /// Discarding the offset still consumes all three random doubles.
    pub fn with_discarded_offset(source: &mut impl RandomSource, discard: bool) -> Self {
        Self(GradientNoise::new(source, if discard { 0. } else { 256. }))
    }
}

impl Noise for SimplexNoise {
    fn get_2d(&self, x: f64, y: f64) -> f32 {
        let g = &self.0;
        let x = x + g.offset[0];
        let y = y + g.offset[1];
        let f2 = 0.5 * (3_f64.sqrt() - 1.);
        let g2 = (3. - 3_f64.sqrt()) / 6.;
        let s = (x + y) * f2;
        let i = (x + s).floor() as i32;
        let j = (y + s).floor() as i32;
        let t = f64::from(i.wrapping_add(j)) * g2;
        let x0 = x - (f64::from(i) - t);
        let y0 = y - (f64::from(j) - t);
        let (di, dj) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let sample = |a: i32, b: i32, delta: f64| {
            let index = g.p((i & 255) + a + g.p((j & 255) + b));
            corner(
                index,
                x0 - f64::from(a) + delta,
                y0 - f64::from(b) + delta,
                0.,
                0.5,
            )
        };
        (70. * (sample(0, 0, 0.) + sample(di, dj, g2) + sample(1, 1, 2. * g2))) as f32
    }

    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let g = &self.0;
        let x = x + g.offset[0];
        let y = y + g.offset[1];
        let z = z + g.offset[2];
        let s = (x + y + z) * (1. / 3.);
        let i = (x + s).floor() as i32;
        let j = (y + s).floor() as i32;
        let k = (z + s).floor() as i32;
        let t = f64::from(i.wrapping_add(j).wrapping_add(k)) * (1. / 6.);
        let x0 = x - (f64::from(i) - t);
        let y0 = y - (f64::from(j) - t);
        let z0 = z - (f64::from(k) - t);
        // Equal coordinates follow Java's X, then Y, then Z tie order.
        let (first, second) = if x0 >= y0 {
            if y0 >= z0 {
                ([1, 0, 0], [1, 1, 0])
            } else if x0 >= z0 {
                ([1, 0, 0], [1, 0, 1])
            } else {
                ([0, 0, 1], [1, 0, 1])
            }
        } else if y0 < z0 {
            ([0, 0, 1], [0, 1, 1])
        } else if x0 < z0 {
            ([0, 1, 0], [0, 1, 1])
        } else {
            ([0, 1, 0], [1, 1, 0])
        };
        let sample = |[a, b, c]: [i32; 3], delta: f64| {
            let index = g.p((i & 255) + a + g.p((j & 255) + b + g.p((k & 255) + c)));
            corner(
                index,
                x0 - f64::from(a) + delta,
                y0 - f64::from(b) + delta,
                z0 - f64::from(c) + delta,
                0.6,
            )
        };
        (32. * (sample([0; 3], 0.)
            + sample(first, 1. / 6.)
            + sample(second, 1. / 3.)
            + sample([1; 3], 0.5))) as f32
    }
}
