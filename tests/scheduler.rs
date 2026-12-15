use rustolia::region::{ChunkPos, RegionError};
use rustolia::scheduler::{ScheduleError, Scheduler};
use rustolia::task::{CancelledState, ExecutionState};
use rustolia::tick::{Action, TickRate};
use std::num::NonZeroUsize;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

const WORKERS: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const WEST: ChunkPos = ChunkPos::new(0, 0);
const BRIDGE: ChunkPos = ChunkPos::new(48, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);

fn world() -> Scheduler {
    Scheduler::new(4, TickRate::new(1_000.0).unwrap())
}

#[test]
fn a_blocked_region_does_not_block_another_regions_next_tick() {
    let mut world = world();
    let slow = world.load(WEST).unwrap();
    let fast = world.load(EAST).unwrap();
    let (send, receive) = mpsc::channel();
    let receive = Mutex::new(receive);
    world.run_ticks(3, WORKERS, |tick| {
        if tick.region == slow && tick.number == 1 {
            // A global tick barrier would deadlock here. Bound the wait so
            // that a regression fails this test instead of hanging CI.
            receive
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
        }
        if tick.region == fast && tick.number == 3 {
            send.send(()).unwrap();
        }
    });
    assert_eq!(world.current_tick(slow), Some(3));
    assert_eq!(world.current_tick(fast), Some(3));
}

#[test]
fn deadlines_survive_merge_and_split_with_different_local_clocks() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    world.run_ticks(3, WORKERS, |_| {});
    let east = world.load(EAST).unwrap();
    let old_west = world.control(WEST).unwrap();
    let old_east = world.control(EAST).unwrap();
    assert_eq!(world.current_tick(east), Some(0));

    let (send, receive) = mpsc::channel();
    for chunk in [WEST, EAST] {
        let send = send.clone();
        world
            .schedule(chunk, 3, None, move |_, tick| {
                send.send((chunk, tick.region, tick.number)).unwrap();
            })
            .unwrap();
    }
    assert_eq!(world.load(BRIDGE).unwrap(), west);
    assert!(old_east.post(Action::Pause).is_err());
    old_west.post(Action::Pause).unwrap();
    world.unload(BRIDGE).unwrap();
    world.run_ticks(3, WORKERS, |tick| {
        // New child handles inherit deadlines and counters, not pause state.
        assert_eq!(tick.runs_game_elements, tick.region != west);
    });
    assert!(old_west.post(Action::Play).is_err());
    assert_eq!(world.regions().region_ids().len(), 2);
    let mut actual: Vec<_> = receive.try_iter().collect();
    actual.sort();
    assert_eq!(
        actual,
        [WEST, EAST].map(|p| (p, world.regions().owner(p).unwrap(), 6))
    );
}

#[test]
fn paused_regions_run_location_tasks_and_apply_actions_next_tick() {
    let mut world = world();
    world.load(WEST).unwrap();
    let control = world.control(WEST).unwrap();
    control.post(Action::Pause).unwrap();
    let (send, receive) = mpsc::channel();
    let task = world
        .schedule(WEST, 1, Some(2), move |handle, tick| {
            let cancel = if tick.number == 1 {
                control.post(Action::Play).unwrap();
                None
            } else {
                Some(handle.cancel())
            };
            send.send((tick.number, tick.runs_game_elements, cancel))
                .unwrap();
        })
        .unwrap();
    world.run_ticks(5, WORKERS, |tick| {
        assert_eq!(tick.runs_game_elements, tick.number != 1);
        assert_eq!(tick.start.broadcast, tick.number <= 2);
    });
    assert_eq!(
        receive.try_iter().collect::<Vec<_>>(),
        [
            (1, false, None),
            (3, true, Some(CancelledState::NextRunsCancelled))
        ]
    );
    assert_eq!(task.execution_state(), ExecutionState::CancelledRunning);
    assert_eq!(task.cancel(), CancelledState::NextRunsCancelledAlready);
}

