use super::*;

const OTHER: [f64; 3] = [42.5, 64., 40.5];

pub(super) fn login(world: &World, roster: &Roster, id: u8, pos: [f64; 3]) -> Slot {
    let profile = Profile {
        id: [id; 16],
        name: format!("Peer{id}"),
        properties: Vec::new(),
    };
    let slot = roster.reserve(world, &profile).unwrap().unwrap();
    publish(&slot, pos);
    slot
}

fn publish(slot: &Slot, pos: [f64; 3]) {
    let pose = Pose {
        pos,
        ..Default::default()
    };
    slot.move_to(pose.chunk()).unwrap();
    slot.stage(
        pose,
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    // Wait for the real repeating publisher, even if it already ran this tick.
    let (send, seen) = mpsc::channel();
    assert!(slot.entity.execute(
        2,
        move |tick| {
            let _ = send.send(tick.region.region);
        },
        None
    ));
    let region = seen.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        slot.roster.peers.lock().unwrap()[&slot.id].pose,
        Some((pose, region))
    );
}

pub(super) fn offer(slot: &Slot, target: i32, origin: [f64; 3]) -> Option<Pending> {
    let mut eye = origin;
    eye[1] += Stance::Standing.eye();
    slot.offer_hit(
        world::Hit {
            player: slot.id,
            uuid: slot.profile_id,
            entity: target,
            eye,
            damage: 2.,
            critical: false,
            cooled: 1.,
            disable_shield: false,
            reach: 3.,
            knockback: [0.; 2],
            sweep: None,
        },
        origin,
    )
}

#[test]
fn simultaneous_player_hits_service_each_other_while_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap()).unwrap();
    let roster = Roster::default();
    let a = login(&world, &roster, 1, SPAWN);
    let b = login(&world, &roster, 2, OTHER);
    a.set_mob_active(true);
    b.set_mob_active(true);
    let (left, right) = (a.id, b.id);
    // Both workers must have outstanding offers before either can get
    // an answer. One target accepts and the other denies the request.
    let exchange = |slot: Slot, target, origin, expected| {
        let mut pending = offer(&slot, target, origin).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let reply = loop {
            assert!(Instant::now() < deadline, "unanswered reciprocal hit");
            let result = pending.wait_slice(Duration::from_millis(2));
            for hit in slot.incoming_hits.try_iter().take(CAPACITY) {
                assert_eq!(hit.origin, expected);
                assert_eq!(hit.hit.player, target);
                assert!(hit.valid(&slot));
                hit.finish(Some(world::HitOutcome {
                    keep_charge: false,
                    hurt: origin == SPAWN,
                    lost: if origin == SPAWN { 2. } else { 0. },
                    center: origin,
                    bounds: Stance::Standing.body(origin),
                    grounded: true,
                }));
            }
            match result {
                Err(TryRecvError::Empty) => {}
                reply => break reply.unwrap().unwrap(),
            }
        };
        assert_eq!(reply.center, expected);
        assert_eq!(reply.hurt, expected == SPAWN);
    };
    std::thread::scope(|scope| {
        scope.spawn(move || exchange(a, right, SPAWN, OTHER));
        scope.spawn(move || exchange(b, left, OTHER, SPAWN));
    });
    executor.shutdown().unwrap();
}

#[test]
fn player_hit_rejects_stale_origin_transfers_and_untracked_players() {
    let dir = tempfile::tempdir().unwrap();
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap()).unwrap();
    let roster = Roster::default();
    let a = login(&world, &roster, 1, SPAWN);
    let b = login(&world, &roster, 2, OTHER);
    a.set_mob_active(true);
    b.set_mob_active(true);
    assert!(offer(&a, b.id, OTHER).is_none());
    let mut stale = offer(&a, b.id, SPAWN).unwrap();
    let hit = b.incoming_hits.try_recv().unwrap();
    publish(&a, OTHER);
    publish(&a, SPAWN);
    assert!(!hit.valid(&b));
    hit.finish(None);
    assert!(matches!(stale.poll(), Ok(None)));

    let mut moved = offer(&a, b.id, SPAWN).unwrap();
    publish(&b, [1600.5, 64., 40.5]);
    assert!(matches!(moved.poll(), Ok(None)));
    assert!(b.incoming_hits.try_recv().is_err());
    assert!(offer(&a, b.id, SPAWN).is_none());
    publish(&b, OTHER);
    let mut old = offer(&a, b.id, SPAWN).unwrap();
    let hit = b.incoming_hits.try_recv().unwrap();
    drop(a);
    let a = login(&world, &roster, 1, SPAWN);
    a.set_mob_active(true);
    assert!(!hit.valid(&b));
    hit.finish(None);
    assert!(matches!(old.poll(), Ok(None)));
    let mut fresh = offer(&a, b.id, SPAWN).unwrap();
    let hit = b.incoming_hits.try_recv().unwrap();
    assert!(hit.valid(&b));
    hit.finish(None);
    assert!(matches!(fresh.poll(), Ok(None)));
    drop((a, b));

    world.visuals.dont_track_players_in_entity_tracking = true;
    let a = login(&world, &roster, 1, SPAWN);
    let b = login(&world, &roster, 2, OTHER);
    a.set_mob_active(true);
    b.set_mob_active(true);
    assert!(offer(&a, b.id, SPAWN).is_none());
    drop((a, b));
    executor.shutdown().unwrap();
}
