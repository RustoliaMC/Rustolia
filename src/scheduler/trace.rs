//! Opt-in wall-clock splits for the current worker's region tick.
use std::{cell::RefCell, sync::LazyLock, time::Instant};

// 1 logs slow ticks only. Use "all" when measuring percentiles.
static MIN_NS: LazyLock<i64> =
    LazyLock::new(|| match std::env::var("RUSTOLIA_TICK_TRACE").as_deref() {
        Ok("1") => 5_000_000,
        Ok("all") => 0,
        _ => i64::MAX,
    });

#[derive(Default)]
struct Trace {
    last: Option<Instant>,
    detail: std::collections::BTreeMap<&'static str, (f64, usize)>,
    parts: Vec<(&'static str, f64)>,
}

thread_local! {
    static TRACE: RefCell<Trace> = RefCell::default();
}

pub(super) fn start() {
    if *MIN_NS != i64::MAX {
        TRACE.with_borrow_mut(|t| {
            t.parts.clear();
            t.detail.clear();
            t.last = Some(Instant::now());
        });
    }
}

#[inline]
pub(crate) fn mark(name: &'static str) {
    TRACE.with_borrow_mut(|t| {
        if let Some(last) = &mut t.last {
            let now = Instant::now();
            t.parts
                .push((name, now.duration_since(*last).as_secs_f64() * 1e3));
            *last = now;
        }
    });
}

pub(super) fn finish(tick: super::Tick, nanos: i64) {
    if *MIN_NS == i64::MAX {
        return;
    }
    TRACE.with_borrow_mut(|t| {
        use std::fmt::Write;
        t.last = None;
        if nanos <= *MIN_NS {
            return;
        }
        let mut line = format!(
            "region={:?} tick={} ms={:.6}",
            tick.region,
            tick.number,
            nanos as f64 / 1e6
        );
        for (name, ms) in &t.parts {
            let _ = write!(line, " {name}={ms:.6}");
        }
        // Inclusive groups overlap the individual splits above. Compute
        // these after the scheduler has closed the timing sample.
        for (name, first, last) in [
            ("scheduled_block_fluid", "flow_posts", "signs"),
            ("mobs_tick", "mob_init", "boats"),
            ("mobs_other", "frames_to_ominous", "spawners"),
            (
                "plates_sensors_beacons",
                "pressure_plates",
                "sensors_beacons",
            ),
        ] {
            if let Some(start) = t.parts.iter().position(|&(key, _)| key == first)
                && let Some(end) = t.parts.iter().rposition(|&(key, _)| key == last)
            {
                let ms: f64 = t.parts[start..=end].iter().map(|p| p.1).sum();
                let _ = write!(line, " {name}={ms:.6}");
            }
        }
        for (name, (ms, count)) in &t.detail {
            let _ = write!(line, " {name}={ms:.6} n_{name}={count}");
        }
        eprintln!("{line}");
    });
}

pub(crate) struct Span(&'static str, Instant);
pub(crate) fn span(name: &'static str) -> Option<Span> {
    (*MIN_NS != i64::MAX).then(|| Span(name, Instant::now()))
}
impl Drop for Span {
    fn drop(&mut self) {
        TRACE.with_borrow_mut(|t| {
            if t.last.is_some() {
                let v = t.detail.entry(self.0).or_default();
                v.0 += self.1.elapsed().as_secs_f64() * 1000.;
                v.1 += 1;
            }
        });
    }
}
