//! Behavior spanning the regionizer, worker pool and task ticket sources.
use rustolia::queue::{Priority, QueueKind};
use rustolia::region::{ChunkPos, RegionState};
use rustolia::scheduler::{ScheduleError, Scheduler};
use rustolia::tick::TickRate;
use rustolia::ticket::{MAX_TICKET_LEVEL, UNLOADED};
use std::num::NonZeroUsize;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

const WEST: ChunkPos = ChunkPos::new(0, 0);
const BRIDGE: ChunkPos = ChunkPos::new(48, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);
const WAIT: Duration = Duration::from_secs(5);
const ONE: NonZeroUsize = NonZeroUsize::MIN;
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const LIMIT: NonZeroUsize = NonZeroUsize::new(16).unwrap();

fn slow() -> Scheduler {
    Scheduler::new(4, TickRate::from_config(0.001).unwrap())
}

#[test]
fn intermediate_dispatch_claims_the_owner_without_advancing_the_clock() {
    let world = slow();
    let executor = world
        .start(ONE, LIMIT, |_, _, _| unreachable!(), |_, _| unreachable!())
        .unwrap();
    let live = executor.handle();
    let (send, events) = mpsc::channel();
    let owner = live.clone();
    let east = live.clone();
    let pos = ChunkPos::new(-1, -1);
    let origin = ChunkPos::new(-16, -16);
    assert!(!live.owns(pos));
    let first = live
        .queue_or_execute(pos, Priority::High, move || {
            assert!(owner.owns(pos));
            assert!(owner.owns(origin));
            assert!(!owner.owns(EAST));
            assert_eq!(owner.ticket_level(pos), UNLOADED);
            assert_eq!(owner.ticket_level(origin), MAX_TICKET_LEVEL);
            let record = send.clone();
            assert!(
                owner
                    .queue_or_execute(pos, Priority::Idle, move || record.send(1).unwrap())
                    .unwrap()
                    .is_none()
            );
            send.send(2).unwrap();
            assert!(
                owner
                    .queue_or_execute(EAST, Priority::High, move || {
                        assert!(east.owns(EAST));
                        assert!(!east.owns(pos));
                        send.send(3).unwrap();
                    })
                    .unwrap()
                    .is_some()
            );
        })
        .unwrap()
        .unwrap();
    for expected in 1..=3 {
        assert_eq!(events.recv_timeout(WAIT).unwrap(), expected);
    }
    assert!(!first.cancel());
    assert_eq!(executor.shutdown().unwrap(), Default::default());
}

#[test]
fn world_chunk_work_runs_without_an_active_region() {
    let executor = slow()
        .start(TWO, LIMIT, |_, _, _| unreachable!(), |_, _| unreachable!())
        .unwrap();
    let live = executor.handle();
    let (send, receive) = mpsc::channel();
    let inner = live.clone();
    live.queue_world_task(move || {
        inner
            .queue_world_task(move || send.send(42).unwrap())
            .unwrap();
    })
    .unwrap();
    assert_eq!(receive.recv_timeout(WAIT).unwrap(), 42);
    assert_eq!(executor.shutdown().unwrap(), Default::default());
}

