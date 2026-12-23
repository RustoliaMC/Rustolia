//! A region tick acknowledges the ticket. The host save thread waits for
//! that acknowledgement and checkpoints published data.
use crate::level::BuiltinDimension;
use crate::play::{
    LocalServer, PearlSave, SaveAllHandle, SaveAllSink, checkpoint::Checkpoints, dimensions::Worlds,
};
use crate::region::RegionId;
use crate::scheduler::TickWorld;
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const FAILED: &str = "Could not save the game (is there enough space on the disk?)";
const CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(10);
type SaveJob = Box<dyn FnOnce() -> io::Result<()> + Send>;

#[derive(Clone)]
struct SaveContext {
    worlds: Arc<Worlds>,
    checkpoints: Arc<Checkpoints>,
    disk: Arc<Mutex<()>>,
}

impl SaveContext {
    fn for_server(server: &LocalServer) -> Self {
        Self {
            worlds: server.worlds.clone(),
            checkpoints: server.roster.checkpoints.clone(),
            disk: server.region_save_io.clone(),
        }
    }

    fn region_job(
        &self,
        dimension: BuiltinDimension,
        id: RegionId,
        flush: bool,
    ) -> Option<SaveJob> {
        let world = &self.worlds.get(dimension)?.world;
        let ticket = world.live.save_ticket(id)?;
        let world = world.clone();
        let context = self.clone();
        Some(Box::new(move || {
            if TickWorld::is_worker() {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "region save on tick worker",
                ));
            }
            ticket.wait()?;
            context.checkpoint(&world.live, true, || {
                // Ground items and player inventories share a dimension
                // checkpoint. Keep their mutations and dirty columns together.
                world.save_ground_and_chunks(PearlSave::All)?;
                if flush && cfg!(unix) {
                    context.worlds.flush_directories()?;
                }
                Ok(())
            })
        }))
    }

    fn checkpoint(
        &self,
        live: &TickWorld,
        players: bool,
        save: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let _disk = self.disk.lock().unwrap_or_else(|e| e.into_inner());
        if live.is_stopped() {
            return Err(io::Error::other("save after server shutdown"));
        }
        let _pause = self
            .checkpoints
            .pause_selected(CHECKPOINT_TIMEOUT, players)?;
        save()
    }
}

impl crate::play::WorldAccess {
    pub(crate) fn plugin_save_ground_and_chunks(&self) -> io::Result<()> {
        let world = self.world.upgrade().ok_or_else(|| io::Error::other("world retired"))?;
        world.save_ground_and_chunks(PearlSave::All)
    }

    pub(crate) fn plugin_region_save(
        &self,
        players: &crate::play::PlayerEntities,
        regions: Vec<RegionId>,
        flush: bool,
    ) -> Option<SaveJob> {
        let world = self.world.upgrade()?;
        let checkpoints = players.checkpoints.clone();
        let tickets: Vec<_> = regions
            .into_iter()
            .filter_map(|id| world.live.save_ticket(id))
            .collect();
        if tickets.is_empty() {
            return None;
        }
        let world = Arc::downgrade(&world);
        Some(Box::new(move || {
            for ticket in &tickets {
                ticket.wait()?;
            }
            let world = world
                .upgrade()
                .ok_or_else(|| io::Error::other("world retired"))?;
            let checkpoints = checkpoints
                .upgrade()
                .ok_or_else(|| io::Error::other("server stopped"))?;
            let _pause = checkpoints.pause(CHECKPOINT_TIMEOUT)?;
            world.save_ground_and_chunks(PearlSave::All)?;
            if flush && cfg!(unix) {
                if world.in_place_java() {
                    world.flush_java_directories()?;
                } else {
                    std::fs::File::open(world.save.root())?.sync_all()?;
                }
            }
            drop(_pause);
            world.notify_saved();
            Ok(())
        }))
    }
}

impl LocalServer {
    /// The host can retain this provider without keeping a server alive.
    /// None denotes an unavailable region or an already propagated ticket.
    pub fn region_save_provider(
        &self,
    ) -> impl Fn(BuiltinDimension, RegionId, bool) -> Option<SaveJob> + Send + Sync + 'static + use<>
    {
        let worlds = Arc::downgrade(&self.worlds);
        let checkpoints = Arc::downgrade(&self.roster.checkpoints);
        let disk = Arc::downgrade(&self.region_save_io);
        move |dimension, id, flush| {
            SaveContext {
                worlds: worlds.upgrade()?,
                checkpoints: checkpoints.upgrade()?,
                disk: disk.upgrade()?,
            }
            .region_job(dimension, id, flush)
        }
    }

