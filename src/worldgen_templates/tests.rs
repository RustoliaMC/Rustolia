use std::{
    cell::Cell,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};

use crate::{
    nbt::{self, Compound, Tag},
    packs::{
        PackLocationInfo, PackType, PathPackResources, ResourceId,
        resources::{EmptyResourceManager, MultiPackResourceManager},
    },
    phys::BlockPos,
    random::{LegacyRandomSource, RandomSource},
    registry::RegistrySnapshot,
};

use super::{
    TemplateCodec,
    alias::{PoolAliasBinding, PoolAliasBindings, PoolAliasLookup},
    block_entity_modifiers::RuleBlockEntityModifier,
    loader::{
        DirectoryTemplateSource, ResourceManagerTemplateSource, TemplateFileConverter,
        TemplatePathFactory, TemplateSource,
    },
    pools::{
        DimensionPadding, JigsawJunction, PoolBounds, PoolElementContext, PoolPlacement,
        Projection, Rotation, StructurePoolElement, StructureTemplatePool, TemplatePoolHolder,
    },
    pos_tests::PosRuleTest,
    processors::{
        Heightmap, LiquidSettings, ProcessorPlacement, ProcessorRule, ProcessorWorld,
        StructureBlockInfo, StructureProcessor, StructureProcessorList,
    },
    rule_tests::{BlockStateSpec, RuleTest, RuleWorld},
};

fn binary_round_trip<T: TemplateCodec + std::fmt::Debug + PartialEq>(value: &T) {
    let tag = value.to_nbt().unwrap();
    let bytes = nbt::write_network(&tag).unwrap();
    let tag = nbt::read_network(&bytes, nbt::Limits::default()).unwrap();
    assert_eq!(&T::from_nbt(&tag).unwrap(), value);
}

fn round_trip<T: TemplateCodec + std::fmt::Debug + PartialEq>(input: Value) -> T {
    let value = T::from_json(&input).unwrap();
    assert_eq!(T::from_json(&value.to_json().unwrap()).unwrap(), value);
    binary_round_trip(&value);
    value
}

fn id(name: &str) -> ResourceId {
    name.parse().unwrap()
}

fn fixture_registry() -> Option<&'static RegistrySnapshot> {
    static REGISTRY: OnceLock<RegistrySnapshot> = OnceLock::new();
    let path = std::env::var_os("TEMPLATE_TEST_REGISTRY").map_or_else(
        || PathBuf::from(crate::registry::VANILLA_SNAPSHOT),
        PathBuf::from,
    );
    if !path.exists() && std::env::var_os("TEMPLATE_TEST_REGISTRY").is_none() {
        return None;
    }
    Some(REGISTRY.get_or_init(|| {
        let registry = RegistrySnapshot::load(path).unwrap();
        assert_eq!(registry.protocol_version(), 777);
        registry
    }))
}

struct World {
    registry: &'static RegistrySnapshot,
    reads: Cell<usize>,
    heightmap: Cell<Option<Heightmap>>,
    server: bool,
}

impl World {
    fn new() -> Option<Self> {
        Some(Self {
            registry: fixture_registry()?,
            reads: Cell::default(),
            heightmap: Cell::default(),
            server: false,
        })
    }

    fn block(&self, name: &str) -> u32 {
        self.registry
            .default_block_state(&format!("minecraft:{name}"))
            .unwrap()
    }
}

impl RuleWorld for World {
    fn registry(&self) -> &RegistrySnapshot {
        self.registry
    }
    fn block_state(&self, _pos: BlockPos) -> u32 {
        self.reads.set(self.reads.get() + 1);
        self.block("dirt")
    }
    fn block_in_tag(&self, name: &str, tag: &ResourceId) -> bool {
        name == "minecraft:stone" && *tag == id("mineable/pickaxe")
    }
}