#[test]
fn priority_and_cancellation_survive_a_deferred_bridge_and_split() {
    let mut world = Scheduler::new(4, TickRate::new(1000.0).unwrap());
    let west = world.load(WEST).unwrap();
    world.load(EAST).unwrap();
    let (record, events) = mpsc::channel();
    let (send, handles) = mpsc::channel();
    world.run_ticks_with(2, ONE, |tick, live| {
        if tick.number != 1 {
            return;
        }
        assert_eq!(tick.region, west);
        // Work posted during the visitor must migrate before the next claim.
        let transient = live.load(BRIDGE).unwrap();
        assert_eq!(live.state(transient), RegionState::Transient);
        for (pos, n) in [(WEST, 0), (EAST, 1), (EAST, 2), (EAST, 3)] {
            let record = record.clone();
            let task = live
                .queue_task(pos, QueueKind::Chunk, Priority::Normal, move || {
                    record.send(n).unwrap()
                })
                .unwrap();
            if n == 2 {
                assert!(task.raise_priority(Priority::Highest));
            }
            if n == 3 {
                assert!(task.cancel());
            }
            send.send(task).unwrap();
        }
        live.unload(BRIDGE).unwrap();
    });
    assert_ne!(world.regions().owner(EAST), world.regions().owner(WEST));
    let actual: Vec<_> = events.try_iter().collect();
    assert_eq!(
        actual
            .iter()
            .copied()
            .filter(|&n| n != 0)
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(actual.len(), 3);
    assert!(handles.try_iter().all(|handle| handle.priority().is_none()));
}

#[test]
fn a_cancelled_task_frees_capacity_and_releases_its_hold_before_purge() {
    let mut world = Scheduler::new(4, TickRate::new(1000.0).unwrap());
    let (entered, started) = mpsc::channel();
    let (unblock, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let west = world.load(WEST).unwrap();
    let executor = world
        .start(
            ONE,
            ONE,
            move |tick, _, _| {
                if tick.region == west && tick.number == 1 {
                    entered.send(()).unwrap();
                    wait.lock().unwrap().recv_timeout(WAIT).unwrap();
                }
            },
            |_, _| {},
        )
        .unwrap();
    let live = executor.handle();
    started.recv_timeout(WAIT).unwrap();
    let task = live
        .queue_task(EAST, QueueKind::Tick, Priority::Normal, || unreachable!())
        .unwrap();
    assert_eq!(
        live.queue_task(WEST, QueueKind::Chunk, Priority::High, || {})
            .unwrap_err(),
        ScheduleError::QueueFull
    );
    assert!(task.cancel());
    let (ran, receive) = mpsc::channel();
    live.queue_task(EAST, QueueKind::Tick, Priority::Low, move || {
        ran.send(()).unwrap()
    })
    .unwrap();
    unblock.send(()).unwrap();
    receive.recv_timeout(WAIT).unwrap();
    let (done, complete) = mpsc::channel();
    let observe = live.clone();
    live.schedule(WEST, 3, None, move |_, _| {
        done.send(observe.ticket_level(EAST)).unwrap()
    })
    .unwrap();
    assert_eq!(complete.recv_timeout(WAIT).unwrap(), UNLOADED);
    executor.shutdown().unwrap();
}

#[test]
fn priority_task_failure_releases_claim_and_stops_other_workers() {
    let mut world = slow();
    let (send, receive) = mpsc::channel();
    world.queue_task(WEST, QueueKind::Tick, Priority::Normal, move || {
        send.send(()).unwrap();
        panic!("intermediate task failed")
    });
    let pending = world.queue_task(WEST, QueueKind::Chunk, Priority::Normal, || unreachable!());
    let executor = world.start(TWO, LIMIT, |_, _, _| {}, |_, _| {}).unwrap();
    receive.recv_timeout(WAIT).unwrap();
    assert!(executor.join().is_err());
    assert_eq!(pending.priority(), None);
}

#[test]
fn queued_region_data_is_borrowed_at_execution_and_keeps_the_tick_clock_still() {
    use rustolia::data::DataKey;
    let key = DataKey::new(|_| 0_u64, |from, to, _| *to += from, |_, _| {});
    let mut world = slow();
    let id = world.load(WEST).unwrap();
    *world.region_data_mut(id).unwrap().get_or_create(&key) = 5;
    let executor = world
        .start(TWO, LIMIT, |_, _, _| unreachable!(), |_, _| unreachable!())
        .unwrap();
    let live = executor.handle();
    let (send, receive) = mpsc::channel();
    for (index, kind) in [QueueKind::Tick, QueueKind::Chunk].into_iter().enumerate() {
        let key = key.clone();
        let record = send.clone();
        let owner = live.clone();
        live.queue_task_with_data(WEST, kind, Priority::Normal, move |mut data| {
            assert_eq!(owner.owner(WEST), Some(data.owner()));
            assert!(owner.owns(WEST));
            let count = data.get_or_create(&key);
            *count += 1;
            record.send(*count).unwrap();
        })
        .unwrap();
        assert_eq!(receive.recv_timeout(WAIT).unwrap(), 6 + index as u64);
    }
    assert_eq!(executor.shutdown().unwrap(), Default::default());
}

#[test]
fn queued_data_follows_the_target_across_region_migration() {
    use rustolia::data::DataKey;
    let mut world = Scheduler::new(4, TickRate::new(1000.).unwrap());
    let key = DataKey::new(
        |_| Vec::<ChunkPos>::new(),
        |from, to, _| to.extend(from),
        |from, children| {
            for pos in from {
                children.at(pos).unwrap().push(pos);
            }
        },
    );
    let west = world.load(WEST).unwrap();
    let east = world.load(EAST).unwrap();
    world
        .region_data_mut(west)
        .unwrap()
        .get_or_create(&key)
        .push(WEST);
    world
        .region_data_mut(east)
        .unwrap()
        .get_or_create(&key)
        .push(EAST);
    let (send, receive) = mpsc::channel();
    for pos in [WEST, EAST] {
        let key = key.clone();
        let record = send.clone();
        world.queue_task_with_data(pos, QueueKind::Tick, Priority::Normal, move |mut data| {
            let id = data.owner();
            let markers = data.get_or_create(&key);
            assert!(markers.contains(&pos));
            record.send((pos, id)).unwrap();
        });
    }
    world.load(BRIDGE).unwrap();
    let merged = world.regions().owner(WEST).unwrap();
    assert_eq!(world.regions().owner(EAST), Some(merged));
    world.run_ticks(1, ONE, |_| {});
    let mut observed: Vec<_> = receive.try_iter().collect();
    observed.sort_by_key(|(pos, _)| pos.x);
    assert_eq!(observed, [(WEST, merged), (EAST, merged)]);
}