    /// Save global state, then propagate a save ticket to each live region.
    /// The sink receives messages in order and one failure callback per
    /// failed save. The handle returns the first I/O error, if any.
    pub fn save_all_async(
        &self,
        flush: bool,
        autosave_pearls: bool,
        sink: impl SaveAllSink + Send + 'static,
    ) -> SaveAllHandle {
        let (complete, done) = mpsc::channel();
        // Keep the sink available to report an OS thread creation failure.
        let sink = Arc::new(Mutex::new(Some(sink)));
        let worker_sink = sink.clone();
        let worker_complete = complete.clone();
        let context = SaveContext::for_server(self);
        let time = self.time.clone();
        let directory = self.directory.clone();
        let storage = self.command_storage.clone();
        let started = thread::Builder::new()
            .name("rustolia-save-all".into())
            .spawn(move || {
                let mut sink = worker_sink.lock().unwrap().take().unwrap();
                // Only the dimension pass snapshots inventories and ground.
                // Serialize global data without requesting another player save.
                let global = context.checkpoint(&context.worlds.primary().live, false, || {
                    let primary = context.worlds.primary();
                    time.save()?;
                    if let Some(difficulty) = &primary.difficulty {
                        difficulty.save()?;
                    }
                    primary.save_maps()?;
                    storage.save(&directory)?;
                    for level in context.worlds.active_levels() {
                        let world = &level.world;
                        let clock = world.time.as_ref().unwrap_or(&time);
                        if world.dimension() != BuiltinDimension::Overworld {
                            clock.save()?;
                            if let Some(difficulty) = &world.difficulty {
                                difficulty.save()?;
                            }
                        }
                        world.border.save(clock.game_time())?;
                        world.save_spawn()?;
                        world.save_persistent_data()?;
                        world.save_forced_chunks()?;
                        if autosave_pearls {
                            world.autosave_pearls()?;
                        }
                    }
                    if autosave_pearls {
                        context.worlds.save_canvas_pearls()?;
                    }
                    Ok(())
                });
                let result = match global {
                    Ok(()) => {
                        sink.message("Saved global data");
                        context.save_regions(flush, &mut sink)
                    }
                    Err(error) => {
                        sink.failure(FAILED, &error);
                        Err(error)
                    }
                };
                let _ = worker_complete.send(result);
            });
        if let Err(error) = started {
            let mut sink = sink.lock().unwrap().take().unwrap();
            sink.failure(FAILED, &error);
            let _ = complete.send(Err(error));
        }
        SaveAllHandle(done)
    }
}

// A detached mob belongs to the source snapshot until try_transfer publishes
// it at the destination. Keep the same generation across every dimension,
// including the intervals between their immutable resident snapshots.
fn checkpoint_dimensions<T>(
    checkpoints: &Checkpoints,
    dimensions: impl IntoIterator<Item = T>,
    mut save: impl FnMut(T) -> io::Result<()>,
) -> io::Result<()> {
    let _pause = checkpoints.pause(CHECKPOINT_TIMEOUT)?;
    for dimension in dimensions {
        save(dimension)?;
    }
    Ok(())
}

