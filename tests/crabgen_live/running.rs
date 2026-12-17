//! Exercise cancellation and replacement after a live provider starts carving.
use super::{EDIT, GEM, SEED, TARGET, TIMEOUT, write_fixture};
use rustolia::{
    chunk::ChunkData,
    generation::TerrainMetrics,
    play::{DedicatedWorld, LocalServer, PlaySettings, WorldAccess},
    properties::ServerProperties,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    storage::RegionFile,
    ticket::{BLOCK_TICKING_LEVEL, ENTITY_TICKING_LEVEL, MAX_TICKET_LEVEL},
};
use std::{
    io,
    sync::{Arc, mpsc},
    thread,
    time::Instant,
};

const EAST: ChunkPos = ChunkPos::new(TARGET.x + 1, TARGET.z);

fn mounted(
    exercise: impl FnOnce(&WorldAccess, u32) -> io::Result<()>,
) -> io::Result<Option<ChunkData>> {
    let root = tempfile::tempdir()?;
    let world = root.path().join("world");
    write_fixture(&world)?;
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
    assert_eq!(access.seed(), Some(SEED));
    assert!(!access.is_chunk_generated(TARGET));
    assert!(access.scheduler().chunk_state(TARGET).is_none());
    let result = exercise(&access, gem);
    server.shutdown()?;
    result?;
    assert_eq!(access.crabgen_metrics(), None);
    match RegionFile::open(world.join("region"), TARGET.into()) {
        Ok(mut file) => file.read_chunk(TARGET),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn metrics(access: &WorldAccess) -> TerrainMetrics {
    access.crabgen_metrics().expect("mounted CrabGen provider")
}

fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < TIMEOUT, "timeout waiting for {what}");
        thread::yield_now();
    }
}

fn carving(access: &WorldAccess, before: TerrainMetrics) {
    wait_for("the first live carve", || {
        let now = metrics(access);
        assert_eq!(
            now.decorated_chunks, before.decorated_chunks,
            "missed carve"
        );
        now.active_workers > 0
    });
}

#[test]
#[ignore = "requires local 26.3 snapshots and CrabGen cache"]
fn stopping_during_generation_rejects_the_unpublished_column() -> io::Result<()> {
    let saved = mounted(|access, _| {
        let live = access.scheduler();
        let before = metrics(access);
        let (send, recv) = mpsc::channel();
        access.load_chunk_async(TARGET, true, false, move |loaded| {
            let _ = send.send(loaded);
        })?;
        carving(access, before);
        let cancelled = Instant::now();
        live.request_stop();
        // A cold column needs all 25 carved inputs. Prove the stop came
        // before the build finished, even on a fast worker.
        let stopped = metrics(access);
        assert!(stopped.terrain_inputs - before.terrain_inputs < 25);
        assert!(!recv.recv_timeout(TIMEOUT).map_err(io::Error::other)?);
        eprintln!("Cancel to rejected callback {:?}", cancelled.elapsed());
        // The reservation checks stop between batches. Completed pristine
        // output can remain cached, but must never get a ticket or be saved.
        assert!(live.is_stopped());
        assert!(live.chunk_state(TARGET).is_none());
        assert!(!access.is_chunk_loaded(TARGET.x, TARGET.z));
        assert!(!access.is_chunk_generated(TARGET));
        let done = metrics(access);
        assert_eq!(done.active_workers, 0);
        eprintln!("Executor stop during carve: {before:?} -> {stopped:?} -> {done:?}");
        Ok(())
    })?;
    assert!(saved.is_none());
    Ok(())
}

fn check_edit(chunk: &ChunkData) {
    let [x, y, z] = EDIT;
    assert_eq!(chunk.pos(), TARGET);
    assert_eq!(*chunk.status(), "minecraft:full");
    assert_eq!(*chunk.block(x, y, z).unwrap().name(), GEM);
}

