use std::{cmp::Ordering, io, path::Path, sync::OnceLock};

/// Word-oriented Leafpile FlatBitsetUtil operations. Ranges are half-open.
pub struct FlatBitsetUtil;

impl FlatBitsetUtil {
    pub const fn word_count(bits: usize) -> usize {
        bits.div_ceil(64)
    }

    pub fn indices(words: &[u64]) -> impl Iterator<Item = usize> + '_ {
        words
            .iter()
            .copied()
            .enumerate()
            .flat_map(|(index, mut word)| {
                std::iter::from_fn(move || {
                    if word == 0 {
                        return None;
                    }
                    let bit = word.trailing_zeros() as usize;
                    word &= word - 1;
                    Some(index * 64 + bit)
                })
            })
    }

    pub fn from_indices(indices: &[usize]) -> Result<Vec<u64>, std::collections::TryReserveError> {
        let count = indices.iter().max().map_or(0, |index| index / 64 + 1);
        let mut words = Vec::new();
        words.try_reserve_exact(count)?;
        words.resize(count, 0);
        for &index in indices {
            Self::set(&mut words, index, true);
        }
        Ok(words)
    }

    pub fn get(words: &[u64], index: usize) -> bool {
        words
            .get(index / 64)
            .is_some_and(|word| word & (1 << (index % 64)) != 0)
    }

    pub fn set(words: &mut [u64], index: usize, value: bool) -> bool {
        let Some(word) = words.get_mut(index / 64) else {
            return false;
        };
        let mask = 1 << (index % 64);
        *word = (*word & !mask) | (u64::from(value) << (index % 64));
        true
    }

    pub fn or(words: &mut [u64], index: usize, value: bool) -> Option<()> {
        *words.get_mut(index / 64)? |= u64::from(value) << (index % 64);
        Some(())
    }

    pub fn xor(words: &mut [u64], index: usize, value: bool) -> Option<()> {
        *words.get_mut(index / 64)? ^= u64::from(value) << (index % 64);
        Some(())
    }

    /// Matches Leafpile's word mask, including clearing the other bits of the word.
    pub fn and(words: &mut [u64], index: usize, value: bool) -> Option<()> {
        *words.get_mut(index / 64)? &= u64::from(value) << (index % 64);
        Some(())
    }

    pub fn first_set(words: &[u64], from: usize, to: usize) -> Option<usize> {
        Self::scan(words, from, to, 0)
    }

    pub fn first_clear(words: &[u64], from: usize, to: usize) -> Option<usize> {
        Self::scan(words, from, to, u64::MAX)
    }

    fn scan(words: &[u64], from: usize, to: usize, invert: u64) -> Option<usize> {
        if from >= to {
            return None;
        }
        let first = from / 64;
        let last = (to - 1) / 64;
        let slice = words.get(first..=last)?;
        for (offset, &word) in slice.iter().enumerate() {
            let mut word = word ^ invert;
            if offset == 0 {
                word &= u64::MAX << (from % 64);
            }
            if word != 0 {
                let index = (first + offset) * 64 + word.trailing_zeros() as usize;
                return (index < to).then_some(index);
            }
        }
        None
    }

    pub fn is_range_set(words: &[u64], from: usize, to: usize) -> bool {
        from <= to && to.div_ceil(64) <= words.len() && Self::first_clear(words, from, to).is_none()
    }

    pub fn clear_range(words: &mut [u64], from: usize, to: usize) -> bool {
        if from > to || to.div_ceil(64) > words.len() {
            return false;
        }
        if from == to {
            return true;
        }
        let first = from / 64;
        let last = (to - 1) / 64;
        let keep_first = !(u64::MAX << (from % 64));
        let keep_last = !(u64::MAX >> (63 - (to - 1) % 64));
        if first == last {
            words[first] &= keep_first | keep_last;
        } else {
            words[first] &= keep_first;
            words[first + 1..last].fill(0);
            words[last] &= keep_last;
        }
        true
    }
}