impl ProcessorWorld for World {
    fn height(&self, heightmap: Heightmap, x: i32, z: i32) -> i32 {
        self.heightmap.set(Some(heightmap));
        60 + x - z
    }
    fn is_server_level(&self) -> bool {
        self.server
    }
    fn world_seed(&self) -> i64 {
        777
    }
    fn process_terrain(
        &mut self,
        _: &StructureProcessor,
        _: ProcessorPlacement,
        _: BlockPos,
        _: StructureBlockInfo,
    ) -> io::Result<Option<StructureBlockInfo>> {
        panic!("unexpected terrain processor")
    }
}

#[test]
fn every_rule_test_short_circuits_and_matches_canvas() {
    let Some(world) = World::new() else { return };
    let stone = world.block("stone");
    let mut random = LegacyRandomSource::new(777);
    let before = random.state();
    let samples = [
        (json!({"predicate_type": "always_true"}), true),
        (
            json!({"predicate_type": "block_match", "block": "stone"}),
            true,
        ),
        (
            json!({"predicate_type": "blockstate_match", "block_state": {"id": "stone"}}),
            true,
        ),
        (
            json!({"predicate_type": "tag_match", "tag": "mineable/pickaxe"}),
            true,
        ),
        (
            json!({"predicate_type": "height_match", "min_inclusive": 6, "max_inclusive": 6}),
            true,
        ),
        (
            json!({"predicate_type": "height_match", "min_inclusive": 7, "max_inclusive": 6}),
            false,
        ),
        (json!({"predicate_type": "all_of", "rules": []}), true),
        (json!({"predicate_type": "any_of", "rules": []}), false),
        (
            json!({"predicate_type": "not", "rule": {"predicate_type": "always_true"}}),
            false,
        ),
        (
            json!({"predicate_type": "random_blockstate_match", "block_state": "dirt", "probability": 1.0}),
            false,
        ),
        (
            json!({"predicate_type": "random_block_match", "block": "dirt", "probability": 1.0}),
            false,
        ),
        (
            json!({"predicate_type": "all_of", "rules": [
                {"predicate_type": "block_match", "block": "dirt"},
                {"predicate_type": "random_block_match", "block": "stone", "probability": 1.0}
            ]}),
            false,
        ),
        (
            json!({"predicate_type": "any_of", "rules": [
                {"predicate_type": "always_true"},
                {"predicate_type": "random_blockstate_match", "block_state": "stone", "probability": 0.0}
            ]}),
            true,
        ),
    ];
    for (config, expected) in samples {
        let rule: RuleTest = round_trip(config);
        assert_eq!(
            rule.test(&world, stone, [4, 6, -1], &mut random),
            expected,
            "{rule:?}"
        );
    }
    assert_eq!(before, random.state());
    assert!(RuleTest::AlwaysTrue.test_against_world_state(&world, [0; 3], &mut random));
    assert_eq!(world.reads.get(), 0);

    for (predicate_type, key, probability, expected) in [
        ("random_blockstate_match", "block_state", 1.0, true),
        ("random_block_match", "block", 0.0, false),
    ] {
        let rule: RuleTest = round_trip(
            json!({"predicate_type": predicate_type, (key): "stone", "probability": probability}),
        );
        assert_eq!(rule.test(&world, stone, [0; 3], &mut random), expected);
    }
    let mut expected = LegacyRandomSource::new(777);
    expected.consume_count(2);
    assert_eq!(random.state(), expected.state());

    let state: BlockStateSpec = round_trip(json!({"id": "oak_stairs", "properties": {
        "facing": "east", "half": "invalid", "waterlogged": "true"
    }}));
    let resolved = state.resolve(world.registry()).unwrap();
    let canonical = BlockStateSpec::from_runtime(world.registry(), resolved).unwrap();
    assert_eq!(canonical.properties["facing"], "east");
    assert_eq!(canonical.properties["half"], "bottom");
    assert_eq!(canonical.properties["waterlogged"], "true");
    assert!(RuleTest::from_json(&json!({"predicate_type": "other:always_true"})).is_err());
}

