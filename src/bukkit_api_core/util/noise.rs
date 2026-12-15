//! Perlin and simplex noise with Bukkit's Java-compatible seed sequence.

#[derive(Clone, Debug)]
pub struct JavaRandom(u64);

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const MASK: u64 = (1 << 48) - 1;

    pub const fn new(seed: i64) -> Self {
        Self((seed as u64 ^ Self::MULTIPLIER) & Self::MASK)
    }

    fn bits(&mut self, count: u32) -> u32 {
        self.0 = self.0.wrapping_mul(Self::MULTIPLIER).wrapping_add(11) & Self::MASK;
        (self.0 >> (48 - count)) as u32
    }

    pub fn next_double(&mut self) -> f64 {
        let bits = (u64::from(self.bits(26)) << 27) | u64::from(self.bits(27));
        bits as f64 / (1_u64 << 53) as f64
    }

    pub fn next_long(&mut self) -> i64 {
        let high = i64::from(self.bits(32) as i32) << 32;
        high.wrapping_add(i64::from(self.bits(32) as i32))
    }

    pub fn next_int(&mut self, bound: i32) -> Option<i32> {
        if bound <= 0 {
            return None;
        }
        Some(self.bounded(bound))
    }

    fn bounded(&mut self, bound: i32) -> i32 {
        if bound.count_ones() == 1 {
            return ((i64::from(bound) * i64::from(self.bits(31))) >> 31) as i32;
        }
        loop {
            let bits = self.bits(31) as i32;
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
                return value;
            }
        }
    }
}

/// Bukkit's noise-specific floor used when selecting lattice cells.
pub fn floor(value: f64) -> i32 {
    if value >= 0.0 {
        value as i32
    } else {
        (value as i32).wrapping_sub(1)
    }
}

pub trait NoiseGenerator {
    fn noise(&self, x: f64, y: f64, z: f64) -> f64;

    fn noise_1d(&self, x: f64) -> f64 {
        self.noise(x, 0.0, 0.0)
    }
    fn noise_2d(&self, x: f64, y: f64) -> f64 {
        self.noise(x, y, 0.0)
    }

    fn fractal(
        &self,
        position: [f64; 3],
        octaves: usize,
        frequency: f64,
        amplitude: f64,
        normalized: bool,
    ) -> f64 {
        blend(
            std::iter::repeat_with(|| self).take(octaves),
            frequency,
            amplitude,
            normalized,
            |generator, scale| {
                let [x, y, z] = position.map(|value| value * scale);
                generator.noise(x, y, z)
            },
        )
    }
}

#[derive(Clone, Debug)]
pub struct PerlinNoiseGenerator {
    perm: [usize; 512],
    offset: [f64; 3],
}

impl Default for PerlinNoiseGenerator {
    fn default() -> Self {
        Self {
            perm: std::array::from_fn(|index| CLASSIC_PERMUTATION[index & 255]),
            offset: [0.0; 3],
        }
    }
}

impl PerlinNoiseGenerator {
    pub fn new(seed: i64) -> Self {
        Self::from_random(&mut JavaRandom::new(seed))
    }

    pub fn from_random(random: &mut JavaRandom) -> Self {
        let offset = std::array::from_fn(|_| random.next_double() * 256.0);
        let mut perm = [0; 512];
        for item in &mut perm[..256] {
            *item = random.bounded(256) as usize;
        }
        for index in 0..256 {
            let next = index + random.bounded(256 - index as i32) as usize;
            perm.swap(index, next);
            perm[index + 256] = perm[index];
        }
        Self { perm, offset }
    }

    pub fn instance() -> &'static Self {
        static INSTANCE: std::sync::LazyLock<PerlinNoiseGenerator> =
            std::sync::LazyLock::new(PerlinNoiseGenerator::default);
        &INSTANCE
    }

    fn hash(&self, cell: &[usize]) -> usize {
        cell.iter()
            .rev()
            .fold(0, |hash, &index| self.perm[index + hash])
    }
}

fn fade(value: f64) -> f64 {
    value * value * value * (value * (value * 6.0 - 15.0) + 10.0)
}

fn lerp(weight: f64, first: f64, second: f64) -> f64 {
    first + weight * (second - first)
}

fn gradient(hash: usize, x: f64, y: f64, z: f64) -> f64 {
    let hash = hash & 15;
    let u = if hash < 8 { x } else { y };
    let v = match hash {
        0..=3 => y,
        12 | 14 => x,
        _ => z,
    };
    let u = if hash & 1 == 0 { u } else { -u };
    let v = if hash & 2 == 0 { v } else { -v };
    u + v
}

