use crate::canvas_runtime::threadedregions::world::{TickReportData, live_chunk_bounds};
use crate::queue::{Priority, QueueKind};
use crate::region::{ChunkPos, RegionId, RegionState};
use crate::scheduler::{AffinityTuning, Executor, Scheduler, SchedulerPolicy, Tick, TickWorld};
use crate::tick::TickRate;
use std::collections::{BTreeSet, HashMap};
use std::num::NonZeroUsize;
use std::sync::{Mutex, mpsc};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

const ONE: NonZeroUsize = NonZeroUsize::MIN;
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const CAPACITY: NonZeroUsize = NonZeroUsize::new(256).unwrap();
const WEST: ChunkPos = ChunkPos::new(0, 0);
const BRIDGE: ChunkPos = ChunkPos::new(48, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);
const TIMEOUT: Duration = Duration::from_secs(4);
const PERIOD_NS: i64 = 20_000_000;

#[test]
fn edf_starts_split_children_with_inherited_deadline_in_region_id_order() {
    let mut world = Scheduler::new(4, TickRate::new(1000.0).unwrap());
    let parent = world.load(WEST).unwrap();
    world.load(EAST).unwrap();
    world.load(BRIDGE).unwrap();
    let trace = Mutex::new(Vec::new());
    world.run_ticks_with(2, ONE, |tick, live| {
        trace.lock().unwrap().push((tick.region, tick.number));
        if tick.region == parent {
            live.unload(BRIDGE).unwrap();
        }
    });
    let west = world.regions().owner(WEST).unwrap();
    let east = world.regions().owner(EAST).unwrap();
    assert!(west < east);
    assert_eq!(*trace.lock().unwrap(), [(parent, 1), (west, 2), (east, 2)]);
    assert_eq!(world.regions().state(parent), RegionState::Dead);
    assert_eq!(world.regions().owner(BRIDGE), None);
}

struct Dispatch {
    tick: Tick,
    worker: ThreadId,
    completed: Instant,
}

fn until<T>(mut read: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(Instant::now() < deadline, "topology transition timed out");
        thread::sleep(Duration::from_millis(1));
    }
}

fn region_ids(live: &TickWorld) -> BTreeSet<RegionId> {
    live.region_ids().into_iter().collect()
}

fn collect_phase(
    live: &TickWorld,
    anchors: &[ChunkPos],
    dispatches: &mpsc::Receiver<Dispatch>,
    active: &BTreeSet<RegionId>,
    heavy: RegionId,
    samples: &mut Vec<i64>,
    light_samples: &mut Vec<i64>,
) -> usize {
    const TICKS_PER_REGION: usize = 8;
    let start = Instant::now();
    let (finish, jobs) = mpsc::channel();
    for &anchor in anchors {
        for kind in [QueueKind::Tick, QueueKind::Chunk] {
            let finish = finish.clone();
            live.queue_task(anchor, kind, Priority::Normal, move || {
                thread::sleep(Duration::from_micros(100));
                let _ = finish.send(());
            })
            .unwrap();
        }
    }
    let mut seen = HashMap::<RegionId, (usize, i64, Option<ThreadId>)>::new();
    let mut switches = 0;
    let mut remaining = active.len() * TICKS_PER_REGION;
    while remaining != 0 {
        let Dispatch {
            tick,
            worker,
            completed,
        } = dispatches
            .recv_timeout((start + TIMEOUT).saturating_duration_since(Instant::now()))
            .expect("every region must make progress");
        if completed < start || !active.contains(&tick.region) {
            continue;
        }
        let (count, last_tick, last_worker) = seen.entry(tick.region).or_default();
        if *count == TICKS_PER_REGION {
            continue;
        }
        if *count != 0 {
            assert_eq!(tick.number, *last_tick + 1);
        }
        *last_tick = tick.number;
        *count += 1;
        remaining -= 1;
        samples.push(tick.lateness_ns);
        if tick.region == heavy {
            switches += usize::from(
                last_worker
                    .replace(worker)
                    .is_some_and(|last| last != worker),
            );
        } else {
            light_samples.push(tick.lateness_ns);
        }
    }
    for _ in 0..2 * anchors.len() {
        jobs.recv_timeout((start + TIMEOUT).saturating_duration_since(Instant::now()))
            .expect("both task queues must make progress");
    }
    switches
}

