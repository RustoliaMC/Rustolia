//! Compare one-at-a-time and concurrent loads across four Anvil regions.
use super::{TARGET, TIMEOUT, write_fixture};
use rustolia::{
    chunk::ChunkData,
    generation::TerrainMetrics,
    play::{DedicatedWorld, LocalServer, PlaySettings, WorldAccess},
    properties::ServerProperties,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

type Published = BTreeMap<ChunkPos, Arc<ChunkData>>;

fn collect(access: &WorldAccess, flight: usize) -> io::Result<(Published, TerrainMetrics)> {
    let requests = (-1..=1)
        .flat_map(|z| (-1..=1).map(move |x| ChunkPos::new(TARGET.x + x, TARGET.z + z)))
        .collect::<Vec<_>>();
    let before = access.crabgen_metrics().expect("mounted CrabGen provider");
    let mut chunks = BTreeMap::new();
    let mut waits = Vec::new();
    let start = Instant::now();
    for batch in requests.chunks(flight) {
        let (send, recv) = mpsc::channel();
        for &pos in batch {
            let owner = access.clone();
            let send = send.clone();
            let sent = Instant::now();
            access.load_chunk_async(pos, true, false, move |loaded| {
                let chunk = owner.owned_chunk(pos);
                let _ = send.send((
                    pos,
                    loaded,
                    owner.scheduler().owns(pos),
                    chunk,
                    sent.elapsed(),
                ));
            })?;
        }
        drop(send);
        for _ in batch {
            let (pos, loaded, owned, chunk, wait) =
                recv.recv_timeout(TIMEOUT).map_err(io::Error::other)?;
            assert!(loaded && owned, "load failed at {pos:?}");
            let chunk = chunk.expect("full chunk on owner");
            assert_eq!(chunk.pos(), pos);
            assert_eq!(*chunk.status(), "minecraft:full");
            assert!(chunks.insert(pos, chunk).is_none());
            waits.push(wait);
        }
    }
    let elapsed = start.elapsed();
    let after = access.crabgen_metrics().expect("live CrabGen provider");
    report(flight, elapsed, &mut waits, after);
    let queue = access.peak_stream_queue().expect("live world");
    eprintln!("{flight} in flight, peak stream queue {queue}");
    assert!((1..=flight).contains(&queue));
    // The nine 5×5 carved windows have a single 7×7 union.
    assert_eq!(after.terrain_inputs - before.terrain_inputs, 49);
    assert_eq!(after.decorated_chunks - before.decorated_chunks, 9);
    assert_eq!(after.active_workers, 0);
    assert_eq!(chunks.len(), requests.len());
    Ok((chunks, after))
}

fn report(flight: usize, elapsed: Duration, waits: &mut [Duration], metrics: TerrainMetrics) {
    waits.sort_unstable();
    let p50 = waits[waits.len() / 2];
    let p95 = waits[(95 * waits.len()).div_ceil(100) - 1];
    eprintln!(
        "{flight} in flight, {} owner callbacks in {elapsed:?}, median {p50:?}, p95 {p95:?}, {metrics:?}",
        waits.len()
    );
}

fn run(registry: Arc<RegistrySnapshot>, flight: usize) -> io::Result<(Published, TerrainMetrics)> {
    let root = tempfile::tempdir()?;
    write_fixture(&root.path().join("world"))?;
    let properties = ServerProperties::from_bytes(
        b"server-ip=127.0.0.1\nserver-port=0\nonline-mode=false\nlevel-name=world\n\
          level-type=minecraft:normal\nlevel-seed=12345\ngenerate-structures=false\n\
          view-distance=2\nsimulation-distance=2\n",
    )?;
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        registry,
        PlaySettings::default(),
    )?;
    let result = collect(&server.world_access(), flight);
    server.shutdown()?;
    result
}

#[test]
#[ignore = "requires local 26.3 snapshots and CrabGen cache"]
fn parallel_requests_reuse_one_halo_across_region_boundaries() -> io::Result<()> {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (serial, first) = run(registry.clone(), 1)?;
    let (parallel, second) = run(registry, 9)?;
    assert_eq!(first.peak_workers, 1);
    assert_eq!(first.ordered_marks, second.ordered_marks);
    for (pos, expected) in serial {
        let observed = parallel[&pos].to_nbt();
        let expected = expected.to_nbt();
        assert!(expected == observed, "different chunk NBT at {pos:?}");
    }
    Ok(())
}
