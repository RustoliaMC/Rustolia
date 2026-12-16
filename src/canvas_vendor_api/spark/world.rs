use crate::canvas_runtime::spark::provider::{Counts, FoliaWorldInfoProvider, ProfilingScope};
use std::collections::{BTreeMap, HashSet};
use std::io;

/// Spark packs Z into the signed high half and X into the unsigned low half.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkCoordinate(i64);

impl ChunkCoordinate {
    pub const fn new(x: i32, z: i32) -> Self {
        Self((z as i64) << 32 | (x as u32 as i64))
    }

    pub const fn from_key(key: i64) -> Self {
        Self(key)
    }

    pub const fn key(self) -> i64 {
        self.0
    }

    pub const fn java_hash(self) -> i32 {
        let hash = (self.0 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (hash ^ (hash >> 32)) as i32
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntityCount {
    pub type_key: String,
    pub display_name: Option<String>,
    pub count: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkInfo {
    pub x: i32,
    pub z: i32,
    pub folia_region_id: Option<i64>,
    pub entities: Vec<EntityCount>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkStatistics {
    pub x: i32,
    pub z: i32,
    pub total_entities: i32,
    pub entity_counts: BTreeMap<String, i32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegionStatistics {
    pub folia_region_id: i64,
    pub total_entities: i32,
    pub chunks: Vec<ChunkStatistics>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct World {
    pub name: String,
    pub total_entities: i32,
    pub regions: Vec<RegionStatistics>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameRule {
    pub name: String,
    pub default_value: String,
    pub world_values: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DataPack {
    pub name: String,
    pub description: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorldStatistics {
    pub total_entities: i32,
    pub entity_counts: BTreeMap<String, i32>,
    pub worlds: Vec<World>,
    pub game_rules: Vec<GameRule>,
    pub data_packs: Vec<DataPack>,
}

pub trait WorldInfoProvider {
    fn chunks(&self) -> Option<Vec<(String, Vec<ChunkInfo>)>>;
    fn game_rules(&self) -> Option<Vec<GameRule>> {
        None
    }
    fn data_packs(&self) -> Option<Vec<DataPack>> {
        None
    }
}

pub struct WorldStatisticsProvider<P>(pub P);

impl<P: WorldInfoProvider> WorldStatisticsProvider<P> {
    pub fn get_world_statistics(&self) -> Option<WorldStatistics> {
        let mut stats = aggregate(self.0.chunks()?);
        stats.game_rules = self.0.game_rules().unwrap_or_default();
        stats.data_packs = self.0.data_packs().unwrap_or_default();
        Some(stats)
    }
}

/// Keeps count polling separate from the Spark protobuf statistics payload,
/// which contains entity breakdowns but no player or tile entity counters.
pub struct FoliaStatistics<'a> {
    pub provider: &'a FoliaWorldInfoProvider,
    pub scope: ProfilingScope,
}

impl FoliaStatistics<'_> {
    pub fn poll_counts(&self) -> io::Result<Counts> {
        self.provider.poll_counts(self.scope)
    }

    pub fn get_world_statistics(&self) -> io::Result<WorldStatistics> {
        let mut worlds = Vec::new();
        for (world, chunks) in self.provider.poll_chunks(self.scope)? {
            let mut converted = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                let entities = chunk
                    .entity_counts()?
                    .into_iter()
                    .map(|(name, count)| EntityCount {
                        type_key: name.clone(),
                        display_name: Some(name),
                        count: count as i32,
                    })
                    .collect();
                converted.push(ChunkInfo {
                    x: chunk.chunk.get_x(),
                    z: chunk.chunk.get_z(),
                    folia_region_id: Some(chunk.chunk.folia_region_id()),
                    entities,
                });
            }
            worlds.push((world, converted));
        }

        let mut stats = aggregate(worlds);
        let rules = self.provider.poll_game_rules();
        let mut by_name = BTreeMap::new();
        for (name, value) in rules.defaults {
            by_name.insert(
                name.clone(),
                GameRule {
                    name,
                    default_value: value,
                    world_values: BTreeMap::new(),
                },
            );
        }
        for (world, values) in rules.worlds {
            for (name, value) in values {
                let rule = by_name.entry(name.clone()).or_insert_with(|| GameRule {
                    name,
                    default_value: String::new(),
                    world_values: BTreeMap::new(),
                });
                rule.world_values.insert(world.clone(), value);
            }
        }
        stats.game_rules = by_name.into_values().collect();
        stats.data_packs = self
            .provider
            .poll_data_packs()
            .into_iter()
            .map(|pack| DataPack {
                name: pack.name,
                description: pack.description,
                source: pack.source,
            })
            .collect();
        Ok(stats)
    }
}

fn aggregate(worlds: Vec<(String, Vec<ChunkInfo>)>) -> WorldStatistics {
    let mut stats = WorldStatistics::default();
    for (name, chunks) in worlds {
        let mut world = World {
            name,
            total_entities: 0,
            regions: Vec::new(),
        };
        let mut region_ids = BTreeMap::new();
        let mut region_chunks = Vec::new();
        for chunk in chunks {
            let count = chunk
                .entities
                .iter()
                .fold(0_i32, |acc, entry| acc.wrapping_add(entry.count));
            if count == 0 {
                continue;
            }
            let id = chunk.folia_region_id.unwrap_or(i64::MIN);
            let index = *region_ids.entry(id).or_insert_with(|| {
                world.regions.push(RegionStatistics {
                    folia_region_id: if id == i64::MIN { 0 } else { id },
                    total_entities: 0,
                    chunks: Vec::new(),
                });
                region_chunks.push(HashSet::new());
                world.regions.len() - 1
            });
            let region = &mut world.regions[index];
            region.total_entities = region.total_entities.wrapping_add(count);
            world.total_entities = world.total_entities.wrapping_add(count);
            // Region.add always adds to the total, even when its chunk
            // set already contains this coordinate.
            if !region_chunks[index].insert(ChunkCoordinate::new(chunk.x, chunk.z)) {
                continue;
            }
            let mut entities = BTreeMap::new();
            for entry in chunk.entities {
                let key = entry
                    .display_name
                    .unwrap_or_else(|| format!("unknown[{}]", entry.type_key));
                let combined = stats.entity_counts.entry(key.clone()).or_default();
                *combined = combined.wrapping_add(entry.count);
                entities.insert(key, entry.count);
            }
            region.chunks.push(ChunkStatistics {
                x: chunk.x,
                z: chunk.z,
                total_entities: count,
                entity_counts: entities,
            });
        }
        stats.total_entities = stats.total_entities.wrapping_add(world.total_entities);
        stats.worlds.push(world);
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_group_by_region_in_encounter_order() {
        struct Provider;
        impl WorldInfoProvider for Provider {
            fn chunks(&self) -> Option<Vec<(String, Vec<ChunkInfo>)>> {
                let chunk = |x, region, count| ChunkInfo {
                    x,
                    z: 0,
                    folia_region_id: region,
                    entities: vec![EntityCount {
                        type_key: "?".into(),
                        display_name: None,
                        count,
                    }],
                };
                Some(vec![(
                    "world".into(),
                    vec![
                        chunk(0, Some(50), 2),
                        chunk(1, None, 1),
                        chunk(700, Some(50), 3),
                        chunk(2, Some(20), 0),
                    ],
                )])
            }
            fn data_packs(&self) -> Option<Vec<DataPack>> {
                Some(vec![DataPack {
                    name: "vanilla".into(),
                    description: String::new(),
                    source: "BUILTIN".into(),
                }])
            }
        }
        let stats = WorldStatisticsProvider(Provider)
            .get_world_statistics()
            .unwrap();
        assert_eq!(stats.total_entities, 6);
        assert_eq!(stats.entity_counts["unknown[?]"], 6);
        assert_eq!(stats.worlds[0].regions.len(), 2);
        assert_eq!(stats.worlds[0].regions[0].folia_region_id, 50);
        assert_eq!(stats.worlds[0].regions[0].chunks[1].x, 700);
        assert_eq!(stats.worlds[0].regions[1].folia_region_id, 0);
        assert_eq!(stats.data_packs[0].name, "vanilla");
    }
}

#[cfg(test)]
mod folia_contract_tests {
    use super::*;
    use crate::canvas_runtime::spark::provider::{
        DataPackInfo, GameRule as HostRule, RegionTask, RegionWorldInfo, RegionWorldView,
        WorldInfo, WorldInfoHost,
    };
    use crate::canvas_runtime::threadedregions::profiler::RegionPinner;
    use std::sync::Arc;

    #[test]
    fn region_totals_and_chunk_sets_follow_spark_and_wrap_like_java_ints() {
        let chunk = |x, z, id: Option<i64>, count| ChunkInfo {
            x,
            z,
            folia_region_id: id,
            entities: vec![EntityCount {
                type_key: "key".into(),
                display_name: None,
                count,
            }],
        };
        let stats = aggregate(vec![
            (
                "first".into(),
                vec![
                    chunk(0, 0, Some(8), i32::MAX),
                    chunk(0, 0, Some(8), 1),
                    chunk(9, -5, None, 2),
                    chunk(9, -5, Some(i64::MIN), 3),
                    chunk(1, 2, Some(0), 4),
                    chunk(4, 3, Some(9), 0),
                ],
            ),
            ("empty".into(), vec![]),
        ]);
        assert_eq!(
            stats
                .worlds
                .iter()
                .map(|world| world.name.as_str())
                .collect::<Vec<_>>(),
            ["first", "empty"]
        );
        assert_eq!(
            stats.worlds[0]
                .regions
                .iter()
                .map(|region| region.folia_region_id)
                .collect::<Vec<_>>(),
            [8, 0, 0]
        );
        assert_eq!(stats.worlds[0].regions[0].total_entities, i32::MIN);
        assert_eq!(stats.worlds[0].regions[0].chunks.len(), 1);
        assert_eq!(stats.worlds[0].regions[1].total_entities, 5);
        assert_eq!(stats.total_entities, i32::MIN + 9);
        assert_eq!(stats.entity_counts["unknown[key]"], i32::MIN + 5);
    }

    #[test]
    fn chunk_coordinate_retains_signed_java_order_and_hash() {
        let pos = ChunkCoordinate::new(-1, -2);
        assert_eq!(pos.key(), -4_294_967_297);
        assert_eq!(ChunkCoordinate::from_key(pos.key()), pos);
        assert!(ChunkCoordinate::new(0, -1) < ChunkCoordinate::new(0, 0));
        assert!(ChunkCoordinate::new(-1, 0) > ChunkCoordinate::new(1, 0));
        assert_eq!(ChunkCoordinate::new(1, 0).java_hash(), -511_900_244);
    }

    struct TestHost;

    impl RegionWorldView for TestHost {
        fn snapshot(&self) -> RegionWorldInfo {
            RegionWorldInfo {
                counts: Counts {
                    players: 1,
                    entities: 2,
                    tile_entities: -1,
                    chunks: 1,
                },
                chunk_positions: vec![(1, -2)],
                ticking_chunk_block_entities: vec![3, 4],
            }
        }

        fn chunk_entities(&self, _: i32, _: i32) -> Vec<String> {
            vec!["minecraft:zombie".into(), "minecraft:zombie".into()]
        }
    }

    impl WorldInfoHost for TestHost {
        fn online_players(&self) -> i32 {
            1
        }
        fn worlds(&self) -> Vec<WorldInfo> {
            vec![WorldInfo {
                id: 1,
                name: "live".into(),
                dimension: "minecraft:overworld".into(),
                entities: 2,
                chunks: 1,
                loaded_chunks: vec![(1, -2)],
                game_rules: vec![HostRule {
                    name: "fallDamage".into(),
                    default: "true".into(),
                    value: "false".into(),
                }],
            }]
        }
        fn enabled_packs(&self) -> Vec<DataPackInfo> {
            vec![DataPackInfo {
                name: "vanilla".into(),
                description: "ignored by Canvas".into(),
                source: "BUILT_IN".into(),
            }]
        }
        fn region_at(&self, _: u64, _: i32, _: i32) -> Option<(i64, Option<(i32, i32)>)> {
            Some((4, Some((1, -2))))
        }
        fn queue_region_task(&self, _: u64, _: i32, _: i32, task: RegionTask) -> io::Result<()> {
            task(self);
            Ok(())
        }
    }

    #[test]
    fn folia_adapter_preserves_owner_scopes_and_separate_tile_counts() {
        let provider = FoliaWorldInfoProvider::new(Arc::new(TestHost));
        let server = FoliaStatistics {
            provider: &provider,
            scope: ProfilingScope::Server,
        };
        assert_eq!(server.poll_counts().unwrap().tile_entities, 0);
        let stats = server.get_world_statistics().unwrap();
        assert_eq!(stats.total_entities, 2);
        assert_eq!(stats.worlds[0].regions[0].folia_region_id, 4);
        assert_eq!(stats.entity_counts["minecraft:zombie"], 2);
        assert_eq!(stats.game_rules[0].world_values["live"], "false");
        assert_eq!(stats.data_packs[0].source, "builtin");
        assert_eq!(stats.data_packs[0].description, "");

        let region = FoliaStatistics {
            provider: &provider,
            scope: ProfilingScope::Region(RegionPinner {
                world: 1,
                from: (16, -32),
                to: (16, -32),
            }),
        };
        assert_eq!(region.poll_counts().unwrap().tile_entities, 7);
        assert_eq!(
            region.get_world_statistics().unwrap().worlds[0].name,
            "live"
        );
        let global = FoliaStatistics {
            provider: &provider,
            scope: ProfilingScope::GlobalTick,
        };
        assert_eq!(global.poll_counts().unwrap(), Counts::default());
        assert!(global.get_world_statistics().unwrap().worlds.is_empty());
    }
}

#[cfg(test)]
#[test]
fn missing_chunk_snapshot_skips_other_statistics_providers() {
    struct Pending;
    impl WorldInfoProvider for Pending {
        fn chunks(&self) -> Option<Vec<(String, Vec<ChunkInfo>)>> {
            None
        }
        fn game_rules(&self) -> Option<Vec<GameRule>> {
            panic!("rules queried before chunk data was available");
        }
        fn data_packs(&self) -> Option<Vec<DataPack>> {
            panic!("packs queried before chunk data was available");
        }
    }

    assert!(
        WorldStatisticsProvider(Pending)
            .get_world_statistics()
            .is_none()
    );
}
