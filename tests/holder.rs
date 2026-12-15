use rustolia::holder::{ChunkStatus, GenerationTask, HolderManager, HolderUpdates};
use rustolia::region::{ChunkPos, Regionizer};
use rustolia::ticket::{
    FullChunkStatus::*, TicketManager, UNLOADED, full_status, generation_status,
};

const CENTER: ChunkPos = ChunkPos::new(-65, 63);

fn world(level: u8) -> (TicketManager, HolderManager) {
    let mut tickets = TicketManager::default();
    let mut holders = HolderManager::for_world(&Regionizer::default());
    tickets.add(CENTER, 1, level, 0);
    let changes = tickets.apply();
    assert_eq!(holders.apply(&changes).len(), changes.len());
    (tickets, holders)
}

fn next_center(holders: &mut HolderManager) -> GenerationTask {
    let tasks = holders.take_work_where(1, |chunk| chunk == CENTER);
    assert_eq!(tasks.len(), 1);
    tasks[0]
}

#[test]
fn ticket_ceiling_is_distinct_from_readiness() {
    let (mut tickets, mut holders) = world(34);
    let h = holders.get(CENTER).unwrap();
    assert_eq!(h.requested(), None);
    assert_eq!(h.generated(), None);
    assert!(!holders.request(CENTER, ChunkStatus::Light));
    assert!(holders.request(CENTER, ChunkStatus::StructureStarts));
    assert!(holders.request(CENTER, ChunkStatus::Empty));
    assert_eq!(holders.advance_where(|_| true), HolderUpdates::default());
    assert_eq!(
        holders.get(CENTER).unwrap().generated(),
        Some(ChunkStatus::StructureStarts)
    );
    tickets.add(CENTER, 2, 31, 0);
    holders.apply(&tickets.apply());
    let h = holders.get(CENTER).unwrap();
    assert_eq!(h.requested(), Some(ChunkStatus::Full));
    assert_eq!(h.status(), Inaccessible);
    let events = holders.advance_where(|_| true);
    let at_center: Vec<_> = events
        .statuses
        .iter()
        .filter(|c| c.chunk == CENTER)
        .map(|c| c.new_status)
        .collect();
    assert_eq!(at_center, [Full, BlockTicking, EntityTicking]);
    for (pos, level) in tickets.levels() {
        let holder = holders.get(pos).unwrap();
        assert_eq!(
            holder.generated(),
            generation_status(level).map(ChunkStatus::from)
        );
        assert_eq!(holder.requested(), None);
        assert_eq!(holder.status(), full_status(level));
    }
    assert_eq!(
        holders.advance_where(|_| panic!("idle work")),
        HolderUpdates::default()
    );
    tickets.remove_immediate(CENTER, 2, 31);
    holders.apply(&tickets.apply());
    let h = holders.get(CENTER).unwrap();
    assert_eq!(h.status(), EntityTicking);
    assert_eq!(h.pending_status(), Inaccessible);
    let updates = holders.process_status_where(|p| p == CENTER);
    let transitions: Vec<_> = updates
        .iter()
        .map(|e| (e.old_status, e.new_status))
        .collect();
    assert_eq!(
        transitions,
        [
            (EntityTicking, BlockTicking),
            (BlockTicking, Full),
            (Full, Inaccessible)
        ]
    );
    // A downgrade preserves completed data until a real unload.
    assert_eq!(
        holders.get(CENTER).unwrap().generated(),
        Some(ChunkStatus::Full)
    );
}

#[test]
fn owner_activation_requires_the_inner_and_outer_full_squares() {
    let (_, mut holders) = world(31);
    // All 25 full chunks were already generated on disk. The loading pyramid
    // needs no new generation on adjacent chunks.
    let loads = holders.take_work_where(100, |_| true);
    assert_eq!(loads.len(), 25);
    for task in loads {
        assert!(holders.complete_loaded(task, ChunkStatus::Full));
    }
    for expected in &ChunkStatus::ALL[1..] {
        let tasks = holders.take_work_where(100, |_| true);
        assert_eq!(tasks.len(), 25);
        for task in tasks {
            assert!(task.loading);
            assert_eq!(task.status, *expected);
            assert!(holders.complete(task));
        }
    }
    let at_center = |p| p == CENTER;
    let inner = |p: ChunkPos| (p.x - CENTER.x).abs().max((p.z - CENTER.z).abs()) == 1;
    let outer = |p: ChunkPos| (p.x - CENTER.x).abs().max((p.z - CENTER.z).abs()) == 2;
    assert_eq!(holders.get(CENTER).unwrap().pending_status(), Full);
    holders.process_status_where(at_center);
    holders.process_status_where(inner);
    let h = holders.get(CENTER).unwrap();
    assert_eq!(h.status(), Full);
    assert_eq!(h.pending_status(), BlockTicking);
    assert_eq!(
        holders.process_status_where(at_center)[0].new_status,
        BlockTicking
    );
    holders.process_status_where(outer);
    assert_eq!(
        holders.process_status_where(at_center)[0].new_status,
        EntityTicking
    );
}

