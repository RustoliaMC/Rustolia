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

#[derive(Default)]
enum Phase {
    #[default]
    Active,
    Unloading { retry: bool },
    SaveFailed(io::Error),
    Retired,
}

#[derive(Default)]
struct Stage {
    phase: Phase,
    arrivals: usize,
}

impl Stage {
    fn finish_retirement(&mut self, result: io::Result<()>) -> io::Result<()> {
        match result {
            Ok(()) => {
                self.phase = Phase::Retired;
                Ok(())
            }
            Err(error) => {
                let report = io::Error::new(error.kind(), error.to_string());
                self.phase = Phase::SaveFailed(error);
                Err(report)
            }
        }
    }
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
        matches!(self.stage.lock().unwrap().phase, Phase::Active)
    }

    pub(in crate::play) fn is_mounted(&self) -> bool {
        matches!(
            self.stage.lock().unwrap().phase,
            Phase::Active | Phase::Unloading { retry: false }
        )
    }

    pub(in crate::play) fn arrive(&self) -> Option<Arrival<'_>> {
        let mut stage = self.stage.lock().unwrap();
        if !matches!(stage.phase, Phase::Active) {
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
        matches!(stage.phase, Phase::Active).then(run)
    }
}

#[derive(Default)]
pub(super) struct Unloads {
    shutting_down: bool,
    workers: Vec<JoinHandle<()>>,
}

/// Session-scoped unload access. A retained ABI handle cannot keep the server alive.
#[derive(Clone)]
pub struct WorldUnloadAccess {
    worlds: Weak<Worlds>,
    players: PlayerEntities,
    disk: Weak<Mutex<()>>,
}

impl WorldUnloadAccess {
    fn check(&self, level: &Mounted, stage: &Stage, shutting_down: bool) -> WorldUnloadResult {
        use WorldUnloadResult::*;
        let dimension = level.world.dimension_key();
        if matches!(stage.phase, Phase::Unloading { .. }) {
            return AlreadyUnloading;
        }
        if matches!(stage.phase, Phase::Retired) {
            return Unknown;
        }
        if dimension == BuiltinDimension::Overworld.id() {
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
        self.preflight_key(dimension.id())
    }

    pub fn preflight_key(&self, dimension: &str) -> Option<WorldUnloadResult> {
        let worlds = self.worlds.upgrade()?;
        if !worlds.primary().live.owns_global() {
            return None;
        }
        let level = worlds
            .levels
            .iter()
            .find(|level| level.world.dimension_key() == dimension)?;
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
        self.start_key(dimension.id(), save, complete)
    }

    pub fn start_key(
        &self,
        dimension: &str,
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
            .position(|level| level.world.dimension_key() == dimension)?;
        let level = &worlds.levels[index];
        let mut unloads = worlds.unloads.lock().unwrap();
        let mut stage = level.world.mount.stage.lock().unwrap();
        let result = self.check(level, &stage, unloads.shutting_down);
        if result != Success {
            return Some(result);
        }
        let retry = matches!(stage.phase, Phase::SaveFailed(_));
        let previous = std::mem::replace(&mut stage.phase, Phase::Unloading { retry });
        let session = worlds.clone();
        let key = dimension.to_owned();
        match thread::Builder::new()
            .name(format!("unload-{key}"))
            .spawn(move || {
                let result = match session.retire(index, &disk, save, retry) {
                    Ok(()) => Success,
                    Err(error) => {
                        eprintln!("Could not finish unloading {key}: {error}");
                        Unknown
                    }
                };
                let complete = Arc::new(Mutex::new(Some(complete)));
                let finish = move |result| {
                    let callback = complete.lock().unwrap().take();
                    if let Some(callback) = callback {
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
                        "Could not finish unloading {key} on the global tick: {error}"
                    );
                    finish(Unknown);
                }
            }) {
            Ok(worker) => {
                unloads.workers.push(worker);
                Some(Success)
            }
            Err(error) => {
                stage.phase = previous;
                eprintln!("Could not start unloading {dimension}: {error}");
                Some(Unknown)
            }
        }
    }
}

impl Worlds {
    pub(in crate::play) fn unload_access(
        self: &Arc<Self>,
        players: PlayerEntities,
        disk: &Arc<Mutex<()>>,
    ) -> WorldUnloadAccess {
        WorldUnloadAccess {
            worlds: Arc::downgrade(self),
            players,
            disk: Arc::downgrade(disk),
        }
    }