#[test]
fn every_position_rule_uses_reference_distance() {
    let always: PosRuleTest = round_trip(json!({"predicate_type": "always_true"}));
    let linear: PosRuleTest =
        round_trip(json!({"predicate_type": "linear_pos", "max_dist": 6, "max_chance": 1.0}));
    let axis: PosRuleTest = round_trip(
        json!({"predicate_type": "axis_aligned_linear_pos", "max_dist": 6, "max_chance": 1.0}),
    );
    let mut random = LegacyRandomSource::new(0);
    let mut expected = random.clone();
    let before = random.state();
    assert!(always.test([100; 3], [0; 3], [0; 3], &mut random));
    assert_eq!(before, random.state());
    assert_eq!(
        linear.test([100; 3], [6, 1, 6], [3, 2, 5], &mut random),
        expected.next_float() <= 5.0 / 6.0
    );
    assert_eq!(
        axis.test([100; 3], [6, 1, 6], [3, 2, 5], &mut random),
        expected.next_float() <= 1.0 / 6.0
    );
    assert_eq!(random.state(), expected.state());
    assert!(
        PosRuleTest::from_json(
            &json!({"predicate_type": "linear_pos", "min_dist": 6, "max_dist": 6})
        )
        .is_err()
    );
    assert!(
        PosRuleTest::from_json(
            &json!({"predicate_type": "axis_aligned_linear_pos", "max_dist": 8, "axis": "q"})
        )
        .is_err()
    );
}

#[test]
fn modifiers_preserve_native_nbt_and_rng() {
    let pass: RuleBlockEntityModifier = round_trip(json!({"type": "passthrough"}));
    let clear: RuleBlockEntityModifier = round_trip(json!({"type": "clear"}));
    let append: RuleBlockEntityModifier = round_trip(
        json!({"type": "append_static", "data": {"nested": {"a": 42}, "extra": "value"}}),
    );
    let loot: RuleBlockEntityModifier =
        round_trip(json!({"type": "append_loot", "loot_table": "chests/simple_dungeon"}));
    let existing: Compound = [
        (
            "nested",
            Tag::Compound(
                [("b", Tag::LongArray(vec![i64::MAX]))]
                    .into_iter()
                    .collect(),
            ),
        ),
        ("extra", Tag::String("old".into())),
    ]
    .into_iter()
    .collect();
    let mut rng = LegacyRandomSource::new(72);
    let before = rng.state();
    assert_eq!(pass.apply(&mut rng, None), None);
    assert_eq!(
        pass.apply(&mut rng, Some(existing.clone())),
        Some(existing.clone())
    );
    assert_eq!(clear.apply(&mut rng, None), Some(Compound::new()));
    let data = append.apply(&mut rng, Some(existing)).unwrap();
    assert_eq!(data.get("extra"), Some(&Tag::String("value".into())));
    let Some(Tag::Compound(nested)) = data.get("nested") else {
        panic!("missing merged compound")
    };
    assert_eq!(nested.get("a"), Some(&Tag::Byte(42)));
    assert_eq!(nested.get("b"), Some(&Tag::LongArray(vec![i64::MAX])));
    assert_eq!(rng.state(), before);
    binary_round_trip(&RuleBlockEntityModifier::AppendStatic(data.clone()));
    let result = loot.apply(&mut rng, Some(data)).unwrap();
    assert_eq!(
        result.get("LootTable"),
        Some(&Tag::String("minecraft:chests/simple_dungeon".into()))
    );
    assert_eq!(
        result.get("LootTableSeed"),
        Some(&Tag::Long(LegacyRandomSource::new(72).next_long()))
    );
}

