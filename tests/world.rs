//! Integration between ownership, ticket lifetimes and region-local clocks.
use rustolia::data::DataKey;
use rustolia::region::{ChunkPos, RegionError, RegionState};
use rustolia::scheduler::Scheduler;
use rustolia::task::ExecutionState;
use rustolia::tick::{Action, TickRate};
use rustolia::ticket::{FULL_CHUNK_LEVEL, MAX_TICKET_LEVEL, UNLOADED};
use std::num::NonZeroUsize;
use std::sync::mpsc;

const WORKERS: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const WEST: ChunkPos = ChunkPos::new(0, 0);
const BRIDGE: ChunkPos = ChunkPos::new(48, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);

fn world() -> Scheduler {
    Scheduler::new(4, TickRate::new(1_000.0).unwrap())
}

#[test]
fn full_ticket_creates_holders_and_preserves_independent_explicit_and_task_sources() {
    let mut world = world();
    assert!(!world.add_ticket(WEST, 0, UNLOADED, 0));
    assert_eq!(world.regions().owner(WEST), None);
    assert!(world.add_ticket(WEST, 0, FULL_CHUNK_LEVEL, 0));
    let id = world.regions().owner(WEST).unwrap();
    assert_eq!(world.regions().chunks(id).count(), 23 * 23);
    let edge = ChunkPos::new(11, -11);
    assert_eq!(world.ticket_level(edge), MAX_TICKET_LEVEL);
    assert_eq!(world.ticket_level(ChunkPos::new(12, -11)), UNLOADED);
    assert_eq!(world.load(edge).unwrap(), id);
    assert_eq!(world.load(edge), Err(RegionError::DuplicateChunk(edge)));
    let task = world.schedule(WEST, 2, None, |_, _| {}).unwrap();
    assert!(world.remove_ticket(WEST, 0, FULL_CHUNK_LEVEL));
    assert!(!world.remove_ticket(WEST, 0, FULL_CHUNK_LEVEL));
    assert_eq!(world.ticket_level(WEST), FULL_CHUNK_LEVEL);
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.ticket_level(WEST), MAX_TICKET_LEVEL);
    // The 527 surplus holders are eligible but the default owner budget
    // retires only 50 per tick.
    assert_eq!(world.regions().chunks(id).count(), 529 - 50);
    assert!(world.regions().contains_chunk(edge));
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(task.execution_state(), ExecutionState::Finished);
    assert_eq!(world.ticket_level(WEST), UNLOADED);
    assert_eq!(world.regions().chunks(id).count(), 529 - 100);
    world.run_ticks(9, WORKERS, |_| {});
    assert_eq!(world.regions().chunks(id).collect::<Vec<_>>(), [edge]);
    world.unload(edge).unwrap();
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.regions().region_ids().len(), 0);
}

#[test]
fn timed_sources_follow_only_their_own_unfrozen_region_clock() {
    let mut world = world();
    for chunk in [EAST, WEST] {
        assert!(world.add_ticket(chunk, 9, MAX_TICKET_LEVEL, 2));
    }
    let control = world.control(EAST).unwrap();
    control.post(Action::Pause).unwrap();
    world.run_ticks(3, WORKERS, |_| {});
    assert_eq!(world.ticket_level(WEST), UNLOADED);
    assert_eq!(world.ticket_level(EAST), MAX_TICKET_LEVEL);
    control.post(Action::Play).unwrap();
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.ticket_level(EAST), MAX_TICKET_LEVEL);
    assert!(!world.add_ticket(EAST, 9, MAX_TICKET_LEVEL, 2));
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.ticket_level(EAST), MAX_TICKET_LEVEL);
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.ticket_level(EAST), UNLOADED);
    assert!(control.post(Action::Pause).is_err());
}

#[test]
fn frozen_task_release_retains_unknown_ticket_until_play() {
    let mut world = world();
    let task = world.schedule(WEST, 1, None, |_, _| {}).unwrap();
    let control = world.control(WEST).unwrap();
    control.post(Action::Pause).unwrap();
    world.run_ticks(2, WORKERS, |_| {});
    assert_eq!(task.execution_state(), ExecutionState::Finished);
    assert_eq!(world.ticket_level(WEST), MAX_TICKET_LEVEL);
    control.post(Action::Play).unwrap();
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.ticket_level(WEST), UNLOADED);
    assert_eq!(world.regions().owner(WEST), None);
}