impl SaveContext {
    fn save_regions(&self, flush: bool, sink: &mut impl SaveAllSink) -> io::Result<()> {
        let start = Instant::now();
        let mut dimensions = Vec::new();
        let mut total = 0;
        for level in self.worlds.active_levels() {
            let world = &level.world;
            if world.live.is_stopped() {
                let error = io::Error::other("region save after server shutdown");
                sink.failure(FAILED, &error);
                return Err(error);
            }
            let tickets: Vec<_> = world
                .live
                .region_ids()
                .into_iter()
                .filter_map(|id| world.live.save_ticket(id))
                .collect();
            total += tickets.len();
            dimensions.push((world, tickets));
        }
        if total == 0 {
            sink.message("No regions to save");
        } else {
            sink.message(&format!("Saving {total} regions"));
        }

        // Wait without the disk lock or a player pause. Retain tickets through
        // the write so a concurrent provider cannot propagate them again.
        let mut last_progress = start;
        let mut done = 0;
        let mut failure = None;
        let mut ready = Vec::new();
        for (world, tickets) in &dimensions {
            let mut count = 0;
            for ticket in tickets {
                match ticket.wait() {
                    Ok(true) => count += 1,
                    Ok(false) => {}
                    Err(error) => {
                        sink.failure(FAILED, &error);
                        failure.get_or_insert(error);
                    }
                }
                done += 1;
                let now = Instant::now();
                if done < total && now.duration_since(last_progress) > Duration::from_secs(1) {
                    let pct = 100.0 * done as f64 / total as f64;
                    sink.message(&format!("Saving all regions ({done}/{total}, {pct:.2}%)"));
                    last_progress = now;
                }
            }
            // A dimension can still own suspended or pending residents after
            // its last live region retires.
            ready.push((*world, count));
        }
        if let Some(error) = failure {
            return Err(error);
        }

        // Each save already captures the whole dimension. Report a failed
        // write to each acknowledged region, outside the checkpoint.
        let mut errors = Vec::new();
        {
            let _disk = self.disk.lock().unwrap_or_else(|e| e.into_inner());
            let result = checkpoint_dimensions(&self.checkpoints, ready, |(world, count)| {
                if world.live.is_stopped() {
                    return Err(io::Error::other("region save after server shutdown"));
                }
                if let Err(error) = world.save_ground_and_chunks(PearlSave::KeepPrevious) {
                    errors.push((count.max(1), error));
                }
                Ok(())
            });
            if let Err(error) = result {
                errors.push((1, error));
            } else if flush
                && cfg!(unix)
                && let Err(error) = self.worlds.flush_directories()
            {
                errors.push((1, error));
            }
        }
        drop(dimensions);
        for (count, error) in errors {
            for _ in 0..count {
                sink.failure(FAILED, &error);
            }
            failure.get_or_insert(error);
        }
        if let Some(error) = failure {
            return Err(error);
        }
        if total != 0 {
            sink.message(&format!(
                "Saved {total} regions in {:.2}s",
                start.elapsed().as_secs_f64()
            ));
        }
        self.worlds.notify_world_save();
        sink.message("Saved the game");
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn world_save_events_fire_once_after_each_completed_save_all() -> io::Result<()> {
    struct Sink;

    impl SaveAllSink for Sink {
        fn message(&mut self, _: &str) {}
        fn failure(&mut self, _: &str, _: &io::Error) {}
    }

    let root = tempfile::tempdir()?;
    let registry = Arc::new(crate::registry::RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?);
    let (send, receive) = mpsc::channel();
    let settings = crate::play::PlaySettings {
        world_save_events: Some(Arc::new(move |world| send.send(world).unwrap())),
        ..Default::default()
    };
    let server = LocalServer::with_settings(root.path(), 0, registry, settings)?;
    assert!(receive.try_recv().is_err());
    server.save_all_console(true, false)?;
    assert_eq!(receive.try_iter().collect::<Vec<_>>(), server.dimensions());
    server.save_all_async(true, false, Sink).wait()?;
    assert_eq!(receive.try_iter().collect::<Vec<_>>(), server.dimensions());
    server.shutdown()
}

#[test]
fn async_save_dimension_barrier_prevents_loss_and_duplication() -> io::Result<()> {
    use std::cell::Cell;
    let checkpoints = Checkpoints::default();
    for source in [0, 1] {
        let owner = Cell::new(source);
        let mut saved = Vec::new();
        // Try to retire the pending source and publish at the destination
        // after the first snapshot returns, before the second starts.
        let dimensions = (0..2).inspect(|&dimension| {
            if dimension == 1 {
                checkpoints.try_transfer(|| owner.set(1 - source));
            }
        });
        checkpoint_dimensions(&checkpoints, dimensions, |dimension| {
            if dimension == owner.get() {
                saved.push(dimension);
            }
            Ok(())
        })?;
        assert_eq!(saved, [source]);
        assert!(checkpoints.try_transfer(|| owner.set(1 - source)));
    }
    Ok(())
}

#[test]
fn async_save_checkpoints_dirty_native_dimension_with_no_live_regions() -> io::Result<()> {
    struct Sink;
    impl SaveAllSink for Sink {
        fn message(&mut self, _: &str) {}
        fn failure(&mut self, _: &str, error: &io::Error) {
            panic!("{error}");
        }
    }
    let root = tempfile::tempdir()?;
    let registry = Arc::new(crate::registry::RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?);
    let server = LocalServer::start(root.path(), 0, registry)?;
    let world = server.worlds.primary();
    let pos = crate::region::ChunkPos::new(81, 81);
    super::tests::mark_flat(world, pos);
    assert!(world.live.region_ids().is_empty());
    assert!(
        world
            .save
            .open_region(pos.into())?
            .is_none_or(|file| file.entry(pos).unwrap().is_none())
    );
    server.save_all_async(true, false, Sink).wait()?;
    let mut region = world.save.open_region(pos.into())?.unwrap();
    assert!(region.read(pos)?.is_some());
    assert!(!world.dirty.has_pending());
    server.shutdown()
}

#[test]
fn region_provider_checkpoints_dirty_data_after_parent_splits() -> io::Result<()> {
    use crate::region::{ChunkPos, RegionState};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(crate::registry::RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?);
    let server = LocalServer::start(root.path(), 0, registry)?;
    let world = server.worlds.primary();
    let left = ChunkPos::new(0, 0);
    let right = ChunkPos::new(96, 0);
    let bridge = ChunkPos::new(48, 0);
    let dirty = ChunkPos::new(81, 81);
    super::tests::mark_flat(world, dirty);

    let parent = world.live.load(left).map_err(io::Error::other)?;
    world.live.load(right).map_err(io::Error::other)?;
    assert_eq!(world.live.load(bridge).map_err(io::Error::other)?, parent);
    let (entered, running) = mpsc::channel();
    let (release, finish) = mpsc::channel();
    world
        .live
        .schedule(left, 1, None, move |_, _| {
            entered.send(()).unwrap();
            let _ = finish.recv_timeout(CHECKPOINT_TIMEOUT);
        })
        .map_err(io::Error::other)?;
    running
        .recv_timeout(CHECKPOINT_TIMEOUT)
        .map_err(io::Error::other)?;

    // The region has already claimed its tick. The pending ticket can
    // only be acknowledged by another parent tick if the split fails.
    let job = server.region_save_provider()(BuiltinDimension::Overworld, parent, true)
        .expect("save ticket registered during the parent tick");
    world.live.unload(bridge).map_err(io::Error::other)?;
    release.send(()).map_err(io::Error::other)?;
    job()?;
    assert_eq!(world.live.state(parent), RegionState::Dead);
    assert_ne!(world.live.owner(left), world.live.owner(right));
    let mut region = world.save.open_region(dirty.into())?.unwrap();
    assert!(region.read(dirty)?.is_some());
    assert!(!world.dirty.has_pending());
    server.shutdown()
}

#[test]
fn async_save_many_regions_requests_one_player_save() -> io::Result<()> {
    struct Sink;
    impl SaveAllSink for Sink {
        fn message(&mut self, _: &str) {}
        fn failure(&mut self, _: &str, error: &io::Error) {
            panic!("{error}")
        }
    }
    let root = tempfile::tempdir()?;
    let registry = Arc::new(crate::registry::RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?);
    let server = LocalServer::start(root.path(), 0, registry)?;
    let world = server.worlds.primary();
    for x in [0, 256, 512] {
        world
            .live
            .load(crate::region::ChunkPos::new(x, 0))
            .map_err(io::Error::other)?;
    }
    assert_eq!(world.live.region_ids().len(), 3);
    let mut player = server.roster.checkpoints.register();
    let mut writes = 0;
    let job = server.save_all_async(false, true, Sink);
    let (tx, rx) = mpsc::channel();
    thread::scope(|scope| -> io::Result<()> {
        scope.spawn(move || tx.send(job.wait()).unwrap());
        loop {
            player.poll(|| {
                writes += 1;
                Ok(())
            });
            match rx.recv_timeout(Duration::from_millis(1)) {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(err) => return Err(io::Error::other(err)),
            }
        }
    })?;
    assert_eq!(writes, 1);
    drop(player);
    server.shutdown()
}
