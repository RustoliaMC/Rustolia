//! Legacy atomic random source and the Marsaglia polar transform.

use crate::random::LegacyPositionalRandomFactory;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering::SeqCst},
};

#[derive(Clone, Debug, Default)]
pub struct MarsagliaPolarGaussian {
    spare: Option<f64>,
}

impl MarsagliaPolarGaussian {
    pub fn reset(&mut self) {
        self.spare = None;
    }

    pub fn sample(&mut self, mut next_double: impl FnMut() -> f64) -> f64 {
        if let Some(spare) = self.spare.take() {
            return spare;
        }
        loop {
            let x = 2.0 * next_double() - 1.0;
            let y = 2.0 * next_double() - 1.0;
            let radius_squared = x * x + y * y;
            if radius_squared >= 1.0 || radius_squared == 0.0 {
                continue;
            }
            let multiplier = (-2.0 * radius_squared.ln() / radius_squared).sqrt();
            self.spare = Some(y * multiplier);
            return x * multiplier;
        }
    }
}

pub struct ThreadSafeLegacyRandomSource {
    seed: AtomicU64,
    gaussian: Mutex<MarsagliaPolarGaussian>,
}

impl ThreadSafeLegacyRandomSource {
    const MULTIPLIER: u64 = 25_214_903_917;
    const MASK: u64 = (1 << 48) - 1;

    pub fn new(seed: i64) -> Self {
        let source = Self {
            seed: AtomicU64::new(0),
            gaussian: Mutex::default(),
        };
        source.set_seed(seed);
        source
    }

    pub fn set_seed(&self, seed: i64) {
        self.seed
            .store((seed as u64 ^ Self::MULTIPLIER) & Self::MASK, SeqCst);
    }

    pub fn next_bits(&self, bits: u32) -> u32 {
        assert!((1..=32).contains(&bits));
        let advance = |seed: u64| seed.wrapping_mul(Self::MULTIPLIER).wrapping_add(11) & Self::MASK;
        let previous = self
            .seed
            .try_update(SeqCst, SeqCst, |seed| Some(advance(seed)))
            .unwrap();
        (advance(previous) >> (48 - bits)) as u32
    }

    pub fn next_int(&self) -> i32 {
        self.next_bits(32) as i32
    }

    pub fn next_bounded(&self, bound: i32) -> i32 {
        assert!(bound > 0);
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next_bits(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next_bits(31) as i32;
            let value = bits % bound;
            if (bits - value).wrapping_add(bound - 1) >= 0 {
                return value;
            }
        }
    }

    pub fn next_long(&self) -> i64 {
        (i64::from(self.next_int()) << 32).wrapping_add(i64::from(self.next_int()))
    }

    pub fn next_float(&self) -> f32 {
        self.next_bits(24) as f32 * (1.0 / (1 << 24) as f32)
    }

    pub fn next_bool(&self) -> bool {
        self.next_bits(1) != 0
    }

    pub fn next_double(&self) -> f64 {
        let bits = (u64::from(self.next_bits(26)) << 27) | u64::from(self.next_bits(27));
        f64::from(bits as f32 * (1.0 / (1u64 << 53) as f32))
    }

    pub fn fork(&self) -> Self {
        Self::new(self.next_long())
    }

    pub fn fork_positional(&self) -> LegacyPositionalRandomFactory {
        LegacyPositionalRandomFactory {
            seed: self.next_long(),
        }
    }

    pub fn next_gaussian(&self) -> f64 {
        self.gaussian
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sample(|| self.next_double())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomAlgorithm {
    Legacy,
    Xoroshiro,
}
