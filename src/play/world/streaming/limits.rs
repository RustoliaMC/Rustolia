//! RegionizedPlayerChunkLoader allocates load, generation and send work
//! independently. A level's background worker must never sleep on one
//! player's budget while another player's work is ready.
use crate::config::ChunkDelivery;
use crate::region::ChunkPos;
use std::cell::Cell;
use std::sync::Mutex;
use std::time::Instant;

pub(in crate::play) struct Limiter {
    updated: Instant,
    buckets: [(f64, f64); 4],
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            updated: Instant::now(),
            buckets: [(0., 0.); 4],
        }
    }
}

impl Limiter {
    // StaggeredRateLimiter takes the minimum allocation over the four
    // intervals. Only a limiting bucket moves fractions into carry.
    pub(in crate::play) fn take(&mut self, maximum: usize, rate: f64) -> usize {
        let rate = if rate <= 0. {
            10_000.
        } else {
            rate.clamp(1., 10_000.)
        };
        let now = Instant::now();
        let dt = now.duration_since(self.updated).as_secs_f64();
        self.updated = now;
        let mut take = maximum;
        for ((allocation, carry), (interval, factor)) in
            self.buckets
                .iter_mut()
                .zip([(0.1, 4.), (0.5, 2.), (1., 1.25), (3., 1.)])
        {
            let per_second = rate * factor;
            *allocation = (*allocation + per_second * dt).min(per_second * interval);
            take = take.min((*allocation + *carry) as usize);
        }
        for (allocation, carry) in &mut self.buckets {
            let rest = (*allocation + *carry - take as f64).max(0.);
            if rest < 1. {
                *allocation = 0.;
                *carry = rest;
            } else {
                *allocation = rest;
                *carry = 0.;
            }
        }
        take
    }
}

#[derive(Default)]
struct Allocation {
    limiter: Limiter,
    reserved: usize,
}

impl Allocation {
    // A tile cannot be installed in pieces. Save each small allocation
    // for the head request until it covers the actual missing columns.
    fn reserve(&mut self, n: usize, concurrent: usize, rate: f64) -> bool {
        if self.reserved < n {
            self.reserved += self.limiter.take((n - self.reserved).min(concurrent), rate);
        }
        self.reserved >= n
    }
}

#[derive(Default)]
struct Balance {
    loads: Allocation,
    generates: Allocation,
    waiting: Option<(ChunkPos, usize)>,
}

pub(in crate::play) struct Budget {
    settings: ChunkDelivery,
    balance: Mutex<Balance>,
}

impl Budget {
    pub(in crate::play) fn new(settings: ChunkDelivery) -> Self {
        Self {
            settings,
            balance: Mutex::default(),
        }
    }

    pub(in crate::play::world) fn permit(&self, center: ChunkPos, radius: u8) -> Permit<'_> {
        let concurrency = |limit: i32| match limit {
            0 => ((2 * (usize::from(radius) + 1) + 1).pow(2) / 5).max(5),
            n if n < 0 => usize::MAX,
            n => n as usize,
        };
        Permit {
            budget: self,
            center,
            loads: concurrency(self.settings.concurrent_loads),
            generates: concurrency(self.settings.concurrent_generates),
            limited: Cell::new(false),
        }
    }
}

pub(in crate::play::world) struct Permit<'a> {
    budget: &'a Budget,
    center: ChunkPos,
    loads: usize,
    generates: usize,
    pub(in crate::play::world) limited: Cell<bool>,
}

impl Permit<'_> {
    pub(in crate::play::world) fn batch(&self) -> usize {
        self.generates.min(3)
    }

    pub(in crate::play::world) fn load(&self, count: usize, generate: bool) -> bool {
        let mut b = self.budget.balance.lock().unwrap();
        let cfg = self.budget.settings;
        // After the initial disk lookup, wait for generation credits
        // before reading again. Never retain file locks across polls.
        let waiting = b.waiting;
        let ready = b.loads.reserve(count, self.loads, cfg.load_rate)
            && waiting.is_none_or(|(center, n)| {
                !generate
                    || center != self.center
                    || count == 0
                    || b.generates
                        .reserve(n.min(count), self.generates, cfg.generate_rate)
            });
        self.limited.set(!ready);
        ready
    }

    pub(in crate::play::world) fn admit(&self, loads: usize, generates: usize) -> bool {
        let mut b = self.budget.balance.lock().unwrap();
        if !b.generates.reserve(
            generates,
            self.generates,
            self.budget.settings.generate_rate,
        ) {
            b.waiting = Some((self.center, generates));
            self.limited.set(true);
            return false;
        }
        b.waiting = None;
        b.loads.reserved -= loads;
        b.generates.reserved -= generates;
        true
    }
}
