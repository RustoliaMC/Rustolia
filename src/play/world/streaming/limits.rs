//! RegionizedPlayerChunkLoader allocates load, generation and send work
//! independently. A level's background worker must never sleep on one
//! player's budget while another player's work is ready.
use crate::config::ChunkDelivery;
use crate::region::ChunkPos;
use std::cell::Cell;
use std::sync::Mutex;
use std::time::Instant;

// A new level subscription gets one allowance for loading and generation.
// Per-poll concurrency and the connection's send limits still apply.
const INITIAL_CHUNKS: usize = 128;

pub(in crate::play) struct Limiter {
    updated: Instant,
    buckets: [(f64, f64); 4],
    initial: usize,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            updated: Instant::now(),
            buckets: [(0., 0.); 4],
            initial: 0,
        }
    }
}

impl Limiter {
    pub(in crate::play) fn with_initial(initial: usize) -> Self {
        Self {
            initial,
            ..Self::default()
        }
    }

    pub(in crate::play) fn take(&mut self, maximum: usize, rate: f64) -> usize {
        self.take_at(maximum, rate, Instant::now())
    }

    pub(in crate::play) fn take_send(&mut self, maximum: usize, rate: f64) -> usize {
        self.allocate(maximum, rate.min(10_000.), Instant::now())
    }

    fn take_at(&mut self, maximum: usize, rate: f64, now: Instant) -> usize {
        let rate = if rate <= 0. {
            10_000.
        } else {
            rate.clamp(1., 10_000.)
        };
        self.allocate(maximum, rate, now)
    }

    fn allocate(&mut self, maximum: usize, rate: f64, now: Instant) -> usize {
        let initial = maximum.min(self.initial);
        self.initial -= initial;
        let dt = now.duration_since(self.updated).as_secs_f64();
        self.updated = now;
        // StaggeredRateLimiter takes the minimum allocation over the four intervals.
        let mut take = maximum - initial;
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
        take + initial
    }
}

struct Allocation {
    limiter: Limiter,
    reserved: usize,
    active: usize,
}

impl Allocation {
    fn initial() -> Self {
        Self {
            limiter: Limiter::with_initial(INITIAL_CHUNKS),
            reserved: 0,
            active: 0,
        }
    }

    // A tile cannot be installed in pieces. Save each small allocation
    // for the head request until it covers the actual missing columns.
    fn reserve(&mut self, n: usize, rate: f64) -> bool {
        if self.reserved < n {
            self.reserved += self.limiter.take(n - self.reserved, rate);
        }
        self.reserved >= n
    }
}

struct Balance {
    loads: Allocation,
    generates: Allocation,
    waiting: Option<(ChunkPos, usize)>,
}

pub(in crate::play) struct Budget {
    settings: ChunkDelivery,
    admission: Mutex<Balance>,
}

impl Budget {
    pub(in crate::play) fn new(settings: ChunkDelivery) -> Self {
        Self {
            settings,
            admission: Mutex::new(Balance {
                loads: Allocation::initial(),
                generates: Allocation::initial(),
                waiting: None,
            }),
        }
    }

    pub(in crate::play::world) fn auto_distance(&self) -> bool {
        self.settings.auto_distance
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

impl<'a> Permit<'a> {
    pub(in crate::play::world) fn batch(&self) -> usize {
        self.generates.min(super::terrain_batch_size())
    }

    pub(in crate::play::world) fn load(
        &self,
        count: usize,
        generate: bool,
    ) -> Option<LoadReservation<'_, 'a>> {
        let mut b = self.budget.admission.lock().unwrap();
        let cfg = self.budget.settings;
        // After the initial disk lookup, wait for generation credits
        // before reading again. Never retain file locks across polls.
        let waiting = b.waiting;
        let active = count.min(self.loads);
        let ready = active <= self.loads.saturating_sub(b.loads.active)
            && b.loads.reserve(count, cfg.load_rate)
            && waiting.is_none_or(|(center, n)| {
                !generate
                    || center != self.center
                    || count == 0
                    || b.generates.reserve(n.min(count), cfg.generate_rate)
            });
        self.limited.set(!ready);
        if !ready {
            return None;
        }
        b.loads.reserved -= count;
        b.loads.active += active;
        Some(LoadReservation {
            permit: self,
            count,
            active,
        })
    }
}

// Hold exactly this request's load credits across the disk read.
pub(in crate::play::world) struct LoadReservation<'permit, 'budget> {
    permit: &'permit Permit<'budget>,
    count: usize,
    active: usize,
}

pub(in crate::play::world) struct Generation<'a> {
    budget: &'a Budget,
    active: usize,
}

impl<'permit, 'budget> LoadReservation<'permit, 'budget> {
    pub(in crate::play::world) fn admit(mut self, generates: usize) -> Option<Generation<'budget>> {
        let permit = self.permit;
        let mut b = permit.budget.admission.lock().unwrap();
        // A halo can be bigger than the concurrency cap. Activation still
        // generates it in batches, and holds one batch's capacity between them.
        let active = generates.min(permit.batch());
        if active > permit.generates.saturating_sub(b.generates.active)
            || !b
                .generates
                .reserve(generates, permit.budget.settings.generate_rate)
        {
            b.waiting = Some((permit.center, generates));
            permit.limited.set(true);
            return None;
        }
        if b.waiting.is_some_and(|(center, _)| center == permit.center) {
            b.waiting = None;
        }
        b.generates.reserved -= generates;
        b.generates.active += active;
        self.count = 0;
        Some(Generation {
            budget: permit.budget,
            active,
        })
    }
}

