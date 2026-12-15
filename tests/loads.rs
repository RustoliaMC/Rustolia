use rustolia::holder::ChunkStatus;
use rustolia::queue::Priority;
use rustolia::region::ChunkPos;
use rustolia::scheduler::{ChunkTarget, Scheduler};
use rustolia::tick::TickRate;
use rustolia::ticket::{ENTITY_TICKING_LEVEL, FullChunkStatus, UNLOADED};
use std::num::NonZeroUsize;
use std::sync::mpsc;
use std::time::Duration;

const POS: ChunkPos = ChunkPos::new(-3, 4);
const TWO: NonZeroUsize = NonZeroUsize::new(2).unwrap();

fn world() -> Scheduler {
    Scheduler::new(4, TickRate::new(1000.0).unwrap())
}

#[test]
fn owner_promotes_neighbours_before_entity_ticking_and_demotes_before_unload() {
    let mut world = world();
    world.add_ticket(POS, 1, ENTITY_TICKING_LEVEL, 0);
    let id = world.regions().owner(POS).unwrap();
    let initial = world.chunk_state(POS).unwrap();
    assert_eq!(initial.status, FullChunkStatus::Inaccessible);
    assert_eq!(initial.requested, Some(ChunkStatus::Full));
    assert_eq!(initial.generated, None);
    world.run_ticks(1, TWO, |_| {});
    for (radius, expected) in [
        FullChunkStatus::EntityTicking,
        FullChunkStatus::BlockTicking,
        FullChunkStatus::Full,
        FullChunkStatus::Inaccessible,
    ]
    .into_iter()
    .enumerate()
    {
        let chunk = ChunkPos::new(POS.x + radius as i32, POS.z);
        assert_eq!(world.chunk_state(chunk).unwrap().status, expected);
    }
    assert!(world.remove_ticket(POS, 1, ENTITY_TICKING_LEVEL));
    world.run_ticks(1, TWO, |_| {});
    assert_eq!(world.ticket_level(POS), UNLOADED);
    assert_eq!(world.regions().chunks(id).count(), 27 * 27 - 50);
    for pos in world.regions().chunks(id) {
        assert_eq!(
            world.chunk_state(pos).unwrap().status,
            FullChunkStatus::Inaccessible
        );
    }
    world.run_ticks(14, TWO, |_| {});
    assert_eq!(world.regions().owner(POS), None);
    assert!(world.chunk_state(POS).is_none());
}

#[test]
fn chunk_success_and_failure_callbacks_observe_the_claim_and_optional_hold() {
    let executor = world().start(TWO, TWO, |_, _, _| {}, |_, _| {}).unwrap();
    let live = executor.handle();
    let (send, receive) = mpsc::channel();
    let missing = live.clone();
    let failed = send.clone();
    live.schedule_chunk(
        POS,
        ChunkTarget::Generation(ChunkStatus::Full),
        false,
        Priority::Blocking,
        move |state| {
            failed
                .send((missing.owns(POS), missing.ticket_level(POS), state))
                .unwrap();
        },
    )
    .unwrap();
    assert_eq!(
        receive.recv_timeout(Duration::from_secs(5)).unwrap(),
        (true, UNLOADED, None)
    );
    let observed = live.clone();
    live.schedule_chunk(
        POS,
        ChunkTarget::EntityTicking,
        true,
        Priority::Normal,
        move |state| {
            send.send((observed.owns(POS), observed.ticket_level(POS), state))
                .unwrap();
        },
    )
    .unwrap();
    let (claimed, level, result) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(claimed);
    assert_eq!(level, ENTITY_TICKING_LEVEL);
    let state = result.unwrap();
    assert_eq!(state.generated, Some(ChunkStatus::Full));
    assert_eq!(state.status, FullChunkStatus::EntityTicking);
    executor.shutdown().unwrap();
}

#[test]
fn non_full_loads_coalesce_and_release_every_source_after_delivery() {
    let mut world = world();
    let (send, receive) = mpsc::channel();
    for (name, stage, priority) in [
        ("starts", ChunkStatus::StructureStarts, Priority::Low),
        ("biomes", ChunkStatus::Biomes, Priority::High),
    ] {
        let send = send.clone();
        world.schedule_chunk(
            POS,
            ChunkTarget::Generation(stage),
            true,
            priority,
            move |state| {
                send.send((name, state.unwrap().generated)).unwrap();
            },
        );
    }
    world.run_ticks(1, TWO, |_| {});
    assert_eq!(
        world.chunk_state(POS).unwrap().generated,
        Some(ChunkStatus::Biomes)
    );
    world.run_ticks(1, TWO, |_| {});
    assert_eq!(
        receive.try_iter().collect::<Vec<_>>(),
        [
            ("biomes", Some(ChunkStatus::Biomes)),
            ("starts", Some(ChunkStatus::Biomes)),
        ]
    );
    assert_eq!(world.ticket_level(POS), UNLOADED);
    world.run_ticks(10, TWO, |_| {});
    assert!(world.regions().owner(POS).is_none());
}

#[test]
fn losing_the_ticket_completes_a_waiter_with_none() {
    let mut world = world();
    let (send, receive) = mpsc::channel();
    world.add_ticket(POS, 1, ENTITY_TICKING_LEVEL, 1);
    world.schedule_chunk(
        POS,
        ChunkTarget::EntityTicking,
        false,
        Priority::Normal,
        move |state| {
            send.send(state).unwrap();
        },
    );
    world.run_ticks(2, TWO, |_| {});
    assert_eq!(receive.try_recv(), Ok(None));
}
