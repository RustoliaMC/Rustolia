use super::{BuiltinDimension, Mounted, Worlds};
use crate::play::{LocalServer, PearlSave, PlayerEntities};
use std::io;
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};

/// Canvas WorldUnloadResult ordinals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum WorldUnloadResult {
    Success = 0,
    PlayersJoining = 1,
    PlayersPresent = 2,
    AlreadyUnloading = 3,
    IsOverworld = 4,
    UnloadEvent = 5,
    IsShutdown = 6,
    Unknown = 7,
}

#[derive(Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Active,
    Unloading,
    Retired,
}

#[derive(Default)]
struct Stage {
    phase: Phase,
    arrivals: usize,
}

#[derive(Default)]
pub(in crate::play) struct Mount {
    stage: Mutex<Stage>,
    portal_job: Mutex<()>,
}

pub(in crate::play) struct Arrival<'a>(&'a Mount);

impl Drop for Arrival<'_> {
    fn drop(&mut self) {
        self.0.stage.lock().unwrap().arrivals -= 1;
    }
}

impl Mount {
    pub(in crate::play) fn is_active(&self) -> bool {
        self.stage.lock().unwrap().phase == Phase::Active
    }

    pub(in crate::play) fn is_mounted(&self) -> bool {
        self.stage.lock().unwrap().phase != Phase::Retired
    }

    pub(in crate::play) fn arrive(&self) -> Option<Arrival<'_>> {
        let mut stage = self.stage.lock().unwrap();
        if stage.phase != Phase::Active {
            return None;
        }
        stage.arrivals += 1;
        Some(Arrival(self))
    }

    pub(super) fn with_portal_job<T>(&self, job: impl FnOnce() -> T) -> Option<T> {
        let _running = self.portal_job.lock().unwrap();
        self.is_active().then(job)
    }

    pub(in crate::play) fn while_active<T>(&self, run: impl FnOnce() -> T) -> Option<T> {
        let stage = self.stage.lock().unwrap();
        (stage.phase == Phase::Active).then(run)
    }
}

#[derive(Default)]
pub(super) struct Unloads {
    shutting_down: bool,
    workers: Vec<JoinHandle<()>>,
}

/// Session-scoped unload access. A retained ABI handle cannot keep the server alive.
pub struct WorldUnloadAccess {
    worlds: Weak<Worlds>,
    players: PlayerEntities,
    disk: Weak<Mutex<()>>,
}

impl WorldUnloadAccess {
    fn check(&self, level: &Mounted, stage: &Stage, shutting_down: bool) -> WorldUnloadResult {
        use WorldUnloadResult::*;
        let dimension = level.world.dimension();
        if stage.phase == Phase::Unloading {
            return AlreadyUnloading;
        }
        if stage.phase == Phase::Retired {
            return Unknown;
        }
        if dimension == BuiltinDimension::Overworld {
            return IsOverworld;
        }
        if shutting_down {
            return IsShutdown;
        }
        let (joining, present) = self.players.dimension_population(dimension);
        if joining || stage.arrivals != 0 {
            PlayersJoining
        } else if present {
            PlayersPresent
        } else {
            Success
        }
    }

    pub fn preflight(&self, dimension: BuiltinDimension) -> Option<WorldUnloadResult> {
        let worlds = self.worlds.upgrade()?;
        if !worlds.primary().live.owns_global() {
            return None;
        }
        let level = worlds
            .levels
            .iter()
            .find(|level| level.world.dimension() == dimension)?;
        let unloads = worlds.unloads.lock().unwrap();
        let stage = level.world.mount.stage.lock().unwrap();
        Some(self.check(level, &stage, unloads.shutting_down))
    }