pub const fn mix_i32(value: i32) -> i32 {
    let mixed = (value as u32).wrapping_mul(0x9e37_79b9);
    (mixed ^ (mixed >> 16)) as i32
}

pub const fn mix_i64(value: i64) -> i64 {
    let mixed = (value as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mixed = mixed ^ (mixed >> 32);
    (mixed ^ (mixed >> 16)) as i64
}

pub const fn trailing_bit(value: u64) -> u64 {
    value.isolate_lowest_one()
}

pub const fn low_bits(count: u32) -> Option<u64> {
    match count {
        0 => Some(0),
        1..=64 => Some(u64::MAX >> (64 - count)),
        _ => None,
    }
}

pub const fn floor_log2(value: u64) -> Option<u32> {
    63u32.checked_sub(value.leading_zeros())
}

pub const fn ceil_log2(value: u64) -> Option<u32> {
    if value == 0 {
        None
    } else {
        Some(64 - (value - 1).leading_zeros())
    }
}

pub const DEADLINE_NOT_SET: i64 = i64::MIN;

pub fn compare_times(first: i64, second: i64) -> Ordering {
    first.wrapping_sub(second).cmp(&0)
}

pub fn clamp_time(time: i64, min: i64, max: i64) -> i64 {
    if compare_times(time, min).is_lt() {
        min
    } else if compare_times(time, max).is_gt() {
        max
    } else {
        time
    }
}

#[derive(Clone, Debug)]
pub struct AllocatingRateLimiter {
    rate: f64,
    interval_ns: i64,
    max_allocation: f64,
    allocation: f64,
    carry: f64,
    last_update: i64,
}

impl AllocatingRateLimiter {
    pub fn new(rate: f64, interval_ns: i64, allocation: f64, time: i64) -> Self {
        let max_allocation = Self::get_max_allocation(rate, interval_ns);
        Self {
            rate,
            interval_ns,
            max_allocation,
            allocation: java_min(allocation, max_allocation),
            carry: 0.0,
            last_update: time,
        }
    }

    pub fn reset(&mut self, rate: f64, interval_ns: i64, allocation: f64, time: i64) {
        *self = Self::new(rate, interval_ns, allocation, time);
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }
    pub fn interval_ns(&self) -> i64 {
        self.interval_ns
    }
    pub fn allocation(&self) -> f64 {
        self.allocation
    }
    pub fn get_allocation(&self) -> f64 {
        self.allocation()
    }
    pub fn last_update(&self) -> i64 {
        self.last_update
    }

    pub fn get_max_allocation(rate: f64, interval_ns: i64) -> f64 {
        rate * (interval_ns as f64 / 1.0e9)
    }

    pub fn tick(&mut self, time: i64) {
        self.tick_allocation(time);
    }

    pub fn tick_allocation(&mut self, time: i64) {
        let elapsed = time.wrapping_sub(self.last_update).max(0);
        self.last_update = time;
        self.allocation = java_min(
            self.max_allocation,
            self.allocation + self.rate * (elapsed as f64 / 1.0e9),
        );
    }

    pub fn preview(&self, max_take: i64) -> i64 {
        self.preview_allocation(max_take)
    }

    pub fn preview_allocation(&self, max_take: i64) -> i64 {
        if max_take < 0 {
            0
        } else {
            java_min(max_take as f64, self.allocation + self.carry).floor() as i64
        }
    }

    pub fn take(&mut self, max_take: i64) -> i64 {
        self.take_allocation(max_take)
    }

    pub fn take_allocation(&mut self, max_take: i64) -> i64 {
        if max_take < 0 {
            return 0;
        }
        let take = java_min(max_take as f64 - self.carry, self.allocation);
        self.allocation -= take;
        let total = self.carry + take;
        let integer = total.floor() as i64;
        self.carry = total - integer as f64;
        integer
    }

    pub fn return_unused(&mut self, unused: i64) {
        if unused > 0 {
            let total = java_min(
                self.max_allocation + 1.0,
                (self.allocation + self.carry) + unused as f64,
            );
            self.allocation = java_min(total - 1.0, self.max_allocation);
            self.carry = 0.9999999999999;
        }
    }
}

fn java_min(first: f64, second: f64) -> f64 {
    if first == 0.0 && second == 0.0 {
        // Java Math.min selects negative zero if either operand is negative zero.
        f64::from_bits(first.to_bits() | second.to_bits())
    } else if first.is_nan() || first <= second {
        first
    } else {
        second
    }
}

#[derive(Default)]
pub struct LazyRunnable<F>(OnceLock<F>);

impl<F: Fn()> LazyRunnable<F> {
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }
    pub fn set(&self, runnable: F) -> Result<(), F> {
        self.0.set(runnable)
    }

    pub fn set_runnable(&self, runnable: F) {
        assert!(self.set(runnable).is_ok(), "Runnable already set");
    }

    pub fn run(&self) -> bool {
        let runnable = self.0.get().expect("Runnable is not set");
        runnable();
        true
    }
}

