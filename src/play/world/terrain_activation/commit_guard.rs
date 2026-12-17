//! Hold a real fresh activation at the owner boundary after planning. The
//! ordinary view admission gate requires an entity-ticking center. A FULL
//! tile and a plugin can independently publish its east edge before then.

use super::{Activation, Batch, ChunkData, ChunkPos, World, save};
use crate::{
    chunk::DATA_VERSION,
    level::{ANVIL_VERSION, LevelMetadata, MountedJava},
    nbt::Tag,
    play::{
        PlaySettings,
        world::{RequestMode, Subscribers, Window, grid},
    },
    storage::RegionFile,
    ticket::ENTITY_TICKING_LEVEL,
};
use std::{
    fs, io,
    path::Path,
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

const SOURCE: ChunkPos = ChunkPos::new(1036, 1015);
const EAST: ChunkPos = ChunkPos::new(SOURCE.x + 1, SOURCE.z);
const EDIT: [i32; 3] = [EAST.x * 16 + 8, 319, EAST.z * 16 + 8];
const GEM: &str = "minecraft:diamond_block";
const VIEW: Activation = Activation::View { generate: true };

fn fixture(root: &Path) -> io::Result<()> {
    fs::create_dir(root.join("region"))?;
    fs::create_dir_all(root.join("players/data"))?;
    let settings = [
        ("seed", Tag::Long(12345)),
        ("generate_features", Tag::Byte(0)),
    ];
    let fields = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        (
            "Version",
            Tag::Compound([("Id", Tag::Int(DATA_VERSION))].into_iter().collect()),
        ),
        ("version", Tag::Int(ANVIL_VERSION)),
        ("SpawnX", Tag::Int(0)),
        ("SpawnY", Tag::Int(64)),
        ("SpawnZ", Tag::Int(0)),
        (
            "WorldGenSettings",
            Tag::Compound(settings.into_iter().collect()),
        ),
    ];
    let data = Tag::Compound(fields.into_iter().collect());
    LevelMetadata::from_nbt([("Data", data)].into_iter().collect())?
        .write_new(root.join("level.dat"))
}

fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "timeout waiting for {what}");
        thread::yield_now();
    }
}

fn queued(world: &World) -> bool {
    world.requests.lock().unwrap().iter().any(|job| {
        job.mode == RequestMode::View && job.center == SOURCE && job.expires > Instant::now()
    })
}

// An unchanged result alone proves nothing if a missing registry, incomplete
// halo or unsupported transition prevented the linked plan from forming.
fn preflight(world: &World, prepared: &mut [save::Prepared]) -> io::Result<[Arc<ChunkData>; 2]> {
    assert_eq!(prepared.len(), 25);
    let registry = world.registry.as_ref().expect("bound host registry");
    for entry in prepared.iter_mut() {
        assert!(entry.editable && entry.generated);
        Arc::make_mut(&mut entry.data).bind_live_blocks(world.dimension(), registry.clone());
    }
    let plan = Batch::prepare(world, SOURCE, VIEW, prepared)?;
    let pair = plan
        .fresh
        .iter()
        .find(|group| {
            group.iter().any(|c| c.pos() == SOURCE) && group.iter().any(|c| c.pos() == EAST)
        })
        .expect("real two-column bubble callback");
    let result = |pos| pair.iter().find(|chunk| chunk.pos() == pos).unwrap();
    let source = result(SOURCE);
    let east = result(EAST);
    // Same witness as tests/crabgen_live/edge.rs. Three callbacks enter
    // EAST ahead of its three local water requests.
    assert!(source.terrain_rows_empty() && east.terrain_rows_empty());
    assert_eq!(source.block_ticks().unwrap().len(), 4);
    assert_eq!(east.fluid_ticks().unwrap().len(), 6);
    assert_eq!(
        *source.block(16_591, 0, 16_249).unwrap().name(),
        "minecraft:bubble_column"
    );
    assert!(plan.sources[&SOURCE].terrain_marks().is_some());
    assert!(plan.sources[&EAST].terrain_marks().is_some());
    Ok([SOURCE, EAST].map(|pos| plan.sources[&pos].clone()))
}

fn replace_east(world: &World) -> io::Result<Arc<ChunkData>> {
    let access = world.access();
    let owner = access.clone();
    let gem = world
        .registry
        .as_ref()
        .unwrap()
        .default_block_state(GEM)
        .unwrap();
    let (tx, rx) = mpsc::channel();
    access.load_chunk_async(EAST, true, true, move |loaded| {
        let change = loaded.then(|| owner.plugin_set_block(EDIT, gem));
        let _ = tx.send((
            owner.scheduler().owns(EAST),
            change,
            owner.owned_chunk(EAST),
        ));
    })?;
    let (owned, change, data) = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;
    assert!(owned);
    assert_eq!(change, Some(Ok(true)));
    let edited = data.unwrap();
    assert_eq!(
        *edited.block(EDIT[0], EDIT[1], EDIT[2]).unwrap().name(),
        GEM
    );
    Ok(edited)
}

