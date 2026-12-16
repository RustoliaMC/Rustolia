use rustolia::moonrise_paper::chunk::ChunkStatus;
use rustolia::region::{ChunkPos, RegionState};
use rustolia::scheduler::moonrise::{
    ChunkRequest, ChunkTaskError, MoonriseChunkExecutor, Priority, TaskStage,
};
use rustolia::scheduler::profiler::RegionProfiler;
use rustolia::scheduler::{Executor, ScheduleError, Scheduler, SchedulerPolicy};
use rustolia::tick::TickRate;
use std::collections::{BTreeSet, HashSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const ONE: NonZeroUsize = NonZeroUsize::MIN;
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const SIX: NonZeroUsize = NonZeroUsize::new(6).unwrap();
const LIMIT: NonZeroUsize = NonZeroUsize::new(64).unwrap();
const WAIT: Duration = Duration::from_secs(8);
const WEST: ChunkPos = ChunkPos::new(0, 0);
const BRIDGE: ChunkPos = ChunkPos::new(48, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);

#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let (open, _) = self
            .changed
            .wait_timeout_while(self.open.lock().unwrap(), WAIT, |open| !*open)
            .unwrap();
        assert!(*open, "test gate timed out");
    }

    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "condition timed out");
        thread::sleep(Duration::from_millis(1));
    }
}

fn exercise_policy(policy: SchedulerPolicy) -> (usize, usize, usize, Vec<i64>) {
    let pairs = [
        (WEST, BRIDGE, EAST),
        (
            ChunkPos::new(0, 192),
            ChunkPos::new(48, 192),
            ChunkPos::new(96, 192),
        ),
    ];
    let mut world = Scheduler::new(4, TickRate::new(40.0).unwrap());
    let mut original = Vec::new();
    for (west, _, east) in pairs {
        for pos in [west, east] {
            original.push((world.load(pos).unwrap(), pos));
        }
    }

    let first = Arc::new(Gate::default());
    let children = Arc::new(Gate::default());
    let owners = Arc::new(Mutex::new(HashSet::new()));
    let (entered, starts) = mpsc::channel();
    let (record, tasks) = mpsc::channel();
    let (global_task, global_tasks) = mpsc::channel();
    let executor = Executor::start_with_policy(
        world,
        SIX,
        LIMIT,
        policy,
        {
            let original = original.clone();
            let first = first.clone();
            let children = children.clone();
            let owners = owners.clone();
            move |tick, live, data| {
                assert_eq!(tick.region, data.owner());
                assert_eq!(live.state(tick.region), RegionState::Ticking);
                assert!(owners.lock().unwrap().insert(tick.region));
                entered.send((tick.region, tick.number)).unwrap();
                match tick.number {
                    1 => {
                        let pos = original
                            .iter()
                            .find(|(id, _)| *id == tick.region)
                            .unwrap()
                            .1;
                        first.wait();
                        let record = record.clone();
                        assert!(live.owns(pos));
                        live.schedule(pos, 1, None, move |_, tick| {
                            record.send((pos, tick.region, tick.number)).unwrap();
                        })
                        .unwrap();
                    }
                    2 => {
                        let &(_, bridge, _) = pairs
                            .iter()
                            .find(|(_, bridge, _)| live.owns(*bridge))
                            .unwrap();
                        live.unload(bridge).unwrap();
                    }
                    3 => children.wait(),
                    _ => {}
                }
                assert!(owners.lock().unwrap().remove(&tick.region));
            }
        },
        move |tick, live| {
            if tick.number == 1 {
                let global_task = global_task.clone();
                live.schedule_global(2, None, move |_, tick| {
                    global_task.send(tick.number).unwrap();
                })
                .unwrap();
            }
        },
    )
    .unwrap();
    let live = executor.handle();
    assert_eq!(live.policy(), policy);
    let first_claims: BTreeSet<_> = (0..4).map(|_| starts.recv_timeout(WAIT).unwrap()).collect();
    assert_eq!(
        first_claims,
        original.iter().map(|&(id, _)| (id, 1)).collect()
    );

    thread::scope(|scope| {
        for (_, bridge, _) in pairs {
            let live = &live;
            scope.spawn(move || {
                let id = live.load(bridge).unwrap();
                assert_eq!(live.state(id), RegionState::Transient);
            });
        }
    });
    first.release();

    // Both merges tick once, then all four children inherit that clock.
    let mut merged = BTreeSet::new();
    let mut split = BTreeSet::new();
    for _ in 0..6 {
        let (id, number) = starts.recv_timeout(WAIT).unwrap();
        match number {
            2 => assert!(merged.insert(id)),
            3 => assert!(split.insert(id)),
            _ => panic!("unexpected tick {number} for region {id}"),
        }
    }
    assert_eq!(merged.len(), 2);
    assert_eq!(split.len(), 4);
    for &(old, _) in &original {
        assert_eq!(live.state(old), RegionState::Dead);
    }

    let seen: BTreeSet<_> = (0..4).map(|_| tasks.recv_timeout(WAIT).unwrap()).collect();
    assert_eq!(seen.len(), 4);
    for (_, pos) in original {
        assert!(
            seen.iter()
                .any(|&(at, id, tick)| at == pos && merged.contains(&id) && tick == 2)
        );
    }
    assert_eq!(global_tasks.recv_timeout(WAIT).unwrap(), 3);

    let view = live.spark_snapshot().unwrap();
    let mut deadline_offsets = Vec::new();
    for (west, _, east) in pairs {
        let deadline = |pos| {
            let id = live.owner(pos).unwrap();
            assert!(split.contains(&id));
            view.world
                .regions
                .iter()
                .find(|r| r.id == id)
                .unwrap()
                .deadline_ns
        };
        deadline_offsets.push(deadline(east) - deadline(west));
    }
    live.request_stop();
    children.release();
    let stats = executor.join().unwrap();
    assert_eq!(stats.region_ticks, 10);
    assert!(owners.lock().unwrap().is_empty());
    assert!(starts.try_recv().is_err());
    assert!(tasks.try_recv().is_err());
    assert!(global_tasks.try_recv().is_err());
    (stats.region_ticks as usize, seen.len(), 1, deadline_offsets)
}

