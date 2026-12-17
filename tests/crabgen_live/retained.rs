//! A visible outer column moves inside the 3×3 neighborhood on the first westward step.
//! Observe its existing holder without asking the world to load any additional columns.
use super::{
    Arrival, EDIT, GEM, PLAYER, Peer, TARGET, TIMEOUT, bubbles, check_activation, check_resident,
    checkpoint, confirm_spawn, connect, varint, wait_for_pose, wire_state, write_at,
};
use rustolia::{
    chunk::ChunkData,
    nbt::Tag,
    play::{DedicatedWorld, LocalServer, PlaySettings},
    properties::ServerProperties,
    queue::Priority,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    storage::RegionFile,
};
use std::{
    io,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const ORIGIN: ChunkPos = ChunkPos::new(1026, 1024);
const SPAWN: [f64; 3] = [16416.5, PLAYER[1], PLAYER[2]];
const WEST: [f64; 3] = [16415.5, PLAYER[1], PLAYER[2]];

fn pause(server: &LocalServer) {
    let access = server.world_access();
    let before = access.crabgen_metrics().expect("mounted CrabGen provider");
    let live = access.scheduler();
    live.load(ORIGIN).unwrap();
    live.control(ORIGIN)
        .unwrap()
        .post(rustolia::tick::Action::Pause)
        .unwrap();
    let (send, recv) = mpsc::channel();
    let _task = live
        .schedule(ORIGIN, 1, Some(1), move |task, tick| {
            if !tick.runs_game_elements {
                task.cancel();
                let _ = send.send(());
            }
        })
        .unwrap();
    recv.recv_timeout(TIMEOUT).expect("startup pause barrier");
    for p in [ORIGIN, TARGET, Arrival::Bubbles.center()] {
        assert!(!access.is_chunk_loaded(p.x, p.z));
        assert!(!access.is_chunk_generated(p));
    }
    assert_eq!(access.crabgen_metrics(), Some(before));
    eprintln!("Paused at origin before login {before:?}");
}

fn login(server: &LocalServer, registry: &RegistrySnapshot) -> io::Result<Peer> {
    let start = Instant::now();
    let mut peer = connect(server)?;
    let mut accepted = false;
    let mut batch = None;
    let mut target = false;
    let mut bubbles = false;
    while !accepted || !target || !bubbles || batch.is_some() {
        assert!(
            start.elapsed() < TIMEOUT,
            "waiting for initial fringe and bubble packets"
        );
        let packet = peer.receive()?;
        match packet.id {
            12 => assert!(batch.replace(0).is_none()),
            46 => {
                *batch.as_mut().expect("chunk outside batch") += 1;
                let data = &packet.payload;
                let x = i32::from_be_bytes(data[..4].try_into().unwrap());
                let z = i32::from_be_bytes(data[4..8].try_into().unwrap());
                let pos = ChunkPos::new(x, z);
                if pos == TARGET {
                    assert!(!target);
                    target = true;
                    let state = wire_state(data, [16399, 42, 16386]);
                    eprintln!(
                        "First fringe packet {pos:?} at {:?}, gravel state {state}",
                        start.elapsed()
                    );
                    assert_eq!(
                        state,
                        registry.default_block_state("minecraft:gravel").unwrap() as usize
                    );
                }
                if pos == Arrival::Bubbles.center() {
                    assert!(!bubbles);
                    bubbles = true;
                    let expected = registry
                        .default_block_state("minecraft:bubble_column")
                        .unwrap() as usize;
                    for (z, top) in [(16373, 33), (16374, 32)] {
                        for y in 31..=top {
                            assert_eq!(wire_state(data, [16419, y, z]), expected);
                        }
                    }
                    eprintln!(
                        "First inner packet {pos:?} at {:?}, 5 bubbles",
                        start.elapsed()
                    );
                }
            }
            11 => {
                assert_eq!(
                    varint(&mut packet.payload.as_slice()),
                    batch.take().expect("batch start")
                );
                peer.send(11, &32_f32.to_be_bytes())?;
            }
            73 => {
                assert!(!accepted);
                confirm_spawn(&mut peer, &packet.payload, SPAWN)?;
                accepted = true;
            }
            45 => peer.send(28, &packet.payload)?,
            32 => panic!(
                "play disconnect {:?}",
                String::from_utf8_lossy(&packet.payload)
            ),
            _ => {}
        }
    }
    wait_for_pose(server, &mut peer, SPAWN)?;
    Ok(peer)
}

fn summary(phase: &str, chunk: &ChunkData) -> usize {
    let fields = chunk.to_nbt();
    let Some(Tag::List(sections)) = fields.get("PostProcessing") else {
        panic!("missing postprocessing")
    };
    assert_eq!(sections.len(), 24);
    let marks = sections
        .iter()
        .map(|section| match section {
            Tag::List(marks) => marks.len(),
            _ => panic!("malformed marks"),
        })
        .sum::<usize>();
    let blocks = chunk.block_ticks().unwrap();
    let fluids = chunk.fluid_ticks().unwrap();
    eprintln!(
        "{phase} {:?} marks={marks} block={} fluid={}",
        chunk.pos(),
        blocks.len(),
        fluids.len()
    );
    marks
}

fn observe(server: &LocalServer, phase: &str, pos: ChunkPos) -> Arc<ChunkData> {
    let access = server.world_access();
    let live = access.scheduler();
    let (send, recv) = mpsc::channel();
    let _task = live
        .queue_or_execute(pos, Priority::Normal, move || {
            let _ = send.send((access.scheduler().owns(pos), access.owned_chunk(pos)));
        })
        .unwrap();
    let (owns, snapshot) = recv.recv_timeout(TIMEOUT).expect("owner timeout");
    assert!(owns);
    let chunk = snapshot.expect("missing resident");
    assert_eq!(chunk.pos(), pos);
    assert!(
        live.ticking_state(pos).is_some_and(|(_, frozen)| frozen),
        "thawed {pos:?}"
    );
    eprintln!(
        "{phase} {pos:?} ticket={} metrics={:?}",
        live.ticket_level(pos),
        server.world_access().crabgen_metrics()
    );
    chunk
}

fn move_player(server: &LocalServer, peer: &mut Peer, to: [f64; 3]) -> io::Result<()> {
    let mut payload = Vec::new();
    for v in to {
        payload.extend_from_slice(&v.to_be_bytes());
    }
    payload.push(0);
    peer.send(30, &payload)?;
    wait_for_pose(server, peer, to)
}

fn promote(server: &LocalServer, registry: &RegistrySnapshot) -> io::Result<Vec<Arc<ChunkData>>> {
    let mut peer = login(server, registry)?;
    let first = observe(server, "Joined", TARGET);
    let marks = summary("Joined", &first);
    // Future generation may have sufficient halo to activate before the
    // packet, but even early activation must yield the full exact queues.
    if marks == 0 {
        check_activation(&first);
    }
    let bubble = Arrival::Bubbles.center();
    bubbles::verify(&observe(server, "Joined", bubble));
    let mut snapshots = Vec::new();
    for (phase, to) in [("Promoted", WEST), ("Returned", SPAWN), ("Repeated", WEST)] {
        move_player(server, &mut peer, to)?;
        let target = observe(server, phase, TARGET);
        summary(phase, &target);
        if to == WEST {
            assert!(
                server.world_access().scheduler().ticket_level(TARGET)
                    <= rustolia::ticket::BLOCK_TICKING_LEVEL
            );
        }
        snapshots.push(target);
        bubbles::verify(&observe(server, phase, bubble));
    }
    // Unmodified generated columns can be evicted without a disk write.
    // Force the checkpoint only after all movement observations are complete.
    check_resident(
        server,
        Some(registry.default_block_state(GEM).unwrap()),
        None,
        Arrival::Solo,
    )?;
    checkpoint(server, &mut peer)?;
    drop(peer);
    let start = Instant::now();
    while !server.players().is_empty() {
        assert!(start.elapsed() < TIMEOUT, "logout timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(snapshots)
}

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn visible_fringe_activates_on_promotion() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let world = root.path().join("world");
    let region = world.join("region");
    write_at(&world, SPAWN)?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    assert_eq!(registry.protocol_version(), 777);
    assert_eq!(registry.data_version(), 5023);
    let properties = ServerProperties::from_bytes(
        b"server-ip=127.0.0.1\nserver-port=0\nonline-mode=false\nwhite-list=false\n\
        enforce-secure-profile=false\nspawn-protection=0\nlevel-name=world\n\
        level-type=minecraft:normal\nlevel-seed=12345\ngenerate-structures=false\n\
        view-distance=2\nsimulation-distance=2\n",
    )?;

    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        registry.clone(),
        PlaySettings {
            threshold: -1,
            ..Default::default()
        },
    )?;
    pause(&server);
    let result = promote(&server, &registry);
    server.world_access().scheduler().unload(ORIGIN).unwrap();
    let shutdown = server.shutdown();
    let snapshots = result?;
    shutdown?;
    let mut file = RegionFile::open(&region, TARGET.into())?;
    let saved = file.read_chunk(TARGET)?.expect("saved fringe");
    let [x, y, z] = EDIT;
    assert_eq!(*saved.block(x, y, z).unwrap().name(), GEM);
    summary("Saved", &saved);
    for chunk in snapshots {
        check_activation(&chunk);
    }
    check_activation(&saved);
    Ok(())
}
