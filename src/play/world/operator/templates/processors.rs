//! Adapt the shared worldgen processors to the operator's loaded terrain.
use super::*;
use crate::worldgen_templates::{
    processors::{
        Heightmap, ProcessorPlacement, ProcessorWorld, StructureBlockInfo, StructureProcessor,
        StructureProcessorList,
    },
    rule_tests::RuleWorld,
};

pub(super) struct Terrain<'a> {
    pub area: &'a EditableArea<'a>,
    pub registry: &'a RegistrySnapshot,
    pub staged: &'a BlockBatch,
    pub seed: i64,
}

impl RuleWorld for Terrain<'_> {
    fn registry(&self) -> &RegistrySnapshot {
        self.registry
    }

    fn block_state(&self, [x, y, z]: Pos) -> u32 {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let resolve = |data: &ChunkData| self.registry.block_id(data.block(x, y, z)?);
        let state = if let Some((data, _)) = self.staged.0.get(&key) {
            resolve(data)
        } else {
            self.area
                .chunks
                .get(&key)
                .and_then(|loaded| resolve(&loaded.chunk.read().unwrap()))
        };
        state.unwrap_or_else(|| {
            self.registry
                .default_block_state("minecraft:air")
                .unwrap_or(0)
        })
    }

    fn block_in_tag(&self, block: &str, tag: &ResourceId) -> bool {
        let Some(id) = self.registry.id("minecraft:block", block) else {
            return false;
        };
        self.registry
            .tag_ids("minecraft:block", &tag.to_string())
            .is_ok_and(|members| members.is_some_and(|members| members.contains(&id)))
    }
}

impl ProcessorWorld for Terrain<'_> {
    fn height(&self, heightmap: Heightmap, x: i32, z: i32) -> i32 {
        self.area
            .range
            .clone()
            .rev()
            .find(|&y| {
                let state = self.block_state([x, y, z]);
                self.registry
                    .block_metadata(state)
                    .is_some_and(|meta| match heightmap {
                        Heightmap::WorldSurface | Heightmap::WorldSurfaceWg => !meta.is_air,
                        Heightmap::OceanFloor | Heightmap::OceanFloorWg => meta.blocks_motion,
                        Heightmap::MotionBlocking => meta.motion_blocking,
                        Heightmap::MotionBlockingNoLeaves => meta.motion_blocking_no_leaves,
                    })
            })
            .map_or(self.area.range.start, |y| y + 1)
    }

    fn is_server_level(&self) -> bool {
        true
    }

    fn world_seed(&self) -> i64 {
        self.seed
    }

    fn process_terrain(
        &mut self,
        _: &StructureProcessor,
        _: ProcessorPlacement,
        _: Pos,
        _: StructureBlockInfo,
    ) -> io::Result<Option<StructureBlockInfo>> {
        Err(invalid("unsupported operator terrain processor"))
    }
}

pub(super) fn process(
    level: &mut impl ProcessorWorld,
    processors: &StructureProcessorList,
    placement: ProcessorPlacement,
    blocks: Vec<(Pos, StructureBlockInfo)>,
) -> io::Result<Vec<StructureBlockInfo>> {
    let mut original = Vec::new();
    let mut current = Vec::new();
    for (pos, block) in blocks {
        if let Some(processed) = processors.process_block(level, placement, pos, block.clone())? {
            original.push(StructureBlockInfo { pos, ..block });
            current.push(processed);
        }
    }
    processors.finalize_processing(level, placement, &original, current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worldgen_templates::TemplateCodec;

    #[test]
    fn operator_processor_list_round_trips_and_applies_ignore_gravity_and_rules() -> io::Result<()>
    {
        struct TestWorld(RegistrySnapshot);
        impl RuleWorld for TestWorld {
            fn registry(&self) -> &RegistrySnapshot {
                &self.0
            }
            fn block_state(&self, _: Pos) -> u32 {
                self.0.default_block_state("minecraft:stone").unwrap()
            }
            fn block_in_tag(&self, _: &str, _: &ResourceId) -> bool {
                false
            }
        }
        impl ProcessorWorld for TestWorld {
            fn height(&self, heightmap: Heightmap, _: i32, _: i32) -> i32 {
                assert_eq!(heightmap, Heightmap::WorldSurface);
                73
            }
            fn world_seed(&self) -> i64 {
                0
            }
            fn is_server_level(&self) -> bool {
                true
            }
            fn process_terrain(
                &mut self,
                _: &StructureProcessor,
                _: ProcessorPlacement,
                _: Pos,
                _: StructureBlockInfo,
            ) -> io::Result<Option<StructureBlockInfo>> {
                unreachable!()
            }
        }

        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let state = |name| registry.default_block_state(name).unwrap();
        let air = state("minecraft:air");
        let stone = state("minecraft:stone");
        let dirt = state("minecraft:dirt");
        let config = serde_json::json!({
            "processors": [
                {"processor_type": "minecraft:block_ignore", "blocks": ["minecraft:air"]},
                {"processor_type": "minecraft:block_rot", "integrity": 1.0},
                {"processor_type": "minecraft:gravity", "heightmap": "WORLD_SURFACE_WG", "offset": -1},
                {"processor_type": "minecraft:rule", "rules": [{
                    "input_predicate": {"predicate_type": "minecraft:block_match", "block": "minecraft:stone"},
                    "location_predicate": {"predicate_type": "minecraft:always_true"},
                    "output_state": "minecraft:dirt"
                }]}
            ]
        });
        let processors = StructureProcessorList::from_json(&config)?;
        let encoded = processors.to_nbt()?;
        assert_eq!(processors, StructureProcessorList::from_nbt(&encoded)?);
        let payload =
            crate::nbt::snbt::compound(r#"{id:"minecraft:chest",LootTable:"fixture:loot"}"#)
                .unwrap();
        let processed = process(
            &mut TestWorld(registry),
            &processors,
            ProcessorPlacement::default(),
            vec![
                (
                    [0, 2, 0],
                    StructureBlockInfo {
                        pos: [20, 62, 10],
                        state: air,
                        nbt: None,
                    },
                ),
                (
                    [1, 2, 0],
                    StructureBlockInfo {
                        pos: [21, 62, 10],
                        state: stone,
                        nbt: Some(payload.clone()),
                    },
                ),
            ],
        )?;
        assert_eq!(
            processed,
            vec![StructureBlockInfo {
                pos: [21, 74, 10],
                state: dirt,
                nbt: Some(payload)
            }]
        );
        Ok(())
    }
}
