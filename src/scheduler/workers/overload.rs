//! ScheduledHandleTickState.tickStart and Util.formatNanosToLargestDecimalUnit.
use super::*;
use std::io::Write;

impl TickWorld {
    /// Change the warning threshold used by subsequent global and region ticks.
    pub fn set_overloaded_log_millis(&self, millis: u64) -> Result<(), ScheduleError> {
        let millis = i64::try_from(millis).map_err(|_| ScheduleError::InvalidDelay)?;
        let mut batch = self.batch.lock().map_err(|_| ScheduleError::Stopped)?;
        if batch.stopped {
            return Err(ScheduleError::Stopped);
        }
        batch
            .world
            .set_overloaded_log_millis(millis)
            .map_err(|_| ScheduleError::InvalidDelay)?;
        self.live_overloaded_log_millis
            .store(millis, Ordering::Relaxed);
        Ok(())
    }

    pub fn overloaded_log_millis(&self) -> u64 {
        self.live_overloaded_log_millis.load(Ordering::Relaxed) as u64
    }

    #[cold]
    pub(in crate::scheduler) fn warn_overload(&self, region: Option<RegionId>, missed: i64) {
        // Only overdue regions need a center. Drop the topology lock before
        // writing and keep a closed diagnostic stream from failing the tick.
        let message = self.overload_message(region, missed);
        crate::util_runtime::eventlog::log_line(&format!("[WARN] {message}"));
        let _ = writeln!(std::io::stderr().lock(), "[WARN] {message}");
    }

    fn overload_message(&self, region: Option<RegionId>, missed: i64) -> String {
        let target = match region {
            None => "Global tick".to_string(),
            Some(id) => {
                let center = self.lock().world.regions.center_chunk(id);
                let pos =
                    center.map_or_else(|| "null".to_string(), |p| format!("[{}, {}]", p.x, p.z));
                format!("Region surrounding {pos} in level \"overworld\"")
            }
        };
        let delay = duration(missed);
        format!("{target} missed deadline by {delay}! Is the scheduler overloaded?")
    }
}

impl Handle {
    pub(super) fn tick_with_live_threshold(
        &mut self,
        live: &TickWorld,
        rate: TickRate,
        threshold: i64,
        visit: impl Fn(Tick, RegionDataMut<'_>),
        results: &mut TickResults,
    ) {
        let start = nanos(live.epoch);
        let control = self.schedule.begin(&mut self.state, start, rate, threshold);
        if let Some(missed) = control.overload_ns {
            live.warn_overload(Some(self.data.owner()), missed);
        }
        self.timings
            .lock()
            .unwrap()
            .begin(start, self.schedule.current);
        let tick = Tick {
            lateness_ns: start.saturating_sub(self.schedule.next).max(0),
            region: self.data.owner(),
            number: self.schedule.current,
            runs_game_elements: self.state.runs_game_elements(),
            sprinting: self.state.is_sprinting(),
            start: control,
        };
        self.queue.drain_scoped(
            Some(&mut QueueScope {
                live,
                data: &mut self.data,
            }),
            || live.run_world_task(),
        );
        results.released = self.tasks.run_due(tick);
        self.entities.tick(tick, results);
        let now = nanos(live.epoch);
        let requested = now >= self.next_bar && self.entities.subscribed();
        self.sample_bars(now, rate, requested);
        visit(tick, self.data.view());
        let end = nanos(live.epoch);
        self.schedule.advance(start, end, control.interval_ns);
        self.state.tick_end(end);
        self.timings.lock().unwrap().finish(end);
    }
}

// Canvas selects the unit before rounding and uses the unrounded value
// for plurals. Decimal half-up matches String.format("%.2f") at ties.
fn duration(ns: i64) -> String {
    const SECOND: i64 = 1_000_000_000;
    const MINUTE: i64 = 60 * SECOND;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    let (unit, label) = match ns {
        ..1_000 => return format!("{ns}.00ns"),
        1_000..SECOND => (1_000_000, "ms"),
        SECOND..MINUTE => (SECOND, "s"),
        MINUTE..HOUR => (MINUTE, " minute"),
        HOUR..DAY => (HOUR, " hour"),
        _ => (DAY, " day"),
    };
    let plural = if unit >= MINUTE && ns != unit {
        "s"
    } else {
        ""
    };
    let value = (i128::from(ns) * 100 + i128::from(unit / 2)) / i128::from(unit);
    format!("{}.{:02}{label}{plural}", value / 100, value % 100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::ChunkPos;
    use crate::scheduler::Scheduler;
    use std::num::NonZeroUsize;

    #[test]
    fn overload_threshold_follows_each_handle_without_a_cooldown() {
        let mut scheduler = Scheduler::default();
        assert_eq!(scheduler.overloaded_log_millis, 5000);
        assert!(scheduler.set_overloaded_log_millis(0).is_err());
        assert!(scheduler.set_overloaded_log_millis(-1).is_err());
        scheduler.set_overloaded_log_millis(7).unwrap();
        let rate = scheduler.rate;
        let id = scheduler.load(ChunkPos::new(-3, 8)).unwrap();
        let world = TickWorld::new(scheduler, Some(NonZeroUsize::MIN));
        let mut global = world.lock().global.take().unwrap();
        let mut region = world.lock().claim_region(id);
        let threshold = world.overloaded_log_millis;
        for (clock, state) in [
            (&mut global.schedule, &mut global.state),
            (&mut region.schedule, &mut region.state),
        ] {
            assert_eq!(clock.begin(state, 0, rate, threshold).overload_ns, None);
            state.tick_end(100_000_000);
            assert_eq!(
                clock.begin(state, 156_999_999, rate, threshold).overload_ns,
                None
            );
            for end in [200_000_000, 300_000_000] {
                state.tick_end(end);
                let start = clock.begin(state, end + 57_000_000, rate, threshold);
                assert_eq!(start.overload_ns, Some(7_000_000));
            }
        }
        assert_eq!(
            world.overload_message(None, 7_000_000),
            "Global tick missed deadline by 7.00ms! Is the scheduler overloaded?"
        );
        assert_eq!(
            world.overload_message(Some(id), 5_000_000_000),
            "Region surrounding [-3, 8] in level \"overworld\" missed deadline by 5.00s! Is the scheduler overloaded?"
        );
    }

    #[test]
    fn overload_duration_matches_canvas_decimal_boundaries() {
        for (ns, expected) in [
            (999, "999.00ns"),
            (1_000, "0.00ms"),
            (1_005_000, "1.01ms"),
            (999_999_999, "1000.00ms"),
            (1_005_000_000, "1.01s"),
            (60_000_000_000, "1.00 minute"),
            (60_000_000_001, "1.00 minutes"),
            (3_600_000_000_000, "1.00 hour"),
            (172_800_000_000_000, "2.00 days"),
        ] {
            assert_eq!(duration(ns), expected);
        }
    }
}
