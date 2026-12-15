use rustolia::region::ChunkPos;
use rustolia::scheduler::{ScheduleError, Scheduler};
use rustolia::task::ExecutionState;
use rustolia::tick::{Action, TickRate};
use rustolia::ticket::{MAX_TICKET_LEVEL, UNLOADED};
use std::num::NonZeroUsize;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

const WEST: ChunkPos = ChunkPos::new(0, 0);
const BRIDGE: ChunkPos = ChunkPos::new(48, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const LIMIT: NonZeroUsize = NonZeroUsize::new(16).unwrap();
const WAIT: Duration = Duration::from_secs(5);

fn world() -> Scheduler {
    Scheduler::new(4, TickRate::new(1000.0).unwrap())
}

#[test]
fn retiring_from_an_entity_task_drains_pending_callbacks_on_the_owner() {
    let mut world = world();
    let entity = world.spawn_entity(EAST, LIMIT);
    let owner = world.regions().owner(EAST).unwrap();
    world.control(EAST).unwrap().post(Action::Pause).unwrap();
    let (record, events) = mpsc::channel();
    let location = record.clone();
    world
        .schedule(EAST, 1, None, move |_, _| {
            location
                .send(("location", std::thread::current().id()))
                .unwrap()
        })
        .unwrap();
    let retire = entity.clone();
    let first = record.clone();
    entity
        .add(
            1,
            None,
            move |_, tick| {
                assert_eq!(tick.region.region, owner);
                assert!(!tick.region.runs_game_elements);
                first.send(("run", std::thread::current().id())).unwrap();
                assert!(retire.request_retire());
                first.send(("after", std::thread::current().id())).unwrap();
            },
            None,
        )
        .unwrap();
    let pending = [1, 40].map(|delay| {
        let record = record.clone();
        entity
            .add(
                delay,
                None,
                |_, _| panic!("retired task ran"),
                Some(Box::new(move || {
                    record
                        .send(("retire", std::thread::current().id()))
                        .unwrap();
                })),
            )
            .unwrap()
    });
    world.run_ticks(1, TWO, |_| {
        record.send(("visit", std::thread::current().id())).unwrap()
    });
    let events: Vec<_> = events.try_iter().collect();
    assert_eq!(
        events.iter().map(|event| event.0).collect::<Vec<_>>(),
        ["location", "run", "retire", "retire", "after", "visit"]
    );
    assert!(events.iter().all(|e| e.1 == events[0].1));
    assert!(
        pending
            .iter()
            .all(|task| task.execution_state() == ExecutionState::Cancelled)
    );
    assert!(entity.is_retired());
    assert_eq!(
        entity.add(1, None, |_, _| {}, None).err(),
        Some(ScheduleError::Stopped)
    );
    assert_eq!(world.ticket_level(EAST), MAX_TICKET_LEVEL);
    world.control(EAST).unwrap().post(Action::Play).unwrap();
    world.run_ticks(1, TWO, |_| {});
    assert_eq!(world.regions().owner(EAST), None);
}

#[test]
fn an_in_flight_destination_receives_interrupted_and_future_tasks_once() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    let east = world.load(EAST).unwrap();
    let entity = world.spawn_entity(WEST, LIMIT);
    let (arrive, arrived) = mpsc::channel();
    let (resume, waiting) = mpsc::channel();
    let (arrived, waiting) = (Mutex::new(arrived), Mutex::new(waiting));
    let moved = entity.clone();
    let (record, events) = mpsc::channel();
    for (name, delay) in [("move", 1), ("interrupted", 1), ("later", 3)] {
        let record = record.clone();
        let moving = entity.clone();
        entity
            .add(
                delay,
                None,
                move |_, tick| {
                    record
                        .send((
                            name,
                            tick.chunk,
                            tick.number,
                            tick.region.region,
                            tick.region.number,
                        ))
                        .unwrap();
                    if name == "move" {
                        assert!(moving.request_move(EAST));
                    }
                },
                None,
            )
            .unwrap();
    }
    world.run_ticks_with(4, TWO, |tick, live| {
        if tick.region == east && tick.number == 1 {
            arrive.send(()).unwrap();
            waiting.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
        if tick.region == west && tick.number == 1 {
            arrived.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
        if tick.region == west && tick.number == 2 {
            assert_eq!(moved.chunk(), EAST);
            assert!(!live.owns(EAST));
            resume.send(()).unwrap();
        }
    });
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [
            ("move", WEST, 1, west, 1),
            ("interrupted", EAST, 2, east, 2),
            ("later", EAST, 3, east, 3),
        ]
    );
}

#[test]
fn entity_clock_stays_local_across_unequal_region_clocks_merge_and_split() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    world.run_ticks(5, TWO, |_| {});
    let entity = world.spawn_entity(EAST, LIMIT);
    let (send, receive) = mpsc::channel();
    entity
        .add(3, None, move |_, tick| send.send(tick).unwrap(), None)
        .unwrap();
    assert_eq!(world.load(BRIDGE).unwrap(), west);
    world.unload(BRIDGE).unwrap();
    world.run_ticks(3, TWO, |_| {});
    let tick = receive.try_recv().unwrap();
    assert_eq!(tick.number, 3);
    assert_eq!(tick.region.number, 8);
    assert_eq!(world.regions().owner(EAST), Some(tick.region.region));
    assert_ne!(tick.region.region, west);
    assert!(entity.request_move(WEST));
    world.run_ticks(1, TWO, |_| {});
    assert_eq!(world.ticket_level(EAST), UNLOADED);
    assert_eq!(entity.chunk(), WEST);
    assert!(entity.request_retire());
    world.run_ticks(1, TWO, |_| {});
    assert_eq!(world.ticket_level(WEST), MAX_TICKET_LEVEL);
}

#[test]
fn shutdown_cancels_pending_entity_tasks_and_breaks_capture_cycles() {
    let executor = world().start(TWO, LIMIT, |_, _, _| {}, |_, _| {}).unwrap();
    let live = executor.handle();
    let entity = live.spawn_entity(EAST, LIMIT).unwrap();
    let capture = live.clone();
    let task = entity
        .add(
            i64::MAX,
            None,
            move |_, _| capture.request_stop(),
            Some(Box::new(|| panic!("shutdown is not retirement"))),
        )
        .unwrap();
    executor.shutdown().unwrap();
    assert!(entity.is_retired());
    assert!(task.is_cancelled());
    assert_eq!(std::sync::Arc::strong_count(&live), 1);
}
