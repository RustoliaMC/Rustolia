use rustolia::region::{ChunkPos, RegionError, RegionState};
use rustolia::scheduler::{ScheduleError, Scheduler};
use rustolia::task::ExecutionState;
use rustolia::tick::{Action, TickRate};
use rustolia::ticket::{MAX_TICKET_LEVEL, UNLOADED};
use std::num::NonZeroUsize;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

const WORKERS: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const LIMIT: NonZeroUsize = NonZeroUsize::new(16).unwrap();
const WEST: ChunkPos = ChunkPos::new(0, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);
const WAIT: Duration = Duration::from_secs(5);

fn world() -> Scheduler {
    Scheduler::new(4, TickRate::new(1_000.0).unwrap())
}

#[test]
fn global_clock_runs_without_regions_and_drains_tasks_while_frozen() {
    let (event, events) = mpsc::channel();
    let executor = world()
        .start(
            WORKERS,
            LIMIT,
            |_, _, _| unreachable!(),
            move |tick, live| {
                event
                    .send(("visit", tick.number, tick.runs_game_elements))
                    .unwrap();
                let control = live.global_control().unwrap();
                match tick.number {
                    1 => {
                        control.post(Action::Pause).unwrap();
                        let event = event.clone();
                        live.schedule_global(1, Some(1), move |task, next| {
                            event
                                .send(("task", next.number, next.runs_game_elements))
                                .unwrap();
                            if next.number == 3 {
                                task.cancel();
                            }
                        })
                        .unwrap();
                    }
                    2 => {
                        control.post(Action::Play).unwrap();
                        live.set_rate(TickRate::new(500.0).unwrap()).unwrap();
                    }
                    3 => assert_eq!(tick.start.interval_ns, 2_000_000),
                    4 => live.request_stop(),
                    _ => unreachable!(),
                }
            },
        )
        .unwrap();
    let stats = executor.join().unwrap();
    assert_eq!(stats.global_ticks, 4);
    assert_eq!(stats.region_ticks, 0);
    assert!(stats.game_time >= 3);
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [
            ("visit", 1, true),
            ("task", 2, false),
            ("visit", 2, false),
            ("task", 3, true),
            ("visit", 3, true),
            ("visit", 4, true)
        ]
    );
}

#[test]
fn external_producers_can_submit_while_a_region_is_blocked() {
    let (entered, started) = mpsc::channel();
    let (unblock, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let executor = world()
        .start(
            WORKERS,
            LIMIT,
            move |tick, live, data| {
                assert_eq!(data.owner(), tick.region);
                if live.owner(WEST) == Some(tick.region) && tick.number == 1 {
                    entered.send(tick.region).unwrap();
                    wait.lock().unwrap().recv_timeout(WAIT).unwrap();
                }
            },
            |_, _| {},
        )
        .unwrap();
    let live = executor.handle();
    let west = live.load(WEST).unwrap();
    assert_eq!(started.recv_timeout(WAIT).unwrap(), west);
    assert_eq!(live.state(west), RegionState::Ticking);
    live.control(WEST).unwrap().post(Action::Pause).unwrap();
    let (record, events) = mpsc::channel();
    let event = record.clone();
    live.schedule(WEST, 1, None, move |_, tick| {
        event
            .send(("west", tick.number, tick.runs_game_elements))
            .unwrap();
    })
    .unwrap();
    let producer = live.clone();
    let before = live.stats().global_ticks;
    live.schedule_global(2, None, move |_, tick| {
        record.send(("global", tick.number, true)).unwrap();
        let event = record.clone();
        producer
            .schedule(EAST, 1, None, move |_, tick| {
                event
                    .send(("east", tick.number, tick.runs_game_elements))
                    .unwrap();
            })
            .unwrap();
    })
    .unwrap();
    let (source, tick, _) = events.recv_timeout(WAIT).unwrap();
    assert_eq!(source, "global");
    assert!(tick >= before as i64 + 2);
    assert_eq!(events.recv_timeout(WAIT).unwrap(), ("east", 1, true));
    unblock.send(()).unwrap();
    assert_eq!(events.recv_timeout(WAIT).unwrap(), ("west", 2, false));
    let stats = executor.shutdown().unwrap();
    assert!(stats.region_ticks >= 3);
    assert_eq!(live.stats(), stats);
    assert_eq!(live.state(west), RegionState::Dead);
}

#[test]
fn capacity_is_independent_and_shutdown_wakes_sleepers_and_drops_captures() {
    // Would wait nearly 17 minutes for a tick if shutdown didn't wake the pool.
    let slow = Scheduler::new(4, TickRate::from_config(0.001).unwrap());
    let executor = slow
        .start(
            WORKERS,
            NonZeroUsize::MIN,
            |_, _, _| unreachable!(),
            |_, _| unreachable!(),
        )
        .unwrap();
    let live = executor.handle();
    let captured = live.clone();
    let first = live
        .schedule(WEST, 1, None, move |_, _| captured.request_stop())
        .unwrap();
    let captured = live.clone();
    let second = live
        .schedule_global(1, None, move |_, _| captured.request_stop())
        .unwrap();
    assert_eq!(
        live.schedule(EAST, 1, None, |_, _| {}).err(),
        Some(ScheduleError::QueueFull)
    );
    assert!(live.owner(EAST).is_none());
    assert_eq!(
        live.schedule_global(1, None, |_, _| {}).err(),
        Some(ScheduleError::QueueFull)
    );
    let region = live.control(WEST).unwrap();
    let global = live.global_control().unwrap();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || send.send(executor.shutdown().unwrap()).unwrap());
    assert_eq!(receive.recv_timeout(WAIT).unwrap(), Default::default());
    assert!(live.is_stopped());
    for handle in [first, second] {
        assert_eq!(handle.execution_state(), ExecutionState::Cancelled);
    }
    for control in [global, region] {
        assert!(control.post(Action::Pause).is_err());
    }
    assert_eq!(live.load(WEST), Err(RegionError::Stopped));
    assert_eq!(
        live.add_ticket(WEST, 1, MAX_TICKET_LEVEL, 0),
        Err(RegionError::Stopped)
    );
    assert_eq!(live.ticket_level(WEST), UNLOADED);
    assert_eq!(
        live.schedule(WEST, 1, None, |_, _| {}).err(),
        Some(ScheduleError::Stopped)
    );
    assert_eq!(
        live.schedule_global(1, None, |_, _| {}).err(),
        Some(ScheduleError::Stopped)
    );
    assert_eq!(std::sync::Arc::strong_count(&live), 1);
}