fn on_owner(access: &WorldAccess, edit: Option<u32>) -> io::Result<()> {
    let (send, recv) = mpsc::channel();
    let owner = access.clone();
    access.load_chunk_async(TARGET, edit.is_some(), true, move |loaded| {
        let owned = owner.scheduler().owns(TARGET);
        let change = edit.map(|id| owner.plugin_set_block(EDIT, id));
        let _ = send.send((loaded, owned, change, owner.owned_chunk(TARGET)));
    })?;
    let (loaded, owned, change, chunk) = recv.recv_timeout(TIMEOUT).map_err(io::Error::other)?;
    assert!(loaded && owned);
    assert_eq!(change, edit.map(|_| Ok(true)));
    check_edit(&chunk.expect("published column on its owner"));
    Ok(())
}

#[test]
#[ignore = "requires local 26.3 snapshots and CrabGen cache"]
fn overlapping_demand_survives_withdrawal_and_empty_holder_replacement() -> io::Result<()> {
    let saved = mounted(|access, gem| {
        let live = access.scheduler();
        let before = metrics(access);
        live.load(TARGET).map_err(io::Error::other)?;
        assert_eq!(live.ticket_level(TARGET), MAX_TICKET_LEVEL);
        assert_eq!(access.plugin_chunk_ticket(TARGET, 1, true), Some(true));
        carving(access, before);

        // The forced loader takes real FULL tickets only after generation.
        // Retire the empty holder now and prove it actually disappeared.
        let replaced_at = Instant::now();
        live.unload(TARGET).map_err(io::Error::other)?;
        assert!(live.chunk_state(TARGET).is_none());
        live.load(TARGET).map_err(io::Error::other)?;
        assert_eq!(access.plugin_chunk_ticket(EAST, 2, true), Some(true));
        assert_eq!(access.plugin_chunk_ticket(TARGET, 1, false), Some(true));
        let replaced = metrics(access);
        assert!(replaced.terrain_inputs - before.terrain_inputs < 81);
        assert_eq!(live.ticket_level(TARGET), MAX_TICKET_LEVEL);
        assert!(!access.is_chunk_loaded(TARGET.x, TARGET.z));
        assert_eq!(access.plugin_chunk_tickets(None), Some(vec![(EAST, 2)]));

        // Withdrawing demand doesn't abort the forced loader's current
        // reservation. Its publication must respect any intervening edit.
        on_owner(access, Some(gem))?;
        wait_for("the shifted pin and retirement of the original pin", || {
            live.ticket_level(EAST) == ENTITY_TICKING_LEVEL
                && live.ticket_level(TARGET) == BLOCK_TICKING_LEVEL
                && access.is_chunk_loaded(EAST.x + 2, EAST.z)
        });
        on_owner(access, None)?;
        eprintln!(
            "Holder replacement to verified shifted owner {:?}",
            replaced_at.elapsed()
        );
        let done = metrics(access);
        // Two 5×5 windows one column apart have a 6×5 union and a 10×9
        // carved halo. The asynchronous edit shares this same build.
        assert_eq!(done.decorated_chunks - before.decorated_chunks, 30);
        assert_eq!(done.terrain_inputs - before.terrain_inputs, 90);
        assert_eq!(done.active_workers, 0);
        eprintln!("Replaced holder: {before:?} -> {replaced:?} -> {done:?}");
        assert_eq!(access.plugin_chunk_ticket(EAST, 2, false), Some(true));
        live.unload(TARGET).map_err(io::Error::other)?;
        wait_for("the populated holder to retire", || {
            live.chunk_state(TARGET).is_none()
        });
        assert!(!access.is_chunk_loaded(TARGET.x, TARGET.z));
        assert!(access.is_chunk_generated(TARGET));

        // Reacquire the edited chunk in the same mount with generation
        // disabled. The callback must still run on the owning region.
        let start = Instant::now();
        on_owner(access, None)?;
        let reload = metrics(access);
        assert_eq!(reload.terrain_inputs, done.terrain_inputs);
        assert_eq!(reload.decorated_chunks, done.decorated_chunks);
        eprintln!("Populated holder reacquired in {:?}", start.elapsed());
        wait_for("the reacquired holder to retire", || {
            live.chunk_state(TARGET).is_none()
        });
        Ok(())
    })?;
    check_edit(&saved.expect("durable owner edit"));
    Ok(())
}
