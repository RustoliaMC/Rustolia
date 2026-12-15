use super::lock;
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SECOND: i64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingKeepAlive {
    pub tx_ns: i64,
    pub challenge: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepAliveResponse {
    pub tx_ns: i64,
    pub rx_ns: i64,
}
impl KeepAliveResponse {
    pub fn latency_ns(self) -> i64 {
        self.rx_ns.wrapping_sub(self.tx_ns)
    }
}
#[derive(Debug, Clone)]
pub struct PingCalculator {
    interval_ns: i64,
    responses: VecDeque<KeepAliveResponse>,
    sum: i64,
    average: i64,
}
impl PingCalculator {
    pub fn new(interval_ns: i64) -> Self {
        Self {
            interval_ns: interval_ns.max(0),
            responses: VecDeque::new(),
            sum: 0,
            average: 0,
        }
    }
    pub fn update(&mut self, response: KeepAliveResponse) {
        self.responses.push_back(response);
        self.sum = self.sum.wrapping_add(response.latency_ns());
        while self
            .responses
            .front()
            .is_some_and(|old| response.tx_ns.wrapping_sub(old.tx_ns) > self.interval_ns)
        {
            if let Some(old) = self.responses.pop_front() {
                self.sum = self.sum.wrapping_sub(old.latency_ns());
            }
        }
        self.average = self.sum / self.responses.len() as i64;
    }
    pub fn average_ns(&self) -> i64 {
        self.average
    }
    pub fn average_ms(&self) -> i32 {
        (self.average / 1_000_000) as i32
    }
    pub fn samples_ns(&self) -> impl Iterator<Item = i64> + '_ {
        self.responses
            .iter()
            .copied()
            .map(KeepAliveResponse::latency_ns)
    }
}

