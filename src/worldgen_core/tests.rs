use super::{
    aquifer::{Aquifer, AquiferSamplers, DisabledAquifer, FluidStatus, NoiseBasedAquifer},
    default_block,
    features::{
        BonusChestFeature, FeatureCountTracker, FeatureLevel, FeatureWorld, ReplaceBlockFeature,
        ReplacementRule,
    },
    heightmap::{Heightmap, HeightmapType, is_opaque, type_from_id},
    pieces::{BoundingBox, PiecesContainer, StructurePiece},
    random::{MarsagliaPolarGaussian, ThreadSafeLegacyRandomSource},
    registries::{BuiltinStructureSets, BuiltinStructures, Noises},
    retrogen::{BelowZeroRetrogen, DebugLevelSource},
    settings::{
        NoiseGeneratorSettings, NoiseSettings, NoiseSettingsHolder, SpawnTargetPoint,
        WorldDimensions,
    },
    state_providers::{BlockStateProvider, ProviderWorld},
    structure_check::{
        StructureCheck, StructureCheckContext, StructureCheckResult::*, StructureScanContext,
    },
    structures::StrongholdStructure,
};
use crate::{
    nbt::{self, Compound, Tag},
    phys::{BlockPos, Direction},
    random::{LegacyPositionalRandomFactory, LegacyRandomSource, RandomSource},
    region::ChunkPos,
    registry::BlockState,
    terrain::{BaseBlock, structure::stronghold_boxes},
    worldgen_density::{DensityVolume, SamplerContext, sampler::Sampler},
    worldgen_placement::{BlockSample, GenerationHeight, PlacementWorld, PredicateWorld},
};
use serde_json::json;
use std::{cell::Cell, collections::HashMap, sync::Arc};

#[test]
fn aquifer_grid_and_fluid_rules() {
    use BaseBlock::*;
    fn constant(value: f32) -> Sampler {
        Arc::new(move |_: &mut SamplerContext, _| value)
    }
    let samplers = AquiferSamplers {
        barrier: constant(0.0),
        floodedness: constant(1.0),
        spread: constant(0.0),
        lava: constant(0.0),
        exclusion: constant(0.0),
        surface: constant(80.0),
    };
    let volume = DensityVolume::new([19, 128, 7], [-19, -64, 11], [1, 1, 2]).unwrap();
    let picker = |[_, y, _]: BlockPos| {
        if y < -54 {
            FluidStatus {
                level: -54,
                fluid: Lava,
            }
        } else {
            FluidStatus {
                level: 63,
                fluid: Water,
            }
        }
    };
    let mut context = SamplerContext::default();
    let factory = LegacyPositionalRandomFactory { seed: 1 };
    let mut aquifer = NoiseBasedAquifer::new(samplers, &mut context, factory, volume, picker);
    assert_eq!(aquifer.compute_substance([-19, -55, 11], 0.0), Some(Lava));
    assert!(!aquifer.should_schedule_fluid_update());
    assert_eq!(aquifer.compute_substance([-1, 0, 23], -10.0), Some(Water));
    assert_eq!(aquifer.compute_substance([-1, 63, 23], 0.0), Some(Air));
    assert_eq!(aquifer.compute_substance([-19, -55, 11], 0.01), None);
    aquifer.disable_fluid_generation = true;
    assert_eq!(aquifer.compute_substance([-19, -55, 11], 0.0), Some(Air));

    let mut disabled = DisabledAquifer(picker);
    assert_eq!(disabled.compute_substance([0, 62, 0], 0.0), Some(Water));
    assert_eq!(disabled.compute_substance([0, 63, 0], -1.0), Some(Air));
    assert_eq!(disabled.compute_substance([0, 0, 0], 1.0), None);
    assert!(!disabled.should_schedule_fluid_update());
}

