use super::super::super::threadedregions::profiler::RegionPinner;
use super::super::super::util::Util;
use super::super::plugin::{AbstractFoliaChunkInfo, ChunkRegionCenter};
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
    fn chunk_entities(&self, x: i32, z: i32) -> Vec<String>;
}

pub trait WorldInfoHost: Send + Sync + 'static {
    fn online_players(&self) -> i32;
    fn worlds(&self) -> Vec<WorldInfo>;
    fn enabled_packs(&self) -> Vec<DataPackInfo>;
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

pub struct FoliaChunkInfo {
    pub chunk: AbstractFoliaChunkInfo,
    counts: Pending<EntityCounts>,
}

impl FoliaChunkInfo {
    pub fn entity_counts(&self) -> io::Result<EntityCounts> {
        self.counts.get()
    }

    pub fn entity_type_name(entity_type: &str) -> &str {
        entity_type
    }
}

#[derive(Clone)]
enum PollFailure {
    TimedOut,
    Disconnected,
    Schedule(io::ErrorKind, String),
}

impl PollFailure {
    fn error(&self) -> io::Error {
        match self {
            Self::TimedOut => io::Error::new(
                io::ErrorKind::TimedOut,
                "timed out waiting for localized world data",
            ),
            Self::Disconnected => io::Error::new(
                io::ErrorKind::BrokenPipe,
                "region task ended without returning world data",
            ),
            Self::Schedule(kind, message) => io::Error::new(*kind, message.clone()),
        }
    }
}

enum PollState<T> {
    Waiting(Receiver<T>),
    Ready(Result<T, PollFailure>),
}

struct Pending<T>(std::sync::Mutex<PollState<T>>);

impl<T: Clone> Pending<T> {
    fn get(&self) -> io::Result<T> {
        let mut state = super::super::super::lock(&self.0);
        if let PollState::Waiting(receiver) = &*state {
            let answered = receiver.recv_timeout(Duration::from_secs(5));
            if matches!(answered, Err(mpsc::RecvTimeoutError::Timeout)) {
                return Err(PollFailure::TimedOut.error());
            }
            *state = PollState::Ready(answered.map_err(|_| PollFailure::Disconnected));
        }
        match &*state {
            PollState::Ready(result) => result.clone().map_err(|error| error.error()),
            PollState::Waiting(_) => unreachable!("receiver result consumed"),
        }
    }
}

pub struct FoliaWorldInfoProvider {
    host: Arc<dyn WorldInfoHost>,
}

