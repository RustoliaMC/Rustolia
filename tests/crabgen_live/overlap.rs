//! Concurrent plugin requests through the live terrain pool and region scheduler.
use super::{EDIT, GEM, SEED, TARGET, TIMEOUT, write_fixture};
use rustolia::{
    chunk::ChunkData,
    play::{DedicatedWorld, LocalServer, PlaySettings, PluginBlockError, WorldAccess},
    properties::ServerProperties,
    queue::{Priority, QueueKind},
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    storage::RegionFile,
};
use std::{
    fs, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

const NEIGHBOR: ChunkPos = ChunkPos::new(TARGET.x + 1, TARGET.z);

struct Observation {
    urgent: bool,
    loaded: bool,
    owned: bool,
    before: Option<Arc<ChunkData>>,
    edit: Option<Result<bool, PluginBlockError>>,
    after: Option<Arc<ChunkData>>,
}

fn submit(
    access: WorldAccess,
    gem: u32,
    done: mpsc::Sender<Observation>,
    stray: mpsc::Sender<bool>,
) -> io::Result<()> {
    let live = access.scheduler();
    if !live.owns_area(TARGET, NEIGHBOR) {
        return Err(io::Error::other("expected one owner for adjacent columns"));
    }
    // Both calls must be pending before this owner can claim either activation.
    // Urgency affects priority, so let whichever callback arrives first edit.
    let edited = Arc::new(AtomicBool::new(false));
    for urgent in [false, true] {
        let owner = access.clone();
        let edited = edited.clone();
        let done = done.clone();
        access.load_chunk_async(TARGET, true, urgent, move |loaded| {
            let owned = owner.scheduler().owns(TARGET);
            let before = owner.owned_chunk(TARGET);
            let edit = (loaded && owned && !edited.swap(true, Ordering::Relaxed))
                .then(|| owner.plugin_set_block(EDIT, gem));
            let after = owner.owned_chunk(TARGET);
            let _ = done.send(Observation {
                urgent,
                loaded,
                owned,
                before,
                edit,
                after,
            });
        })?;
    }

    // load_chunk_async has no cancellation handle after submission. Cancel
    // a separate queued producer while its region is still ours.
    let pending = live
        .queue_task(NEIGHBOR, QueueKind::Chunk, Priority::Normal, move || {
            let _ = access.load_chunk_async(NEIGHBOR, true, false, move |loaded| {
                let _ = stray.send(loaded);
            });
        })
        .map_err(io::Error::other)?;
    if !pending.cancel() || pending.cancel() {
        return Err(io::Error::other(
            "expected exactly one successful cancellation",
        ));
    }
    Ok(())
}

fn overlap(access: &WorldAccess, gem: u32) -> io::Result<()> {
    let before = access.crabgen_metrics().expect("mounted CrabGen provider");
    assert_eq!(access.seed(), Some(SEED));
    assert!(!access.is_chunk_generated(TARGET));
    assert!(!access.is_chunk_loaded(TARGET.x, TARGET.z));
    let (done, results) = mpsc::channel();
    let (stray, cancelled) = mpsc::channel();
    let (sent, submission) = mpsc::channel();
    let owner = access.clone();
    access
        .scheduler()
        .queue_task(TARGET, QueueKind::Chunk, Priority::Normal, move || {
            let _ = sent.send(submit(owner, gem, done, stray));
        })
        .map_err(io::Error::other)?;
    submission
        .recv_timeout(TIMEOUT)
        .map_err(io::Error::other)??;
    assert_eq!(cancelled.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    let first = results.recv_timeout(TIMEOUT).map_err(io::Error::other)?;
    let second = results.recv_timeout(TIMEOUT).map_err(io::Error::other)?;
    assert_ne!(first.urgent, second.urgent);
    let [x, y, z] = EDIT;
    for request in [&first, &second] {
        assert!(request.loaded && request.owned);
        let chunk = request.after.as_ref().expect("published on owner");
        assert_eq!(chunk.pos(), TARGET);
        assert_eq!(*chunk.status(), "minecraft:full");
        assert_eq!(*chunk.block(x, y, z).unwrap().name(), GEM);
    }
    let cold = first.before.unwrap();
    assert_eq!(*cold.block(x, y, z).unwrap().name(), "minecraft:air");
    assert_eq!(first.edit, Some(Ok(true)));
    assert_eq!(second.edit, None);
    // Check that the second callback saw the same live edit, then count the
    // 5 x 5 pristine terrain inputs and single decorated output behind it.
    assert!(Arc::ptr_eq(&first.after.unwrap(), &second.before.unwrap()));
    assert!(access.is_chunk_generated(TARGET));
    let completed = access.crabgen_metrics().expect("live CrabGen provider");
    eprintln!("Overlapping requests: {before:?} -> {completed:?}");
    assert_eq!(completed.terrain_inputs - before.terrain_inputs, 25);
    assert_eq!(completed.decorated_chunks - before.decorated_chunks, 1);
    assert_eq!(completed.active_workers, 0);
    assert_eq!(completed.peak_workers, 1);

    let (send, recv) = mpsc::channel();
    let owner = access.clone();
    access.load_chunk_async(NEIGHBOR, false, false, move |loaded| {
        let _ = send.send((
            loaded,
            owner.scheduler().owns(NEIGHBOR),
            owner.owned_chunk(NEIGHBOR).is_some(),
        ));
    })?;
    assert_eq!(
        recv.recv_timeout(TIMEOUT).map_err(io::Error::other)?,
        (false, true, false)
    );
    assert!(!access.is_chunk_generated(NEIGHBOR));
    assert_eq!(access.crabgen_metrics(), Some(completed));
    Ok(())
}

#[test]
#[ignore = "requires local 26.3 registry and structure-free terrain inputs"]
fn concurrent_loads_share_one_owner_edit_and_reject_stale_access() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let world = root.path().join("world");
    let level_bytes = write_fixture(&world)?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let gem = registry.default_block_state(GEM).unwrap();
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
    let access = server.world_access();
    let result = overlap(&access, gem);
    let shutdown = server.shutdown();
    result?;
    shutdown?;
    assert_eq!(access.crabgen_metrics(), None);

    let (send, recv) = mpsc::channel();
    assert!(
        access
            .load_chunk_async(NEIGHBOR, true, true, move |loaded| {
                let _ = send.send(loaded);
            })
            .is_err()
    );
    assert_eq!(recv.try_recv(), Err(mpsc::TryRecvError::Disconnected));

    let mut file = RegionFile::open(world.join("region"), TARGET.into())?;
    let chunk = file.read_chunk(TARGET)?.expect("saved plugin edit");
    let [x, y, z] = EDIT;
    assert_eq!(chunk.pos(), TARGET);
    assert_eq!(chunk.data_version(), 5023);
    assert_eq!(*chunk.status(), "minecraft:full");
    assert_eq!(*chunk.block(x, y, z).unwrap().name(), GEM);
    assert!(file.read_chunk(NEIGHBOR)?.is_none());
    assert_eq!(fs::read(world.join("level.dat"))?, level_bytes);
    Ok(())
}