#[test]
fn gaussian_rejects_and_caches_and_atomic_matches_legacy() {
    let mut gaussian = MarsagliaPolarGaussian::default();
    let mut draws = [0.0, 0.0, 0.5, 0.5, 0.75, 0.625].into_iter();
    let factor = (-2.0 * 0.3125f64.ln() / 0.3125).sqrt();
    assert_eq!(gaussian.sample(|| draws.next().unwrap()), 0.5 * factor);
    assert_eq!(
        gaussian.sample(|| panic!("cached sample consumes no draws")),
        0.25 * factor
    );
    let mut normal = LegacyRandomSource::new(2026);
    let atomic = Arc::new(ThreadSafeLegacyRandomSource::new(2026));
    for _ in 0..20 {
        assert_eq!(atomic.next_long(), normal.next_long());
        assert_eq!(atomic.next_bounded(23), normal.next_bounded(23));
        assert_eq!(atomic.next_gaussian(), normal.next_gaussian());
    }
    let mut expected: Vec<_> = (0..400).map(|_| normal.next_int()).collect();
    let mut actual = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| (0..100).map(|_| atomic.next_int()).collect::<Vec<_>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn heightmap_six_and_nine_bit_packing_and_column_updates() {
    let mut six = Heightmap::new(HeightmapType::WorldSurface, 0, 63);
    six.set_height(9, 0, 63);
    six.set_height(10, 0, 42);
    assert_eq!(six.raw_data().len(), 26);
    assert_eq!(six.raw_data()[0], 63 << 54);
    assert_eq!(six.raw_data()[1], 42);

    let mut nine = Heightmap::new(HeightmapType::MotionBlockingNoLeaves, -64, 384);
    nine.set_height(6, 0, 320);
    nine.set_height(7, 0, 100);
    assert_eq!(nine.raw_data().len(), 37);
    assert_eq!(nine.raw_data()[0], 384 << 54);
    assert_eq!(nine.raw_data()[1], 164);
    assert_eq!(nine.highest_taken(6, 0), 319);
    assert!(!nine.update([6, 317, 0], false, |_, _| panic!()));
    assert!(nine.update([6, 319, 0], false, |_, [_, y, _]| y == 18));
    assert_eq!(nine.first_available(6, 0), 19);
    assert!(nine.update([6, 18, 0], false, |_, _| false));
    assert_eq!(nine.first_available(6, 0), -64);
    nine.load_or_prime(&[0], 0, |_, [x, y, z]| [x, y, z] == [0, 13, 0]);
    assert_eq!(nine.first_available(0, 0), 14);
    assert_eq!(nine.first_available(7, 0), -64);
    assert_eq!(type_from_id(-1), HeightmapType::WorldSurfaceWg);
}

#[test]
fn noise_generator_and_dimension_codecs() {
    let builtins = NoiseGeneratorSettings::bootstrap();
    for (id, settings) in &builtins {
        let encoded = serde_json::to_string(settings).unwrap();
        assert_eq!(
            &serde_json::from_str::<NoiseGeneratorSettings>(&encoded).unwrap(),
            settings,
            "{id}"
        );
    }
    let overworld = &builtins["minecraft:overworld"];
    assert_eq!(overworld.noise, NoiseSettings::OVERWORLD);
    assert_eq!(
        (overworld.fluid_picker())([0, -55, 0]).fluid.name,
        "minecraft:lava"
    );
    assert_eq!(
        (overworld.fluid_picker())([0, -54, 0]).fluid.name,
        "minecraft:water"
    );
    assert!(
        matches!(serde_json::from_value::<NoiseSettingsHolder>(json!("overworld")).unwrap(), NoiseSettingsHolder::Reference(id) if id == "minecraft:overworld")
    );
    for invalid in [
        json!({"min_y":-63,"height":384}),
        json!({"min_y":-64,"height":383}),
        json!({"min_y":2016,"height":32}),
    ] {
        assert!(serde_json::from_value::<NoiseSettings>(invalid).is_err());
    }
    let spawn: SpawnTargetPoint =
        serde_json::from_value(json!({"temperature":{"min":-1.0,"max":1.0},"depth":0})).unwrap();
    assert_eq!(
        serde_json::to_value(spawn).unwrap(),
        json!({"minecraft:temperature":[-1.0,1.0],"minecraft:depth":0.0})
    );

    let preset = crate::worldgen_density::presets::WorldPresets::create_normal_world_dimensions();
    let mut dimensions: WorldDimensions =
        serde_json::from_value(serde_json::to_value(&preset).unwrap()).unwrap();
    assert!(dimensions.bake(&Default::default()).stable);
    dimensions.replace_overworld_generator(super::settings::ChunkGenerator::Debug);
    assert!(dimensions.is_debug());
    assert_eq!(
        dimensions.bake(&preset.dimensions).dimensions[0].0,
        "minecraft:overworld"
    );
    assert!(serde_json::from_value::<WorldDimensions>(json!({"dimensions":{}})).is_err());
    assert!(Noises::ALL.contains(&"minecraft:sulfur_cave_gradient"));
    assert_eq!(BuiltinStructures::ALL.len(), 52);
    assert_eq!(BuiltinStructureSets::ALL.len(), 21);
}

#[test]
fn feature_count_tracker_is_per_level_and_tracks_top_features() {
    let counts = FeatureCountTracker::default();
    let level = FeatureLevel::new("minecraft:overworld");
    let other = FeatureLevel::new("minecraft:overworld");
    counts.chunk_decorated(&level);
    counts.chunk_decorated(&level.clone());
    counts.feature_placed(&level, "ore", Some("iron"));
    counts.feature_placed(&level, "ore", Some("iron"));
    counts.feature_placed(&level, "ore", None);
    counts.feature_placed(&other, "ore", None);
    assert_eq!(counts.counts().len(), 2);
    drop(other);
    let active = counts.counts().pop().unwrap().1;
    assert_eq!(active.chunks, 2);
    assert_eq!(active.features.len(), 2);
    assert_eq!(active.per_chunk(1), 0.5);
    counts.clear_counts();
    assert!(counts.counts().is_empty());
}

#[derive(Default)]
struct TestWorld {
    placed: Vec<(BlockPos, BlockState, u32)>,
    loot: Option<(BlockPos, String, i64)>,
}

impl PredicateWorld for TestWorld {
    fn bounds(&self) -> GenerationHeight {
        GenerationHeight {
            min_y: -64,
            height: 384,
            sea_level: 63,
        }
    }
    fn block_at(&self, [x, _, _]: BlockPos) -> BlockSample<'_> {
        match x {
            1 => BlockSample {
                block: "minecraft:oak_leaves",
                fluid: "minecraft:empty",
                air: false,
                solid: true,
                replaceable: false,
            },
            2 => BlockSample {
                block: "minecraft:oak_leaves",
                fluid: "minecraft:water",
                air: false,
                solid: true,
                replaceable: false,
            },
            _ => BlockSample {
                block: "minecraft:air",
                fluid: "minecraft:empty",
                air: true,
                solid: false,
                replaceable: true,
            },
        }
    }
    fn biome_at(&self, _: BlockPos) -> &str {
        "minecraft:plains"
    }
    fn in_tag(&self, _: &str, tag: &str, id: &str) -> bool {
        tag == "minecraft:blocks_motion_in_heightmap" && id == "minecraft:oak_leaves"
    }
    fn has_sturdy_face(&self, _: BlockPos, _: Direction) -> bool {
        true
    }
    fn would_survive(&self, _: &BlockState, _: BlockPos) -> bool {
        true
    }
    fn is_unobstructed(&self, _: BlockPos) -> bool {
        true
    }
}