/// Java's 48-bit random source. The simple flavor uses multiply-high for bounds.
#[derive(Clone, Debug)]
pub struct MoonriseRandom<const SIMPLE: bool> {
    seed: u64,
    gaussian: Option<f64>,
}

pub type ThreadUnsafeRandom = MoonriseRandom<false>;
pub type SimpleThreadUnsafeRandom = MoonriseRandom<true>;

impl<const SIMPLE: bool> MoonriseRandom<SIMPLE> {
    const MULTIPLIER: u64 = 25_214_903_917;
    const MASK: u64 = (1 << 48) - 1;

    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed as u64 ^ Self::MULTIPLIER) & Self::MASK,
            gaussian: None,
        }
    }

    pub fn reseed(&mut self, seed: i64) {
        *self = Self::new(seed);
    }

    pub fn next_bits(&mut self, bits: u32) -> Option<u32> {
        if !(1..=32).contains(&bits) {
            return None;
        }
        Some(self.draw(bits))
    }

    fn draw(&mut self, bits: u32) -> u32 {
        self.seed = (self.seed.wrapping_mul(Self::MULTIPLIER) + 11) & Self::MASK;
        (self.seed >> (48 - bits)) as u32
    }

    pub fn next_int(&mut self) -> i32 {
        self.draw(32) as i32
    }

    pub fn next_bound(&mut self, bound: i32) -> Option<i32> {
        if bound <= 0 {
            return None;
        }
        if SIMPLE {
            return Some(((u64::from(self.draw(32)) * bound as u64) >> 32) as i32);
        }
        if (bound as u32).is_power_of_two() {
            return Some(((u64::from(self.draw(31)) * bound as u64) >> 31) as i32);
        }
        loop {
            let bits = self.draw(31) as i32;
            let value = bits % bound;
            if (bits - value).wrapping_add(bound - 1) >= 0 {
                return Some(value);
            }
        }
    }

    pub fn next_long(&mut self) -> i64 {
        (i64::from(self.next_int()) << 32).wrapping_add(i64::from(self.next_int()))
    }

    pub fn next_double(&mut self) -> f64 {
        let bits = (u64::from(self.draw(26)) << 27) | u64::from(self.draw(27));
        bits as f64 / ((1u64 << 53) as f64)
    }

    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(value) = self.gaussian.take() {
            return value;
        }
        loop {
            let x = 2.0 * self.next_double() - 1.0;
            let y = 2.0 * self.next_double() - 1.0;
            let square = x * x + y * y;
            if square != 0.0 && square < 1.0 {
                let scale = (-2.0 * square.ln() / square).sqrt();
                self.gaussian = Some(y * scale);
                return x * scale;
            }
        }
    }

    pub fn fork(&mut self) -> Self {
        Self::new(self.next_long())
    }

    pub fn fork_positional(&mut self) -> PositionalRandomFactory<SIMPLE> {
        PositionalRandomFactory(self.next_long())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionalRandomFactory<const SIMPLE: bool>(pub i64);

impl<const SIMPLE: bool> PositionalRandomFactory<SIMPLE> {
    pub fn from_hash_of(self, text: &str) -> MoonriseRandom<SIMPLE> {
        let hash = text.encode_utf16().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        });
        self.from_seed(i64::from(hash) ^ self.0)
    }
    pub fn from_seed(self, seed: i64) -> MoonriseRandom<SIMPLE> {
        MoonriseRandom::new(seed)
    }
    pub fn at(self, x: i32, y: i32, z: i32) -> MoonriseRandom<SIMPLE> {
        let mixed =
            i64::from(x.wrapping_mul(3_129_871)) ^ (i64::from(z) * 116_129_781) ^ i64::from(y);
        let seed = mixed
            .wrapping_mul(mixed)
            .wrapping_mul(42_317_861)
            .wrapping_add(mixed.wrapping_mul(11))
            >> 16;
        self.from_seed(seed ^ self.0)
    }
}

