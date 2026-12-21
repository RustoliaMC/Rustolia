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
        processor: &StructureProcessor,
        _: ProcessorPlacement,
        _: Pos,
        block: StructureBlockInfo,
    ) -> io::Result<Option<StructureBlockInfo>> {
        process_terrain(self, processor, block)
    }
}

fn process_terrain(
    level: &impl RuleWorld,
    processor: &StructureProcessor,
    mut block: StructureBlockInfo,
) -> io::Result<Option<StructureBlockInfo>> {
    let registry = level.registry();
    let state = registry
        .block_state(block.state)
        .ok_or_else(|| invalid("unknown structure block state"))?;
    let copied =
        |name: &str| registry.resolve_block_state_id(name, &state.pairs().collect::<Vec<_>>());
    let default = |name: &str| registry.default_block_state(name);
    let replacement = match processor {
        StructureProcessor::BlackstoneReplace => {
            let Some(name) = blackstone_replacement(&state.name) else {
                return Ok(Some(block));
            };
            let properties: Vec<_> = state
                .pairs()
                .filter(|(key, _)| matches!(*key, "facing" | "half" | "type"))
                .collect();
            registry.resolve_block_state_id(name, &properties)
        }
        StructureProcessor::LavaSubmergedBlock => {
            if !registry
                .block_state(level.block_state(block.pos))
                .is_some_and(|target| target.name == "minecraft:lava")
                || full_outline(registry, block.state, state)
            {
                return Ok(Some(block));
            }
            default("minecraft:lava")
        }
        StructureProcessor::BlockAge { mossiness } => {
            let [x, y, z] = block.pos;
            let mut random = LegacyRandomSource::new(crate::random::position_seed(x, y, z));
            let in_tag = |tag: &str| level.block_in_tag(&state.name, &tag.parse().unwrap());
            match state.name.as_str() {
                "minecraft:stone"
                | "minecraft:stone_bricks"
                | "minecraft:chiseled_stone_bricks" => {
                    if random.next_float() >= 0.5 {
                        return Ok(Some(block));
                    }
                    // Both stair candidates consume their direction and half rolls.
                    let stairs = [(); 2].map(|()| {
                        let facing =
                            ["north", "east", "south", "west"][random.next_bounded(4) as usize];
                        let half = ["top", "bottom"][random.next_bounded(2) as usize];
                        [("facing", facing), ("half", half)]
                    });
                    let mossy = usize::from(random.next_float() < *mossiness);
                    if random.next_bounded(2) == 0 {
                        default(
                            [
                                "minecraft:cracked_stone_bricks",
                                "minecraft:mossy_stone_bricks",
                            ][mossy],
                        )
                    } else {
                        registry.resolve_block_state_id(
                            [
                                "minecraft:stone_brick_stairs",
                                "minecraft:mossy_stone_brick_stairs",
                            ][mossy],
                            &stairs[mossy],
                        )
                    }
                }
                _ if in_tag("minecraft:stairs") => {
                    if random.next_float() >= 0.5 {
                        return Ok(Some(block));
                    }
                    match (random.next_float() < *mossiness, random.next_bounded(2)) {
                        (false, 0) => default("minecraft:stone_slab"),
                        (false, _) => default("minecraft:stone_brick_slab"),
                        (true, 0) => copied("minecraft:mossy_stone_brick_stairs"),
                        (true, _) => default("minecraft:mossy_stone_brick_slab"),
                    }
                }
                _ if in_tag("minecraft:slabs") && random.next_float() < *mossiness => {
                    copied("minecraft:mossy_stone_brick_slab")
                }
                _ if in_tag("minecraft:walls") && random.next_float() < *mossiness => {
                    copied("minecraft:mossy_stone_brick_wall")
                }
                "minecraft:obsidian" if random.next_float() < 0.15 => {
                    default("minecraft:crying_obsidian")
                }
                _ => return Ok(Some(block)),
            }
        }
        _ => return Err(invalid("unexpected operator terrain processor")),
    };
    block.state =
        replacement.ok_or_else(|| invalid("missing terrain processor replacement state"))?;
    Ok(Some(block))
}