impl PlacementWorld for TestWorld {
    fn heightmap(&self, _: HeightmapType, _: i32, _: i32) -> i32 {
        70
    }
}

impl FeatureWorld for TestWorld {
    fn current_state(&self, pos: BlockPos) -> BlockState {
        default_block(self.block_at(pos).block)
    }
    fn collision_shape_empty(&self, _: BlockPos) -> bool {
        true
    }
    fn set_block(&mut self, pos: BlockPos, state: BlockState, flags: u32) {
        self.placed.push((pos, state, flags));
    }
    fn set_loot_table(&mut self, pos: BlockPos, id: &str, loot_seed: impl FnOnce() -> i64) {
        self.loot = Some((pos, id.into(), loot_seed()));
    }
}

impl ProviderWorld for TestWorld {
    fn current_state(&self, pos: BlockPos) -> BlockState {
        FeatureWorld::current_state(self, pos)
    }
    fn try_set_property(&self, state: &mut BlockState, property: &str, value: &str) {
        if let Some((_, old)) = state.properties.iter_mut().find(|(key, _)| key == property) {
            *old = value.into();
        }
    }
}

#[test]
fn bonus_chest_and_replace_block_use_first_match_and_client_updates() {
    let mut world = TestWorld::default();
    let mut random = LegacyRandomSource::new(0);
    assert!(BonusChestFeature::default().place(&mut world, &mut random, [-17, 4, 21]));
    assert_eq!(world.placed.len(), 5);
    let (chest, state, flags) = &world.placed[0];
    assert_eq!(state.name, "minecraft:chest");
    assert_eq!((*flags, chest[0] >> 4, chest[2] >> 4), (2, -2, 1));
    assert_eq!(world.loot.unwrap().1, BonusChestFeature::LOOT_TABLE);
    world.loot = None;
    world.placed.clear();

    #[derive(serde::Deserialize)]
    struct Match(String);
    impl ReplacementRule for Match {
        fn test(&self, state: &BlockState, _: BlockPos, _: &mut impl RandomSource) -> bool {
            self.0 == state.name
        }
    }
    let feature: ReplaceBlockFeature<Match> = serde_json::from_value(json!({"targets":[
        {"target":"minecraft:stone","state":"air"},
        {"target":"minecraft:air","state":"stone"},
        {"target":"minecraft:air","state":"dirt"}
    ]}))
    .unwrap();
    assert!(feature.place(&mut world, &mut random, [0, 70, 0]));
    assert_eq!(
        world.placed,
        vec![([0, 70, 0], default_block("minecraft:stone"), 2)]
    );
}

