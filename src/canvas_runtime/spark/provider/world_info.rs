use super::super::super::threadedregions::profiler::RegionPinner;
use super::super::super::util::Util;
use super::super::plugin::{AbstractFoliaChunkInfo, ChunkRegionCenter};
use crate::scheduler::profiler::SparkWorldSnapshot;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub players: i32,
    pub entities: i32,
    pub tile_entities: i32,
    pub chunks: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameRule {
    pub name: String,
    pub default: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameRules {
    pub defaults: BTreeMap<String, String>,
    pub worlds: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPackInfo {
    pub name: String,
    pub description: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldInfo {
    pub id: u64,
    pub name: String,
    pub dimension: String,
    pub entities: i32,
    pub chunks: i32,
    pub loaded_chunks: Vec<(i32, i32)>,
    pub game_rules: Vec<GameRule>,
}

pub struct RegionWorldInfo {
    pub counts: Counts,
    pub chunk_positions: Vec<(i32, i32)>,
    pub ticking_chunk_block_entities: Vec<i32>,
}

pub type RegionTask = Box<dyn FnOnce(&dyn RegionWorldView) + Send>;

pub trait RegionWorldView {
    fn snapshot(&self) -> RegionWorldInfo;
    /// Returns one stable entity type identifier per entity in the chunk.
    fn chunk_entities(&self, x: i32, z: i32) -> Vec<String>;

    fn read_chunk_entities(&self, x: i32, z: i32) -> io::Result<Vec<String>> {
        Ok(self.chunk_entities(x, z))
    }
}

pub trait WorldInfoHost: Send + Sync + 'static {
    fn online_players(&self) -> i32;
    fn worlds(&self) -> Vec<WorldInfo>;
    fn enabled_packs(&self) -> Vec<DataPackInfo>;

    /// Native hosts can return `TickWorld::spark_world_snapshot()` here.
    fn region_telemetry(&self, _world: u64) -> Option<SparkWorldSnapshot> {
        None
    }

    /// Resolves the pinned level's Bukkit name.
    fn world_name(&self, world: u64) -> Option<String> {
        self.worlds()
            .into_iter()
            .find(|entry| entry.id == world)
            .map(|entry| entry.name)
    }
    /// Returns the region id and optional center chunk for the given chunk.
    fn region_at(&self, world: u64, x: i32, z: i32) -> Option<(i64, Option<(i32, i32)>)>;
    /// Queues or executes data collection on the owning tick at blocking priority.
    fn queue_region_task(&self, world: u64, x: i32, z: i32, task: RegionTask) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfilingScope {
    Server,
    GlobalTick,
    Region(RegionPinner),
}

pub type EntityCounts = BTreeMap<String, usize>;
pub type ChunkGroups = BTreeMap<String, Vec<FoliaChunkInfo>>;
type ChunkCountResult = Result<EntityCounts, (io::ErrorKind, String)>;

pub struct FoliaChunkInfo {
    pub chunk: AbstractFoliaChunkInfo,
    counts: Pending<ChunkCountResult>,
}

impl FoliaChunkInfo {
    pub fn entity_counts(&self) -> io::Result<EntityCounts> {
        let x = self.chunk.get_x();
        let z = self.chunk.get_z();
        let context = |error: io::Error| {
            let message = if error.kind() == io::ErrorKind::TimedOut {
                format!("Timed out waiting for statistics for chunk {x}, {z}")
            } else {
                format!("Exception reading statistics for chunk {x}, {z}: {error}")
            };
            io::Error::new(error.kind(), message)
        };
        self.counts
            .get()
            .map_err(context)?
            .map_err(|(kind, message)| {
                io::Error::new(
                    kind,
                    format!("Exception reading statistics for chunk {x}, {z}: {message}"),
                )
            })
    }

    pub fn entity_type_name<'a>(registered_name: impl Into<Option<&'a str>>) -> Option<&'a str> {
        registered_name.into()
    }
}

enum PollState<T> {
    Waiting(Receiver<T>),
    Ready(Option<T>),
}

struct Pending<T>(std::sync::Mutex<PollState<T>>);

const POLL_TIMEOUT: Duration = Duration::from_secs(5);

impl<T> Pending<T> {
    fn receive(self) -> io::Result<T> {
        match self
            .0
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            PollState::Waiting(receiver) => Self::wait(&receiver, POLL_TIMEOUT),
            PollState::Ready(_) => unreachable!("localized results are consumed once"),
        }
    }

    fn wait(receiver: &Receiver<T>, timeout: Duration) -> io::Result<T> {
        receiver.recv_timeout(timeout).map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => {
                io::Error::new(io::ErrorKind::TimedOut, "region task is still pending")
            }
            mpsc::RecvTimeoutError::Disconnected => io::Error::new(
                io::ErrorKind::BrokenPipe,
                "region task ended without returning world data",
            ),
        })
    }
}