#[test]
fn cancellation_and_last_task_release_retire_the_region() {
    let mut world = world();
    let id = world.load(WEST).unwrap();
    let (unexpected, ran) = mpsc::channel();
    let cancelled = world
        .schedule(WEST, 2, None, move |_, _| unexpected.send(()).unwrap())
        .unwrap();
    let (send, receive) = mpsc::channel();
    let once = world
        .schedule(WEST, 1, None, move |handle, _| {
            send.send(handle.cancel()).unwrap();
        })
        .unwrap();
    world.unload(WEST).unwrap();
    assert_eq!(world.unload(WEST), Err(RegionError::MissingChunk(WEST)));
    assert_eq!(cancelled.cancel(), CancelledState::CancelledByCaller);
    assert_eq!(cancelled.cancel(), CancelledState::CancelledAlready);
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(receive.try_recv(), Ok(CancelledState::Running));
    assert_eq!(once.cancel(), CancelledState::AlreadyExecuted);
    assert_eq!(world.current_tick(id), Some(1));
    world.run_ticks(4, WORKERS, |tick| assert_eq!(tick.number, 2));
    assert_eq!(world.current_tick(id), None);
    assert!(!world.regions().contains_chunk(WEST));
    assert_eq!(cancelled.execution_state(), ExecutionState::Cancelled);
    assert_eq!(ran.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[test]
fn rejects_invalid_tasks_and_releases_callbacks_on_shutdown() {
    let mut world = world();
    world.load(WEST).unwrap();
    for (delay, period, error) in [
        (0, None, ScheduleError::InvalidDelay),
        (1, Some(-1), ScheduleError::InvalidPeriod),
    ] {
        assert_eq!(
            world.schedule(WEST, delay, period, |_, _| {}).err(),
            Some(error)
        );
    }
    let task = world.schedule(WEST, 5, None, |_, _| {}).unwrap();
    drop(world);
    assert_eq!(task.execution_state(), ExecutionState::Cancelled);
}

#[test]
fn task_panics_are_isolated_but_tick_failure_stops_workers() {
    let mut world = world();
    let id = world.load(WEST).unwrap();
    let task = world
        .schedule(WEST, 1, None, |_, _| panic!("task failed"))
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_ticks(10, WORKERS, |tick| {
            if tick.number == 2 {
                panic!("game tick failed");
            }
        });
    }));
    assert!(result.is_err());
    assert_eq!(task.execution_state(), ExecutionState::Finished);
    assert_eq!(world.current_tick(id), Some(2));
}

#[test]
fn failed_tick_still_releases_completed_task_holds() {
    let mut world = world();
    let original = world.load(WEST).unwrap();
    let task = world.schedule(WEST, 1, None, |_, _| {}).unwrap();
    world.unload(WEST).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_ticks(2, WORKERS, |_| {
            panic!("game tick failed after task execution")
        });
    }));
    assert!(result.is_err());
    assert_eq!(task.execution_state(), ExecutionState::Finished);
    assert_eq!(world.current_tick(original), None);
    assert!(!world.regions().contains_chunk(WEST));
    assert_ne!(world.load(WEST).unwrap(), original);
}

#[test]
fn location_tasks_share_a_section_ticket_until_the_last_deadline() {
    let mut world = world();
    let origin = ChunkPos::new(-16, -32);
    let first = world
        .schedule(ChunkPos::new(-15, -32), 1, None, |_, _| {})
        .unwrap();
    let last = world
        .schedule(ChunkPos::new(-1, -17), 3, None, |_, _| {})
        .unwrap();
    let id = world.regions().owner(origin).unwrap();
    assert_eq!(world.regions().chunks(id).collect::<Vec<_>>(), [origin]);
    world.run_ticks(2, WORKERS, |_| {});
    assert_eq!(first.execution_state(), ExecutionState::Finished);
    assert_eq!(last.execution_state(), ExecutionState::Idle);
    assert!(world.regions().contains_chunk(origin));
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(last.execution_state(), ExecutionState::Finished);
    assert!(world.regions().owner(origin).is_none());

    // An explicit load keeps the section alive after the task releases it.
    world
        .schedule(ChunkPos::new(-1, -17), 1, None, |_, _| {})
        .unwrap();
    world.load(origin).unwrap();
    world.run_ticks(1, WORKERS, |_| {});
    assert!(world.regions().contains_chunk(origin));
}

#[test]
fn a_different_thread_can_cancel_a_running_repeating_task() {
    let mut world = world();
    let (entered, started) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let timeout = Duration::from_secs(5);
    let handle = world
        .schedule(WEST, 1, Some(1), move |_, _| {
            entered.send(()).unwrap();
            wait.recv_timeout(timeout).unwrap();
        })
        .unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| world.run_ticks(3, WORKERS, |_| {}));
        started.recv_timeout(timeout).unwrap();
        assert_eq!(handle.execution_state(), ExecutionState::Running);
        assert_eq!(handle.cancel(), CancelledState::NextRunsCancelled);
        release.send(()).unwrap();
    });
    assert!(handle.is_cancelled());
    assert_eq!(started.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert_eq!(world.regions().region_ids().len(), 0);
}