#[derive(Debug)]
struct KeepAliveState {
    last_tx: i64,
    pending: VecDeque<PendingKeepAlive>,
    minute: PingCalculator,
    five_seconds: PingCalculator,
}
#[derive(Debug)]
pub struct KeepAlive(Mutex<KeepAliveState>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAliveTick {
    pub challenge: Option<PendingKeepAlive>,
    pub timed_out: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepAliveReply {
    Accepted { latency_ms: i32 },
    OutOfOrder,
    UnknownChallenge,
}
impl KeepAlive {
    pub const DEFAULT_TIMEOUT_NS: i64 = 30 * SECOND;
    pub fn new(now_ns: i64) -> Self {
        Self(Mutex::new(KeepAliveState {
            last_tx: now_ns,
            pending: VecDeque::new(),
            minute: PingCalculator::new(60 * SECOND),
            five_seconds: PingCalculator::new(5 * SECOND),
        }))
    }
    pub fn tick(&self, now_ns: i64, challenge_id: i64, timeout_ns: i64) -> KeepAliveTick {
        let mut state = lock(&self.0);
        let challenge = if now_ns.wrapping_sub(state.last_tx) >= SECOND {
            state.last_tx = now_ns;
            let challenge = PendingKeepAlive {
                tx_ns: now_ns,
                challenge: challenge_id,
            };
            state.pending.push_back(challenge);
            Some(challenge)
        } else {
            None
        };
        let timed_out = state
            .pending
            .front()
            .is_some_and(|old| now_ns.wrapping_sub(old.tx_ns) > timeout_ns);
        KeepAliveTick {
            challenge,
            timed_out,
        }
    }
    pub fn respond(&self, challenge: i64, now_ns: i64) -> KeepAliveReply {
        let mut state = lock(&self.0);
        if let Some(index) = state.pending.iter().position(|p| p.challenge == challenge) {
            if let Some(pending) = state.pending.remove(index) {
                if index != 0 {
                    return KeepAliveReply::OutOfOrder;
                }
                let response = KeepAliveResponse {
                    tx_ns: pending.tx_ns,
                    rx_ns: now_ns,
                };
                state.minute.update(response);
                state.five_seconds.update(response);
                return KeepAliveReply::Accepted {
                    latency_ms: state.five_seconds.average_ms(),
                };
            }
        }
        KeepAliveReply::UnknownChallenge
    }
    pub fn calculators(&self) -> (PingCalculator, PingCalculator) {
        let state = lock(&self.0);
        (state.minute.clone(), state.five_seconds.clone())
    }
    pub fn copy_for_listener_handoff(&self) -> Self {
        let state = lock(&self.0);
        Self(Mutex::new(KeepAliveState {
            last_tx: state.last_tx,
            pending: VecDeque::new(),
            minute: state.minute.clone(),
            five_seconds: state.five_seconds.clone(),
        }))
    }
}

const GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
static SEEDER: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static RNG_STATE: Cell<(u64, u64)> = {
        let ordinal = SEEDER.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
        Cell::new((mix(time ^ ordinal.wrapping_mul(GAMMA)), GAMMA.wrapping_add(ordinal << 1)))
    };
    static GAUSSIAN: Cell<Option<f64>> = const { Cell::new(None) };
}

fn mix(value: u64) -> u64 {
    let value = (value ^ (value >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    let value = (value ^ (value >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    value ^ (value >> 33)
}

fn next_seed() -> u64 {
    RNG_STATE.with(|state| {
        let (seed, gamma) = state.get();
        let value = seed.wrapping_add(gamma);
        state.set((value, gamma));
        value
    })
}

fn next_int_bits() -> u32 {
    let value = next_seed();
    let value = (value ^ (value >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    ((value ^ (value >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53) >> 32) as u32
}
#[derive(Debug, Clone, Copy, Default)]
pub struct ThreadLocalRandomSource;
impl ThreadLocalRandomSource {
    pub fn next_bits(self, bits: u32) -> Option<u32> {
        (1..=32)
            .contains(&bits)
            .then(|| next_int_bits() >> (32 - bits))
    }
    pub fn next_i32(self) -> i32 {
        next_int_bits() as i32
    }
    pub fn bounded(self, bound: i32) -> Option<i32> {
        if bound <= 0 {
            return None;
        }
        let mask = bound - 1;
        let mut raw = self.next_i32();
        if bound & mask == 0 {
            return Some(raw & mask);
        }
        loop {
            let candidate = ((raw as u32) >> 1) as i32;
            let value = candidate % bound;
            if candidate.wrapping_add(mask).wrapping_sub(value) >= 0 {
                return Some(value);
            }
            raw = self.next_i32();
        }
    }
    pub fn gaussian(self) -> f64 {
        GAUSSIAN.with(|spare| {
            if let Some(value) = spare.take() {
                return value;
            }
            loop {
                let unit = || (mix(next_seed()) >> 11) as f64 / (1u64 << 53) as f64;
                let x = 2.0 * unit() - 1.0;
                let y = 2.0 * unit() - 1.0;
                let radius = x * x + y * y;
                if radius > 0.0 && radius < 1.0 {
                    let factor = (-2.0 * radius.ln() / radius).sqrt();
                    spare.set(Some(y * factor));
                    return x * factor;
                }
            }
        })
    }
    pub fn set_seed(self, _seed: i64) {}
    pub fn fork(self) -> Self {
        self
    }
    pub fn from_hash_of(self, _seed: &str) -> Self {
        self
    }
    pub fn from_seed(self, _seed: i64) -> Self {
        self
    }
    pub fn at(self, _x: i32, _y: i32, _z: i32) -> Self {
        self
    }
    pub const fn parity_config(self) -> &'static str {
        "ThreadLocalRandomPositionalRandomFactory{}"
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SimpleThreadLocalRandomSource;
impl SimpleThreadLocalRandomSource {
    pub fn next_bits(self, bits: u32) -> Option<u32> {
        ThreadLocalRandomSource.next_bits(bits)
    }
    pub fn next_i32(self) -> i32 {
        ThreadLocalRandomSource.next_i32()
    }
    pub fn bounded(self, bound: i32) -> Option<i32> {
        (bound > 0).then(|| ((u64::from(self.next_i32() as u32) * bound as u64) >> 32) as i32)
    }
    pub fn gaussian(self) -> f64 {
        ThreadLocalRandomSource.gaussian()
    }
    pub fn set_seed(self, _seed: i64) {}
    pub fn fork(self) -> Self {
        self
    }
    pub fn from_hash_of(self, _seed: &str) -> Self {
        self
    }
    pub fn from_seed(self, _seed: i64) -> Self {
        self
    }
    pub fn at(self, _x: i32, _y: i32, _z: i32) -> Self {
        self
    }
    pub const fn parity_config(self) -> &'static str {
        "SimpleThreadLocalRandomPositionalRandomFactory{}"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_challenges_and_strict_timeout() {
        let keep = KeepAlive::new(0);
        assert!(keep.tick(SECOND - 1, 1, SECOND).challenge.is_none());
        assert!(keep.tick(SECOND, 1, SECOND).challenge.is_some());
        assert!(!keep.tick(2 * SECOND, 2, SECOND).timed_out);
        assert!(keep.tick(2 * SECOND + 1, 3, SECOND).timed_out);
        assert_eq!(keep.respond(2, 2 * SECOND), KeepAliveReply::OutOfOrder);
        assert_eq!(
            keep.respond(1, 2 * SECOND),
            KeepAliveReply::Accepted { latency_ms: 1000 }
        );
        let handoff = keep.copy_for_listener_handoff();
        assert_eq!(
            handoff.respond(2, 2 * SECOND),
            KeepAliveReply::UnknownChallenge
        );
        assert_eq!(handoff.calculators().1.average_ms(), 1000);
    }
    #[test]
    fn ping_window_is_inclusive_and_transmit_based() {
        let mut calc = PingCalculator::new(10);
        for (tx_ns, rx_ns) in [(0, 2), (10, 14), (11, 20)] {
            calc.update(KeepAliveResponse { tx_ns, rx_ns });
        }
        assert_eq!(calc.samples_ns().collect::<Vec<_>>(), [4, 9]);
        assert_eq!(calc.average_ns(), 6);
    }
    #[test]
    fn thread_local_bounds() {
        assert_eq!(ThreadLocalRandomSource.next_bits(33), None);
        assert_eq!(SimpleThreadLocalRandomSource.bounded(0), None);
        for _ in 0..100 {
            assert_eq!(ThreadLocalRandomSource.bounded(1), Some(0));
            assert!(
                SimpleThreadLocalRandomSource
                    .bounded(7)
                    .is_some_and(|n| (0..7).contains(&n))
            );
            assert!(ThreadLocalRandomSource.gaussian().is_finite());
        }
    }
}