impl FoliaWorldInfoProvider {
    pub fn new(host: Arc<dyn WorldInfoHost>) -> Self {
        Self { host }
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
                })
                .get(),
        }
    }

    pub fn poll_chunks(&self, scope: ProfilingScope) -> io::Result<ChunkGroups> {
        let mut groups: ChunkGroups = BTreeMap::new();
        match scope {
            ProfilingScope::GlobalTick => {}
            ProfilingScope::Region(pinner) => {
                let world = self
                    .host
                    .worlds()
                    .into_iter()
                    .find(|world| world.id == pinner.world)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::NotFound, "profiling world is unavailable")
                    })?;
                let chunks = self
                    .regional(pinner.world, pinner.center(), |view| {
                        view.snapshot().chunk_positions
                    })
                    .get()?;
                let mut centers = HashMap::new();
                let chunks = chunks
                    .into_iter()
                    .map(|(x, z)| self.chunk(pinner.world, x, z, &mut centers))
                    .collect();
                groups.insert(world.name, chunks);
            }
            ProfilingScope::Server => {
                for world in self.host.worlds() {
                    let name = Util::capitalize(&Util::world_name(&world.dimension));
                    let mut centers = HashMap::new();
                    let mut by_region: BTreeMap<i64, Vec<_>> = BTreeMap::new();
                    for (x, z) in world.loaded_chunks {
                        let info = self.chunk(world.id, x, z, &mut centers);
                        by_region
                            .entry(info.chunk.folia_region_id())
                            .or_default()
                            .push(info);
                    }
                    for (id, chunks) in by_region {
                        let key = centers.get(&id).map_or_else(
                            || format!("{name} [region=unknown]"),
                            |center| {
                                format!(
                                    "{name} region at {}, {}",
                                    center.center_block_x, center.center_block_z
                                )
                            },
                        );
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
    ) -> Pending<T> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let submitted = self.host.queue_region_task(
            world,
            position.0,
            position.1,
            Box::new(move |view| {
                let _ = sender.send(read(view));
            }),
        );
        let state = match submitted {
            Ok(()) => PollState::Waiting(receiver),
            Err(error) => {
                PollState::Ready(Err(PollFailure::Schedule(error.kind(), error.to_string())))
            }
        };
        Pending(std::sync::Mutex::new(state))
    }

    fn chunk(
        &self,
        world: u64,
        x: i32,
        z: i32,
        centers: &mut HashMap<i64, ChunkRegionCenter>,
    ) -> FoliaChunkInfo {
        let mut center = ChunkRegionCenter::UNKNOWN;
        if let Some((id, chunk)) = self.host.region_at(world, x, z) {
            if let Some(existing) = centers.get(&id) {
                center = *existing;
            } else if let Some((center_x, center_z)) = chunk {
                center = ChunkRegionCenter::from_chunk(id, center_x, center_z);
                centers.insert(id, center);
            }
        }
        let counts = self.regional(world, (x, z), move |view| {
            let mut counts = BTreeMap::new();
            for kind in view.chunk_entities(x, z) {
                *counts.entry(kind).or_default() += 1;
            }
            counts
        });
        FoliaChunkInfo {
            chunk: AbstractFoliaChunkInfo::new(x, z, center),
            counts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestWorld;

    impl RegionWorldView for TestWorld {
        fn snapshot(&self) -> RegionWorldInfo {
            RegionWorldInfo {
                counts: Counts {
                    players: 2,
                    entities: 4,
                    tile_entities: 0,
                    chunks: 2,
                },
                chunk_positions: vec![(0, 0), (1, 0)],
                ticking_chunk_block_entities: vec![1, 6],
            }
        }

        fn chunk_entities(&self, _: i32, _: i32) -> Vec<String> {
            vec!["pig".into(), "pig".into(), "cow".into()]
        }
    }

    impl WorldInfoHost for TestWorld {
        fn online_players(&self) -> i32 {
            5
        }

        fn worlds(&self) -> Vec<WorldInfo> {
            vec![WorldInfo {
                id: 1,
                name: "the-world".into(),
                dimension: "minecraft:overworld".into(),
                entities: 10,
                chunks: 2,
                loaded_chunks: vec![(0, 0), (1, 0)],
                game_rules: vec![GameRule {
                    name: "doWeatherCycle".into(),
                    default: "true".into(),
                    value: "false".into(),
                }],
            }]
        }

        fn enabled_packs(&self) -> Vec<DataPackInfo> {
            vec![DataPackInfo {
                name: "pack".into(),
                description: "test".into(),
                source: "WORLD_DIR".into(),
            }]
        }

        fn region_at(&self, _: u64, x: i32, _: i32) -> Option<(i64, Option<(i32, i32)>)> {
            (x == 0).then_some((3, Some((0, 0))))
        }

        fn queue_region_task(&self, _: u64, _: i32, _: i32, task: RegionTask) -> io::Result<()> {
            task(self);
            Ok(())
        }
    }

    #[test]
    fn spark_world_polling_switches_between_server_region_and_global_tick() {
        let provider = FoliaWorldInfoProvider::new(Arc::new(TestWorld));
        let scope = ProfilingScope::Region(RegionPinner {
            from: (0, 0),
            to: (0, 0),
            world: 1,
        });
        assert_eq!(
            provider.poll_counts(ProfilingScope::GlobalTick).unwrap(),
            Counts::default()
        );
        assert_eq!(
            provider
                .poll_counts(ProfilingScope::Server)
                .unwrap()
                .tile_entities,
            0
        );
        assert_eq!(provider.poll_counts(scope).unwrap().tile_entities, 7);
        let chunks = provider.poll_chunks(ProfilingScope::Server).unwrap();
        assert_eq!(
            chunks["Overworld region at 8, 8"][0]
                .chunk
                .folia_region_id(),
            3
        );
        assert_eq!(
            chunks["Overworld [region=unknown]"][0]
                .chunk
                .folia_region_id(),
            -1
        );
        let local = provider.poll_chunks(scope).unwrap();
        assert_eq!(local["the-world"].len(), 2);
        assert_eq!(local["the-world"][0].entity_counts().unwrap()["pig"], 2);
        assert_eq!(local["the-world"][0].entity_counts().unwrap()["cow"], 1);
        assert_eq!(
            provider.poll_game_rules().defaults["doWeatherCycle"],
            "true"
        );
        assert_eq!(provider.poll_data_packs()[0].source, "worlddir");
    }
}