#[test]
fn every_policy_preserves_ownership_tasks_and_inherited_deadlines() {
    let edf = exercise_policy(SchedulerPolicy::Edf);
    assert_eq!(edf, (10, 4, 1, vec![0, 0]));
    assert_eq!(exercise_policy(SchedulerPolicy::Affinity), edf);
    assert_eq!(exercise_policy(SchedulerPolicy::WorkStealing), edf);
}

#[test]
fn resize_grows_and_retires_workers_with_claims_in_flight() {
    let mut world = Scheduler::new(4, TickRate::new(60.0).unwrap());
    let west = world.load(WEST).unwrap();
    let east = world.load(EAST).unwrap();
    let initial = Arc::new(Gate::default());
    let added = Arc::new(Gate::default());
    let (started, starts) = mpsc::channel();
    let executor = Executor::start_with_policy(
        world,
        TWO,
        LIMIT,
        SchedulerPolicy::WorkStealing,
        {
            let initial = initial.clone();
            let added = added.clone();
            move |tick, live, _| {
                if tick.number == 1 {
                    started.send((tick.region, thread::current().id())).unwrap();
                    if [west, east].contains(&tick.region) {
                        initial.wait();
                    } else {
                        added.wait();
                    }
                    assert_eq!(live.state(tick.region), RegionState::Ticking);
                } else if tick.number == 2 && live.owns(BRIDGE) {
                    live.unload(BRIDGE).unwrap();
                }
            }
        },
        |_, _| {},
    )
    .unwrap();
    let live = executor.handle();
    let mut threads = HashSet::new();
    for _ in 0..2 {
        assert!(threads.insert(starts.recv_timeout(WAIT).unwrap().1));
    }
    let transient = live.load(BRIDGE).unwrap();
    assert_eq!(live.state(transient), RegionState::Transient);
    live.resize_workers(SIX).unwrap();
    for i in 1..=4 {
        live.load(ChunkPos::new(i * 192, 192)).unwrap();
    }
    let mut extra = Vec::new();
    for _ in 0..4 {
        let (id, thread) = starts.recv_timeout(WAIT).unwrap();
        assert!(threads.insert(thread));
        extra.push(id);
    }
    assert_eq!(live.spark_snapshot().unwrap().worker_count, 6);

    executor.resize(TWO).unwrap();
    assert_eq!(live.worker_count(), 2);
    assert!(
        extra
            .iter()
            .all(|&id| live.state(id) == RegionState::Ticking)
    );
    initial.release();
    added.release();
    until(|| {
        let ids = (live.owner(WEST)?, live.owner(EAST)?);
        (ids.0 != ids.1 && ![west, east].contains(&ids.0) && ![west, east].contains(&ids.1))
            .then_some(())
    });
    executor.check_health().unwrap();
    assert!(executor.shutdown().unwrap().region_ticks >= 7);
    assert_eq!(live.worker_count(), 0);
    assert!(live.resize_workers(SIX).is_err());
}