#[test]
fn rule_provider_falls_through_and_rotates_selected_state() {
    let world = TestWorld::default();
    assert!(is_opaque(HeightmapType::OceanFloor, &world, [1, 0, 0]));
    assert!(!is_opaque(
        HeightmapType::MotionBlockingNoLeaves,
        &world,
        [1, 0, 0]
    ));
    assert!(is_opaque(
        HeightmapType::MotionBlockingNoLeaves,
        &world,
        [2, 0, 0]
    ));
    let rule = |then| json!({"if_true":{"type":"minecraft:true"},"then":then});
    let provider: BlockStateProvider = serde_json::from_value(json!({
        "type":"minecraft:rule_based", "rules":[
            rule(json!({"type":"rule_based","rules":[]})),
            rule(json!({"type":"rotated","direction":"east","state":{"id":"oak_log","properties":{"axis":"y"}}}))
        ], "fallback":{"id":"water"}
    })).unwrap();
    let mut random = LegacyRandomSource::new(2);
    let resolved = provider
        .state(&world, &HashMap::new(), &mut random, [0; 3])
        .unwrap();
    assert_eq!(resolved.name, "minecraft:oak_log");
    assert_eq!(resolved.properties, vec![("axis".into(), "x".into())]);
    let empty: BlockStateProvider =
        serde_json::from_value(json!({"type":"rule_based","rules":[]})).unwrap();
    assert!(
        empty
            .optional_state(&world, &HashMap::new(), &mut random, [1, 0, 0])
            .unwrap()
            .is_none()
    );
    assert_eq!(
        empty
            .state(&world, &HashMap::new(), &mut random, [1, 0, 0])
            .unwrap()
            .name,
        "minecraft:oak_leaves"
    );

    let noise: BlockStateProvider = serde_json::from_value(json!({
        "type":"noise", "seed":17, "noise":{"base_octave":-3}, "scale":0.1, "states":["stone","dirt"]
    })).unwrap();
    let BlockStateProvider::Noise(noise) = noise else {
        panic!()
    };
    assert_eq!(noise.state_for_noise(-1.0).name, "minecraft:stone");
    assert_eq!(noise.state_for_noise(1.0).name, "minecraft:dirt");
}

