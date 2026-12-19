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
        pearls: PearlSave,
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
            if !ticket.wait()? {
                return Ok(());
            }
            context.checkpoint(&world.live, || {
                // Ground items and player inventories share a dimension
                // checkpoint. Keep their mutations and dirty columns together.
                world.save_ground_and_chunks(pearls)?;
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
        save: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let _disk = self.disk.lock().unwrap_or_else(|e| e.into_inner());
        if live.is_stopped() {
            return Err(io::Error::other("save after server shutdown"));
        }
        let _pause = self.checkpoints.pause(CHECKPOINT_TIMEOUT)?;
        save()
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
            .region_job(dimension, id, flush, PearlSave::All)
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
                let global = context.checkpoint(&context.worlds.primary().live, || {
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

impl SaveContext {
    fn save_regions(&self, flush: bool, sink: &mut impl SaveAllSink) -> io::Result<()> {
        let start = Instant::now();
        let mut jobs = Vec::new();
        for level in self.worlds.active_levels() {
            let world = &level.world;
            if world.live.is_stopped() {
                let error = io::Error::other("region save after server shutdown");
                sink.failure(FAILED, &error);
                return Err(error);
            }
            let regions = world.live.region_ids();
            if regions.is_empty() && world.in_place_java() {
                // The last ticket may have gone away with unsaved residents.
                if let Err(error) = self.checkpoint(&world.live, || {
                    world.save_ground_and_chunks(PearlSave::KeepPrevious)
                }) {
                    sink.failure(FAILED, &error);
                    return Err(error);
                }
            }
            jobs.extend(regions.into_iter().filter_map(|id| {
                self.region_job(world.dimension(), id, flush, PearlSave::KeepPrevious)
            }));
        }
        let total = jobs.len();
        if total == 0 {
            sink.message("No regions to save");
            if flush
                && cfg!(unix)
                && let Err(error) = self.checkpoint(&self.worlds.primary().live, || {
                    self.worlds.flush_directories()
                })
            {
                sink.failure(FAILED, &error);
                return Err(error);
            }
        } else {
            sink.message(&format!("Saving {total} regions"));
            let mut last_progress = start;
            let mut failure = None;
            for (index, job) in jobs.into_iter().enumerate() {
                if let Err(error) = job() {
                    sink.failure(FAILED, &error);
                    failure.get_or_insert(error);
                }
                let done = index + 1;
                let now = Instant::now();
                if done < total && now.duration_since(last_progress) > Duration::from_secs(1) {
                    let pct = 100.0 * done as f64 / total as f64;
                    sink.message(&format!("Saving all regions ({done}/{total}, {pct:.2}%)"));
                    last_progress = now;
                }
            }
            if let Some(error) = failure {
                return Err(error);
            }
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