#[test]
fn live_bridge_forwards_tasks_from_both_workers_and_the_transient_region() {
    use rustolia::region::RegionState;

    let mut world = world();
    let west = world.load(WEST).unwrap();
    let east = world.load(EAST).unwrap();
    let (arrive, arrived) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let (arrived, released) = (Mutex::new(arrived), Mutex::new(released));
    let (record, calls) = mpsc::channel();
    let timeout = Duration::from_secs(5);

    world.run_ticks_with(2, WORKERS, |tick, live| {
        if tick.number != 1 {
            return;
        }
        if tick.region == east {
            arrive.send(()).unwrap();
            released.lock().unwrap().recv_timeout(timeout).unwrap();
            return;
        }
        assert_eq!(tick.region, west);
        arrived.lock().unwrap().recv_timeout(timeout).unwrap();
        let bridge = live.load(BRIDGE).unwrap();
        assert_eq!(live.state(bridge), RegionState::Transient);
        for (pos, id) in [(WEST, west), (EAST, east)] {
            assert_eq!(live.owner(pos), Some(id));
            assert_eq!(live.state(id), RegionState::Ticking);
        }
        for pos in [WEST, BRIDGE, EAST] {
            let record = record.clone();
            live.schedule(pos, 1, None, move |_, tick| {
                record.send((pos, tick.region, tick.number)).unwrap();
            })
            .unwrap();
        }
        release.send(()).unwrap();
    });

    let survivor = world.regions().owner(WEST).unwrap();
    assert!(survivor == west || survivor == east);
    assert_eq!(world.regions().region_ids().len(), 1);
    let mut actual: Vec<_> = calls.try_iter().collect();
    actual.sort();
    assert_eq!(actual, [WEST, BRIDGE, EAST].map(|pos| (pos, survivor, 2)));
}

#[test]
fn live_load_deschedules_a_ready_neighbour_and_splits_again_after_unload() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    let east = world.load(EAST).unwrap();
    let old_control = world.control(EAST).unwrap();
    let (record, calls) = mpsc::channel();
    // One worker guarantees the eastern handle is waiting in the ready queue.
    world.run_ticks_with(3, NonZeroUsize::MIN, |tick, live| {
        record.send((tick.region, tick.number)).unwrap();
        match tick.number {
            1 => {
                assert_eq!(tick.region, west);
                assert_eq!(live.load(BRIDGE).unwrap(), east);
                assert!(old_control.post(Action::Pause).is_err());
            }
            2 => {
                assert_eq!(live.owner(EAST), Some(west));
                live.unload(BRIDGE).unwrap();
            }
            _ => {}
        }
    });
    let mut actual: Vec<_> = calls.try_iter().collect();
    actual.sort();
    let mut expected = vec![(west, 1), (west, 2)];
    expected.extend(world.regions().region_ids().map(|id| (id, 3)));
    assert_eq!(expected.len(), 4);
    assert_eq!(actual, expected);
}

#[test]
fn submitting_to_a_distant_unloaded_section_starts_an_independent_region() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    let (record, calls) = mpsc::channel();
    world.run_ticks_with(2, WORKERS, |tick, live| {
        if tick.region == west && tick.number == 1 {
            let record = record.clone();
            live.schedule(EAST, 1, None, move |_, tick| {
                record.send((tick.region, tick.number)).unwrap();
            })
            .unwrap();
        }
    });
    let (id, number) = calls.try_recv().unwrap();
    assert_ne!(id, west);
    assert_eq!(number, 1);
    assert_eq!(world.regions().owner(EAST), None);
    assert_eq!(world.current_tick(west), Some(2));
}