#[test]
fn processor_rule_and_block_processors() {
    let Some(mut world) = World::new() else {
        return;
    };
    let rule: ProcessorRule = round_trip(json!({
        "input_predicate": {"predicate_type": "block_match", "block": "stone"},
        "location_predicate": {"predicate_type": "block_match", "block": "dirt"},
        "position_predicate": {"predicate_type": "linear_pos"},
        "output_state": "cobblestone",
        "block_entity_modifier": {"type": "unknown"}
    }));
    assert_eq!(rule.position_predicate, PosRuleTest::AlwaysTrue);
    assert_eq!(
        rule.block_entity_modifier,
        RuleBlockEntityModifier::Passthrough
    );
    assert!(!rule.test(
        &world,
        world.block("dirt"),
        [0; 3],
        [2, 8, 1],
        [0; 3],
        &mut LegacyRandomSource::new(1)
    ));
    assert_eq!(world.reads.get(), 0);
    assert!(rule.test(
        &world,
        world.block("stone"),
        [0; 3],
        [2, 8, 1],
        [0; 3],
        &mut LegacyRandomSource::new(1)
    ));
    assert_eq!(world.reads.get(), 1);

    let placement = ProcessorPlacement::default();
    let stone = StructureBlockInfo {
        pos: [2, 8, 1],
        state: world.block("stone"),
        nbt: None,
    };
    let ignore: StructureProcessor = round_trip(
        json!({"processor_type": "block_ignore", "blocks": ["stone", {"id": "deepslate"}]}),
    );
    assert_eq!(
        ignore
            .process_block(&mut world, placement, [0; 3], stone.clone())
            .unwrap(),
        None
    );
    let nop: StructureProcessor = round_trip(json!({"processor_type": "nop"}));
    assert_eq!(
        nop.process_block(&mut world, placement, [0; 3], stone.clone())
            .unwrap(),
        Some(stone.clone())
    );
    let gravity: StructureProcessor =
        round_trip(json!({"processor_type": "gravity", "offset": -2}));
    assert_eq!(
        gravity
            .process_block(&mut world, placement, [0, 4, 0], stone.clone())
            .unwrap()
            .unwrap()
            .pos,
        [2, 63, 1]
    );
    assert_eq!(world.heightmap.get(), Some(Heightmap::WorldSurfaceWg));
    world.server = true;
    gravity
        .process_block(&mut world, placement, [0; 3], stone.clone())
        .unwrap();
    assert_eq!(world.heightmap.get(), Some(Heightmap::WorldSurface));

    let jig: StructureProcessor = round_trip(json!({"processor_type": "jigsaw_replacement"}));
    let mut block = StructureBlockInfo {
        state: world.block("jigsaw"),
        ..stone.clone()
    };
    assert_eq!(
        jig.process_block(&mut world, placement, [0; 3], block.clone())
            .unwrap(),
        Some(block.clone())
    );
    for (final_state, result) in [
        ("minecraft:structure_void", None),
        ("#minecraft:air", None),
        ("minecraft:stone", Some(world.block("stone"))),
    ] {
        block.nbt = Some(
            [("final_state", Tag::String(final_state.into()))]
                .into_iter()
                .collect(),
        );
        let processed = jig
            .process_block(&mut world, placement, [0; 3], block.clone())
            .unwrap();
        assert_eq!(processed.as_ref().map(|b| b.state), result);
        assert!(processed.is_none_or(|b| b.nbt.is_none()));
    }
    block.nbt = Some(Compound::new());
    let replaced = jig
        .process_block(&mut world, placement, [0; 3], block.clone())
        .unwrap()
        .unwrap();
    assert_eq!(replaced.state, world.block("air"));
    let keep = ProcessorPlacement {
        debug_keep_jigsaws: true,
        ..placement
    };
    assert_eq!(
        jig.process_block(&mut world, keep, [0; 3], block.clone())
            .unwrap(),
        Some(block)
    );

    let rules = StructureProcessor::Rule { rules: vec![rule] };
    let replaced = rules
        .process_block(&mut world, placement, [0; 3], stone)
        .unwrap()
        .unwrap();
    assert_eq!(replaced.state, world.block("cobblestone"));
}