#[test]
fn deferred_merge_and_immediate_split_rebase_data_and_tasks_together() {
    let mut world = world();
    let west = world.load(WEST).unwrap();
    world.run_ticks(3, WORKERS, |_| {});
    let east = world.load(EAST).unwrap();
    let key = DataKey::new(
        |_| Vec::<(ChunkPos, i64)>::new(),
        |source, target, offset| {
            for (pos, deadline) in source {
                target.push((pos, deadline.wrapping_add(offset)));
            }
        },
        |source, children| {
            for (pos, deadline) in source {
                children.at(pos).unwrap().push((pos, deadline));
            }
        },
    );
    let (record, calls) = mpsc::channel();
    world.run_ticks_with_data(1, WORKERS, |tick, live, mut data| {
        assert_eq!(data.owner(), tick.region);
        let pos = if tick.region == west { WEST } else { EAST };
        data.get_or_create(&key).push((pos, tick.number + 2));
        let record = record.clone();
        live.schedule(pos, 2, None, move |_, tick| {
            record.send((pos, tick.region, tick.number)).unwrap();
        })
        .unwrap();
    });
    assert_eq!(world.current_tick(west), Some(4));
    assert_eq!(world.current_tick(east), Some(1));
    let (record, first) = mpsc::channel();
    // A single worker leaves its neighbour ready. Its own release has to
    // merge the neighbour, distribute the data, then retire both old IDs.
    world.run_ticks_with_data(1, NonZeroUsize::MIN, |tick, live, data| {
        let (own, peer) = if tick.region == west {
            (WEST, east)
        } else {
            (EAST, west)
        };
        assert_eq!(data.get(&key).unwrap().as_slice(), [(own, tick.number + 1)]);
        let bridge = live.load(BRIDGE).unwrap();
        assert_eq!(bridge, peer);
        assert_eq!(live.state(peer), RegionState::Transient);
        live.unload(BRIDGE).unwrap();
        record.send((own, tick.number)).unwrap();
    });
    let (own, base) = first.try_recv().unwrap();
    assert!(first.try_recv().is_err());
    assert!(world.region_data(west).is_none());
    assert!(world.region_data(east).is_none());
    let expected = [WEST, EAST].map(|pos| {
        let owner = world.regions().owner(pos).unwrap();
        let deadline = base + if pos == own { 1 } else { 2 };
        assert_eq!(world.current_tick(owner), Some(base));
        let data = world.region_data(owner).unwrap();
        assert_eq!(data.owner(), owner);
        assert_eq!(data.get(&key).unwrap().as_slice(), [(pos, deadline)]);
        (pos, owner, deadline)
    });
    world.run_ticks(2, WORKERS, |_| {});
    let mut actual: Vec<_> = calls.try_iter().collect();
    actual.sort();
    assert_eq!(actual, expected);
}

#[test]
fn a_timed_bridge_merges_then_splits_regions_without_resetting_timers() {
    let mut world = world();
    for chunk in [WEST, EAST] {
        world.add_ticket(chunk, 7, MAX_TICKET_LEVEL, 4);
    }
    assert_eq!(world.regions().region_ids().len(), 2);
    assert!(world.add_ticket(BRIDGE, 7, MAX_TICKET_LEVEL, 2));
    assert_eq!(world.regions().region_ids().len(), 1);
    world.run_ticks(2, WORKERS, |_| {});
    assert_eq!(world.ticket_level(BRIDGE), UNLOADED);
    assert_eq!(world.regions().region_ids().len(), 2);
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.regions().region_ids().len(), 2);
    world.run_ticks(1, WORKERS, |_| {});
    assert_eq!(world.regions().region_ids().len(), 0);
}

#[test]
fn expiry_is_indexed_by_the_configured_grid_on_both_sides_of_zero() {
    for shift in [2, 3, 4, 5] {
        let mut world = Scheduler::new(shift, TickRate::new(10_000.0).unwrap());
        let side = 1 << shift;
        let origin = ChunkPos::new(-side, -side);
        let inside = ChunkPos::new(-1, -1);
        let neighbour = ChunkPos::new(0, 0);
        let distant = ChunkPos::new(32 * side, -1);
        for (pos, lifetime) in [(origin, 1), (inside, 2), (neighbour, 3), (distant, 1)] {
            assert!(world.add_ticket(pos, 1, MAX_TICKET_LEVEL, lifetime));
        }
        let paused = world.control(distant).unwrap();
        paused.post(Action::Pause).unwrap();
        for pos in [origin, inside, neighbour, distant] {
            assert_eq!(world.ticket_level(pos), MAX_TICKET_LEVEL);
            if pos == distant {
                paused.post(Action::Play).unwrap();
            }
            world.run_ticks(1, WORKERS, |_| {});
            assert_eq!(world.ticket_level(pos), UNLOADED);
        }
        assert_eq!(world.regions().region_ids().len(), 0);
    }
}