#[derive(Default)]
struct Scan {
    reads: Cell<usize>,
    fixes: Cell<usize>,
    generation: Cell<usize>,
}

impl StructureCheckContext for &Scan {
    type Error = ();
    fn scan_chunk(&self, pos: ChunkPos) -> Result<Option<Compound>, ()> {
        self.reads.set(self.reads.get() + 1);
        match pos.x {
            0 => Ok(Some(
                [
                    ("DataVersion", Tag::Int(100)),
                    (
                        "structures",
                        Tag::Compound(
                            [(
                                "starts",
                                Tag::Compound(
                                    [
                                        (
                                            "igloo",
                                            Tag::Compound(
                                                [
                                                    ("id", Tag::String("minecraft:igloo".into())),
                                                    ("references", Tag::Int(0)),
                                                ]
                                                .into_iter()
                                                .collect(),
                                            ),
                                        ),
                                        (
                                            "stronghold",
                                            Tag::Compound(
                                                [("id", Tag::String("INVALID".into()))]
                                                    .into_iter()
                                                    .collect(),
                                            ),
                                        ),
                                    ]
                                    .into_iter()
                                    .collect(),
                                ),
                            )]
                            .into_iter()
                            .collect(),
                        ),
                    ),
                ]
                .into_iter()
                .collect(),
            )),
            3 => Err(()),
            _ => Ok(None),
        }
    }
    fn fix_chunk(
        &self,
        tag: Compound,
        version: i32,
        context: &StructureScanContext<'_>,
    ) -> Result<Compound, ()> {
        self.fixes.set(self.fixes.get() + 1);
        assert_eq!(version, 100);
        assert_eq!(context.level_stem, "minecraft:overworld");
        Ok(tag)
    }
    fn is_registered(&self, structure: &str) -> bool {
        BuiltinStructures::get(structure).is_some()
    }
    fn placement_allows(&self, pos: ChunkPos, _: &str, _: i64) -> bool {
        pos.x != 2
    }
    fn can_create_structure(&self, _: ChunkPos, _: &str, _: i64) -> bool {
        self.generation.set(self.generation.get() + 1);
        true
    }
}

#[test]
fn structure_check_caches_storage_and_generation_and_invalidates_on_load() {
    let scan = Scan::default();
    let checker = StructureCheck::new(
        &scan,
        StructureScanContext {
            dimension: "minecraft:overworld",
            level_stem: "minecraft:overworld",
            generator: "minecraft:noise",
        },
        1,
    );
    let stored = ChunkPos::new(0, 0);
    assert_eq!(checker.check_start(stored, "igloo", true), StartPresent);
    assert_eq!(
        checker.check_start(stored, "stronghold", false),
        StartNotPresent
    );
    assert_eq!((scan.reads.get(), scan.fixes.get()), (1, 1));
    checker.increment_reference(stored, "igloo");
    assert_eq!(checker.check_start(stored, "igloo", true), StartNotPresent);
    assert_eq!(checker.check_start(stored, "igloo", false), StartPresent);

    let missing = ChunkPos::new(1, 0);
    for _ in 0..2 {
        assert_eq!(
            checker.check_start(missing, "igloo", false),
            ChunkLoadNeeded
        );
    }
    assert_eq!((scan.reads.get(), scan.generation.get()), (2, 1));
    checker.on_structure_load(missing, [("igloo", Some(0))]);
    assert_eq!(checker.check_start(missing, "igloo", true), StartPresent);
    assert_eq!(
        checker.check_start(ChunkPos::new(2, 0), "igloo", true),
        StartNotPresent
    );
    assert_eq!(
        checker.check_start(ChunkPos::new(3, 0), "igloo", true),
        ChunkLoadNeeded
    );
}

