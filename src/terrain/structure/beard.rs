//! Terrain adjustment for rigid pieces and jigsaw junctions. The
//! kernel rounds to float first, then the smooth transition to the ground
//! uses Mth.fastInvSqrt with one Newton step in double precision.

use super::*;

#[derive(Clone, Debug, Default)]
pub struct Beardifier {
    pub(super) rigid: Vec<[i32; 6]>,
    pub(super) boxes: Vec<[i32; 6]>,
    pub(super) buried: Vec<[i32; 6]>,
    pub(super) encapsulated: Vec<[i32; 6]>,
    pub(super) junctions: Vec<[i32; 3]>,
}

fn kernel() -> &'static [f32; 24 * 24 * 24] {
    static KERNEL: OnceLock<[f32; 24 * 24 * 24]> = OnceLock::new();
    KERNEL.get_or_init(|| {
        std::array::from_fn(|i| {
            let z = (i / 576) as f64 - 12.;
            let x = (i / 24 % 24) as f64 - 12.;
            let y = (i % 24) as f64 - 11.5;
            std::f64::consts::E.powf(-(x * x + y * y + z * z) / 16.) as f32
        })
    })
}

fn fast_inv_sqrt(value: f64) -> f64 {
    let x = f64::from_bits(6_910_469_410_427_058_090 - (value.to_bits() >> 1));
    x * (1.5 - 0.5 * value * x * x)
}

fn contribution(dx: i32, dy: i32, dz: i32, to_ground: i32) -> f32 {
    if !(-12..12).contains(&dx) || !(-12..12).contains(&dy) || !(-12..12).contains(&dz) {
        return 0.;
    }
    let index = ((dz + 12) * 576 + (dx + 12) * 24 + dy + 12) as usize;
    let x = dx as f32;
    let y = to_ground as f32 + 0.5;
    let z = dz as f32;
    let len = x * x + y * y + z * z;
    let scale = -y * fast_inv_sqrt(f64::from(len / 2.)) as f32 / 2.;
    scale * kernel()[index] * 0.8
}

impl Beardifier {
    pub fn is_empty(&self) -> bool {
        self.rigid.is_empty()
            && self.boxes.is_empty()
            && self.buried.is_empty()
            && self.encapsulated.is_empty()
            && self.junctions.is_empty()
    }

    pub fn sample(&self, [x, y, z]: [i32; 3]) -> f32 {
        let mut value = 0.;
        for &[a, b, c, d, _, f] in &self.rigid {
            let dx = x.abs_diff(x.clamp(a, d)).min(12) as i32;
            let dz = z.abs_diff(z.clamp(c, f)).min(12) as i32;
            let dy = y.saturating_sub(b);
            value += contribution(dx, dy, dz, dy);
        }
        // BEARD_BOX indexes the kernel by the distance to the piece but
        // uses signed distance from the projected ground for its gradient.
        for &[a, b, c, d, e, f] in &self.boxes {
            let dx = x.abs_diff(x.clamp(a, d)).min(12) as i32;
            let dz = z.abs_diff(z.clamp(c, f)).min(12) as i32;
            let dy = b.saturating_sub(y).max(y.saturating_sub(e)).max(0);
            value += contribution(dx, dy, dz, y.saturating_sub(b));
        }
        // BURY uses the distance to ground under each rigid piece, halving
        // only the vertical component and using a six-block kernel.
        for &[a, b, c, d, _, f] in &self.buried {
            let dx = x.abs_diff(x.clamp(a, d)) as f32;
            let dy = y.saturating_sub(b) as f32 * 0.5;
            let dz = z.abs_diff(z.clamp(c, f)) as f32;
            let squared = dx * dx + dy * dy + dz * dz;
            if squared < 36. {
                value += 1. - squared.sqrt() / 6.;
            }
        }
        // ENCAPSULATE uses the distance to the closed piece volume. The
        // ground offset affects junctions, never the chamber's outer shell.
        for &[a, b, c, d, e, f] in &self.encapsulated {
            let dx = x.abs_diff(x.clamp(a, d)) as f32 * 0.5;
            let dy = y.abs_diff(y.clamp(b, e)) as f32 * 0.5;
            let dz = z.abs_diff(z.clamp(c, f)) as f32 * 0.5;
            let squared = dx * dx + dy * dy + dz * dz;
            if squared < 36. {
                value += (1. - squared.sqrt() / 6.) * 0.8;
            }
        }
        for &[a, b, c] in &self.junctions {
            value += 0.5
                * contribution(
                    x.saturating_sub(a),
                    y.saturating_sub(b),
                    z.saturating_sub(c),
                    y.saturating_sub(b),
                );
        }
        value
    }

    /// Full final density of a vanilla chunk with these adjustments.
    pub fn density_chunk(
        &self,
        terrain: &super::super::TerrainSampler,
        chunk: ChunkPos,
    ) -> Vec<f32> {
        let mut values = terrain.density_chunk(chunk.x, chunk.z);
        self.apply(chunk.x << 4, chunk.z << 4, terrain.settings(), &mut values);
        values
    }

    pub(in crate::terrain) fn apply(
        &self,
        x: i32,
        z: i32,
        shape: super::super::TerrainSettings,
        values: &mut [f32],
    ) {
        if self.is_empty() {
            return;
        }
        for (i, column) in values.chunks_exact_mut(shape.height).enumerate() {
            let u = x.wrapping_add((i % 16) as i32);
            let v = z.wrapping_add((i / 16) as i32);
            for (dy, cell) in column.iter_mut().enumerate() {
                *cell += self.sample([u, shape.min_y + dy as i32, v]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn beard_changes_sign_at_ground_and_stops_at_kernel_edges() {
        let beard = Beardifier {
            rigid: vec![[-12, 59, -28, -4, 62, -24]],
            ..Beardifier::default()
        };
        assert!(beard.sample([-8, 58, -25]) > 0.);
        assert_eq!(beard.sample([-8, 59, -25]), -beard.sample([-8, 58, -25]));
        assert_eq!(beard.sample([-8, 71, -25]), 0.);
        assert_eq!(beard.sample([8, 58, -25]), 0.);
        assert_eq!(beard.sample([i32::MAX, i32::MIN, i32::MIN]), 0.);
    }
}
