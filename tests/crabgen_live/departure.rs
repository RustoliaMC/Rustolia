//! One client disconnects during foreground generation. The initial player
//! view is synchronous, so the server can notice the closed socket only after
//! doing work for it. The surviving client must still get the shared terrain.
use super::{Arrival, Peer, TARGET, TIMEOUT, configure, player_round_trip, pump, receive_join};
use rustolia::{play::LocalServer, protocol::Profile};
use std::{
    io,
    net::Shutdown,
    thread,
    time::{Duration, Instant},
};

pub(super) fn join_survivor(server: &LocalServer, expected: u32) -> io::Result<Peer> {
    let mut survivor = configure(server, "Tester")?;
    let mut leaver = configure(server, "Leaver")?;
    let first = Profile::offline("Leaver")?.id;
    let second = Profile::offline("Tester")?.id;
    let access = server.world_access();
    let roster = server.player_entities();

    // A reserved login is visible by UUID before it has a published pose.
    // First observe work with only Leaver admitted. After admitting Tester
    // require fresh progress while both are reserved and the target is absent.
    let start = Instant::now();
    let pending = |after: Option<u64>| loop {
        let stats = access.crabgen_metrics().expect("live CrabGen provider");
        assert!(
            start.elapsed() < TIMEOUT && !access.is_chunk_loaded(TARGET.x, TARGET.z),
            "missed outstanding terrain request, after={after:?}, {stats:?}"
        );
        if stats.active_workers > 0
            && roster.get(first).is_some()
            && after.is_none_or(|last| stats.terrain_inputs > last && roster.get(second).is_some())
        {
            assert!(server.players().is_empty());
            eprintln!("Login pending after {:?}, {stats:?}", start.elapsed());
            break stats.terrain_inputs;
        }
        thread::yield_now();
    };

    leaver.send(3, &[])?;
    let initial = pending(None);
    survivor.send(3, &[])?;
    pending(Some(initial));
    leaver.stream().shutdown(Shutdown::Both)?;
    drop(leaver);
    assert!(!access.is_chunk_loaded(TARGET.x, TARGET.z));
    eprintln!(
        "Leaver disconnected before publication at {:?}",
        start.elapsed()
    );

    let mut peer = receive_join(survivor, expected, None, start, Arrival::NeighborLeaves)?;
    while roster.get(first).is_some() {
        assert!(start.elapsed() < TIMEOUT, "departed login still reserved");
        pump(&mut peer, Duration::from_millis(20))?;
    }
    assert!(roster.get(second).is_some());
    Ok(peer)
}

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn survivor_keeps_edit_after_neighbor_disconnects_during_generation() -> io::Result<()> {
    player_round_trip(Arrival::NeighborLeaves, None)
}
