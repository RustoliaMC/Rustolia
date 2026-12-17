//! Freeze fresh 5×5 windows before forced activation. Capture their 3×3 interiors
//! in four independent mounted saves. No player, packet or async load warms the area.
//! CRABGEN_SQUARE_CAPTURE_263 must name a new directory. CRABGEN_SQUARE_SIDE_263
//! optionally crops the 32×32 square to a smaller side, starting at (1008,1008).
//! CRABGEN_SQUARE_SEED_ZERO_263=1 selects a seed-zero square around the origin.
//! Side 32 spans -16..=15 and side 3 captures -2..=0 in a single owner turn.
//! CRABGEN_SQUARE_STRUCTURES_263=1 enables structures for either seed. Set
//! RUSTOLIA_DATA_DIR when template snapshots are outside target/registry.
use super::{Arrival, PLAYER, SEED, TIMEOUT, capture_chunk, write_configured};
use rustolia::{
    generation::TerrainMetrics,
    play::{DedicatedWorld, LocalServer, PlaySettings, WorldAccess},
    properties::ServerProperties,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    tick::Action,
    ticket::ENTITY_TICKING_LEVEL,
};
use std::{
    collections::BTreeSet,
    env, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
struct Square {
    low: i32,
    side: i32,
    seed: i64,
    structures: bool,
}

fn flag(key: &str) -> bool {
    match env::var_os(key) {
        None => false,
        Some(value) if value == "1" => true,
        _ => panic!("set {key}=1 or leave it unset"),
    }
}

impl Square {
    fn requested() -> Self {
        let side = env::var_os("CRABGEN_SQUARE_SIDE_263").map_or(32, |v| {
            v.to_str().unwrap().parse::<i32>().expect("square side")
        });
        assert!((1..=32).contains(&side));
        let (low, seed) = if flag("CRABGEN_SQUARE_SEED_ZERO_263") {
            (-(side + 1) / 2, 0)
        } else {
            (1008, SEED)
        };
        Self {
            low,
            side,
            seed,
            structures: flag("CRABGEN_SQUARE_STRUCTURES_263"),
        }
    }
}

fn grid(center: ChunkPos, radius: i32) -> impl Iterator<Item = ChunkPos> {
    (-radius..=radius).flat_map(move |dz| {
        (-radius..=radius).map(move |dx| ChunkPos::new(center.x + dx, center.z + dz))
    })
}

fn centers(square: Square, pass: i32) -> impl Iterator<Item = ChunkPos> {
    let count = (square.side + 2) / 3;
    ((pass / 2)..count).step_by(2).flat_map(move |j| {
        ((pass % 2)..count)
            .step_by(2)
            .map(move |i| ChunkPos::new(square.low + 1 + 3 * i, square.low + 1 + 3 * j))
    })
}

fn wait_for(center: ChunkPos, what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < TIMEOUT,
            "timeout waiting for {what} at {center:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn frozen(access: &WorldAccess, center: ChunkPos) -> bool {
    let live = access.scheduler();
    grid(center, 2).all(|pos| live.ticking_state(pos).is_some_and(|(_, paused)| paused))
}

fn pause(access: &WorldAccess, center: ChunkPos) {
    // Explicit scheduler holders alone have level 44. Attach all 25 first
    // so no required owner starts its game clock during the real request.
    let live = access.scheduler();
    for pos in grid(center, 2) {
        live.load(pos).unwrap();
    }
    wait_for(center, "one region", || {
        live.owner(center)
            .is_some_and(|owner| grid(center, 2).all(|pos| live.owner(pos) == Some(owner)))
    });
    live.control(center).unwrap().post(Action::Pause).unwrap();
    wait_for(center, "paused clocks", || frozen(access, center));
    assert!(grid(center, 2).all(|p| !access.is_chunk_loaded(p.x, p.z)));
}

// A plugin pin is asynchronous. Read the publication index only after the
// owner has installed the whole window, then take immutable snapshots in
// one frozen turn. Serialize and write them on the calling test thread.
fn capture(
    server: &LocalServer,
    center: ChunkPos,
    square: Square,
    output: &Path,
) -> io::Result<usize> {
    let access = server.world_access();
    let live = access.scheduler();
    wait_for(center, "forced publication", || {
        grid(center, 2).all(|p| access.is_chunk_loaded(p.x, p.z))
    });
    assert_eq!(live.ticket_level(center), ENTITY_TICKING_LEVEL);
    assert!(frozen(&access, center));
    let (send, recv) = mpsc::channel();
    let _task = live
        .schedule(center, 1, None, move |_, tick| {
            let images = grid(center, 1)
                .filter(|pos| pos.x < square.low + square.side && pos.z < square.low + square.side)
                .map(|pos| (pos, access.owned_chunk(pos)))
                .collect::<Vec<_>>();
            let _ = send.send((tick.runs_game_elements, images));
        })
        .unwrap();
    let (running, images) = recv.recv_timeout(TIMEOUT).expect("frozen owner turn");
    assert!(!running, "thawed {center:?}");
    let count = images.len();
    for (pos, image) in images {
        let chunk = image.expect("missing forced resident");
        assert_eq!(chunk.pos(), pos);
        assert_eq!(chunk.data_version(), 5023);
        assert_eq!(*chunk.status(), "minecraft:full");
        capture_chunk(Some(output), &format!("{}.{}.nbt", pos.x, pos.z), &chunk)?;
    }
    Ok(count)
}

fn window(
    server: &LocalServer,
    center: ChunkPos,
    square: Square,
    output: &Path,
) -> io::Result<usize> {
    let access = server.world_access();
    let live = access.scheduler();
    let before = access.crabgen_metrics().expect("mounted CrabGen provider");
    pause(&access, center);
    assert_eq!(access.crabgen_metrics(), Some(before));
    let plugin = u32::try_from(1 + 32 * (center.z - square.low) + center.x - square.low).unwrap();
    assert_eq!(access.plugin_chunk_ticket(center, plugin, true), Some(true));
    let result = capture(server, center, square, output);
    assert_eq!(
        access.plugin_chunk_ticket(center, plugin, false),
        Some(true)
    );
    for pos in grid(center, 2) {
        live.unload(pos).unwrap();
    }
    let written = result?;
    let after = access.crabgen_metrics().unwrap();
    assert_eq!(after.decorated_chunks - before.decorated_chunks, 25);
    Ok(written)
}

fn check_starts(square: Square, pass: i32, metrics: TerrainMetrics) {
    if !square.structures {
        assert_eq!(metrics.structure_owners, 0);
        assert_eq!(metrics.structure_starts, 0);
        return;
    }
    // Each forced 5×5 window requires a radius-eight start neighborhood
    // around every target. Count overlaps once. Other terrain inputs,
    // cache evictions and templates can all increase the observed count.
    let required = centers(square, pass)
        .flat_map(|center| grid(center, 2 + 8))
        .collect::<BTreeSet<_>>();
    eprintln!(
        "Pass {pass} requires at least {} start owners, observed {metrics:?}",
        required.len()
    );
    assert!(metrics.structure_owners >= required.len() as u64);
    // An arbitrary small square can have no accepted starts. This owner
    // has independent stock evidence from the seed-12345 trial capture.
    if square.seed == SEED && required.contains(&Arrival::Trial.center()) {
        assert!(metrics.structure_starts > 0);
    }
}

fn run_pass(
    registry: Arc<RegistrySnapshot>,
    square: Square,
    pass: i32,
    output: &Path,
) -> io::Result<usize> {
    let root = tempfile::tempdir()?;
    write_configured(
        &root.path().join("world"),
        PLAYER,
        square.seed,
        square.structures,
    )?;
    let raw = format!(
        "server-ip=127.0.0.1\nserver-port=0\nonline-mode=false\nlevel-name=world\n\
          level-type=minecraft:normal\nlevel-seed={}\ngenerate-structures={}\n\
          view-distance=2\nsimulation-distance=2\n",
        square.seed, square.structures
    );
    let properties = ServerProperties::from_bytes(raw.as_bytes())?;
    assert_eq!(properties.world_seed, square.seed);
    assert_eq!(properties.generate_structures, square.structures);
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        registry,
        PlaySettings::default(),
    )?;
    assert_eq!(server.world_access().seed(), Some(square.seed));
    let start = Instant::now();
    let result = centers(square, pass).try_fold(0, |total, center| {
        let written = window(&server, center, square, output)?;
        eprintln!(
            "Pass {pass} {center:?} +{written}, {} columns in {:?}",
            total + written,
            start.elapsed()
        );
        Ok::<_, io::Error>(total + written)
    });
    // A paused owner doesn't expire one-tick ticket removals. Close each
    // world before starting the next pass, including on a failed write.
    let metrics = server
        .world_access()
        .crabgen_metrics()
        .expect("mounted CrabGen provider");
    let queue = server
        .world_access()
        .peak_stream_queue()
        .expect("live world");
    eprintln!("Pass {pass}, peak stream queue {queue}");
    server.shutdown()?;
    let written = result?;
    check_starts(square, pass, metrics);
    Ok(written)
}

#[test]
#[ignore = "requires local 26.3 inputs and a new CRABGEN_SQUARE_CAPTURE_263 directory"]
fn frozen_forced_owner_square() -> io::Result<()> {
    let output =
        PathBuf::from(env::var_os("CRABGEN_SQUARE_CAPTURE_263").expect("new capture directory"));
    let square = Square::requested();
    eprintln!(
        "Seed {}, {}..={} on both axes, structures={}",
        square.seed,
        square.low,
        square.low + square.side - 1,
        square.structures
    );
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    assert_eq!(registry.data_version(), 5023);
    // Refuse even an existing empty directory. capture_chunk also uses
    // create_new for every file, so overlapping intervals cannot hide.
    fs::create_dir(&output)?;
    let mut total = 0;
    for pass in 0..4 {
        if centers(square, pass).next().is_some() {
            total += run_pass(registry.clone(), square, pass, &output)?;
        }
    }
    assert_eq!(total, usize::try_from(square.side * square.side).unwrap());
    eprintln!("Captured {total} fresh owner columns");
    Ok(())
}