#[test]
fn moonrise_prioritizes_cancels_and_delivers_on_the_current_owner() {
    let mut world = Scheduler::default();
    world.load(WEST).unwrap();
    world.load(EAST).unwrap();
    world.load(BRIDGE).unwrap();
    let executor = world.start(TWO, LIMIT, |_, _, _| {}, |_, _| {}).unwrap();
    let live = executor.handle();
    let original = live.owner(EAST).unwrap();
    let pool = MoonriseChunkExecutor::start(&live, ONE, NonZeroUsize::new(11).unwrap()).unwrap();
    let blocker = Arc::new(Gate::default());
    let (claim, claimed) = mpsc::channel();
    let (finished, results) = mpsc::channel();
    let (start, order) = mpsc::channel();

    let submit = |i, priority| {
        let live = live.clone();
        let start = start.clone();
        let blocker = blocker.clone();
        let claim = claim.clone();
        let finished = finished.clone();
        pool.submit(
            ChunkRequest {
                chunk: EAST,
                target: ChunkStatus::Light,
                priority,
            },
            move |job| {
                if i == 9 {
                    claim.send(()).unwrap();
                    blocker.wait();
                    assert!(job.is_cancelled());
                } else {
                    assert_ne!(i, 10, "cancelled chunk job ran");
                    start.send(i).unwrap();
                }
                Ok(i)
            },
            move |owner, result| {
                assert!(live.owns(EAST));
                assert_eq!(live.owner(EAST), Some(owner.owner()));
                finished.send((i, owner.owner(), result)).unwrap();
            },
        )
    };

    let running = submit(9, Priority::Normal).unwrap();
    claimed.recv_timeout(WAIT).unwrap();
    assert_eq!(running.stage(), TaskStage::Running);
    assert_eq!(
        pool.poll_watchdog(Instant::now() + Duration::from_secs(6))
            .len(),
        1
    );
    let promoted = submit(0, Priority::Idle).unwrap();
    for (i, priority) in [
        Priority::Highest,
        Priority::Higher,
        Priority::High,
        Priority::Normal,
        Priority::Low,
        Priority::Lower,
        Priority::Lowest,
        Priority::Idle,
    ]
    .into_iter()
    .enumerate()
    {
        submit(i + 1, priority).unwrap();
    }
    let cancelled = submit(10, Priority::Idle).unwrap();
    assert!(matches!(
        submit(11, Priority::Blocking),
        Err(ScheduleError::QueueFull)
    ));
    assert!(promoted.raise_priority(Priority::Blocking));
    assert!(!promoted.raise_priority(Priority::Normal));

    live.unload(BRIDGE).unwrap();
    let new_owner = until(|| live.owner(EAST).filter(|&id| id != original));
    assert!(cancelled.cancel());
    assert_eq!(cancelled.stage(), TaskStage::Cancelled);
    assert!(!cancelled.cancel());
    assert!(running.raise_priority(Priority::Highest));
    assert!(running.cancel());
    assert!(!running.cancel());
    blocker.release();

    for i in 0..=8 {
        assert_eq!(order.recv_timeout(WAIT).unwrap(), i);
    }
    let mut observed: Vec<_> = (0..11)
        .map(|_| results.recv_timeout(WAIT).unwrap())
        .collect();
    observed.sort_by_key(|item| item.0);
    for (i, owner, result) in observed {
        assert_eq!(owner, new_owner);
        assert_eq!(
            result,
            if i >= 9 {
                Err(ChunkTaskError::Cancelled)
            } else {
                Ok(i)
            }
        );
    }
    assert_eq!(running.stage(), TaskStage::Cancelled);
    assert_eq!(promoted.stage(), TaskStage::Complete);
    pool.shutdown();
    assert!(results.try_recv().is_err());
    executor.shutdown().unwrap();
}

#[test]
fn canvas_profiler_samples_real_region_and_spark_world_data() {
    let mut world = Scheduler::new(4, TickRate::new(100.0).unwrap());
    let west = world.load(WEST).unwrap();
    let executor = Executor::start_with_policy(
        world,
        TWO,
        LIMIT,
        SchedulerPolicy::Affinity,
        |_, _, _| thread::sleep(Duration::from_millis(2)),
        |_, _| {},
    )
    .unwrap();
    let live = executor.handle();
    let profiler = RegionProfiler::default();
    let snapshot = until(|| {
        let snapshot = profiler.snapshot(&live)?;
        (snapshot.stats.region_ticks >= 3 && snapshot.global_tps.is_some()).then_some(snapshot)
    });
    assert_eq!(snapshot.policy, SchedulerPolicy::Affinity);
    assert_eq!(snapshot.worker_count, 2);
    assert_eq!(snapshot.workers.len(), 2);
    assert!(
        snapshot
            .workers
            .iter()
            .all(|worker| worker.group == "Folia Region Scheduler Thread")
    );
    assert!(snapshot.global_tps.unwrap() > 0.0);
    assert_eq!(snapshot.target_tps, 100.0);
    assert!(!snapshot.stopped);
    assert_eq!(snapshot.world.regions.len(), 1);
    let region = &snapshot.world.regions[0];
    assert_eq!(region.id, west);
    assert!(region.chunks.iter().any(|chunk| {
        chunk.x == WEST.x && chunk.z == WEST.z && chunk.folia_region_id() == west as i64
    }));
    assert_eq!(snapshot.world.chunks, region.chunks.len());
    let metrics = region.metrics.unwrap();
    assert!(metrics.tps > 0.0 && metrics.mspt >= 1.0);
    assert!(metrics.utilisation > 0.0 && metrics.utilisation <= 1.0);
    assert_eq!(metrics.rate, 100.0);
    executor.shutdown().unwrap();
}

