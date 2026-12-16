//! RegionizedTpsBar and RegionTickData consume the full segment of
//! Leafpile's TickData reports. All five windows share prefix totals.
use crate::canvas_runtime::world::region_bar::UPDATE_INTERVAL_NS;
use crate::tick::TickRate;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const WINDOW: i64 = 5_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionMetrics {
    pub tick: i64,
    pub tps: f64,
    pub mspt: f64,
    /// Fraction of the last five seconds spent inside region ticks.
    pub utilisation: f64,
    pub players: usize,
    pub sprinting: bool,
    pub rate: f32,
    pub(crate) average_tick_ns: f64,
    pub(crate) tick_rate: TickRate,
    completed_tps: Option<f64>,
}

impl RegionMetrics {
    /// The same window with the in-progress tick excluded, as Spark requests.
    pub(super) fn completed_tps(self) -> Option<f64> {
        self.completed_tps
    }
}

/// One unread region sample per login. A stalled connection sees the latest
/// value, never a backlog. The mutex protects copies only, never packet I/O.
#[derive(Default)]
pub(crate) struct RegionSamples {
    subscribed: AtomicBool,
    ready: AtomicBool,
    latest: Mutex<Option<RegionMetrics>>,
}

impl RegionSamples {
    pub(crate) fn poll(&self, subscribe: bool) -> Option<RegionMetrics> {
        if subscribe != self.subscribed.load(Ordering::Relaxed) {
            self.subscribed.store(subscribe, Ordering::Relaxed);
            self.take();
            return None;
        }
        if subscribe { self.take() } else { None }
    }

    pub(super) fn subscribed(&self) -> bool {
        self.subscribed.load(Ordering::Relaxed)
    }

    pub(super) fn publish(&self, sample: RegionMetrics) {
        let mut latest = self.latest.lock().unwrap();
        *latest = Some(sample);
        self.ready.store(true, Ordering::Release);
    }

    pub(super) fn take(&self) -> Option<RegionMetrics> {
        if !self.ready.load(Ordering::Acquire) {
            return None;
        }
        let mut latest = self.latest.lock().unwrap();
        self.ready.store(false, Ordering::Relaxed);
        latest.take()
    }
}

impl super::Handle {
    // CanvasRegionizedWorldData keeps the destination's bars on merge
    // and constructs new, immediately due bars for each child on split.
    pub(super) fn sample_bars(&mut self, now: i64, rate: TickRate, requested: bool) {
        if now < self.next_bar {
            return;
        }
        self.next_bar = now.saturating_add(UPDATE_INTERVAL_NS);
        if requested {
            let sample = self
                .timings
                .lock()
                .unwrap()
                .report(now, rate, self.entities.players, self.state.is_sprinting())
                .expect("active region tick");
            self.entities.publish(sample);
        }
    }
}

pub(super) type Timings = Arc<Mutex<TickTimes>>;

struct Sample {
    start: i64,
    end: i64,
    cost_before: i64,
    busy_before: i64,
}

#[derive(Default)]
pub(super) struct TickTimes {
    samples: VecDeque<Sample>,
    extended: bool,
    previous: Option<i64>,
    running: Option<i64>,
    tick: i64,
    cost: i64,
    busy: i64,
    pub(super) intermediate_ns: i64,
}

impl TickTimes {
    pub(super) fn extend_window(&mut self) {
        self.extended = true;
    }

    pub(super) fn current_tick(&self) -> i64 {
        self.tick
    }

    // ConcreteRegionTickHandle.copy retains the last start, but no samples.
    pub(super) fn reset(&mut self) {
        let previous = self.samples.back().map(|s| s.start).or(self.previous);
        *self = Self {
            previous,
            ..Self::default()
        };
    }

    pub(super) fn begin(&mut self, start: i64, tick: i64) {
        self.running = Some(start);
        self.tick = tick;
    }

    pub(super) fn finish(&mut self, end: i64) {
        let start = self.running.take().unwrap();
        // TickData.addDataFrom expires by the incoming START and keeps an
        // exact boundary. Reports between ticks do not evict old entries.
        // Longer history is retained only on live servers with the API
        // mounted. Keep five seconds unconditionally, even in a long sprint.
        let window = if self.extended {
            900_000_000_000
        } else {
            WINDOW
        };
        while self.samples.front().is_some_and(|s| {
            start - s.end > window || self.samples.len() >= 524_288 && start - s.end > WINDOW
        }) {
            self.previous = Some(self.samples.pop_front().unwrap().start);
        }
        // Return oversized sprint buffers once normal ticking has resumed.
        if self.samples.capacity() >= 2048 && self.samples.len() < self.samples.capacity() / 4 {
            self.samples.shrink_to(self.samples.len() * 2);
        }
        let cost = end - start + std::mem::take(&mut self.intermediate_ns);
        self.samples.push_back(Sample {
            start,
            end,
            cost_before: self.cost,
            busy_before: self.busy,
        });
        self.cost += cost;
        self.busy += end - start;
    }

    pub(super) fn report(
        &self,
        now: i64,
        rate: TickRate,
        players: usize,
        sprinting: bool,
    ) -> Option<RegionMetrics> {
        self.window_report(now, rate, players, sprinting, WINDOW)
    }