#[test]
fn blocked_generation_waits_across_owner_boundaries_then_resumes() {
    let (_, mut holders) = world(33);
    for expected in [ChunkStatus::Empty, ChunkStatus::StructureStarts] {
        let task = next_center(&mut holders);
        assert_eq!(task.status, expected);
        assert!(holders.complete(task));
    }
    assert!(holders.take_work_where(1, |p| p == CENTER).is_empty());
    let blocked = ChunkPos::new(CENTER.x + 8, CENTER.z - 8);
    assert_eq!(
        holders.get(blocked).unwrap().requested(),
        Some(ChunkStatus::StructureStarts)
    );
    holders.advance_where(|p| p != blocked);
    assert_eq!(
        holders.get(CENTER).unwrap().generated(),
        Some(ChunkStatus::StructureStarts)
    );
    assert!(holders.advance_where(|p| p == blocked).statuses.is_empty());
    assert_eq!(holders.advance_where(|_| true).statuses[0].new_status, Full);
}

#[test]
fn cancelled_tasks_retry_and_downgrade_clamps_or_revokes_work() {
    let (mut tickets, mut holders) = world(33);
    let old = next_center(&mut holders);
    assert!(holders.cancel(old));
    let replacement = next_center(&mut holders);
    assert_ne!(old, replacement);
    assert!(!holders.complete(old));
    tickets.add(CENTER, 2, 44, 0);
    tickets.remove_immediate(CENTER, 1, 33);
    holders.apply(&tickets.apply());
    assert_eq!(
        holders.get(CENTER).unwrap().requested(),
        Some(ChunkStatus::StructureStarts)
    );
    assert!(holders.complete(replacement));
    let starts = next_center(&mut holders);
    assert!(!holders.complete_loaded(starts, ChunkStatus::Full));
    tickets.remove_immediate(CENTER, 2, 44);
    holders.apply(&tickets.apply());
    assert!(!holders.complete(starts));
    assert!(!holders.cancel(starts));
    assert!(!holders.unload_empty(CENTER));
    holders.unload_where(usize::MAX, |_| true);
    assert!(holders.get(CENTER).is_none());
    tickets.add(CENTER, 1, 33, 0);
    holders.apply(&tickets.apply());
    let new = next_center(&mut holders);
    assert!(!holders.complete(old));
    assert!(holders.complete(new));
}

#[test]
fn removing_a_blocked_source_unlinks_all_waiters() {
    let (mut tickets, mut holders) = world(33);
    holders.advance_where(|p| p == CENTER);
    let in_flight = holders.take_work_where(10, |_| true);
    assert_eq!(in_flight.len(), 10);
    tickets.remove_immediate(CENTER, 1, 33);
    holders.apply(&tickets.apply());
    assert_eq!(holders.unload_where(usize::MAX, |_| true).len(), 529);
    for task in in_flight {
        assert!(!holders.complete(task));
    }
    assert_eq!(
        holders.advance_where(|_| panic!("dangling work")),
        HolderUpdates::default()
    );
}