    /// A successful return starts the unload worker and a global completion.
    pub fn start(
        &self,
        dimension: BuiltinDimension,
        save: bool,
        complete: impl FnOnce(WorldUnloadResult) + Send + 'static,
    ) -> Option<WorldUnloadResult> {
        use WorldUnloadResult::*;
        let worlds = self.worlds.upgrade()?;
        let disk = self.disk.upgrade()?;
        if !worlds.primary().live.owns_global() {
            return None;
        }
        let index = worlds
            .levels
            .iter()
            .position(|level| level.world.dimension() == dimension)?;
        let level = &worlds.levels[index];
        let mut unloads = worlds.unloads.lock().unwrap();
        let mut stage = level.world.mount.stage.lock().unwrap();
        let result = self.check(level, &stage, unloads.shutting_down);
        if result != Success {
            return Some(result);
        }
        stage.phase = Phase::Unloading;
        let session = worlds.clone();
        match thread::Builder::new()
            .name(format!("unload-{}", dimension.id()))
            .spawn(move || {
                let result = match session.retire(index, &disk, save) {
                    Ok(()) => Success,
                    Err(error) => {
                        eprintln!("Could not finish unloading {}: {error}", dimension.id());
                        Unknown
                    }
                };
                let world = session.levels[index].world.clone();
                let complete = Arc::new(Mutex::new(Some(complete)));
                let finish = move |result| {
                    let callback = complete.lock().unwrap().take();
                    if let Some(callback) = callback {
                        world.mount.stage.lock().unwrap().phase = Phase::Retired;
                        callback(result);
                    }
                };
                let primary = session.primary();
                let on_global = finish.clone();
                let completion =
                    primary
                        .time
                        .as_ref()
                        .expect("primary clock")
                        .on_global(primary, move |_| {
                            on_global(result);
                            Ok(())
                        });
                if let Err(error) = completion {
                    eprintln!(
                        "Could not finish unloading {} on the global tick: {error}",
                        dimension.id()
                    );
                    finish(Unknown);
                }
            }) {
            Ok(worker) => {
                unloads.workers.push(worker);
                Some(Success)
            }
            Err(error) => {
                stage.phase = Phase::Active;
                eprintln!("Could not start unloading {}: {error}", dimension.id());
                Some(Unknown)
            }
        }
    }
}

impl Worlds {
    fn retire(&self, index: usize, disk: &Mutex<()>, save: bool) -> io::Result<()> {
        let level = &self.levels[index];
        let world = &level.world;
        drop(world.mount.portal_job.lock().unwrap());
        let result = world
            .finish_gateway_searches()
            .and(world.stop_forced_chunks())
            .and(world.stop_simulation())
            .and(world.stop_streaming());
        let executor = self.executors[index]
            .lock()
            .unwrap()
            .take()
            .expect("mounted executor");
        let result = result.and(
            executor
                .shutdown()
                .map(|_| ())
                .map_err(|_| io::Error::other("world executor failed")),
        );
        if save {
            let _disk = disk.lock().unwrap();
            result
                .and(level.save(
                    self.primary().time.as_ref().expect("primary clock"),
                    PearlSave::All,
                ))
                .and_then(|()| self.save_canvas_pearls())
        } else {
            result
        }
    }

    pub(in crate::play) fn start_shutdown(&self) -> Vec<JoinHandle<()>> {
        let mut unloads = self.unloads.lock().unwrap();
        unloads.shutting_down = true;
        std::mem::take(&mut unloads.workers)
    }

    pub(in crate::play) fn join_unloads(workers: Vec<JoinHandle<()>>) -> io::Result<()> {
        let mut result = Ok(());
        for worker in workers {
            result = result.and(
                worker
                    .join()
                    .map_err(|_| io::Error::other("world unload worker failed")),
            );
        }
        result
    }
}

impl LocalServer {
    pub fn world_unload_access(&self) -> WorldUnloadAccess {
        WorldUnloadAccess {
            worlds: Arc::downgrade(&self.worlds),
            players: self.roster.entities(),
            disk: Arc::downgrade(&self.region_save_io),
        }
    }
}