    fn retire(&self, index: usize, disk: &Mutex<()>, save: bool, retry: bool) -> io::Result<()> {
        let level = &self.levels[index];
        let world = &level.world;
        let stopped = if retry {
            Ok(())
        } else {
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
            result.and(
                executor
                    .shutdown()
                    .map(|_| ())
                    .map_err(|_| io::Error::other("world executor failed")),
            )
        };
        // Keep the stopped world's stores in Mounted until persistence succeeds.
        let _disk = disk.lock().unwrap();
        let persisted = if save {
            self.save_retirement(level)
        } else {
            Ok(())
        };
        let persisted = world.mount.stage.lock().unwrap().finish_retirement(persisted);
        persisted.and(stopped)
    }

    fn save_retirement(&self, level: &Mounted) -> io::Result<()> {
        level
            .save(
                self.primary().time.as_ref().expect("primary clock"),
                PearlSave::All,
            )
            .and(self.save_canvas_pearls())
    }

    pub(in crate::play) fn retry_retirement_saves(&self) -> io::Result<()> {
        let mut result = Ok(());
        for level in &self.levels {
            let mount = &level.world.mount;
            let previous = match &mount.stage.lock().unwrap().phase {
                Phase::SaveFailed(error) => error.to_string(),
                _ => continue,
            };
            let saved = self.save_retirement(level).map_err(|error| {
                let message = format!(
                    "Could not persist {} during shutdown after unload save failed ({previous}): {error}",
                    level.world.dimension_key()
                );
                eprintln!("{message}");
                io::Error::new(error.kind(), message)
            });
            result = result.and(mount.stage.lock().unwrap().finish_retirement(saved));
        }
        result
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
        self.worlds.unload_access(self.roster.entities(), &self.region_save_io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{DedicatedWorld, PlaySettings};
    use crate::properties::ServerProperties;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use std::{fs, sync::mpsc, time::Duration};

    #[test]
    fn shutdown_retries_a_failed_dimension_save_and_reports_persistent_failure() -> io::Result<()> {
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        for repair in [true, false] {
            let root = tempfile::tempdir()?;
            fs::write(root.path().join("bukkit.yml"), "settings:
  allow-end: false
")?;
            let properties = ServerProperties::from_bytes(
                b"level-name=retirement
level-seed=42
level-type=minecraft:flat
online-mode=false
server-port=0
server-ip=127.0.0.1
generate-structures=false
",
            )?;
            let server = LocalServer::with_properties(
                DedicatedWorld::resolve(root.path(), &properties)?,
                registry.clone(),
                PlaySettings::default(),
            )?;
            let worlds = server.worlds.clone();
            let level = worlds
                .get(BuiltinDimension::Nether)
                .expect("enabled Nether");
            let rule_file = level.directory.join("data/minecraft/game_rules.dat");
            fs::create_dir_all(rule_file.parent().unwrap())?;
            // Use a directory at the file path so the save fails even with elevated permissions.
            match fs::remove_file(&rule_file) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            fs::create_dir(&rule_file)?;
            let access = server.world_unload_access();
            let (send, done) = mpsc::channel();
            let primary = worlds.primary();
            let started = primary
                .time
                .as_ref()
                .unwrap()
                .on_global(primary, move |_| {
                    let send = send.clone();
                    Ok(access.start(BuiltinDimension::Nether, true, move |result| {
                        send.send(result).unwrap();
                    }))
                })?;
            assert_eq!(started, Some(WorldUnloadResult::Success));
            assert_eq!(
                done.recv_timeout(Duration::from_secs(15))
                    .map_err(io::Error::other)?,
                WorldUnloadResult::Unknown,
            );
            assert!(!level.world.mount.is_active());
            assert!(!level.world.mount.is_mounted());
            assert!(matches!(
                &level.world.mount.stage.lock().unwrap().phase,
                Phase::SaveFailed(_)
            ));

            let stopped = server.shutdown_with(|| {
                if repair {
                    fs::remove_dir(&rule_file).unwrap();
                }
            });
            if repair {
                stopped?;
                assert!(rule_file.is_file());
                assert!(matches!(
                    &level.world.mount.stage.lock().unwrap().phase,
                    Phase::Retired
                ));
            } else {
                assert!(
                    stopped
                        .unwrap_err()
                        .to_string()
                        .contains("after unload save failed")
                );
                assert!(matches!(
                    &level.world.mount.stage.lock().unwrap().phase,
                    Phase::SaveFailed(_)
                ));
            }
        }
        Ok(())
    }
}