#[test]
fn off_owner_submission_starts_on_the_new_childs_clock_after_a_split() {
    let mut world = world();
    world.load(WEST).unwrap();
    world.load(BRIDGE).unwrap();
    world.load(EAST).unwrap();
    world.run_ticks(3, WORKERS, |_| {});
    let (record, calls) = mpsc::channel();
    world.run_ticks_with(3, WORKERS, |tick, live| {
        if tick.number == 4 {
            assert!(live.owns(EAST));
            let record = record.clone();
            // The registration will migrate as tick work. Neither child's
            // deadline map contains a task when it inherits the parent's clock.
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    assert!(!live.owns(EAST));
                    live.schedule(EAST, 1, None, move |_, tick| {
                        record.send((tick.region, tick.number)).unwrap();
                    })
                    .unwrap();
                });
            });
            live.unload(BRIDGE).unwrap();
        }
    });
    let child = world.regions().owner(EAST).unwrap();
    assert_ne!(world.regions().owner(WEST), Some(child));
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [(child, 5)]);
}

#[test]
fn cancellation_before_off_owner_delivery_skips_the_location_hold() {
    use rustolia::ticket::{MAX_TICKET_LEVEL, UNLOADED};

    let mut world = world();
    let pos = ChunkPos::new(-1, -18);
    world.load(pos).unwrap();
    let origin = world.regions().section_origin(pos);
    assert_eq!(world.ticket_level(origin), UNLOADED);
    world.run_ticks_with(3, WORKERS, |tick, live| {
        if tick.number == 1 {
            // Cancel before the owner can poll its queue. Only the queue
            // ticket and its one-tick removal grace period should survive.
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    let task = live
                        .schedule(pos, 100, None, |_, _| unreachable!())
                        .unwrap();
                    assert_eq!(task.cancel(), CancelledState::CancelledByCaller);
                });
            });
            assert_eq!(live.ticket_level(origin), MAX_TICKET_LEVEL);
        }
        if tick.number == 3 {
            assert_eq!(live.ticket_level(origin), UNLOADED);
        }
    });
    world.unload(pos).unwrap();
    world.run_ticks(1, WORKERS, |_| {});
    assert!(world.regions().owner(pos).is_none());
}

// Keep every region overdue so the panic happens in the tick's queue
// drain, after the region clock advances and before the location phase.
fn interrupted_world() -> Scheduler {
    Scheduler::new(4, TickRate::from_config(1_000_000_000.).unwrap())
}

fn interrupt_before_location_phase(world: &mut Scheduler) {
    use rustolia::queue::{Priority, QueueKind};

    let owner = world.regions().owner(EAST).unwrap();
    world.queue_task(EAST, QueueKind::Tick, Priority::Normal, || {
        panic!("queue interrupted the tick")
    });
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_ticks(1, NonZeroUsize::MIN, |_| {});
    }))
    .unwrap_err();
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"queue interrupted the tick")
    );
    assert_eq!(world.current_tick(owner), Some(1));
}

#[test]
fn resumed_location_phase_runs_waiting_and_new_tasks_and_releases_the_section() {
    let mut world = interrupted_world();
    let (send, events) = mpsc::channel();
    let record = send.clone();
    let waiting = world
        .schedule(EAST, 1, None, move |_, tick| {
            record.send(("waiting", tick.number)).unwrap();
        })
        .unwrap();
    interrupt_before_location_phase(&mut world);
    let fresh = world
        .schedule(EAST, 1, None, move |_, tick| {
            send.send(("fresh", tick.number)).unwrap();
        })
        .unwrap();

    world.run_ticks(1, NonZeroUsize::MIN, |_| {});
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [("waiting", 2), ("fresh", 2)]
    );
    assert_eq!(waiting.execution_state(), ExecutionState::Finished);
    assert_eq!(fresh.execution_state(), ExecutionState::Finished);
    assert!(world.regions().owner(EAST).is_none());
}

#[test]
fn merge_preserves_remaining_delays_after_an_interrupted_location_phase() {
    let mut world = interrupted_world();
    let west = world.load(WEST).unwrap();
    world.run_ticks(3, NonZeroUsize::MIN, |_| {});
    let (send, events) = mpsc::channel();
    let record = send.clone();
    world
        .schedule(EAST, 2, None, move |_, tick| {
            record.send(("waiting", tick.region, tick.number)).unwrap();
        })
        .unwrap();
    interrupt_before_location_phase(&mut world);
    world
        .schedule(EAST, 1, None, move |_, tick| {
            send.send(("fresh", tick.region, tick.number)).unwrap();
        })
        .unwrap();

    let base = world.current_tick(west).unwrap();
    assert_eq!(world.load(BRIDGE), Ok(west));
    world.run_ticks(2, NonZeroUsize::MIN, |_| {});
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [("fresh", west, base + 1), ("waiting", west, base + 2),]
    );
    assert!(!world.regions().contains_chunk(EAST));
}