impl NoiseGenerator for PerlinNoiseGenerator {
    fn noise(&self, x: f64, y: f64, z: f64) -> f64 {
        let point = [x + self.offset[0], y + self.offset[1], z + self.offset[2]];
        let origin = point.map(floor);
        let [ix, iy, iz] = origin.map(|cell| (cell & 255) as usize);
        let [x, y, z] = std::array::from_fn(|index| point[index] - f64::from(origin[index]));
        let [fx, fy, fz] = [x, y, z].map(fade);

        let corner = |dx: usize, dy: usize, dz: usize| {
            let hash = self.hash(&[iz + dz, iy + dy, ix + dx]);
            gradient(hash, x - dx as f64, y - dy as f64, z - dz as f64)
        };
        let row = |dy, dz| lerp(fx, corner(0, dy, dz), corner(1, dy, dz));
        let plane = |dz| lerp(fy, row(0, dz), row(1, dz));
        lerp(fz, plane(0), plane(1))
    }
}

#[derive(Clone, Debug, Default)]
pub struct SimplexNoiseGenerator {
    perlin: PerlinNoiseGenerator,
    offset_w: f64,
}

impl SimplexNoiseGenerator {
    pub fn new(seed: i64) -> Self {
        Self::from_random(&mut JavaRandom::new(seed))
    }

    pub fn from_random(random: &mut JavaRandom) -> Self {
        Self {
            perlin: PerlinNoiseGenerator::from_random(random),
            offset_w: random.next_double() * 256.0,
        }
    }

    pub fn instance() -> &'static Self {
        static INSTANCE: std::sync::LazyLock<SimplexNoiseGenerator> =
            std::sync::LazyLock::new(SimplexNoiseGenerator::default);
        &INSTANCE
    }

    pub fn noise_4d(&self, x: f64, y: f64, z: f64, w: f64) -> f64 {
        self.sample(
            [x, y, z, w],
            (5.0_f64.sqrt() - 1.0) / 4.0,
            (5.0 - 5.0_f64.sqrt()) / 20.0,
            0.6,
            27.0,
            &GRADIENT_4,
        )
    }

    fn sample<const N: usize, const D: usize>(
        &self,
        mut point: [f64; N],
        skew: f64,
        unskew: f64,
        radius: f64,
        scale: f64,
        gradients: &[[i8; D]],
    ) -> f64 {
        for (coordinate, offset) in point
            .iter_mut()
            .zip(self.perlin.offset.into_iter().chain([self.offset_w]))
        {
            *coordinate += offset;
        }
        let skewed = point
            .iter()
            .copied()
            .reduce(|a, b| a + b)
            .unwrap_or_default()
            * skew;
        let cell = point.map(|value| floor(value + skewed));
        let origin_offset = f64::from(cell.into_iter().fold(0_i32, i32::wrapping_add)) * unskew;
        let relative: [f64; N] =
            std::array::from_fn(|index| point[index] - (f64::from(cell[index]) - origin_offset));
        let hash_origin = cell.map(|value| (value & 255) as usize);

        // Paper resolves three-dimensional ties in x/y/z order. In two and four
        // dimensions its strict comparisons prefer the later coordinate.
        let mut ranks = [0; N];
        for first in 0..N {
            for second in first + 1..N {
                if relative[first] > relative[second]
                    || (N == 3 && relative[first] == relative[second])
                {
                    ranks[first] += 1;
                } else {
                    ranks[second] += 1;
                }
            }
        }

        let mut noise = 0.0;
        for corner in 0..=N {
            let step = ranks.map(|rank| usize::from(rank >= N - corner));
            let coordinate: [f64; N] = std::array::from_fn(|axis| {
                if corner == N && N != 3 {
                    relative[axis] + (N as f64 * unskew - 1.0)
                } else {
                    relative[axis] - step[axis] as f64 + corner as f64 * unskew
                }
            });
            let mut attenuation = radius;
            for value in coordinate {
                attenuation -= value * value;
            }
            if attenuation < 0.0 {
                continue;
            }
            let lattice: [usize; N] = std::array::from_fn(|axis| hash_origin[axis] + step[axis]);
            let gradient = gradients[self.perlin.hash(&lattice) % gradients.len()];
            let dot = coordinate
                .into_iter()
                .zip(gradient)
                .map(|(value, component)| f64::from(component) * value)
                .reduce(|a, b| a + b)
                .unwrap_or_default();
            attenuation *= attenuation;
            noise += attenuation * attenuation * dot;
        }
        scale * noise
    }
}

impl NoiseGenerator for SimplexNoiseGenerator {
    fn noise(&self, x: f64, y: f64, z: f64) -> f64 {
        self.sample([x, y, z], 1.0 / 3.0, 1.0 / 6.0, 0.6, 32.0, &GRADIENT_3)
    }

    fn noise_2d(&self, x: f64, y: f64) -> f64 {
        self.sample(
            [x, y],
            0.5 * (3.0_f64.sqrt() - 1.0),
            (3.0 - 3.0_f64.sqrt()) / 6.0,
            0.5,
            70.0,
            &GRADIENT_3,
        )
    }
}

#[derive(Clone, Debug)]
pub struct OctaveGenerator<G> {
    octaves: Vec<G>,
    pub scales: [f64; 4],
}