fn blackstone_replacement(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:")? {
        "cobblestone" | "mossy_cobblestone" => "minecraft:blackstone",
        "stone" => "minecraft:polished_blackstone",
        "stone_bricks" | "mossy_stone_bricks" => "minecraft:polished_blackstone_bricks",
        "cobblestone_stairs" | "mossy_cobblestone_stairs" => "minecraft:blackstone_stairs",
        "stone_stairs" => "minecraft:polished_blackstone_stairs",
        "stone_brick_stairs" | "mossy_stone_brick_stairs" => {
            "minecraft:polished_blackstone_brick_stairs"
        }
        "cobblestone_slab" | "mossy_cobblestone_slab" => "minecraft:blackstone_slab",
        "smooth_stone_slab" | "stone_slab" => "minecraft:polished_blackstone_slab",
        "stone_brick_slab" | "mossy_stone_brick_slab" => "minecraft:polished_blackstone_brick_slab",
        "stone_brick_wall" | "mossy_stone_brick_wall" => "minecraft:polished_blackstone_brick_wall",
        "cobblestone_wall" | "mossy_cobblestone_wall" => "minecraft:blackstone_wall",
        "chiseled_stone_bricks" => "minecraft:chiseled_polished_blackstone",
        "cracked_stone_bricks" => "minecraft:cracked_polished_blackstone_bricks",
        "iron_bars" => "minecraft:iron_chain",
        _ => return None,
    })
}