#[test]
fn moonrise_runs_ported_chunk_generation_and_lighting_before_owner_delivery() {
    use rustolia::moonrise_paper::ChunkPos as MoonrisePos;
    use rustolia::moonrise_paper::chunk_tasks::{ChunkBackend, ChunkUpgradeGenericStatusTask};

    struct Backend;
    struct Chunk {
        status: ChunkStatus,
        lit: bool,
    }

    impl ChunkBackend for Backend {
        type Chunk = Chunk;

        fn load_chunk(
            &mut self,
            _: MoonrisePos,
            _: Priority,
        ) -> Result<Option<Chunk>, ChunkTaskError> {
            Ok(None)
        }

        fn load_poi_data(&mut self, _: MoonrisePos, _: Priority) -> Result<(), ChunkTaskError> {
            Ok(())
        }

        fn load_entity_data(&mut self, _: MoonrisePos, _: Priority) -> Result<(), ChunkTaskError> {
            Ok(())
        }

        fn empty_chunk(&mut self, _: MoonrisePos) -> Chunk {
            Chunk {
                status: ChunkStatus::Empty,
                lit: false,
            }
        }

        fn persisted_status(&self, chunk: &Chunk) -> ChunkStatus {
            chunk.status
        }

        fn light_correct(&self, chunk: &Chunk) -> bool {
            chunk.lit
        }

        fn set_light_correct(&mut self, chunk: &mut Chunk, correct: bool) {
            chunk.lit = correct;
        }

        fn set_persisted_status(&mut self, chunk: &mut Chunk, status: ChunkStatus) {
            chunk.status = status;
        }

        fn upgrade(
            &mut self,
            _: &mut Chunk,
            task: &ChunkUpgradeGenericStatusTask,
            _: &[(MoonrisePos, &Chunk)],
        ) -> Result<(), ChunkTaskError> {
            assert!(task.generating);
            assert_eq!(task.priority, Priority::High);
            Ok(())
        }

        fn light(
            &mut self,
            _: MoonrisePos,
            _: &mut Chunk,
            reuse: bool,
        ) -> Result<(), ChunkTaskError> {
            assert!(!reuse);
            Ok(())
        }

        fn check_light_edges(
            &mut self,
            _: MoonrisePos,
            _: &mut Chunk,
        ) -> Result<(), ChunkTaskError> {
            unreachable!()
        }

        fn promote_full(&mut self, _: MoonrisePos, _: &mut Chunk) -> Result<(), ChunkTaskError> {
            unreachable!()
        }
    }

    let executor = Scheduler::default()
        .start(TWO, LIMIT, |_, _, _| {}, |_, _| {})
        .unwrap();
    let live = executor.handle();
    let pool = MoonriseChunkExecutor::start(&live, ONE, TWO).unwrap();
    let (result, results) = mpsc::channel();
    let observe = live.clone();
    pool.submit_progression(
        ChunkRequest {
            chunk: WEST,
            target: ChunkStatus::Light,
            priority: Priority::High,
        },
        Backend,
        true,
        move |data, loaded| {
            assert!(observe.owns(WEST));
            assert_eq!(observe.owner(WEST), Some(data.owner()));
            let loaded = loaded.unwrap();
            result.send((loaded.status, loaded.lit)).unwrap();
        },
    )
    .unwrap();
    assert_eq!(
        results.recv_timeout(WAIT).unwrap(),
        (ChunkStatus::Light, true)
    );

    let (result, results) = mpsc::channel();
    pool.submit_load(EAST, Priority::Normal, Backend, false, move |_, loaded| {
        assert!(live.owns(EAST));
        result.send(loaded.err()).unwrap();
    })
    .unwrap();
    assert_eq!(
        results.recv_timeout(WAIT).unwrap(),
        Some(ChunkTaskError::MissingChunk)
    );
    pool.shutdown();
    executor.shutdown().unwrap();
}