fn unchanged_work(before: &ChunkData, after: &ChunkData) {
    assert_eq!(before.pos(), after.pos());
    assert_eq!(before.block_ticks().unwrap(), after.block_ticks().unwrap());
    assert_eq!(before.fluid_ticks().unwrap(), after.fluid_ticks().unwrap());
    assert_eq!(
        before.to_nbt().get("PostProcessing"),
        after.to_nbt().get("PostProcessing")
    );
}

fn race(world: &World) -> io::Result<Window> {
    let mut reserved = world
        .reserve_columns(SOURCE, grid(SOURCE), None, VIEW, None, || false)?
        .expect("cold view reservation");
    let [source, east] = preflight(world, &mut reserved.prepared)?;
    // The reservation keeps its original file guards on this thread. Open
    // the competing FULL-only 5×5 on another loader before starting the
    // bounded dispatch wait. Its west edge covers EAST but excludes SOURCE.
    let tile = thread::scope(|scope| {
        scope
            .spawn(|| world.full_tile(ChunkPos::new(EAST.x + 2, EAST.z), true, None, || false))
            .join()
            .unwrap()
    })?
    .expect("first east publication");
    let old = Arc::downgrade(&tile.visible[&EAST]);
    assert!(!tile.visible.contains_key(&SOURCE));
    assert!(world.dirty.pending(EAST).is_none());
    let subscribers = Arc::new(Subscribers::default());
    let prepared = reserved.prepared;
    thread::scope(|scope| -> io::Result<Window> {
        let subscription = subscribers.clone();
        let job = scope.spawn(move || world.activate_columns(SOURCE, prepared, subscription, VIEW));
        // Production dispatch enqueues this closure only after Batch::prepare.
        // No scheduler sleep or terrain counter is used to infer readiness.
        wait_until("prepared view awaiting its owner", || queued(world));
        assert!(world.live.ticket_level(SOURCE) > ENTITY_TICKING_LEVEL);
        drop(tile);
        wait_until("retired east holder", || {
            old.upgrade().is_none() && world.live.chunk_state(EAST).is_none()
        });
        let edited = replace_east(world)?;
        let winner = world.dirty.pending(EAST).expect("edited replacement");
        assert_ne!(old.as_ptr(), Arc::as_ptr(&winner));
        assert!(queued(world) && !job.is_finished());
        let ticket = world.next.fetch_add(1, Ordering::Relaxed);
        assert!(
            world
                .live
                .add_ticket(SOURCE, ticket, ENTITY_TICKING_LEVEL, 0)
                .map_err(io::Error::other)?
        );
        let mut window = Window {
            effects: world.effects.clone(),
            center: SOURCE,
            ticket,
            live: world.live.clone(),
            subscribers,
            visible: Default::default(),
        };
        window.visible = job.join().unwrap()?;
        assert!(Arc::ptr_eq(&winner, &window.visible[&EAST]));
        let receiver = winner.read().unwrap().clone();
        assert!(Arc::ptr_eq(&receiver, &edited));
        unchanged_work(&east, &receiver);
        let actual = window.visible[&SOURCE].read().unwrap().clone();
        assert_eq!(
            *actual.block(16_591, 0, 16_249).unwrap().name(),
            "minecraft:water"
        );
        unchanged_work(&source, &actual);
        assert!(world.dirty.pending(SOURCE).is_none());
        Ok(window)
    })
}

fn exercise(world: &World, root: &Path) -> io::Result<()> {
    let held = race(world)?;
    // No cached player window was inserted by the diagnostic. A normal
    // view must re-reserve and keep these now-visible images on the retry.
    let (retry, _) = world.watch(SOURCE)?;
    for pos in [SOURCE, EAST] {
        let previous = held.visible[&pos].read().unwrap().clone();
        assert!(Arc::ptr_eq(&previous, &retry.chunk(pos).unwrap()));
    }
    drop(held);
    world.save_chunks()?;
    let mut region = RegionFile::open(root.join("region"), EAST.into())?;
    let saved = region.read_chunk(EAST)?.expect("edited east saved");
    assert_eq!(*saved.block(EDIT[0], EDIT[1], EDIT[2]).unwrap().name(), GEM);
    unchanged_work(&retry.chunk(EAST).unwrap(), &saved);
    assert!(region.read_chunk(SOURCE)?.is_none());
    Ok(())
}

#[test]
#[ignore = "requires Java 26.3 snapshots and CRABGEN_DATA_263"]
fn prepared_edge_rejects_replaced_receiver_before_owner_publication() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    fixture(root.path())?;
    let (world, executor) =
        World::open_java(MountedJava::primary(root.path())?, &PlaySettings::default())?;
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();
    assert!(world.access().crabgen_metrics().is_some());
    let result = exercise(&world, root.path());
    world.stop_streaming()?;
    executor.shutdown().unwrap();
    result
}
