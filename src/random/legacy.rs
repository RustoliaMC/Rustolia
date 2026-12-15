use super::*;

const MASK: u64 = (1 << 48) - 1;
const MULTIPLIER: u64 = 25_214_903_917;

#[derive(Clone, Debug)]
pub struct LegacyRandomSource {
    seed: u64,
    gaussian: Option<f64>,
}

impl LegacyRandomSource {
    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed as u64 ^ MULTIPLIER) & MASK,
            gaussian: None,
        }
    }
}

impl RandomSource for LegacyRandomSource {
    type Fork = Self;
    type Factory = LegacyPositionalRandomFactory;
    type State = RandomState<u64>;

    fn state(&self) -> Self::State {
        RandomState {
            seed: self.seed,
            gaussian: self.gaussian,
        }
    }

    fn from_state(state: Self::State) -> Option<Self> {
        if state.seed > MASK || state.gaussian.is_some_and(|x| !x.is_finite()) {
            return None;
        }
        Some(Self {
            seed: state.seed,
            gaussian: state.gaussian,
        })
    }

    fn fork(&mut self) -> Self {
        Self::new(self.next_long())
    }

    fn fork_positional(&mut self) -> Self::Factory {
        LegacyPositionalRandomFactory {
            seed: self.next_long(),
        }
    }

    fn set_seed(&mut self, seed: i64) {
        *self = Self::new(seed);
    }

    fn next_bits(&mut self, bits: u32) -> u32 {
        assert!((1..=32).contains(&bits));
        self.seed = self.seed.wrapping_mul(MULTIPLIER).wrapping_add(11) & MASK;
        (self.seed >> (48 - bits)) as u32
    }

    fn gaussian_cache(&mut self) -> &mut Option<f64> {
        &mut self.gaussian
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegacyPositionalRandomFactory {
    pub seed: i64,
}

impl PositionalRandomFactory for LegacyPositionalRandomFactory {
    type Source = LegacyRandomSource;

    fn at(&self, x: i32, y: i32, z: i32) -> Self::Source {
        Self::Source::new(self.seed ^ position_seed(x, y, z))
    }

    fn from_hash_of(&self, name: &str) -> Self::Source {
        // String.hashCode uses UTF-16 units and sign-extends its int result.
        let hash = name
            .encode_utf16()
            .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
        Self::Source::new(self.seed ^ i64::from(hash))
    }

    fn from_seed(&self, seed: i64) -> Self::Source {
        Self::Source::new(seed)
    }
}