fn full_outline(registry: &RegistrySnapshot, id: u32, state: &crate::registry::BlockState) -> bool {
    // LavaSubmergedBlock tests the outline. These 26.3 states have a full
    // outline despite having an empty or partial default collision shape.
    let has = |key, value| state.pairs().any(|pair| pair == (key, value));
    registry
        .block_metadata(id)
        .is_some_and(|meta| meta.full_collision)
        || match state.name.as_str() {
            "minecraft:cobweb"
            | "minecraft:soul_sand"
            | "minecraft:sunflower"
            | "minecraft:lilac"
            | "minecraft:rose_bush"
            | "minecraft:peony"
            | "minecraft:tall_grass"
            | "minecraft:large_fern"
            | "minecraft:pitcher_plant"
            | "minecraft:end_gateway"
            | "minecraft:kelp_plant"
            | "minecraft:honey_block"
            | "minecraft:powder_snow"
            | "minecraft:sculk_shrieker"
            | "minecraft:mud"
            | "minecraft:firefly_bush" => true,
            "minecraft:wheat" => has("age", "7"),
            "minecraft:sweet_berry_bush" => has("age", "3"),
            "minecraft:snow" => has("layers", "8"),
            "minecraft:vine"
            | "minecraft:glow_lichen"
            | "minecraft:resin_clump"
            | "minecraft:sculk_vein" => !state
                .pairs()
                .any(|(key, value)| key != "waterlogged" && value == "true"),
            "minecraft:pale_moss_carpet" => {
                has("bottom", "false")
                    && ["north", "east", "south", "west"]
                        .into_iter()
                        .all(|side| has(side, "none"))
            }
            _ => false,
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

    struct Fixture {
        registry: RegistrySnapshot,
        terrain: &'static str,
    }

    impl RuleWorld for Fixture {
        fn registry(&self) -> &RegistrySnapshot {
            &self.registry
        }

        fn block_state(&self, _: Pos) -> u32 {
            self.registry.default_block_state(self.terrain).unwrap()
        }

        fn block_in_tag(&self, block: &str, tag: &ResourceId) -> bool {
            let id = self.registry.id("minecraft:block", block).unwrap();
            self.registry
                .tag_ids("minecraft:block", &tag.to_string())
                .unwrap()
                .is_some_and(|ids| ids.contains(&id))
        }
    }

    impl ProcessorWorld for Fixture {
        fn height(&self, _: Heightmap, _: i32, _: i32) -> i32 {
            0
        }

        fn world_seed(&self) -> i64 {
            0
        }

        fn is_server_level(&self) -> bool {
            true
        }

        fn process_terrain(
            &mut self,
            processor: &StructureProcessor,
            _: ProcessorPlacement,
            _: Pos,
            block: StructureBlockInfo,
        ) -> io::Result<Option<StructureBlockInfo>> {
            process_terrain(self, processor, block)
        }
    }

    fn terrain_case(
        world: &mut Fixture,
        processor: &StructureProcessor,
        pos: Pos,
        input: (&str, &[(&str, &str)]),
        expected: (&str, &[(&str, &str)]),
    ) -> io::Result<()> {
        let state = |(name, pairs)| world.registry.resolve_block_state_id(name, pairs).unwrap();
        let nbt = Some(crate::nbt::snbt::compound("{keep:{nested:7}}").unwrap());
        let input = StructureBlockInfo {
            pos,
            state: state(input),
            nbt: nbt.clone(),
        };
        let expected = StructureBlockInfo {
            pos,
            state: state(expected),
            nbt,
        };
        let output =
            processor.process_block(world, ProcessorPlacement::default(), [0; 3], input)?;
        assert_eq!(output, Some(expected), "case at {pos:?}");
        Ok(())
    }

    #[test]
    fn blackstone_replace_copies_only_stair_orientation_and_slab_type() -> io::Result<()> {
        let mut world = Fixture {
            registry: RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?,
            terrain: "minecraft:air",
        };
        let case = StructureProcessor::BlackstoneReplace;
        terrain_case(
            &mut world,
            &case,
            [0; 3],
            (
                "minecraft:mossy_cobblestone_stairs",
                &[
                    ("facing", "east"),
                    ("half", "top"),
                    ("shape", "inner_left"),
                    ("waterlogged", "true"),
                ],
            ),
            (
                "minecraft:blackstone_stairs",
                &[("facing", "east"), ("half", "top")],
            ),
        )?;
        terrain_case(
            &mut world,
            &case,
            [0; 3],
            (
                "minecraft:smooth_stone_slab",
                &[("type", "top"), ("waterlogged", "true")],
            ),
            ("minecraft:polished_blackstone_slab", &[("type", "top")]),
        )?;
        terrain_case(
            &mut world,
            &case,
            [0; 3],
            ("minecraft:iron_bars", &[]),
            ("minecraft:iron_chain", &[]),
        )
    }

    #[test]
    fn lava_submerged_block_checks_outline_at_the_destination() -> io::Result<()> {
        let mut world = Fixture {
            registry: RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?,
            terrain: "minecraft:lava",
        };
        let case = StructureProcessor::LavaSubmergedBlock;
        for name in ["minecraft:stone", "minecraft:cobweb", "minecraft:soul_sand"] {
            terrain_case(&mut world, &case, [0; 3], (name, &[]), (name, &[]))?;
        }
        terrain_case(
            &mut world,
            &case,
            [0; 3],
            ("minecraft:stone_slab", &[]),
            ("minecraft:lava", &[]),
        )?;
        world.terrain = "minecraft:water";
        terrain_case(
            &mut world,
            &case,
            [0; 3],
            ("minecraft:stone_slab", &[]),
            ("minecraft:stone_slab", &[]),
        )
    }

    #[test]
    fn block_age_uses_position_random_and_preserves_compatible_properties() -> io::Result<()> {
        let mut world = Fixture {
            registry: RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?,
            terrain: "minecraft:air",
        };
        let mossy = StructureProcessor::BlockAge { mossiness: 1. };
        let dry = StructureProcessor::BlockAge { mossiness: 0. };
        terrain_case(
            &mut world,
            &mossy,
            [0, 64, 0],
            ("minecraft:stone", &[]),
            ("minecraft:stone", &[]),
        )?;
        terrain_case(
            &mut world,
            &mossy,
            [2, 64, 0],
            ("minecraft:stone", &[]),
            (
                "minecraft:mossy_stone_brick_stairs",
                &[("facing", "east"), ("half", "bottom")],
            ),
        )?;
        terrain_case(
            &mut world,
            &dry,
            [8, 64, 0],
            ("minecraft:stone_bricks", &[]),
            ("minecraft:cracked_stone_bricks", &[]),
        )?;
        terrain_case(
            &mut world,
            &dry,
            [11, 64, 0],
            ("minecraft:obsidian", &[]),
            ("minecraft:crying_obsidian", &[]),
        )?;
        let slab = &[("type", "top"), ("waterlogged", "true")];
        terrain_case(
            &mut world,
            &mossy,
            [0; 3],
            ("minecraft:oak_slab", slab),
            ("minecraft:mossy_stone_brick_slab", slab),
        )?;
        let wall = &[("east", "tall"), ("up", "false"), ("waterlogged", "true")];
        terrain_case(
            &mut world,
            &mossy,
            [0; 3],
            ("minecraft:cobblestone_wall", wall),
            ("minecraft:mossy_stone_brick_wall", wall),
        )
    }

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
