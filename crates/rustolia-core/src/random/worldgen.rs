use super::*;

/// A counted bit stream. With Xoroshiro each draw uses the high bits of a
/// fresh word, unlike the unwrapped source's next_int and next_long.
#[derive(Clone, Debug)]
pub struct WorldgenRandom<R> {
    source: R,
    count: i32,
    gaussian: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldgenState<S> {
    pub source: S,
    pub count: i32,
    pub gaussian: Option<f64>,
}

impl<R: RandomSource> WorldgenRandom<R> {
    pub fn new(source: R) -> Self {
        Self {
            source,
            count: 0,
            gaussian: None,
        }
    }

    pub fn count(&self) -> i32 {
        self.count
    }

    pub fn into_inner(self) -> R {
        self.source
    }

    pub fn set_decoration_seed(&mut self, seed: i64, x: i32, z: i32) -> i64 {
        self.set_seed(seed);
        let ax = self.next_long() | 1;
        let az = self.next_long() | 1;
        let result = ax
            .wrapping_mul(i64::from(x))
            .wrapping_add(az.wrapping_mul(i64::from(z)))
            ^ seed;
        self.set_seed(result);
        result
    }

    pub fn set_feature_seed(&mut self, seed: i64, index: i32, step: i32) {
        let n = seed
            .wrapping_add(i64::from(index))
            .wrapping_add(i64::from(step.wrapping_mul(10000)));
        self.set_seed(n);
    }

    pub fn set_large_feature_seed(&mut self, seed: i64, x: i32, z: i32) {
        self.set_seed(seed);
        let ax = self.next_long().wrapping_mul(i64::from(x));
        let az = self.next_long().wrapping_mul(i64::from(z));
        self.set_seed(ax ^ az ^ seed);
    }

    pub fn set_large_feature_with_salt(&mut self, seed: i64, x: i32, z: i32, salt: i32) {
        let n = i64::from(x)
            .wrapping_mul(341_873_128_712)
            .wrapping_add(i64::from(z).wrapping_mul(132_897_987_541))
            .wrapping_add(seed)
            .wrapping_add(i64::from(salt));
        self.set_seed(n);
    }
}

impl<R: RandomSource> RandomSource for WorldgenRandom<R> {
    type Fork = R::Fork;
    type Factory = R::Factory;
    type State = WorldgenState<R::State>;

    fn state(&self) -> Self::State {
        WorldgenState {
            source: self.source.state(),
            count: self.count,
            gaussian: self.gaussian,
        }
    }

    fn from_state(state: Self::State) -> Option<Self> {
        if state.gaussian.is_some_and(|v| !v.is_finite()) {
            return None;
        }
        Some(Self {
            source: R::from_state(state.source)?,
            count: state.count,
            gaussian: state.gaussian,
        })
    }

    fn fork(&mut self) -> Self::Fork {
        self.source.fork()
    }

    fn fork_positional(&mut self) -> Self::Factory {
        self.source.fork_positional()
    }

    fn set_seed(&mut self, seed: i64) {
        // Java delegates only to the source, preserving this wrapper's
        // count and any cached Gaussian from a previous pair.
        self.source.set_seed(seed);
    }

    fn next_bits(&mut self, bits: u32) -> u32 {
        self.count = self.count.wrapping_add(1);
        self.source.next_bits(bits)
    }

    fn gaussian_cache(&mut self) -> &mut Option<f64> {
        &mut self.gaussian
    }
}

/// SingleThreadedRandomSource has the same bit sequence as the legacy LCG.
pub fn seed_slime_chunk(x: i32, z: i32, seed: i64, salt: i64) -> LegacyRandomSource {
    let n = seed
        .wrapping_add(i64::from(x.wrapping_mul(x).wrapping_mul(4_987_142)))
        .wrapping_add(i64::from(x.wrapping_mul(5_947_611)))
        .wrapping_add(i64::from(z.wrapping_mul(z)) * 4_392_871)
        .wrapping_add(i64::from(z.wrapping_mul(389_711)));
    LegacyRandomSource::new(n ^ salt)
}