impl<G> OctaveGenerator<G> {
    pub fn new(octaves: Vec<G>) -> Self {
        Self {
            octaves,
            scales: [1.0; 4],
        }
    }
    pub fn octaves(&self) -> &[G] {
        &self.octaves
    }
    pub fn set_scale(&mut self, scale: f64) {
        self.scales = [scale; 4];
    }
}

impl<G: NoiseGenerator> OctaveGenerator<G> {
    pub fn noise(
        &self,
        position: [f64; 3],
        frequency: f64,
        amplitude: f64,
        normalized: bool,
    ) -> f64 {
        let [x, y, z] = std::array::from_fn(|axis| position[axis] * self.scales[axis]);
        blend(
            &self.octaves,
            frequency,
            amplitude,
            normalized,
            |generator, factor| generator.noise(x * factor, y * factor, z * factor),
        )
    }
}

pub type PerlinOctaveGenerator = OctaveGenerator<PerlinNoiseGenerator>;
pub type SimplexOctaveGenerator = OctaveGenerator<SimplexNoiseGenerator>;

impl PerlinOctaveGenerator {
    pub fn seeded(seed: i64, octaves: usize) -> Self {
        Self::from_random(&mut JavaRandom::new(seed), octaves)
    }

    pub fn from_random(random: &mut JavaRandom, octaves: usize) -> Self {
        Self::new(
            (0..octaves)
                .map(|_| PerlinNoiseGenerator::from_random(random))
                .collect(),
        )
    }
}

impl SimplexOctaveGenerator {
    pub fn seeded(seed: i64, octaves: usize) -> Self {
        Self::from_random(&mut JavaRandom::new(seed), octaves)
    }

    pub fn from_random(random: &mut JavaRandom, octaves: usize) -> Self {
        Self::new(
            (0..octaves)
                .map(|_| SimplexNoiseGenerator::from_random(random))
                .collect(),
        )
    }

    pub fn noise_4d(
        &self,
        position: [f64; 4],
        frequency: f64,
        amplitude: f64,
        normalized: bool,
    ) -> f64 {
        let [x, y, z, w] = std::array::from_fn(|axis| position[axis] * self.scales[axis]);
        blend(
            &self.octaves,
            frequency,
            amplitude,
            normalized,
            |generator, factor| generator.noise_4d(x * factor, y * factor, z * factor, w * factor),
        )
    }
}

fn blend<T>(
    octaves: impl IntoIterator<Item = T>,
    frequency: f64,
    amplitude: f64,
    normalized: bool,
    mut sample: impl FnMut(T, f64) -> f64,
) -> f64 {
    let (mut result, mut total, mut current_frequency, mut current_amplitude) =
        (0.0, 0.0, 1.0, 1.0);
    for octave in octaves {
        result += sample(octave, current_frequency) * current_amplitude;
        total += current_amplitude;
        current_frequency *= frequency;
        current_amplitude *= amplitude;
    }
    if normalized { result / total } else { result }
}

const CLASSIC_PERMUTATION: [usize; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225, 140, 36, 103, 30, 69,
    142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148, 247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219,
    203, 117, 35, 11, 32, 57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
    74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122, 60, 211, 133, 230,
    220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54, 65, 25, 63, 161, 1, 216, 80, 73, 209, 76,
    132, 187, 208, 89, 18, 169, 200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173,
    186, 3, 64, 52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212, 207, 206,
    59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213, 119, 248, 152, 2, 44, 154, 163,
    70, 221, 153, 101, 155, 167, 43, 172, 9, 129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232,
    178, 185, 112, 104, 218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162,
    241, 81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157, 184, 84, 204,
    176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93, 222, 114, 67, 29, 24, 72, 243, 141,
    128, 195, 78, 66, 215, 61, 156, 180,
];

const GRADIENT_3: [[i8; 3]; 12] = [
    [1, 1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [-1, -1, 0],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
];

const GRADIENT_4: [[i8; 4]; 32] = [
    [0, 1, 1, 1],
    [0, 1, 1, -1],
    [0, 1, -1, 1],
    [0, 1, -1, -1],
    [0, -1, 1, 1],
    [0, -1, 1, -1],
    [0, -1, -1, 1],
    [0, -1, -1, -1],
    [1, 0, 1, 1],
    [1, 0, 1, -1],
    [1, 0, -1, 1],
    [1, 0, -1, -1],
    [-1, 0, 1, 1],
    [-1, 0, 1, -1],
    [-1, 0, -1, 1],
    [-1, 0, -1, -1],
    [1, 1, 0, 1],
    [1, 1, 0, -1],
    [1, -1, 0, 1],
    [1, -1, 0, -1],
    [-1, 1, 0, 1],
    [-1, 1, 0, -1],
    [-1, -1, 0, 1],
    [-1, -1, 0, -1],
    [1, 1, 1, 0],
    [1, 1, -1, 0],
    [1, -1, 1, 0],
    [1, -1, -1, 0],
    [-1, 1, 1, 0],
    [-1, 1, -1, 0],
    [-1, -1, 1, 0],
    [-1, -1, -1, 0],
];