#[test]
fn stop_drains_claims_and_cancels_pending_tasks_during_a_deferred_merge() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    let east = world.load(EAST).unwrap();
    let (entered, started) = mpsc::channel();
    let (unblock, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let executor = world
        .start(
            WORKERS,
            LIMIT,
            move |tick, _, _| {
                entered.send(tick.region).unwrap();
                wait.lock().unwrap().recv_timeout(WAIT).unwrap();
            },
            |_, _| {},
        )
        .unwrap();
    let live = executor.handle();
    let mut active = [
        started.recv_timeout(WAIT).unwrap(),
        started.recv_timeout(WAIT).unwrap(),
    ];
    active.sort();
    assert_eq!(active, [west, east]);
    let bridge = ChunkPos::new(48, 0);
    assert!(live.add_ticket(bridge, 1, MAX_TICKET_LEVEL, 1).unwrap());
    assert_eq!(
        live.state(live.owner(bridge).unwrap()),
        RegionState::Transient
    );
    let pending = [WEST, bridge, EAST].map(|pos| live.schedule(pos, 1, None, |_, _| {}).unwrap());
    executor.request_stop();
    assert_eq!(live.unload(WEST), Err(RegionError::Stopped));
    assert_eq!(
        live.schedule(EAST, 1, None, |_, _| {}).err(),
        Some(ScheduleError::Stopped)
    );
    for _ in 0..2 {
        unblock.send(()).unwrap();
    }
    assert_eq!(executor.join().unwrap().region_ticks, 2);
    for task in pending {
        assert!(task.is_cancelled());
    }
}

#[test]
fn visitor_failure_stops_every_worker_and_releases_outstanding_tasks() {
    for global_fails in [false, true] {
        let mut world = world();
        let pending = world.schedule(WEST, 1000, None, |_, _| {}).unwrap();
        let executor = world
            .start(
                WORKERS,
                LIMIT,
                move |_, _, _| assert!(global_fails, "region failed"),
                move |_, _| assert!(!global_fails, "global failed"),
            )
            .unwrap();
        let live = executor.handle();
        let payload = executor.join().unwrap_err();
        assert_eq!(
            payload.downcast_ref::<&str>().copied(),
            Some(if global_fails {
                "global failed"
            } else {
                "region failed"
            })
        );
        assert!(live.is_stopped());
        assert!(pending.is_cancelled());
    }
}

#[test]
fn startup_rejects_an_over_capacity_world_without_executing_callbacks() {
    let mut world = world();
    let tasks = [WEST, EAST].map(|pos| world.schedule(pos, 1, None, |_, _| {}).unwrap());
    let error = world
        .start(WORKERS, NonZeroUsize::MIN, |_, _, _| {}, |_, _| {})
        .err()
        .unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(tasks.into_iter().all(|task| task.is_cancelled()));
}

#[test]
fn dropping_the_supervisor_cancels_queued_work_even_with_a_live_handle() {
    let executor = world()
        .start(WORKERS, LIMIT, |_, _, _| {}, |_, _| {})
        .unwrap();
    let live = executor.handle();
    let global = live.schedule_global(i64::MAX, None, |_, _| {}).unwrap();
    let local = live.schedule(EAST, i64::MAX, None, |_, _| {}).unwrap();
    drop(executor);
    assert!(global.is_cancelled() && local.is_cancelled());
    assert!(live.is_stopped());
    assert_eq!(live.owner(EAST), None);
}
