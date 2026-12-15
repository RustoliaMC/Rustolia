use super::*;

const GOLDEN_RATIO: u64 = 0x9e37_79b9_7f4a_7c15;
const SILVER_RATIO: u64 = 0x6a09_e667_f3bc_c909;

fn mix_stafford13(mut n: u64) -> u64 {
    n = (n ^ n >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    n = (n ^ n >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    n ^ (n >> 31)
}

fn unmixed(seed: i64) -> [u64; 2] {
    let lo = seed as u64 ^ SILVER_RATIO;
    [lo, lo.wrapping_add(GOLDEN_RATIO)]
}

pub fn upgrade_seed(seed: i64) -> [u64; 2] {
    unmixed(seed).map(mix_stafford13)
}

/// Guava hashes UTF-8 bytes and reads each half of the MD5 digest big-endian.
pub fn seed_from_hash(name: &str) -> [u64; 2] {
    let digest = md5::compute(name.as_bytes()).0;
    [
        u64::from_be_bytes(digest[..8].try_into().unwrap()),
        u64::from_be_bytes(digest[8..].try_into().unwrap()),
    ]
}

#[derive(Clone, Debug)]
pub struct XoroshiroRandomSource {
    seed: [u64; 2],
    gaussian: Option<f64>,
}

impl XoroshiroRandomSource {
    pub fn new(seed: i64) -> Self {
        Self::from_pair(upgrade_seed(seed))
    }

    /// RandomSequence.createSequence folds in the key before mixing either word.
    pub(crate) fn for_sequence(seed: i64, key: Option<&str>) -> Self {
        let [lo, hi] = unmixed(seed);
        let [a, b] = key.map(seed_from_hash).unwrap_or_default();
        Self::from_pair([lo ^ a, hi ^ b].map(mix_stafford13))
    }

    /// Xoroshiro128PlusPlus.CODEC order. The constructor replaces the
    /// forbidden all-zero pair with the two Java constants.
    pub fn from_pair(seed: [u64; 2]) -> Self {
        Self {
            seed: if seed == [0; 2] {
                [GOLDEN_RATIO, SILVER_RATIO]
            } else {
                seed
            },
            gaussian: None,
        }
    }
}

impl RandomSource for XoroshiroRandomSource {
    type Fork = Self;
    type Factory = XoroshiroPositionalRandomFactory;
    type State = RandomState<[u64; 2]>;

    fn state(&self) -> Self::State {
        RandomState {
            seed: self.seed,
            gaussian: self.gaussian,
        }
    }

    fn from_state(state: Self::State) -> Option<Self> {
        if state.seed == [0; 2] || state.gaussian.is_some_and(|v| !v.is_finite()) {
            return None;
        }
        Some(Self {
            seed: state.seed,
            gaussian: state.gaussian,
        })
    }

    fn fork(&mut self) -> Self {
        Self::from_pair([self.next_long() as u64, self.next_long() as u64])
    }

    fn fork_positional(&mut self) -> Self::Factory {
        XoroshiroPositionalRandomFactory {
            seed: [self.next_long() as u64, self.next_long() as u64],
        }
    }

    fn set_seed(&mut self, seed: i64) {
        *self = Self::new(seed);
    }

    fn next_bits(&mut self, bits: u32) -> u32 {
        assert!((1..=32).contains(&bits));
        (self.next_long() as u64 >> (64 - bits)) as u32
    }

    fn next_int(&mut self) -> i32 {
        self.next_long() as i32
    }

    fn next_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let bound = bound as u32;
        loop {
            let product = u64::from(self.next_int() as u32) * u64::from(bound);
            let part = product as u32;
            if part >= bound || part >= bound.wrapping_neg() % bound {
                return (product >> 32) as i32;
            }
        }
    }

    fn next_long(&mut self) -> i64 {
        let [lo, hi] = self.seed;
        let result = lo.wrapping_add(hi).rotate_left(17).wrapping_add(lo);
        let hi = hi ^ lo;
        self.seed = [lo.rotate_left(49) ^ hi ^ (hi << 21), hi.rotate_left(28)];
        result as i64
    }

    fn next_boolean(&mut self) -> bool {
        self.next_long() & 1 != 0
    }

    fn next_double(&mut self) -> f64 {
        f64::from((self.next_long() as u64 >> 11) as f32 * DOUBLE_UNIT)
    }

    fn gaussian_cache(&mut self) -> &mut Option<f64> {
        &mut self.gaussian
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XoroshiroPositionalRandomFactory {
    pub seed: [u64; 2],
}

impl PositionalRandomFactory for XoroshiroPositionalRandomFactory {
    type Source = XoroshiroRandomSource;

    fn at(&self, x: i32, y: i32, z: i32) -> Self::Source {
        let [lo, hi] = self.seed;
        Self::Source::from_pair([lo ^ position_seed(x, y, z) as u64, hi])
    }

    fn from_hash_of(&self, name: &str) -> Self::Source {
        let [lo, hi] = seed_from_hash(name);
        Self::Source::from_pair([self.seed[0] ^ lo, self.seed[1] ^ hi])
    }

    fn from_seed(&self, seed: i64) -> Self::Source {
        Self::Source::from_pair(self.seed.map(|v| v ^ seed as u64))
    }
}