pub fn clone_array<T: Copy>(values: &[T]) -> Vec<T> {
    values.to_vec()
}

pub fn write_json(value: &serde_json::Value, path: &Path) -> io::Result<()> {
    use serde::Serialize;
    if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serializer =
        serde_json::Serializer::with_formatter(std::fs::File::create(path)?, formatter);
    value.serialize(&mut serializer).map_err(io::Error::other)
}

pub fn fma_supported() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("fma")
    }
    #[cfg(target_arch = "aarch64")]
    {
        true
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn allocating_rate_limiter_matches_java_clock_carry_and_numeric_edges() {
        let mut limiter = AllocatingRateLimiter::new(8.0, 1_000_000_000, 0.0, 0);
        limiter.tick_allocation(187_500_000);
        assert_eq!(limiter.take_allocation(-1), 0);
        assert_eq!(limiter.get_allocation(), 1.5);
        assert_eq!(limiter.preview_allocation(10), 1);
        assert_eq!(limiter.take_allocation(10), 1);
        assert_eq!(limiter.get_allocation(), 0.0);

        limiter.tick_allocation(125_000_000);
        assert_eq!(limiter.last_update(), 125_000_000);
        assert_eq!(limiter.get_allocation(), 0.0);
        limiter.tick_allocation(187_500_000);
        assert_eq!(limiter.take_allocation(10), 1);
        limiter.return_unused(2);
        assert_eq!(limiter.get_allocation(), 1.0);
        assert_eq!(limiter.take_allocation(10), 1);
        limiter.reset(8.0, 1_000_000_000, 0.0, i64::MAX - 62_499_999);
        limiter.tick_allocation(i64::MIN);
        assert_eq!(limiter.get_allocation(), 0.5);
        assert_eq!(limiter.preview_allocation(10), 0);

        limiter.reset(f64::MAX, i64::MAX, f64::INFINITY, 0);
        assert!(limiter.get_allocation().is_infinite());
        assert_eq!(limiter.preview_allocation(i64::MAX), i64::MAX);
        assert_eq!(limiter.take_allocation(i64::MAX), i64::MAX);
        limiter.reset(f64::INFINITY, 1_000_000_000, 0.0, 0);
        limiter.tick_allocation(0);
        assert!(limiter.get_allocation().is_nan());
        assert_eq!(limiter.take_allocation(10), 0);
        limiter.reset(-0.0, 1_000_000_000, 0.0, 0);
        assert_eq!(limiter.get_allocation().to_bits(), (-0.0f64).to_bits());
        limiter.reset(0.0, 1_000_000_000, -0.0, 0);
        assert_eq!(limiter.get_allocation().to_bits(), (-0.0f64).to_bits());
    }

    #[test]
    fn lazy_runnable_panics_if_unset_or_set_twice_and_runs_repeatedly() {
        let calls = AtomicUsize::new(0);
        let lazy = LazyRunnable::new();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lazy.run())).is_err());
        let callback = || {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        lazy.set_runnable(callback);
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lazy.set_runnable(callback)))
                .is_err()
        );
        assert!(lazy.run());
        assert!(lazy.run());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
}
