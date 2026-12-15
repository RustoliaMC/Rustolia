use super::*;
use crate::phys::{BlockPos, Direction};
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::BlockState;
use serde_json::{Value, json};
use std::{fs, io, path::PathBuf};

const BOUNDS: GenerationHeight = GenerationHeight {
    min_y: -64,
    height: 384,
    sea_level: 63,
};

#[test]
fn vertical_anchors() {
    for (encoded, anchor, y) in [
        (json!({"absolute": -10}), VerticalAnchor::Absolute(-10), -10),
        (
            json!({"above_bottom": 3}),
            VerticalAnchor::AboveBottom(3),
            -61,
        ),
        (json!({"below_top": 5}), VerticalAnchor::BelowTop(5), 314),
        (
            json!({"relative_to_sea_level": -3}),
            VerticalAnchor::RelativeToSeaLevel(-3),
            60,
        ),
    ] {
        assert_eq!(VerticalAnchor::from_json(&encoded).unwrap(), anchor);
        assert_eq!(anchor.resolve(BOUNDS), y);
        assert_eq!(anchor.to_json(), encoded);
    }
    assert_eq!(VerticalAnchor::BOTTOM.resolve_y(-64, 384), -64);
    assert_eq!(VerticalAnchor::TOP.resolve_y(-64, 384), 319);
    assert!(VerticalAnchor::from_json(&json!({"absolute": -2032})).is_ok());
    assert!(VerticalAnchor::from_json(&json!({"absolute": 2032})).is_err());
    assert!(VerticalAnchor::from_json(&json!({"absolute": 0, "below_top": 0})).is_err());
    assert_eq!(
        VerticalAnchor::from_json(&serde_json::from_str(r#"{"absolute":4294967297.9}"#).unwrap())
            .unwrap(),
        VerticalAnchor::Absolute(1)
    );
}

#[test]
fn height_provider_vectors_from_canvas() {
    let range = |kind| json!({"type": kind, "min_inclusive": {"above_bottom": 4}, "max_inclusive": {"absolute": -50}});
    let parameter = |kind, key: &str, amount| {
        let mut value = range(kind);
        value[key] = json!(amount);
        value
    };
    let cases = [
        (
            json!({"type":"constant","value":{"relative_to_sea_level":-2}}),
            [61; 8],
            1553932502,
        ),
        (
            range("uniform"),
            [-54, -54, -54, -50, -59, -50, -53, -54],
            1011567003,
        ),
        (
            parameter("biased_to_bottom", "inner", 3),
            [-60, -52, -56, -58, -60, -58, -56, -60],
            679749574,
        ),
        (
            parameter("very_biased_to_bottom", "inner", 3),
            [-60, -60, -59, -58, -60, -57, -58, -59],
            -815050439,
        ),
        (
            parameter("trapezoid", "plateau", 4),
            [-56, -50, -54, -58, -59, -55, -54, -55],
            679749574,
        ),
        (
            json!({"type": "weighted_list", "distribution": [
                {"weight": 0, "data": {"absolute": 100}}, {"weight": 2, "data": {"absolute": 5}},
                {"weight": 3, "data": range("uniform")}
            ]}),
            [5, 5, 5, -59, -53, -57, -52, -58],
            -370025683,
        ),
    ];
    for (input, samples, next) in cases {
        let provider = HeightProvider::from_json(&input).unwrap();
        let mut random = LegacyRandomSource::new(12345);
        let actual: [i32; 8] = std::array::from_fn(|_| provider.sample(&mut random, BOUNDS));
        assert_eq!(actual, samples, "{input}");
        assert_eq!(random.next_int(), next, "{input}");
        assert_eq!(
            HeightProvider::from_json(&provider.to_json()).unwrap(),
            provider
        );
    }
}

#[test]
fn height_provider_degenerate_ranges_and_codec_defaults() {
    let encoded = |kind, max| json!({"type": kind, "min_inclusive":{"absolute":3}, "max_inclusive":{"absolute":max}});
    for kind in [
        "uniform",
        "biased_to_bottom",
        "very_biased_to_bottom",
        "trapezoid",
    ] {
        let mut rng = LegacyRandomSource::new(7);
        let initial = rng.state();
        let provider = HeightProvider::from_json(&encoded(kind, 2)).unwrap();
        assert_eq!(provider.sample(&mut rng, BOUNDS), 3);
        assert_eq!(rng.state(), initial);
        assert!(provider.to_json().get("inner").is_none());
        assert!(provider.to_json().get("plateau").is_none());
        let single = HeightProvider::from_json(&encoded(kind, 3)).unwrap();
        assert_eq!(single.sample(&mut rng, BOUNDS), 3);
        assert_eq!(
            rng.state() == initial,
            matches!(kind, "biased_to_bottom" | "very_biased_to_bottom")
        );
    }

    let mut triangle = encoded("trapezoid", 10);
    triangle["plateau"] = json!(7);
    let mut actual = LegacyRandomSource::new(123);
    let mut expected = actual.clone();
    assert_eq!(
        HeightProvider::from_json(&triangle)
            .unwrap()
            .sample(&mut actual, BOUNDS),
        expected.next_int_inclusive(3, 10)
    );
    assert_eq!(actual.state(), expected.state());

    assert!(
        HeightProvider::from_json(
            &json!({"type":"weighted_list","distribution":[{"data":{"absolute":1},"weight":0}]})
        )
        .is_err()
    );
    let mut invalid = encoded("biased_to_bottom", 10);
    invalid["inner"] = json!(0);
    assert!(HeightProvider::from_json(&invalid).is_err());
    invalid["inner"] = Value::Null;
    assert!(
        HeightProvider::from_json(&invalid)
            .unwrap()
            .to_json()
            .get("inner")
            .is_none()
    );
    assert_eq!(
        HeightProvider::from_json(&json!({"type": "constant", "value": {"absolute": 8}}))
            .unwrap()
            .to_json(),
        json!({"absolute": 8})
    );
}

#[derive(Default)]
struct World {
    changed: bool,
}

impl PredicateWorld for World {
    fn bounds(&self) -> GenerationHeight {
        BOUNDS
    }

    fn block_at(&self, pos: BlockPos) -> BlockSample<'_> {
        let block = match pos[1] {
            -64 => "minecraft:bedrock",
            1 => "minecraft:dirt",
            2 => "minecraft:lava",
            4 => "minecraft:stone",
            5 => "minecraft:water",
            _ => "minecraft:air",
        };
        BlockSample {
            block,
            fluid: match block {
                "minecraft:water" => "minecraft:flowing_water",
                "minecraft:lava" => "minecraft:lava",
                _ => "minecraft:empty",
            },
            air: block == "minecraft:air",
            solid: matches!(
                block,
                "minecraft:bedrock" | "minecraft:dirt" | "minecraft:stone"
            ),
            replaceable: block != "minecraft:stone",
        }
    }

    fn biome_at(&self, pos: BlockPos) -> &str {
        if pos[0] < 0 || self.changed {
            "minecraft:desert"
        } else {
            "minecraft:plains"
        }
    }

    fn in_tag(&self, registry: &str, tag: &str, id: &str) -> bool {
        matches!(
            (registry, tag, id),
            ("minecraft:block", "minecraft:stone_test", "minecraft:stone")
                | (
                    "minecraft:fluid",
                    "minecraft:water",
                    "minecraft:flowing_water"
                )
                | (
                    "minecraft:worldgen/biome",
                    "minecraft:is_overworld",
                    "minecraft:plains"
                )
        )
    }

    fn has_sturdy_face(&self, pos: BlockPos, face: Direction) -> bool {
        self.block_at(pos).solid && face == Direction::Up
    }

    fn would_survive(&self, state: &BlockState, pos: BlockPos) -> bool {
        state.name == "minecraft:grass_block" && pos[1] == 5
    }

    fn is_unobstructed(&self, pos: BlockPos) -> bool {
        pos[1] == 5
    }
}

impl PlacementWorld for World {
    fn heightmap(&self, heightmap: Heightmap, x: i32, _: i32) -> i32 {
        if x == -32 {
            return self.bounds().min_y;
        }
        match heightmap {
            Heightmap::MotionBlocking => 7,
            Heightmap::OceanFloor => 5,
            _ => 6,
        }
    }
}

struct Generator;

impl PlacementGenerator for Generator {
    fn generation_bounds(&self) -> GenerationHeight {
        GenerationHeight {
            min_y: -48,
            height: 256,
            sea_level: 60,
        }
    }

    fn biome_has_feature(&self, biome: &str, feature: &PlacedFeature) -> bool {
        biome == "minecraft:plains"
            && feature.feature == FeatureHolder::Reference("minecraft:test".into())
    }
}

#[test]
fn all_block_predicates_decode_and_evaluate() {
    let cases = [
        (
            json!({"type":"all_of","predicates":[{"type":"true"},{"type":"solid","offset":[0,-1,0]}]}),
            true,
        ),
        (
            json!({"type":"any_of","predicates":[{"type":"solid"},{"type":"true"}]}),
            true,
        ),
        (json!({"type":"not","predicate":{"type":"true"}}), false),
        (json!({"type":"true"}), true),
        (
            json!({"type":"matching_blocks","offset":[0,-1,0],"blocks":["dirt","stone"]}),
            true,
        ),
        (
            json!({"type":"matching_block_tag","offset":[0,-1,0],"tag":"stone_test"}),
            true,
        ),
        (
            json!({"type":"matching_fluids","fluids":"#minecraft:water"}),
            true,
        ),
        (
            json!({"type":"matching_biomes","biomes":"#is_overworld"}),
            true,
        ),
        (
            json!({"type":"has_sturdy_face","offset":[0,-1,0],"direction":"up"}),
            true,
        ),
        (
            json!({"type":"height_range","min_inclusive":{"absolute":5},"max_inclusive":{"below_top":1}}),
            true,
        ),
        (
            json!({"type":"inside_world_bounds","offset":[0,-1,0]}),
            true,
        ),
        (json!({"type":"replaceable","offset":[0,-1,0]}), false),
        (json!({"type":"solid","offset":[0,-1,0]}), true),
        (json!({"type":"unobstructed","offset":[0,1000,0]}), true),
        (
            json!({"type":"would_survive","state":{"id":"grass_block","properties":{"snowy":"true"}}}),
            true,
        ),
        (
            json!({"type":"volume_match","min":[0,-1,0],"max":[1,-1,1],"match":{"type":"solid"}}),
            true,
        ),
    ];
    let world = World::default();
    let mut types = std::collections::HashSet::new();
    for (input, expected) in cases {
        let predicate = BlockPredicate::from_json(&input).unwrap();
        types.insert(predicate.predicate_type().id());
        assert_eq!(predicate.test(&world, [0, 5, 0]), expected, "{input}");
        assert_eq!(
            BlockPredicate::from_json(&predicate.to_json()).unwrap(),
            predicate
        );
    }
    assert_eq!(types.len(), 16);

    for (kind, expected) in [("all_of", true), ("any_of", false)] {
        let predicate = BlockPredicate::from_json(&json!({"type": kind, "predicates":[]})).unwrap();
        assert_eq!(predicate.test(&world, [0, 5, 0]), expected);
    }
    assert!(!BlockPredicate::InsideWorldBounds([0, -1, 0]).test(&world, [0, -64, 0]));
    assert!(BlockPredicate::InsideWorldBounds([0; 3]).test(&world, [i32::MAX, -64, i32::MAX]));
    assert!(BlockPredicate::from_json(&json!({"type":"solid","offset":[0,-17,0]})).is_err());
    assert!(BlockPredicate::from_json(&json!({"type":"matching_block_tag","tag":"#air"})).is_err());
    assert!(
        BlockPredicate::from_json(
            &json!({"type":"volume_match","min":[1,0,0],"max":[0,0,0],"match":{"type":"true"}})
        )
        .is_err()
    );
    assert_eq!(
        BlockPredicate::from_json(
            &json!({"type":"matching_blocks","offset":[0,0,0],"blocks":["stone"]})
        )
        .unwrap()
        .to_json(),
        json!({"type":"minecraft:matching_blocks","blocks":"minecraft:stone"})
    );
}

fn test_feature(placement: Value) -> PlacedFeature {
    PlacedFeature::from_json(&json!({"feature":"test","placement":placement})).unwrap()
}

#[test]
fn all_placement_modifiers_decode_and_emit_positions() {
    let world = World::default();
    let placed = test_feature(json!([]));
    let context = PlacementContext::new(&world, &Generator, Some(&placed));
    let origin = [0, 5, 0];
    let cases = [
        (json!({"type":"biome"}), vec![origin]),
        (
            json!({"type":"block_predicate_filter","predicate":{"type":"solid"}}),
            vec![],
        ),
        (json!({"type":"rarity_filter","chance":1}), vec![origin]),
        (json!({"type":"random_chance","chance":0}), vec![]),
        (
            json!({"type":"surface_relative_threshold_filter","heightmap":"WORLD_SURFACE","max_inclusive":-1}),
            vec![origin],
        ),
        (
            json!({"type":"surface_water_depth_filter","max_water_depth":0}),
            vec![],
        ),
        (json!({"type":"count","count":3}), vec![origin; 3]),
        (
            json!({"type":"count_on_every_layer","count":1}),
            vec![[5, 5, 8], [14, 2, 14]],
        ),
        (
            json!({"type":"noise_based_count","noise_to_count_ratio":10,"noise_factor":200,"noise_offset":0.2}),
            vec![origin; 2],
        ),
        (
            json!({"type":"noise_threshold_count","noise_level":0,"below_noise":2,"above_noise":1}),
            vec![origin],
        ),
        (
            json!({"type":"fixed_placement","positions":[[3,7,8],[-1,2,0],[1,9,4]]}),
            vec![[3, 7, 8], [1, 9, 4]],
        ),
        (
            json!({"type":"height_range","height":{"relative_to_sea_level":-1}}),
            vec![[0, 59, 0]],
        ),
        (
            json!({"type":"heightmap","heightmap":"MOTION_BLOCKING"}),
            vec![[0, 7, 0]],
        ),
        (json!({"type":"in_square"}), vec![[5, 5, 8]]),
        (
            json!({"type":"offset","x":-1,"y":0,"z":2}),
            vec![[-1, 5, 2]],
        ),
        (
            json!({"type":"environment_scan","direction_of_search":"down","target_condition":{"type":"solid"},"allowed_search_condition":{"type":"replaceable"},"max_steps":1}),
            vec![[0, 4, 0]],
        ),
        (
            json!({"type":"randomly_selected","placements":[{"type":"offset","x":1,"y":0,"z":0}]}),
            vec![[1, 5, 0]],
        ),
        (
            json!({"type":"cuboid","xz_size":2,"y_size":2,"include_edges":false,"include_interior":false}),
            vec![
                [0, 6, 1],
                [1, 5, 1],
                [1, 6, 0],
                [1, 6, 2],
                [1, 7, 1],
                [2, 6, 1],
            ],
        ),
    ];
    let mut types = std::collections::HashSet::new();
    for (input, expected) in cases {
        let modifier = PlacementModifier::from_json(&input).unwrap();
        types.insert(modifier.type_id());
        let mut random = LegacyRandomSource::new(12345);
        let mut actual = Vec::new();
        modifier
            .modify(&context, &mut random, origin, |pos| actual.push(pos))
            .unwrap();
        assert_eq!(actual, expected, "{input}");
        assert_eq!(
            PlacementModifier::from_json(&modifier.to_json()).unwrap(),
            modifier
        );
    }
    assert_eq!(types, PlacementModifierTypes::IDS.iter().copied().collect());

    for input in [
        json!({"type":"count", "count":4097}),
        json!({"type":"count_on_every_layer", "count":257}),
        json!({"type":"offset", "x":0,"y":-17,"z":0}),
        json!({"type":"rarity_filter", "chance":0}),
        json!({"type":"random_chance", "chance":1.1}),
        json!({"type":"heightmap", "heightmap":"motion_blocking"}),
        json!({"type":"environment_scan","direction_of_search":"north","target_condition":{"type":"true"},"max_steps":1}),
        json!({"type":"randomly_selected","placements":[]}),
    ] {
        assert!(PlacementModifier::from_json(&input).is_err(), "{input}");
    }
    let mut random = LegacyRandomSource::new(0);
    let heightmap = PlacementModifier::Heightmap(Heightmap::MotionBlocking);
    heightmap
        .modify(&context, &mut random, [-32, 0, 0], |_| {
            panic!("heightmap emitted minimum Y")
        })
        .unwrap();
    assert_eq!(
        CaveSurface::from_json(&json!("floor")).unwrap().direction(),
        Direction::Down
    );
    assert_eq!(CaveSurface::Ceiling.y(), 1);
    assert_eq!(CaveSurface::Ceiling.to_json(), json!("ceiling"));
}

#[test]
fn count_on_every_layer_resamples_each_loop_condition() {
    let world = World::default();
    let context = PlacementContext::new(&world, &Generator, None);
    let modifier = PlacementModifier::from_json(&json!({
        "type": "count_on_every_layer",
        "count": {"type": "uniform", "min_inclusive": 1, "max_inclusive": 2}
    }))
    .unwrap();
    let mut random = LegacyRandomSource::new(12345);
    let mut positions = Vec::new();
    modifier
        .modify(&context, &mut random, [0, 0, 0], |pos| positions.push(pos))
        .unwrap();
    assert_eq!(positions, [[8, 5, 14], [13, 5, 0], [3, 2, 0]]);
    assert_eq!(random.next_int(), -992618231);
}

#[test]
fn noise_count_vectors_from_canvas() {
    use placement::RepeatingPlacement;
    let based = RepeatingPlacement::NoiseBasedCount {
        noise_to_count_ratio: 80,
        noise_factor: 200.0,
        noise_offset: 0.3,
    };
    let threshold = RepeatingPlacement::NoiseThresholdCount {
        noise_level: -0.2,
        below_noise: 5,
        above_noise: 9,
    };
    let mut random = LegacyRandomSource::new(12345);
    let initial = random.state();
    for (pos, count, threshold_count) in [
        ([0, 0, 0], 24, 9),
        ([300, 0, -200], 27, 9),
        ([-836, 0, 291], 6, 5),
        ([-1234, 0, -5678], 67, 9),
        ([44, 0, 91], 15, 9),
    ] {
        assert_eq!(based.count(&mut random, pos), count);
        assert_eq!(threshold.count(&mut random, pos), threshold_count);
    }
    assert_eq!(random.state(), initial);
}

#[derive(Default)]
struct Executor {
    attempts: Vec<(BlockPos, i32)>,
    tracked: Vec<bool>,
    change_biome: bool,
}

impl FeatureExecutor<World, Generator, LegacyRandomSource> for Executor {
    type Feature = FeatureHolder;

    fn resolve(&self, holder: &FeatureHolder) -> io::Result<FeatureHolder> {
        Ok(holder.clone())
    }

    fn place(
        &mut self,
        _: &FeatureHolder,
        world: &mut World,
        _: &Generator,
        random: &mut LegacyRandomSource,
        origin: BlockPos,
    ) -> io::Result<bool> {
        let first = self.attempts.is_empty();
        self.attempts.push((origin, random.next_int()));
        if self.change_biome {
            world.changed = true;
        }
        Ok(first)
    }

    fn sub_features(&self, _: &FeatureHolder, output: &mut Vec<FeatureHolder>) {
        output.push(FeatureHolder::Reference("minecraft:child".into()));
    }

    fn track_attempt(&mut self, _: &World, _: &FeatureHolder, top_feature: Option<&PlacedFeature>) {
        self.tracked.push(top_feature.is_some());
    }
}

#[test]
fn placed_feature_chain_uses_depth_first_order_and_live_world() {
    let placed = test_feature(json!([
        {"type":"fixed_placement","positions":[[0,3,0],[4,7,2]]},
        {"type":"count","count":2},
        {"type":"in_square"},
        {"type":"offset","x":-1,"y":2,"z":3}
    ]));
    let mut world = World::default();
    let mut executor = Executor::default();
    let mut random = LegacyRandomSource::new(789);
    assert!(
        placed
            .place(&mut world, &Generator, &mut executor, &mut random, [0; 3])
            .unwrap()
    );

    let mut expected_random = LegacyRandomSource::new(789);
    let mut expected = Vec::new();
    for [x, y, z] in [[0, 3, 0], [4, 7, 2]] {
        for _ in 0..2 {
            let pos = [
                x + expected_random.next_bounded(16) - 1,
                y + 2,
                z + expected_random.next_bounded(16) + 3,
            ];
            expected.push((pos, expected_random.next_int()));
        }
    }
    assert_eq!(executor.attempts, expected);
    assert_eq!(executor.tracked, [false; 4]);
    assert_eq!(random.state(), expected_random.state());
    assert_eq!(
        placed.get_features(&executor).unwrap(),
        [
            placed.feature.clone(),
            FeatureHolder::Reference("minecraft:child".into())
        ]
    );

    let biome = test_feature(json!([{"type":"count","count":2},{"type":"biome"}]));
    let mut executor = Executor {
        change_biome: true,
        ..Executor::default()
    };
    let mut placer = FeaturePlacer::new(&mut world, &Generator, &mut executor);
    assert!(placer.place(&biome, &mut random, [0; 3]).is_err());
    assert!(
        placer
            .place_with_biome_check(&biome, &mut random, [0; 3])
            .unwrap()
    );
    assert!(
        !placer
            .place_with_biome_check(&biome, &mut random, [0; 3])
            .unwrap()
    );
    assert_eq!(executor.attempts.len(), 1);
    assert_eq!(executor.tracked, [true]);

    let mut executor = Executor::default();
    let no_modifiers = test_feature(json!([]));
    assert!(
        no_modifiers
            .place(
                &mut world,
                &Generator,
                &mut executor,
                &mut random,
                [-1, 4, 19]
            )
            .unwrap()
    );
    assert_eq!(executor.attempts[0].0, [-1, 4, 19]);
    assert_eq!(executor.tracked, [false]);
}

#[test]
fn placed_feature_holder_codecs() {
    use crate::components::NbtValues;
    let inline = json!({"feature":{"type":"minecraft:no_op"},"placement":[]});
    let holder = PlacedFeatureHolder::from_json(&inline).unwrap();
    assert_eq!(holder.to_json(), inline);
    let set = PlacedFeatureSet::from_json(&json!(["test"])).unwrap();
    assert_eq!(set.to_json(), json!("minecraft:test"));
    assert_eq!(
        PlacedFeatureSet::from_json(&json!("#test"))
            .unwrap()
            .to_json(),
        json!("#minecraft:test")
    );
    let lists = PlacedFeatureSet::list_of_lists_from_json(
        &json!([["test"], "#minecraft:ore", []]),
        &NbtValues,
    )
    .unwrap();
    assert_eq!(
        PlacedFeatureSet::list_of_lists_to_json(&lists),
        json!([["minecraft:test"], "#minecraft:ore", []])
    );
    assert!(PlacedFeatureSet::list_of_lists_from_json(&json!(["test"]), &NbtValues).is_err());
}

#[test]
fn vanilla_placed_feature_json() {
    let explicit = std::env::var_os("RUSTOLIA_PLACED_FEATURE_FIXTURES");
    let root = explicit.as_ref().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("canvas-server/src/minecraft/resources/data/minecraft/worldgen/placed_feature")
    });
    if explicit.is_none() && !root.exists() {
        eprintln!("Assembled Canvas placed-feature fixtures are absent");
        return;
    }
    let canonical = std::env::var_os("RUSTOLIA_PLACED_FEATURE_CANONICAL").map(PathBuf::from);
    let registry = std::env::var_os("RUSTOLIA_PLACEMENT_REGISTRY")
        .map(|path| crate::registry::RegistrySnapshot::load(path).unwrap());
    if let Some(registry) = &registry {
        for (axis, expected) in [
            ("y", json!("minecraft:oak_log")),
            ("invalid", json!("minecraft:oak_log")),
            (
                "x",
                json!({"id":"minecraft:oak_log","properties":{"axis":"x"}}),
            ),
        ] {
            let predicate = BlockPredicate::from_json_with(
                &json!({"type":"would_survive","state":{"id":"oak_log","properties":{"axis":axis}}}),
                registry,
            ).unwrap();
            assert_eq!(predicate.to_json()["state"], expected);
        }
    }
    let mut count = 0;
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let input = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            let feature = match &registry {
                Some(registry) => PlacedFeature::from_json_with(&input, registry),
                None => PlacedFeature::from_json(&input),
            }
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            let encoded = feature.to_json();
            assert_eq!(
                PlacedFeature::from_json(&encoded).unwrap(),
                feature,
                "{}",
                path.display()
            );
            if let Some(canonical) = &canonical {
                let reference = serde_json::from_slice::<Value>(
                    &fs::read(canonical.join(path.file_name().unwrap())).unwrap(),
                )
                .unwrap();
                assert_eq!(encoded, reference, "{}", path.display());
            }
            count += 1;
        }
    }
    assert!(count > 0);
    eprintln!("Decoded and re-encoded {count} vanilla placed features");
}