impl Drop for LoadReservation<'_, '_> {
    fn drop(&mut self) {
        let mut balance = self.permit.budget.admission.lock().unwrap();
        balance.loads.reserved += self.count;
        balance.loads.active -= self.active;
    }
}

impl Drop for Generation<'_> {
    fn drop(&mut self) {
        self.budget.admission.lock().unwrap().generates.active -= self.active;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn initial_credit_is_bounded_and_never_refills() {
        let mut limiter = Limiter::with_initial(128);
        let joined = limiter.updated;
        assert_eq!(limiter.take_at(0, 10., joined), 0);
        for _ in 0..16 {
            assert_eq!(limiter.take_at(8, 10., joined), 8);
        }
        assert_eq!(limiter.take_at(8, 10., joined), 0);

        let later = joined + Duration::from_secs(3);
        assert_eq!(limiter.take_at(128, 10., later), 4);
        assert_eq!(limiter.take_at(128, 10., later), 0);
    }

    #[test]
    fn a_new_send_limiter_uses_steady_state_credit() {
        let mut limiter = Limiter::default();
        assert_eq!(limiter.take_at(128, 10., limiter.updated), 0);
    }

    #[test]
    fn initial_tile_credit_spans_tiles_and_keeps_steady_concurrency_limits() {
        let budget = Budget::new(ChunkDelivery {
            load_rate: 1.,
            generate_rate: 1.,
            concurrent_loads: 8,
            concurrent_generates: 8,
            ..ChunkDelivery::default()
        });
        for tile in 0..16 {
            let permit = budget.permit(ChunkPos::new(tile * 3, 0), 6);
            assert_eq!(permit.batch(), 8.min(super::super::terrain_batch_size()));
            assert!(permit.load(8, true).unwrap().admit(8).is_some());
        }
        let permit = budget.permit(ChunkPos::new(48, 0), 6);
        assert!(permit.load(8, true).is_none());
        assert!(permit.limited.get());
        let balance = budget.admission.lock().unwrap();
        assert_eq!(balance.loads.limiter.initial, 0);
        assert_eq!(balance.generates.limiter.initial, 0);
    }

    #[test]
    fn parallel_loads_claim_separate_credits_before_admission() {
        let budget = Budget::new(ChunkDelivery {
            load_rate: 1.,
            concurrent_loads: -1,
            ..ChunkDelivery::default()
        });
        let ready = Barrier::new(3);
        let finish = Barrier::new(3);
        thread::scope(|scope| {
            let mut workers = Vec::new();
            for x in 0..2 {
                let (budget, ready, finish) = (&budget, &ready, &finish);
                workers.push(scope.spawn(move || {
                    let permit = budget.permit(ChunkPos::new(x, 0), 32);
                    let load = permit.load(64, false);
                    ready.wait();
                    finish.wait();
                    load.unwrap().admit(0).is_some()
                }));
            }
            ready.wait();
            let third = budget.permit(ChunkPos::new(2, 0), 32);
            let blocked = third.load(64, false).is_none();
            finish.wait();
            assert!(blocked);
            for worker in workers {
                assert!(worker.join().unwrap());
            }
        });
        let b = budget.admission.lock().unwrap();
        assert_eq!(b.loads.limiter.initial, 0);
        assert!(b.loads.reserved <= 1);
    }

    #[test]
    fn unused_load_credits_return_after_cancellation_or_generation_limit() {
        let budget = Budget::new(ChunkDelivery {
            load_rate: 1.,
            generate_rate: 1.,
            concurrent_loads: -1,
            concurrent_generates: -1,
            ..ChunkDelivery::default()
        });
        budget.admission.lock().unwrap().generates.limiter.initial = 0;
        let missing = budget.permit(ChunkPos::new(0, 0), 32);
        drop(missing.load(25, true).unwrap());
        assert!(missing.load(25, true).unwrap().admit(25).is_none());
        assert!(missing.limited.get());
        assert!(missing.load(25, true).is_none());

        let saved = budget.permit(ChunkPos::new(3, 0), 32);
        assert!(saved.load(25, false).unwrap().admit(0).is_some());
        let b = budget.admission.lock().unwrap();
        assert_eq!(b.loads.limiter.initial, INITIAL_CHUNKS - 25);
        assert_eq!(b.loads.reserved, 0);
        assert_eq!(b.waiting, Some((missing.center, 25)));
    }
}

#[test]
fn concurrent_loads_and_generates_are_independent_across_tile_workers() {
    let budget = Budget::new(ChunkDelivery {
        concurrent_loads: 2,
        concurrent_generates: 1,
        ..ChunkDelivery::default()
    });
    let first = budget.permit(ChunkPos::new(0, 0), 8);
    let second = budget.permit(ChunkPos::new(3, 0), 8);
    let third = budget.permit(ChunkPos::new(6, 0), 8);
    let reading = first.load(25, true).unwrap();
    assert!(second.load(25, true).is_none());
    let generating = reading.admit(25).unwrap();
    assert_eq!(first.batch(), 1);
    assert!(second.load(25, true).unwrap().admit(25).is_none());
    assert!(third.load(25, false).unwrap().admit(0).is_some());
    drop(generating);
    assert!(second.load(25, true).unwrap().admit(25).is_some());
}
