/// BiomeManager's offset Voronoi sampling. The hashed seed can be shared
/// across dimensions and between worker-local biome resolvers.
#[derive(Clone, Copy, Debug)]
pub struct BiomeZoom(i64);

fn mix(value: i64, salt: i64) -> i64 {
    let factor = value
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    value.wrapping_mul(factor).wrapping_add(salt)
}

fn fiddle(value: i64) -> f64 {
    (((value >> 24) & 1023) - 512) as f64 * (0.9 / 1024.)
}

impl BiomeZoom {
    pub fn new(seed: i64) -> Self {
        let digest = crate::crypto::sha256(&seed.to_le_bytes());
        Self(i64::from_le_bytes(digest[..8].try_into().unwrap()))
    }

    pub fn obfuscated_seed(self) -> i64 {
        self.0
    }

    /// Return the source quart position. The containing chunk determines
    /// how to handle queries outside its vertical build range.
    pub fn quart(self, block: [i32; 3]) -> [i32; 3] {
        let offset = block.map(|n| n.wrapping_sub(2));
        let base = offset.map(|n| n >> 2);
        let fractions = offset.map(|n| f64::from(n & 3) * 0.25);
        let mut best = base;
        let mut distance = f64::INFINITY;
        for i in 0..8 {
            let bits = [i >> 2, (i >> 1) & 1, i & 1];
            let corner: [i32; 3] = std::array::from_fn(|k| base[k] + bits[k]);
            let [dx, dy, dz] = std::array::from_fn(|k| fractions[k] - f64::from(bits[k]));
            let mut value = self.0;
            for _ in 0..2 {
                for axis in corner {
                    value = mix(value, i64::from(axis));
                }
            }
            let x = dx + fiddle(value);
            value = mix(value, self.0);
            let y = dy + fiddle(value);
            value = mix(value, self.0);
            let z = dz + fiddle(value);
            let candidate = x * x + y * y + z * z;
            if candidate < distance {
                distance = candidate;
                best = corner;
            }
        }
        best
    }
}