impl<T: Clone> Pending<T> {
    fn get(&self) -> io::Result<T> {
        self.get_with_timeout(POLL_TIMEOUT)
    }

    fn get_with_timeout(&self, timeout: Duration) -> io::Result<T> {
        let mut state = super::super::super::lock(&self.0);
        if let PollState::Waiting(receiver) = &*state {
            *state = match Self::wait(receiver, timeout) {
                Ok(value) => PollState::Ready(Some(value)),
                Err(error) if error.kind() == io::ErrorKind::TimedOut => return Err(error),
                Err(_) => PollState::Ready(None),
            };
        }
        match &*state {
            PollState::Ready(value) => value.clone().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "region task ended without returning world data",
                )
            }),
            PollState::Waiting(_) => unreachable!("receiver result consumed"),
        }
    }
}

fn localized_error(error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Couldn't fetch localized world data: {error}"),
    )
}

pub struct FoliaWorldInfoProvider {
    host: Arc<dyn WorldInfoHost>,
}

impl FoliaWorldInfoProvider {
    pub fn new(host: Arc<dyn WorldInfoHost>) -> Self {
        Self { host }
    }

    /// Poll scheduler-owned counts and timings without requesting a game-world task.
    pub fn poll_region_telemetry(&self, world: u64) -> Option<SparkWorldSnapshot> {
        self.host.region_telemetry(world)
    }

    pub fn poll_counts(&self, scope: ProfilingScope) -> io::Result<Counts> {
        match scope {
            ProfilingScope::Server => {
                let mut counts = Counts {
                    players: self.host.online_players(),
                    ..Counts::default()
                };
                for world in self.host.worlds() {
                    counts.entities = counts.entities.wrapping_add(world.entities);
                    counts.chunks = counts.chunks.wrapping_add(world.chunks);
                }
                Ok(counts)
            }
            ProfilingScope::GlobalTick => Ok(Counts::default()),
            ProfilingScope::Region(pinner) => self
                .regional(pinner.world, pinner.center(), |view| {
                    let mut world = view.snapshot();
                    world.counts.tile_entities = world
                        .ticking_chunk_block_entities
                        .into_iter()
                        .fold(0, i32::wrapping_add);
                    world.counts
                })?
                .receive()
                .map_err(localized_error),
        }
    }

