//! The End's island field. The same seeded simplex sampler drives the
//! terrain graph and the erosion channel used by TheEndBiomeSource.
use super::*;
use crate::random::LegacyRandomSource;

#[derive(Clone)]
pub struct EndIslands(SimplexNoise);

impl EndIslands {
    pub fn new(seed: i64) -> Self {
        let mut random = LegacyRandomSource::new(seed);
        random.consume_count(17292);
        Self(SimplexNoise::with_discarded_offset(&mut random, true))
    }

    pub fn outer(&self, x: i32, z: i32) -> f32 {
        // Java division truncates toward zero, including the remainder
        // offsets in negative chunks. Do not use a signed shift here.
        let (sx, sz) = (x / 8, z / 8);
        let mut height = -100.0_f32;
        for dx in -12..=12 {
            let cx = i64::from(sx / 2 + dx);
            for dz in -12..=12 {
                let cz = i64::from(sz / 2 + dz);
                if cx * cx + cz * cz <= 4096 || self.0.get_2d(cx as f64, cz as f64) >= -0.9 {
                    continue;
                }
                let size = ((cx as f32).abs() * 3439. + (cz as f32).abs() * 147.) % 13. + 9.;
                let rx = (sx % 2 - dx * 2) as f32;
                let rz = (sz % 2 - dz * 2) as f32;
                height = height.max(100. - (rx * rx + rz * rz).sqrt() * size);
            }
        }
        (height.min(80.) - 8.) / 128.
    }

    pub fn erosion(&self, x: i32, z: i32) -> f32 {
        let distance = ((x as f32) * (x as f32) + (z as f32) * (z as f32)).sqrt();
        let main = ((100. - distance).clamp(-100., 80.) - 8.) / 128.;
        main.max(self.outer(x, z))
    }
}