    pub(super) fn window_report(
        &self,
        now: i64,
        rate: TickRate,
        players: usize,
        sprinting: bool,
        window: i64,
    ) -> Option<RegionMetrics> {
        // adjustCurrentTickData includes the unfinished tick with no
        // intermediate time. The next completed report includes that cost.
        let current = self.running.map(|start| Sample {
            start,
            end: now,
            cost_before: self.cost,
            busy_before: self.busy,
        });
        // TickData removes expired entries only when the *completed* sample
        // is inserted. Long gaps do not change the MSPT and TPS denominator.
        let start = self.samples.back().map_or(0, |last| {
            self.samples
                .partition_point(|sample| last.start - sample.end > window)
        });
        let completed_first = self.samples.get(start);
        let first = completed_first.or(current.as_ref())?;
        let last = current.as_ref().or_else(|| self.samples.back()).unwrap();
        let completed_count = self.samples.len() - start;
        let count = (completed_count + usize::from(current.is_some())) as f64;
        let cost = self.cost - first.cost_before + current.as_ref().map_or(0, |s| s.end - s.start);
        let previous = if start == 0 {
            self.previous
        } else {
            Some(self.samples[start - 1].start)
        };
        // TickTime.differenceFromLastTick telescopes. Only a newly created
        // handle lacks a previous start and uses the current normal period.
        let average_tps = |last: &Sample, count: f64| {
            let elapsed = match previous {
                Some(previous) => last.start - previous,
                None => (last.start - first.start)
                    .wrapping_add(rate.interval_ns().max(first.end - first.start)),
            };
            count / (elapsed as f64 / 1e9)
        };
        let tps = average_tps(last, count);
        let completed_tps = if current.is_none() {
            Some(tps)
        } else {
            completed_first
                .map(|_| average_tps(self.samples.back().unwrap(), completed_count as f64))
        };
        // Only utilisation clips to the wall-clock window. Prefix totals
        // let even a long stall skip expired samples without a linear scan.
        let cutoff = now - window;
        let index = if first.end > cutoff {
            start
        } else {
            self.samples.partition_point(|s| s.end <= cutoff)
        };
        let busy = self.samples.get(index).or(current.as_ref()).map_or(0, |s| {
            last.busy_before + (last.end - last.start) - s.busy_before - (cutoff - s.start).max(0)
        });
        let average_tick_ns = cost as f64 / count;
        Some(RegionMetrics {
            tick: self.tick,
            tps,
            mspt: average_tick_ns / 1e6,
            utilisation: busy as f64 / window as f64,
            players,
            sprinting,
            rate: rate.tps(),
            average_tick_ns,
            tick_rate: rate,
            completed_tps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::ChunkPos;
    use crate::scheduler::Scheduler;
    use std::num::NonZeroUsize;

    #[test]
    fn spark_tps_keeps_exact_window_edge_and_excludes_running_tick() {
        const SECOND: i64 = 1_000_000_000;
        let rate = TickRate::default();
        for seconds in [5, 15, 60, 300, 900] {
            let window = seconds * SECOND;
            let report =
                |times: &TickTimes, now| times.window_report(now, rate, 0, false, window).unwrap();
            let mut times = TickTimes::default();
            times.extend_window();
            times.begin(0, 1);
            assert_eq!(report(&times, 1).completed_tps(), None);
            times.finish(1);
            times.begin(window + 1, 2);
            assert_eq!(report(&times, window + 1).completed_tps(), Some(20.0));
            times.finish(window + 2);

            let edge = 2.0 / ((window + 1 + rate.interval_ns()) as f64 / 1e9);
            assert_eq!(report(&times, window * 2).completed_tps(), Some(edge));
            times.begin(window + 3, 3);
            let running = report(&times, window + 4);
            assert_eq!(running.completed_tps(), Some(edge));
            assert_ne!(running.tps, edge);
            times.finish(window + 4);
            let past_edge = 2.0 / ((window + 3) as f64 / 1e9);
            assert_eq!(report(&times, window + 4).completed_tps(), Some(past_edge));
        }
    }

    #[test]
    fn region_metrics_match_leafpile_five_second_report() {
        // Pinned common-1.3.3 TickData.generateTickReport, adjusted current
        // ticks, two intermediate jobs, and a sample exactly on the cutoff.
        const MS: i64 = 1_000_000;
        let mut times = TickTimes::default();
        let report = |times: &TickTimes, now: i64| {
            let m = times
                .report(now * MS, TickRate::default(), 2, false)
                .unwrap();
            (m.tps, m.mspt, m.utilisation)
        };
        times.begin(0, 1);
        assert_eq!(report(&times, 5), (20., 5., 0.001));
        times.finish(20 * MS);
        times.intermediate_ns = 7 * MS;
        times.begin(80 * MS, 2);
        assert_eq!(report(&times, 100), (15.384615384615383, 20., 0.008));
        times.finish(100 * MS);
        times.begin(5020 * MS, 3);
        assert_eq!(report(&times, 5030), (0.5917159763313609, 19., 0.006));
        times.finish(5040 * MS);
        assert_eq!(
            report(&times, 5085),
            (0.5917159763313609, 22.333333333333332, 0.007)
        );
        times.intermediate_ns = 5 * MS;
        times.begin(5100 * MS, 4);
        times.finish(5110 * MS);
        assert_eq!(
            report(&times, 5110),
            (0.5882352941176471, 20.666666666666668, 0.006)
        );
        times.begin(5150 * MS, 5);
        assert_eq!(report(&times, 5160), (0.7766990291262136, 18., 0.008));
        times.finish(5160 * MS);
        assert_eq!(report(&times, 10500), (0.5917159763313609, 15., 0.));
        times.reset();
        times.begin(5250 * MS, 6);
        assert_eq!(report(&times, 5260), (10., 10., 0.002));
    }

    #[test]
    fn region_bar_cadence_is_shared_and_skips_missed_intervals() {
        let rate = TickRate::default();
        let mut world = Scheduler::new(4, rate);
        let west = ChunkPos::new(0, 0);
        let east = ChunkPos::new(96, 0);
        let id = world.load(west).unwrap();
        let a = Arc::<RegionSamples>::default();
        let b = Arc::<RegionSamples>::default();
        world.spawn_at(west, NonZeroUsize::MIN, Some(a.clone()));
        let moving = world.spawn_at(west, NonZeroUsize::MIN, Some(b.clone()));
        let owner = world.handles.get_mut(&id).unwrap();
        let mut pulse = |now: i64, tick: i64, requested| {
            owner.timings.lock().unwrap().begin(now - 1, tick);
            owner.sample_bars(now, rate, requested);
            owner.timings.lock().unwrap().finish(now);
        };
        const SECOND: i64 = 1_000_000_000;
        pulse(1, 1, false); // no subscription, but the region clock advances
        assert_eq!(a.poll(true), None);
        pulse(SECOND, 2, true);
        assert_eq!(a.poll(true), None);
        assert_eq!(b.poll(true), None);
        pulse(SECOND + 1, 3, true);
        let first = a.poll(true).unwrap();
        assert_eq!((first.players, first.tick), (2, 3));
        assert_eq!(b.poll(true), Some(first));
        pulse(5 * SECOND, 4, true);
        pulse(5 * SECOND + 1, 5, true);
        assert_eq!(a.poll(true).unwrap().tick, 4);
        pulse(6 * SECOND, 6, true);
        assert_eq!(b.poll(true).unwrap().tick, 6);
        pulse(7 * SECOND, 7, true);
        world.transfer_entities(
            id,
            vec![(moving.id(), crate::entity::EntityAction::Move(east))],
        );
        assert_eq!(b.poll(true), None);
        assert!(b.subscribed());
        assert_eq!(a.poll(true).unwrap().tick, 7);
        a.publish(first);
        assert_eq!(a.poll(false), None);
        assert!(!a.subscribed());
        assert_eq!(a.poll(true), None);
        let detached = Arc::downgrade(&b);
        drop(b);
        world.transfer_entities(
            world.regions.owner(east).unwrap(),
            vec![(moving.id(), crate::entity::EntityAction::Retire)],
        );
        assert!(detached.upgrade().is_none());
    }

    #[test]
    fn region_metrics_track_players_through_claim_merge_split_and_move() {
        let west = ChunkPos::new(0, 0);
        let bridge = ChunkPos::new(48, 0);
        let east = ChunkPos::new(96, 0);
        let one = NonZeroUsize::MIN;
        let mut world = Scheduler::new(4, TickRate::new(1000.).unwrap());
        let id = world.load(west).unwrap();
        let player = world.spawn_at(west, one, Some(Arc::default()));
        world.spawn_entity(west, one);
        world.load(east).unwrap();
        world.run_ticks_with(1, one, |tick, live| {
            if tick.region == id {
                let report = live.region_metrics(west).unwrap();
                assert_eq!((report.players, report.tick, report.rate), (1, 1, 1000.));
            } else {
                assert_eq!(live.region_metrics(east).unwrap().players, 0);
                live.spawn_player(east, one).unwrap();
                assert_eq!(live.region_metrics(east).unwrap().players, 1);
            }
        });
        world.load(bridge).unwrap();
        world.run_ticks_with(1, one, |_, live| {
            assert_eq!(live.region_metrics(east).unwrap().players, 2);
        });
        world.unload(bridge).unwrap();
        world.run_ticks(3, one, |_| {});
        assert_ne!(world.regions().owner(east), world.regions().owner(west));
        assert!(player.request_move(east));
        world.run_ticks(1, one, |_| {});
        assert_eq!(player.chunk(), east);
        world.run_ticks_with(1, one, |_, live| {
            assert_eq!(live.region_metrics(west).unwrap().players, 0);
            assert_eq!(live.region_metrics(east).unwrap().players, 2);
        });
        assert!(player.request_retire());
        world.run_ticks(1, one, |_| {});
        world.run_ticks_with(1, one, |_, live| {
            assert_eq!(live.region_metrics(east).unwrap().players, 1);
        });
    }
}