    pub fn poll_chunks(&self, scope: ProfilingScope) -> io::Result<ChunkGroups> {
        let mut groups: ChunkGroups = BTreeMap::new();
        match scope {
            ProfilingScope::GlobalTick => {}
            ProfilingScope::Region(pinner) => {
                let world = pinner.world;
                let host = Arc::clone(&self.host);
                let chunks = self
                    .regional(world, pinner.center(), move |view| {
                        view.snapshot()
                            .chunk_positions
                            .into_iter()
                            .map(|(x, z)| {
                                // The regional constructor resolves each center with a fresh cache.
                                Self::chunk(&*host, world, x, z, &mut HashMap::new())
                            })
                            .collect::<io::Result<Vec<_>>>()
                    })?
                    .receive()
                    .map_err(localized_error)?
                    .map_err(localized_error)?;
                let name = self.host.world_name(world).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "profiling world is unavailable")
                })?;
                groups.insert(name, chunks);
            }
            ProfilingScope::Server => {
                for world in self.host.worlds() {
                    let name = Util::capitalize(&Util::world_name(&world.dimension));
                    let mut centers = HashMap::new();
                    let mut by_region: BTreeMap<i64, Vec<_>> = BTreeMap::new();
                    for (x, z) in world.loaded_chunks {
                        let info = Self::chunk(&*self.host, world.id, x, z, &mut centers)?;
                        by_region
                            .entry(info.chunk.folia_region_id())
                            .or_default()
                            .push(info);
                    }
                    for (id, chunks) in by_region {
                        let center = centers
                            .get(&id)
                            .copied()
                            .unwrap_or(ChunkRegionCenter::UNKNOWN);
                        let key = if center.id == -1 {
                            format!("{name} [region=unknown]")
                        } else {
                            format!(
                                "{name} region at {}, {}",
                                center.center_block_x, center.center_block_z
                            )
                        };
                        groups.insert(key, chunks);
                    }
                }
            }
        }
        Ok(groups)
    }

    pub fn poll_game_rules(&self) -> GameRules {
        let mut result = GameRules::default();
        for (index, world) in self.host.worlds().into_iter().enumerate() {
            for rule in world.game_rules {
                if index == 0 {
                    result.defaults.insert(rule.name.clone(), rule.default);
                }
                result
                    .worlds
                    .entry(world.name.clone())
                    .or_default()
                    .insert(rule.name, rule.value);
            }
        }
        result
    }

    pub fn poll_data_packs(&self) -> Vec<DataPackInfo> {
        self.host
            .enabled_packs()
            .into_iter()
            .map(|mut pack| {
                // The Java text builder appends the description as a child. Its own content is empty.
                pack.description.clear();
                pack.source = pack.source.to_lowercase().replace('_', "");
                pack
            })
            .collect()
    }

    fn regional<T: Send + 'static>(
        &self,
        world: u64,
        position: (i32, i32),
        read: impl FnOnce(&dyn RegionWorldView) -> T + Send + 'static,
    ) -> io::Result<Pending<T>> {
        Self::queue(&*self.host, world, position, read)
    }

    fn queue<T: Send + 'static>(
        host: &dyn WorldInfoHost,
        world: u64,
        position: (i32, i32),
        read: impl FnOnce(&dyn RegionWorldView) -> T + Send + 'static,
    ) -> io::Result<Pending<T>> {
        let (sender, receiver) = mpsc::sync_channel(1);
        host.queue_region_task(
            world,
            position.0,
            position.1,
            Box::new(move |view| {
                let _ = sender.send(read(view));
            }),
        )?;
        Ok(Pending(std::sync::Mutex::new(PollState::Waiting(receiver))))
    }

    fn chunk(
        host: &dyn WorldInfoHost,
        world: u64,
        x: i32,
        z: i32,
        centers: &mut HashMap<i64, ChunkRegionCenter>,
    ) -> io::Result<FoliaChunkInfo> {
        let mut center = ChunkRegionCenter::UNKNOWN;
        if let Some((id, chunk)) = host.region_at(world, x, z) {
            if let Some(existing) = centers.get(&id) {
                center = *existing;
            } else if let Some((center_x, center_z)) = chunk {
                center = ChunkRegionCenter::from_chunk(id, center_x, center_z);
                centers.insert(id, center);
            }
        }
        let counts = Self::queue(host, world, (x, z), move |view| {
            let mut counts = BTreeMap::new();
            let entities = view
                .read_chunk_entities(x, z)
                .map_err(|error| (error.kind(), error.to_string()))?;
            for kind in entities {
                *counts.entry(kind).or_default() += 1;
            }
            Ok(counts)
        })?;
        Ok(FoliaChunkInfo {
            chunk: AbstractFoliaChunkInfo::new(x, z, center),
            counts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas_runtime::spark::plugin::TpsWindow;
    use crate::region::ChunkPos;
    use crate::scheduler::Scheduler;
    use crate::tick::TickRate;
    use std::num::NonZeroUsize;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct TelemetryHost(Mutex<Option<SparkWorldSnapshot>>);

    impl WorldInfoHost for TelemetryHost {
        fn online_players(&self) -> i32 {
            unreachable!()
        }
        fn worlds(&self) -> Vec<WorldInfo> {
            unreachable!()
        }
        fn enabled_packs(&self) -> Vec<DataPackInfo> {
            unreachable!()
        }
        fn region_telemetry(&self, world: u64) -> Option<SparkWorldSnapshot> {
            if world == 1 {
                self.0.lock().unwrap().take()
            } else {
                None
            }
        }
        fn region_at(&self, _: u64, _: i32, _: i32) -> Option<(i64, Option<(i32, i32)>)> {
            unreachable!()
        }
        fn queue_region_task(&self, _: u64, _: i32, _: i32, _: RegionTask) -> io::Result<()> {
            panic!("telemetry must not need a region task")
        }
    }

    #[test]
    fn world_info_reports_multiple_regions_from_scheduler_snapshots() {
        let mut scheduler = Scheduler::new(4, TickRate::default());
        let west = ChunkPos::new(0, 0);
        let east = ChunkPos::new(96, 0);
        let west_id = scheduler.load(west).unwrap();
        let east_id = scheduler.load(east).unwrap();
        let one = NonZeroUsize::MIN;
        let _entity = scheduler.spawn_entity(west, one);
        let host = Arc::new(TelemetryHost(Mutex::new(None)));
        let provider = FoliaWorldInfoProvider::new(host.clone());
        let checked = AtomicBool::new(false);
        scheduler.run_ticks_with(2, one, |tick, live| {
            if tick.region != west_id || tick.number != 2 {
                return;
            }
            let _player = live.spawn_player(east, one).unwrap();
            *host.0.lock().unwrap() = live.spark_world_snapshot();
            assert!(provider.poll_region_telemetry(2).is_none());
            let snapshot = provider.poll_region_telemetry(1).unwrap();
            assert_eq!(snapshot.active_regions, 2);
            assert_eq!(snapshot.chunks, 2);
            assert_eq!(snapshot.tracked_entities, 2);
            assert_eq!(snapshot.players, 1);
            let west = snapshot
                .regions
                .iter()
                .find(|region| region.id == west_id)
                .unwrap();
            let east = snapshot
                .regions
                .iter()
                .find(|region| region.id == east_id)
                .unwrap();
            assert_eq!(
                (west.chunks.len(), west.players, west.tracked_entities),
                (1, 0, 1)
            );
            assert_eq!(
                (east.chunks.len(), east.players, east.tracked_entities),
                (1, 1, 1)
            );
            let duration = west.tick_statistics.duration(TpsWindow::FiveSeconds);
            assert_eq!(duration.sample_count(), 1);
            assert_eq!(duration.min(), duration.max());
            checked.store(true, Ordering::Relaxed);
        });
        assert!(checked.load(Ordering::Relaxed));
    }

    #[test]
    fn chunk_result_times_out_without_discarding_later_completion() {
        assert_eq!(POLL_TIMEOUT, Duration::from_secs(5));
        let (sender, receiver) = mpsc::sync_channel(1);
        let pending = Pending(std::sync::Mutex::new(PollState::Waiting(receiver)));
        assert_eq!(
            pending.get_with_timeout(Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        sender.send(42).unwrap();
        assert_eq!(pending.get().unwrap(), 42);
        assert_eq!(pending.get().unwrap(), 42);
    }
}