#[test]
fn unload_rechecks_for_replacement_work_and_rejects_stale_completion() {
    let (mut tickets, mut holders) = world(44);
    assert!(holders.request(CENTER, ChunkStatus::StructureStarts));
    holders.advance_where(|_| true);
    tickets.remove_immediate(CENTER, 1, 44);
    holders.apply(&tickets.apply());
    assert!(holders.begin_unload_where(0, |_| true).detached.is_empty());
    let batch = holders.begin_unload_where(1, |_| true);
    let detached = batch.detached[0];
    assert!(batch.removed.is_empty());
    assert_eq!(detached.generated, ChunkStatus::StructureStarts);
    assert!(holders.get(CENTER).unwrap().is_unloading());
    assert_eq!(holders.get(CENTER).unwrap().generated(), None);
    tickets.add(CENTER, 2, 44, 0);
    assert!(holders.apply(&tickets.apply()).is_empty());
    assert!(holders.request(CENTER, ChunkStatus::Empty));
    let task = next_center(&mut holders);
    assert!(holders.complete(task));
    assert!(!holders.finish_unload(detached));
    assert_eq!(
        holders.get(CENTER).unwrap().generated(),
        Some(ChunkStatus::Empty)
    );
    tickets.remove_immediate(CENTER, 2, 44);
    holders.apply(&tickets.apply());
    let next = holders.begin_unload_where(1, |_| true).detached[0];
    assert!(!holders.finish_unload(detached));
    assert!(holders.finish_unload(next));
    assert!(!holders.finish_unload(next));
    assert!(holders.get(CENTER).is_none());
}

#[test]
fn section_filter_and_limit_apply_to_the_actual_unload_queue() {
    let (mut tickets, mut holders) = world(43);
    tickets.remove_immediate(CENTER, 1, 43);
    holders.apply(&tickets.apply());
    let map = Regionizer::default();
    let key = map.section_key(CENTER);
    let expected = holders.advance_sections([key]);
    assert_eq!(expected.removed.len(), 4);
    assert!(expected.removed.iter().all(|p| map.section_key(*p) == key));
    assert_eq!(holders.unload_where(2, |_| true).len(), 2);
    assert_eq!(holders.unload_where(usize::MAX, |_| true).len(), 3);
    tickets.add(CENTER, 2, 44, 0);
    assert_eq!(holders.apply(&tickets.apply()), [CENTER]);
    tickets.remove_immediate(CENTER, 2, 44);
    holders.apply(&tickets.apply());
    assert_eq!(holders.get(CENTER).unwrap().level(), UNLOADED);
    assert!(holders.unload_empty(CENTER));
    assert!(!holders.unload_empty(CENTER));
}

#[test]
fn task_identity_survives_world_replacement() {
    let (_, mut first) = world(33);
    let (_, mut second) = world(33);
    let a = next_center(&mut first);
    let b = next_center(&mut second);
    assert!(!second.complete(a));
    assert!(!first.cancel(b));
    assert!(second.complete(b));
    assert!(first.complete(a));
}

#[test]
fn per_owner_unload_budget_uses_rounding_and_the_configured_floor() {
    let mut tickets = TicketManager::default();
    let mut holders = HolderManager::for_world(&Regionizer::default());
    // 1030 candidates owned by one region and 99 in an unrelated one.
    for x in -99..1030 {
        tickets.add(ChunkPos::new(x, 0), 1, 44, 0);
    }
    holders.apply(&tickets.apply());
    for x in -99..1030 {
        tickets.remove_immediate(ChunkPos::new(x, 0), 1, 44);
    }
    holders.apply(&tickets.apply());
    assert_eq!(holders.advance_where(|p| p.x >= 0).removed.len(), 52);
    assert_eq!(holders.advance_where(|p| p.x >= 0).removed.len(), 50);
    assert_eq!(holders.advance_where(|p| p.x < 0).removed.len(), 50);
    assert_eq!(holders.advance_where(|p| p.x < 0).removed.len(), 49);
}

#[test]
fn replacing_holders_next_to_a_pending_demotion_rebuilds_readiness() {
    let (mut tickets, mut holders) = world(31);
    holders.advance_where(|_| true);
    tickets.remove_immediate(CENTER, 1, 31);
    holders.apply(&tickets.apply());
    // One owner's center has not processed its demotion. The neighbours
    // have already dropped their full status and retired their holders.
    holders.process_status_where(|p| p != CENTER);
    holders.unload_where(usize::MAX, |p| p != CENTER);
    assert_eq!(holders.get(CENTER).unwrap().status(), EntityTicking);
    tickets.add(CENTER, 2, 31, 0);
    holders.apply(&tickets.apply());
    holders.advance_where(|_| true);
    for (p, level) in tickets.levels() {
        assert_eq!(holders.get(p).unwrap().status(), full_status(level));
    }
}