#[test]
fn dimension_padding_junction_and_alias_resolution() {
    let padding: DimensionPadding = round_trip(json!(4));
    assert_eq!(padding, DimensionPadding { bottom: 4, top: 4 });
    assert_eq!(padding.to_json().unwrap(), json!(4));
    let padding: DimensionPadding = round_trip(json!({"bottom": -3, "top": 2}));
    assert_eq!(padding.to_json().unwrap(), json!({"top": 2}));
    assert!(DimensionPadding::from_json(&json!(-1)).is_err());
    let junction: JigsawJunction = round_trip(
        json!({"source_x": 1, "source_ground_y": -12, "source_z": -3, "delta_y": 4, "dest_proj": "rigid"}),
    );
    assert_eq!(junction.source_ground_y, -12);
    assert_eq!(junction.dest_projection, Some(Projection::Rigid));

    let direct: PoolAliasBinding =
        round_trip(json!({"type": "direct", "alias": "a", "target": "b"}));
    let random: PoolAliasBinding = round_trip(json!({"type": "random", "alias": "b", "targets": [
        {"data": "c", "weight": 3}, {"data": "d", "weight": 4}, {"data": "never", "weight": 0}
    ]}));
    let group: PoolAliasBinding = round_trip(json!({"type": "random_group", "groups": [
        {"data": [{"type": "direct", "alias": "g", "target": "g1"}, {"type": "direct", "alias": "h", "target": "h1"}], "weight": 2},
        {"data": [{"type": "direct", "alias": "g", "target": "g2"}, {"type": "direct", "alias": "h", "target": "h2"}], "weight": 3}
    ]}));
    let pos = [19, -4, 7];
    let bindings = [direct.clone(), random, group];
    let lookup = PoolAliasLookup::create(&bindings, pos, 777).unwrap();
    assert_eq!(lookup.lookup(&id("a")), &id("b"));
    assert_eq!(lookup.lookup(&id("b")), &id("d"));
    assert_eq!(lookup.lookup(&id("g")), &id("g2"));
    assert_eq!(lookup.lookup(&id("h")), &id("h2"));
    assert_eq!(lookup.lookup(&id("missing")), &id("missing"));
    assert!(PoolAliasLookup::create(&[direct.clone(), direct], pos, 777).is_err());
    assert!(
        PoolAliasBinding::from_json(
            &json!({"type": "random", "alias": "a", "targets": [{"data":"b","weight":0}]})
        )
        .is_err()
    );
    let mut registered = Vec::new();
    PoolAliasBindings::register_targets_as_pools(
        &bindings,
        &TemplatePoolHolder::Reference(id("empty")),
        |id, pool| {
            assert_eq!(pool.elements[0].weight(), 1);
            assert_eq!(pool.elements[0].element.projection(), Projection::Rigid);
            registered.push(id);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        registered,
        ["b", "c", "d", "never", "g1", "h1", "g2", "h2"].map(id)
    );
}

#[derive(Default)]
struct PoolContext {
    placed: Vec<ResourceId>,
}

impl PoolElementContext for PoolContext {
    type Jigsaw = ResourceId;

    fn size(&self, element: &super::pools::SinglePoolElement, _: Rotation) -> io::Result<BlockPos> {
        Ok(if element.location.path() == "a" {
            [2, 8, 5]
        } else {
            [4, 5, 7]
        })
    }

    fn shuffled_jigsaws(
        &self,
        element: &StructurePoolElement,
        _: BlockPos,
        _: Rotation,
        _: &mut impl RandomSource,
    ) -> io::Result<Vec<Self::Jigsaw>> {
        let StructurePoolElement::Single(element) = element else {
            panic!("expected a single element")
        };
        Ok(vec![element.location.clone()])
    }

    fn bounds(
        &self,
        element: &super::pools::SinglePoolElement,
        pos: BlockPos,
        rotation: Rotation,
    ) -> io::Result<PoolBounds> {
        let size = self.size(element, rotation)?;
        Ok(PoolBounds {
            min: pos,
            max: std::array::from_fn(|i| pos[i] + size[i] - 1),
        })
    }

    fn place(
        &mut self,
        element: &StructurePoolElement,
        _: PoolPlacement,
        _: &mut impl RandomSource,
    ) -> io::Result<bool> {
        let StructurePoolElement::Single(element) = element else {
            panic!("expected a single element")
        };
        self.placed.push(element.location.clone());
        Ok(element.location.path() == "a")
    }
}

#[test]
fn list_and_empty_pool_elements_compose_placement() {
    let mut element: StructurePoolElement = StructurePoolElement::from_json(&json!({
        "element_type": "list_pool_element", "projection": "rigid", "elements": [
            {"element_type": "single_pool_element", "location": "a", "projection": "terrain_matching", "processors": []},
            {"element_type": "empty_pool_element"},
            {"element_type": "single_pool_element", "location": "b", "projection": "rigid", "processors": "empty"},
            {"element_type": "single_pool_element", "location": "c", "projection": "rigid", "processors": "empty"}
        ]
    })).unwrap();
    binary_round_trip(&element);
    let mut context = PoolContext::default();
    let rotation = Rotation::None;
    let pos = [0; 3];
    let mut random = LegacyRandomSource::new(0);
    assert_eq!(element.size(&context, rotation).unwrap(), [4, 8, 7]);
    assert_eq!(
        element
            .shuffled_jigsaws(&context, pos, rotation, &mut random)
            .unwrap(),
        [id("a")]
    );
    let bounds = element.bounds(&context, pos, rotation).unwrap();
    assert_eq!(bounds.max, [3, 7, 6]);
    let liquid_settings = round_trip(json!("apply_waterlogging"));
    assert_eq!(liquid_settings, LiquidSettings::ApplyWaterlogging);
    let placement = PoolPlacement {
        pos,
        reference_pos: pos,
        rotation,
        chunk_bounds: bounds,
        liquid_settings,
        keep_jigsaws: false,
    };
    assert!(!element.place(&mut context, placement, &mut random).unwrap());
    assert_eq!(context.placed, [id("a"), id("b")]);
    element.set_projection(Projection::TerrainMatching);
    let StructurePoolElement::List(list) = element else {
        panic!("expected a list element")
    };
    assert!(
        list.elements()
            .iter()
            .all(|e| e.projection() == Projection::TerrainMatching)
    );
    let empty = StructurePoolElement::empty();
    assert!(empty.place(&mut context, placement, &mut random).unwrap());
    assert!(empty.bounds(&context, pos, rotation).is_err());
    assert!(
        StructurePoolElement::from_json(
            &json!({"element_type":"list_pool_element","projection":"rigid","elements":[]})
        )
        .is_err()
    );
}

#[test]
fn directory_and_resource_manager_load_templates_and_validate_paths() {
    let root = tempfile::tempdir().unwrap();
    let paths = TemplatePathFactory::for_pack(root.path(), PackType::ServerData);
    let converter = TemplateFileConverter::nbt();
    let id = id("test:nested/example");
    let path = paths.path_for_template(&id, &converter).unwrap();
    assert_eq!(
        path,
        root.path().join("data/test/structure/nested/example.nbt")
    );
    for path in [
        "../outside",
        "inside/../../outside",
        "/outside",
        "foo//bar",
        "con/sub",
        "lpt1/test",
        "aux",
    ] {
        let attack = ResourceId::new("test", path).unwrap();
        assert!(
            paths.path_for_template(&attack, &converter).is_err(),
            "{path}"
        );
    }
    assert!(
        paths
            .path_for_resource(&ResourceId::new(".", "test.nbt").unwrap())
            .is_err()
    );
    assert!(ResourceId::new("test", "a\\..\\b").is_err());

    let data: Compound = [
        ("DataVersion", Tag::Int(5006)),
        ("size", Tag::List(vec![Tag::Int(1); 3])),
    ]
    .into_iter()
    .collect();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut gzip = GzEncoder::new(fs::File::create(&path).unwrap(), Compression::default());
    gzip.write_all(&nbt::write_file(&data).unwrap()).unwrap();
    gzip.finish().unwrap();
    fs::write(path.with_extension("txt"), "ignored").unwrap();

    let dir = DirectoryTemplateSource::new(paths.clone(), converter.clone(), false);
    assert_eq!(dir.list().unwrap(), vec![id.clone()]);
    assert_eq!(dir.load(&id).unwrap(), Some(data.clone()));
    assert_eq!(
        dir.load_decoded(&id, |tag, version| Ok((tag, version)))
            .unwrap(),
        Some((data.clone(), 5006))
    );
    let missing = ResourceId::new("test", "missing").unwrap();
    assert_eq!(dir.load(&missing).unwrap(), None);
    if let Some(registry) = fixture_registry() {
        let template = dir
            .load_template(&id, registry, |raw, version| {
                assert_eq!(version, 5006);
                Ok(raw)
            })
            .unwrap()
            .unwrap();
        assert_eq!(template.size, [1; 3]);
        assert_eq!(template.palettes, vec![vec![]]);
    }

    fs::write(
        paths.path_for_template(&missing, &converter).unwrap(),
        "bad gzip",
    )
    .unwrap();
    assert!(dir.load(&missing).is_err());
    fs::remove_file(paths.path_for_template(&missing, &converter).unwrap()).unwrap();

    let pack = PathPackResources::new(
        PackLocationInfo {
            id: "test".into(),
            title: json!("Test"),
            source: Default::default(),
            known_pack_info: None,
        },
        root.path(),
    );
    let manager = MultiPackResourceManager::new(PackType::ServerData, vec![Arc::new(pack)]);
    let mut resource = ResourceManagerTemplateSource::new(Arc::new(manager), converter);
    assert_eq!(resource.list().unwrap(), vec![id.clone()]);
    assert_eq!(resource.load(&id).unwrap(), Some(data));
    resource.set_resource_manager(Arc::new(EmptyResourceManager));
    assert!(resource.list().unwrap().is_empty());
    assert_eq!(resource.load(&id).unwrap(), None);

    fs::write(
        path.with_extension("snbt"),
        r#"{
        DataVersion:5006,palette:["minecraft:stone","minecraft:oak_stairs{facing:east}"],
        data:[{pos:[0,0,0],state:"minecraft:oak_stairs{facing:east}"}]
    }"#,
    )
    .unwrap();
    let text_source = DirectoryTemplateSource::new(paths, TemplateFileConverter::snbt(), true);
    assert_eq!(text_source.list().unwrap(), vec![id.clone()]);
    let decoded = text_source.load(&id).unwrap().unwrap();
    let Some(Tag::List(palette)) = decoded.get("palette") else {
        panic!("missing palette")
    };
    assert_eq!(palette.len(), 2);
    let Some(Tag::List(blocks)) = decoded.get("blocks") else {
        panic!("missing blocks")
    };
    let Tag::Compound(block) = &blocks[0] else {
        panic!("missing block")
    };
    assert_eq!(block.get("state"), Some(&Tag::Int(1)));
}

#[test]
fn vanilla_processor_lists_and_template_pools() {
    let Some(base) = std::env::var_os("TEMPLATE_TEST_WORLDGEN") else {
        return;
    };
    fn verify<T: TemplateCodec + PartialEq + std::fmt::Debug>(path: &Path) -> usize {
        let mut decoded = 0;
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                decoded += verify::<T>(&path);
            } else if path.extension().is_some_and(|ext| ext == "json") {
                let json = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                let value = T::from_json(&json)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                binary_round_trip(&value);
                assert_eq!(
                    T::from_json(&value.to_json().unwrap()).unwrap(),
                    value,
                    "{}",
                    path.display()
                );
                decoded += 1;
            }
        }
        decoded
    }
    let base = PathBuf::from(base);
    assert_eq!(
        verify::<StructureProcessorList>(&base.join("processor_list")),
        40
    );
    assert_eq!(
        verify::<StructureTemplatePool>(&base.join("template_pool")),
        245
    );
}