fn exercise(label: &str, policy: SchedulerPolicy, tuning: AffinityTuning) {
    let mut anchors = vec![WEST, EAST];
    anchors.extend((2..16).map(|i| ChunkPos::new(i * 192, 0)));
    let mut world = Scheduler::new(4, TickRate::new(50.0).unwrap());
    for &chunk in &anchors {
        world.load(chunk).unwrap();
    }
    let (send, recv) = mpsc::channel();
    let executor = Executor::start_with_tuning(
        world,
        TWO,
        CAPACITY,
        policy,
        tuning,
        move |tick, live, data| {
            assert_eq!(tick.region, data.owner());
            assert_eq!(live.state(tick.region), RegionState::Ticking);
            // Model one overloaded region and fifteen cheap ones without
            // spinning either CPU. Player schedulers themselves run normally.
            let work = if live.owns(WEST) { 23_400 } else { 200 };
            thread::sleep(Duration::from_micros(work));
            let _ = send.send(Dispatch {
                tick,
                worker: thread::current().id(),
                completed: Instant::now(),
            });
        },
        |_, _| {},
    )
    .unwrap();
    let live = executor.handle();
    let mut players = Vec::new();
    for &chunk in &anchors {
        let count = if chunk == WEST { 68 } else { 4 };
        players.extend((0..count).map(|_| live.spawn_player(chunk, ONE).unwrap().0));
    }
    assert_eq!(players.len(), 128);
    let original = region_ids(&live);
    assert_eq!(original.len(), 16);
    assert_eq!(live.spark_world_snapshot().unwrap().players, 128);

    let start = Instant::now();
    let mut samples = Vec::new();
    let mut light = Vec::new();
    let west = live.owner(WEST).unwrap();
    assert_eq!(TickReportData::read(&live, west).unwrap().windows.len(), 5);
    let mut switches = collect_phase(
        &live,
        &anchors,
        &recv,
        &original,
        west,
        &mut samples,
        &mut light,
    );
    let timing = TickReportData::read(&live, west).unwrap();
    assert!(timing.times.completed.is_some());
    assert!(
        timing
            .windows
            .iter()
            .all(|(_, sample)| sample.is_some_and(|sample| sample.players == 68))
    );

    live.load(BRIDGE).unwrap();
    let merged = until(|| {
        let ids = region_ids(&live);
        (ids.len() == 15).then_some(ids)
    });
    let merged_id = live.owner(WEST).unwrap();
    let bounds = live_chunk_bounds(&live, merged_id).unwrap();
    assert_eq!((bounds.min, bounds.max), (WEST, EAST));
    switches += collect_phase(
        &live,
        &anchors,
        &recv,
        &merged,
        merged_id,
        &mut samples,
        &mut light,
    );
    live.unload(BRIDGE).unwrap();
    let children = until(|| {
        let ids = region_ids(&live);
        (ids.len() == 16 && live.owner(BRIDGE).is_none()).then_some(ids)
    });
    assert_eq!(children.difference(&merged).count(), 2);
    switches += collect_phase(
        &live,
        &anchors,
        &recv,
        &children,
        live.owner(WEST).unwrap(),
        &mut samples,
        &mut light,
    );
    let elapsed = start.elapsed();
    assert_eq!(live.spark_world_snapshot().unwrap().players, 128);
    executor.check_health().unwrap();
    executor.shutdown().unwrap();

    assert_eq!(samples.len(), (16 + 15 + 16) * 8);
    light.sort_unstable();
    let percentile = |percent: usize| light[(light.len() * percent).div_ceil(100) - 1];
    let on_time = samples.iter().filter(|&&ns| ns < PERIOD_NS).count();
    let ms = |ns| ns as f64 / 1_000_000.0;
    // Keep host scheduling noise out of the relative policy assertions.
    // A region delayed by ten periods indicates a dispatch regression.
    assert!(
        percentile(99) < 10 * PERIOD_NS,
        "{label} light regions stalled"
    );
    println!(
        "{label}: {} sampled ticks, {:.1} ticks/s, {on_time}/{} within 20ms, light p95/p99 {:.3}/{:.3}ms, {switches} heavy worker switches",
        samples.len(),
        samples.len() as f64 / elapsed.as_secs_f64(),
        samples.len(),
        ms(percentile(95)),
        ms(percentile(99)),
    );
}

#[test]
fn edf_and_affinity_stress_128_players_across_merge_and_split() {
    let defaults = AffinityTuning::default();
    exercise("EDF", SchedulerPolicy::Edf, defaults.clone());
    exercise(
        "Affinity default",
        SchedulerPolicy::Affinity,
        defaults.clone(),
    );
    exercise(
        "Affinity with 1ms steal delay and 250us task buffer",
        SchedulerPolicy::Affinity,
        AffinityTuning {
            steal_threshold_nanos: 1_000_000,
            run_tasks_buffer_nanos: 250_000,
            ..defaults
        },
    );
}
