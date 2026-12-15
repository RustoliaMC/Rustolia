//! Deterministic Canvas random streams for generation. All mutable state
//! belongs to the calling worker, including cached Gaussian samples.
//! Arithmetic wraps at the same widths as Java int and long.

mod legacy;
mod worldgen;
mod xoroshiro;

pub use legacy::{LegacyPositionalRandomFactory, LegacyRandomSource};
pub use worldgen::{WorldgenRandom, WorldgenState, seed_slime_chunk};
pub use xoroshiro::{
    XoroshiroPositionalRandomFactory, XoroshiroRandomSource, seed_from_hash, upgrade_seed,
};

const FLOAT_UNIT: f32 = 1. / (1 << 24) as f32;
// The pinned bytecode uses l2f, fmul, f2d even for nextDouble.
const DOUBLE_UNIT: f32 = 1. / (1u64 << 53) as f32;

/// A checkpoint includes the spare Gaussian sample. The raw generator alone
/// (as in the Xoroshiro long pair codec) does not preserve that sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RandomState<S> {
    pub seed: S,
    pub gaussian: Option<f64>,
}

/// Implementations derive independent streams without advancing the factory.
pub trait PositionalRandomFactory {
    type Source: RandomSource;
    fn at(&self, x: i32, y: i32, z: i32) -> Self::Source;
    #[allow(clippy::wrong_self_convention)] // Java names
    fn from_hash_of(&self, name: &str) -> Self::Source;
    #[allow(clippy::wrong_self_convention)]
    fn from_seed(&self, seed: i64) -> Self::Source;
}

/// The 32-bit multiply on x precedes widening. The final shift is signed.
pub fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let n = i64::from(x.wrapping_mul(3_129_871)) ^ (i64::from(z) * 116_129_781) ^ i64::from(y);
    n.wrapping_mul(n)
        .wrapping_mul(42_317_861)
        .wrapping_add(n.wrapping_mul(11))
        >> 16
}

/// Java's BitRandomSource defaults. Xoroshiro overrides the operations that
/// sample its low bits or consume a single 64-bit word.
pub trait RandomSource: Clone {
    type Fork: RandomSource;
    type Factory: PositionalRandomFactory<Source = Self::Fork>;
    type State: Clone;
    fn state(&self) -> Self::State;
    fn from_state(state: Self::State) -> Option<Self>;
    fn fork(&mut self) -> Self::Fork;
    fn fork_positional(&mut self) -> Self::Factory;
    fn set_seed(&mut self, seed: i64);
    /// Return the high bits of the next generator step. Requires 1..=32.
    fn next_bits(&mut self, bits: u32) -> u32;

    fn next_int(&mut self) -> i32 {
        self.next_bits(32) as i32
    }

    /// Draw in [0, bound). Panics for nonpositive bounds like Java nextInt.
    fn next_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next_bits(31))) >> 31) as i32;
        }
        loop {
            let sample = self.next_bits(31) as i32;
            let result = sample % bound;
            if (sample - result).wrapping_add(bound - 1) >= 0 {
                return result;
            }
        }
    }

    fn next_int_between(&mut self, origin: i32, bound: i32) -> i32 {
        assert!(origin < bound);
        origin.wrapping_add(self.next_bounded(bound.wrapping_sub(origin)))
    }

    fn next_int_inclusive(&mut self, min: i32, max: i32) -> i32 {
        min.wrapping_add(self.next_bounded(max.wrapping_sub(min).wrapping_add(1)))
    }

    fn next_long(&mut self) -> i64 {
        // The lower int is sign-extended before addition.
        (i64::from(self.next_int()) << 32).wrapping_add(i64::from(self.next_int()))
    }

    fn next_boolean(&mut self) -> bool {
        self.next_bits(1) != 0
    }

    fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * FLOAT_UNIT
    }

    fn next_double(&mut self) -> f64 {
        let n = (u64::from(self.next_bits(26)) << 27) | u64::from(self.next_bits(27));
        f64::from(n as f32 * DOUBLE_UNIT)
    }

    fn triangle(&mut self, mean: f64, spread: f64) -> f64 {
        mean + spread * (self.next_double() - self.next_double())
    }

    fn triangle_float(&mut self, mean: f32, spread: f32) -> f32 {
        mean + spread * (self.next_float() - self.next_float())
    }

    fn consume_count(&mut self, rounds: i32) {
        for _ in 0..rounds {
            self.next_int();
        }
    }

    #[doc(hidden)]
    fn gaussian_cache(&mut self) -> &mut Option<f64>;

    fn next_gaussian(&mut self) -> f64 {
        if let Some(value) = self.gaussian_cache().take() {
            return value;
        }
        loop {
            let x = 2.0 * self.next_double() - 1.0;
            let y = 2.0 * self.next_double() - 1.0;
            let radius_squared = x * x + y * y;
            if radius_squared < 1.0 && radius_squared != 0.0 {
                let multiplier = (-2.0 * radius_squared.ln() / radius_squared).sqrt();
                *self.gaussian_cache() = Some(y * multiplier);
                return x * multiplier;
            }
        }
    }
}
