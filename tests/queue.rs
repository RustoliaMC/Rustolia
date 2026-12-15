use rustolia::queue::{Priority::*, QueueKind::*, RegionQueue};
use rustolia::region::{ChunkPos, Regionizer};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;

const WEST: ChunkPos = ChunkPos::new(-1, -1);
const EAST: ChunkPos = ChunkPos::new(95, -1);

#[test]
fn returning_to_the_original_priority_preserves_fifo() {
    let queue = RegionQueue::default();
    let (log, events) = mpsc::channel();
    let submit = |name| {
        let log = log.clone();
        queue.push(WEST, Tick, Normal, move || log.send(name).unwrap(), || {})
    };
    let first = submit("first");
    let second = submit("second");
    assert!(!first.raise_priority(Normal));
    assert!(first.raise_priority(Highest));
    assert!(first.lower_priority(Normal));
    assert_eq!(queue.scheduled(Tick), 4);
    assert!(queue.execute(Tick));
    assert_eq!(first.priority(), None);
    assert!(!first.set_priority(Blocking));
    assert!(!first.cancel());
    assert_eq!(queue.scheduled(Tick), 2);
    assert!(second.lower_priority(Idle));
    assert!(queue.execute(Tick));
    assert!(!queue.has_tasks());
    assert_eq!(events.try_iter().collect::<Vec<_>>(), ["first", "second"]);
}

#[test]
fn drain_snapshots_local_budgets_and_alternates_global_work() {
    let queue = RegionQueue::default();
    let (log, events) = mpsc::channel();
    let nested = queue.clone();
    let outer = log.clone();
    queue.push(
        WEST,
        Tick,
        Normal,
        move || {
            outer.send("outer").unwrap();
            let tick = outer.clone();
            nested.push(
                WEST,
                Tick,
                High,
                move || tick.send("inner tick").unwrap(),
                || {},
            );
            nested.push(
                WEST,
                Chunk,
                High,
                move || outer.send("inner chunk").unwrap(),
                || {},
            );
        },
        || {},
    );
    for (kind, name) in [(Chunk, "chunk"), (Tick, "tick")] {
        let log = log.clone();
        queue.push(WEST, kind, Low, move || log.send(name).unwrap(), || {});
    }
    let mut global = ["a", "b", "c"].into_iter();
    queue.drain(|| global.next().is_some_and(|name| log.send(name).is_ok()));
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        ["outer", "inner chunk", "a", "inner tick", "b", "c"]
    );
    assert_eq!(queue.scheduled(Tick), 1);
    assert_eq!(queue.scheduled(Chunk), 1);
    queue.drain(|| false);
    assert_eq!(events.try_iter().collect::<Vec<_>>(), ["tick", "chunk"]);
}

#[test]
fn cancellation_releases_the_hold_before_polling_or_splitting() {
    let queue = RegionQueue::default();
    let (send, released) = mpsc::channel();
    let cancelled = queue.push(
        WEST,
        Tick,
        Low,
        || unreachable!(),
        move || send.send(()).unwrap(),
    );
    assert!(cancelled.set_priority(Idle));
    assert!(cancelled.cancel());
    assert!(!cancelled.cancel());
    assert_eq!(released.try_iter().count(), 1);
    assert_eq!(queue.scheduled(Tick), 2);
    assert!(queue.split(&Regionizer::default()).is_empty());
}

#[test]
fn running_task_cannot_be_cancelled_or_reprioritized() {
    let queue = RegionQueue::default();
    let gate = Arc::new(Barrier::new(2));
    let worker = gate.clone();
    let (send, released) = mpsc::channel();
    let task = queue.push(
        WEST,
        Chunk,
        High,
        move || {
            worker.wait();
            worker.wait();
        },
        move || send.send(()).unwrap(),
    );
    thread::scope(|scope| {
        scope.spawn(|| assert!(queue.execute(Chunk)));
        gate.wait();
        let state = (task.priority(), task.cancel(), task.lower_priority(Low));
        let held = released.try_recv().is_err();
        gate.wait();
        assert_eq!(state, (None, false, false));
        assert!(held);
    });
    assert_eq!(released.try_iter().count(), 1);
}

#[test]
fn priority_changes_racing_with_migrations_still_execute_once_on_each_owner() {
    let mut map = Regionizer::default();
    map.add_chunk(WEST).unwrap();
    map.add_chunk(EAST).unwrap();
    let mut queue = RegionQueue::default();
    let (log, events) = mpsc::channel();
    let first = log.clone();
    let task = queue.push(WEST, Tick, Normal, move || first.send(WEST).unwrap(), || {});
    queue.push(EAST, Tick, Normal, move || log.send(EAST).unwrap(), || {});
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        scope.spawn(|| {
            barrier.wait();
            for _ in 0..128 {
                assert!(task.raise_priority(Blocking));
                assert!(task.lower_priority(Idle));
            }
        });
        barrier.wait();
        for _ in 0..16 {
            let mut regions = queue.clone().split(&map);
            queue = regions.remove(&map.owner(EAST).unwrap()).unwrap();
            queue.merge(regions.remove(&map.owner(WEST).unwrap()).unwrap());
        }
    });
    let children = queue.split(&map);
    assert!(task.raise_priority(Highest));
    for chunk in [EAST, WEST] {
        let child = &children[&map.owner(chunk).unwrap()];
        child.drain(|| false);
        assert_eq!(events.try_iter().collect::<Vec<_>>(), [chunk]);
        assert!(!child.has_tasks());
    }
}

#[test]
fn shutdown_and_unwinding_release_captures_and_hooks_outside_locks() {
    let queue = RegionQueue::default();
    let released = Arc::new(AtomicUsize::new(0));
    let hook = || {
        let count = released.clone();
        move || {
            count.fetch_add(1, Ordering::SeqCst);
        }
    };
    let failed = queue.push(WEST, Tick, High, || panic!("task failed"), hook());
    assert!(catch_unwind(AssertUnwindSafe(|| queue.execute(Tick))).is_err());
    assert_eq!(failed.priority(), None);
    assert_eq!(released.load(Ordering::SeqCst), 1);

    let captured = queue.clone();
    let stopped = queue.push(
        WEST,
        Chunk,
        Normal,
        || unreachable!(),
        move || {
            assert!(!captured.has_tasks());
        },
    );
    assert!(stopped.set_priority(Blocking));
    queue.close();
    assert!(!stopped.cancel());
    let rejected = queue.push(EAST, Tick, Low, || unreachable!(), hook());
    assert_eq!(rejected.priority(), None);
    assert_eq!(released.load(Ordering::SeqCst), 2);

    let owner = RegionQueue::default();
    let abandoned = owner.push(WEST, Tick, Normal, || unreachable!(), hook());
    drop(owner);
    assert!(!abandoned.cancel());
    assert_eq!(released.load(Ordering::SeqCst), 3);
}
