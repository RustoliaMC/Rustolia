//! Run `cargo run --locked --release --example dispatch` for the matrix or add
//! `-- bridges 128` for one case. Four workers share a 1,000 TPS schedule for
//! 256 global ticks. Latencies exclude the first 16 ticks of each region clock.
//! Each process reports its own peak RSS on Linux, including setup, workers
//! and sample storage.

use rustolia::region::ChunkPos;
use rustolia::scheduler::Scheduler;
use rustolia::tick::TickRate;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::process::Command;
use std::sync::mpsc;

const WORKERS: NonZeroUsize = NonZeroUsize::new(4).unwrap();
const TICKS: i64 = 256;
const CASES: [&str; 3] = ["dense", "sparse", "bridges"];
const OWNERS: [i32; 3] = [2, 16, 128];

fn peak_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn measure(case: &str, owners: i32) {
    let mut scheduler = Scheduler::new(4, TickRate::new(1_000.0).unwrap());
    // Fill one 16x16 section per owner or place a single chunk in it.
    let side = if case == "dense" { 16 } else { 1 };
    for i in 0..owners {
        for dx in 0..side {
            for z in 0..side {
                scheduler.load(ChunkPos::new(i * 96 + dx, z)).unwrap();
            }
        }
    }
    assert_eq!(scheduler.regions().region_ids().len(), owners as usize);

    let bridges = case == "bridges";
    let (send, receive) = mpsc::channel();
    let executor = scheduler
        .start(
            WORKERS,
            NonZeroUsize::new(1024).unwrap(),
            move |tick, _, data| {
                assert_eq!(tick.region, data.owner());
                send.send((tick.region, tick.number, tick.lateness_ns))
                    .unwrap();
            },
            move |tick, live| {
                if tick.number == TICKS {
                    live.request_stop();
                } else if bridges && tick.number % 4 == 0 && tick.number <= TICKS - 8 {
                    // Repeatedly join and separate adjacent pairs while ticking.
                    for i in (0..owners).step_by(2) {
                        let bridge = ChunkPos::new(i * 96 + 48, 0);
                        if tick.number % 8 == 4 {
                            live.load(bridge).unwrap();
                        } else {
                            live.unload(bridge).unwrap();
                        }
                    }
                }
            },
        )
        .unwrap();
    // Drain while the workers run. The last worker drops the sender on exit.
    let mut last = HashMap::new();
    let mut samples = Vec::new();
    let mut count = 0;
    for (id, number, delay) in receive {
        if let Some(previous) = last.insert(id, number) {
            assert_eq!(number, previous + 1, "discontinuous ticks for region {id}");
        }
        if number > 16 {
            samples.push(delay);
        }
        count += 1;
    }
    let stats = executor.join().unwrap();
    assert_eq!(stats.global_ticks, TICKS as u64);
    assert_eq!(stats.region_ticks, count);
    if bridges {
        assert!(last.len() > owners as usize, "expected split children");
    } else {
        assert_eq!(last.len(), owners as usize);
    }
    assert!(!samples.is_empty());
    samples.sort_unstable();
    let peak = peak_rss_kib().map_or_else(|| "n/a".into(), |n| n.to_string());
    let n = samples.len();
    let percentile = |p: usize| samples[(n * p).div_ceil(100) - 1];
    println!(
        "{case},{owners},{n},{},{},{},{peak}",
        percentile(50),
        percentile(95),
        percentile(99),
    );
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    if let Some(case) = args.next() {
        let owners = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if !CASES.contains(&case.as_str()) || !OWNERS.contains(&owners) || args.next().is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "usage: dispatch [dense|sparse|bridges 2|16|128]",
            ));
        }
        measure(&case, owners);
        return Ok(());
    }
    println!("workload,initial_owners,samples,p50_ns,p95_ns,p99_ns,peak_rss_kib");
    for owners in OWNERS {
        for case in CASES {
            let status = Command::new(std::env::current_exe()?)
                .arg(case)
                .arg(owners.to_string())
                .status()?;
            assert!(status.success(), "workload {case} {owners} failed");
        }
    }
    Ok(())
}