#[test]
fn pieces_container_binary_nbt_round_trip_and_legacy_piece_ids() {
    let piece = StructurePiece {
        piece_type: "minecraft:jigsaw".into(),
        bounding_box: BoundingBox::from_corners([-3, 1, 3], [2, 9, 8]),
        orientation: None,
        generation_depth: 4,
        data: [("custom", Tag::Long(12))].into_iter().collect(),
    };
    let expected = PiecesContainer::new(vec![piece.clone()]);
    let mut old = piece.save();
    old.insert("id", Tag::String("NVI".into()));
    let tag = Tag::Compound(
        [("Children", Tag::List(vec![Tag::Compound(old)]))]
            .into_iter()
            .collect(),
    );
    let bytes = nbt::write_named(&"start".into(), &tag).unwrap();
    let (_, Tag::Compound(root)) = nbt::read_named(&bytes, nbt::Limits::default()).unwrap() else {
        panic!()
    };
    let loaded = PiecesContainer::load(root.get("Children").unwrap(), &(), |id, error| {
        panic!("{id}: {error}")
    });
    assert_eq!(loaded, expected);
    assert_eq!(
        loaded.save(&()),
        Tag::List(vec![Tag::Compound(piece.save())])
    );
    assert!(loaded.is_inside_piece([2, 9, 8]));
    assert!(!loaded.is_inside_piece([3, 9, 8]));
}

#[test]
fn stronghold_generates_portal_and_matches_existing_layout() {
    let stronghold: StrongholdStructure = serde_json::from_value(json!({
        "biomes":"#minecraft:has_structure/stronghold","spawn_overrides":{},"step":"strongholds","terrain_adaptation":"bury"
    })).unwrap();
    let chunk = ChunkPos::new(-9, 14);
    assert_eq!(stronghold.find_generation_point(chunk), [-144, 0, 224]);
    for seed in [0, 8, -27] {
        let start = stronghold.generate(seed, chunk, 63, -64);
        assert!(
            start
                .pieces
                .pieces()
                .iter()
                .any(|piece| piece.piece_type == "minecraft:shpr")
        );
        let boxes: Vec<_> = start
            .pieces
            .pieces()
            .iter()
            .map(|piece| {
                let BoundingBox {
                    min: [a, b, c],
                    max: [d, e, f],
                } = piece.bounding_box;
                [a, b, c, d, e, f]
            })
            .collect();
        assert_eq!(boxes, stronghold_boxes(seed, chunk, false));
        let elevated = stronghold.generate(seed, chunk, 0, 80);
        assert_eq!(start.pieces.pieces().len(), elevated.pieces.pieces().len());
        assert_eq!(elevated.pieces.calculate_bounding_box().unwrap().min[1], 82);
    }
}

#[test]
fn retrogen_mask_and_debug_grid() {
    let upgrade: BelowZeroRetrogen =
        serde_json::from_value(json!({"target_status":"terrain","missing_bedrock":[2,0]})).unwrap();
    assert!(upgrade.has_bedrock_hole(17, 0));
    assert!(!upgrade.has_bedrock_hole(0, 0));
    assert_eq!(
        serde_json::to_value(&upgrade).unwrap()["missing_bedrock"],
        json!([2])
    );
    assert!(serde_json::from_value::<BelowZeroRetrogen>(json!({"target_status":"empty"})).is_err());
    let states = [
        default_block("minecraft:stone"),
        default_block("minecraft:dirt"),
    ];
    let air = default_block("minecraft:air");
    let barrier = default_block("minecraft:barrier");
    let debug = DebugLevelSource::new(&states, &air, &barrier);
    assert_eq!(debug.state_for(1, 1), &states[0]);
    assert_eq!(debug.state_for(1, 3), &states[1]);
    assert_eq!(debug.state_for(2, 1), &air);
}
