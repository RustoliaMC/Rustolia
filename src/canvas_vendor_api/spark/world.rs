use std::collections::BTreeMap;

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
        let mut stats = WorldStatistics::default();
        for (name, chunks) in self.0.chunks()? {
            let mut world = World {
                name,
                total_entities: 0,
                regions: Vec::new(),
            };
            let mut region_ids = BTreeMap::new();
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
                    world.regions.len() - 1
                });
                let region = &mut world.regions[index];
                region.total_entities = region.total_entities.wrapping_add(count);
                world.total_entities = world.total_entities.wrapping_add(count);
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
        stats.game_rules = self.0.game_rules().unwrap_or_default();
        stats.data_packs = self.0.data_packs().unwrap_or_default();
        Some(stats)
    }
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
