use super::{
    block_family::{BlockFamilies, BlockFamily, Variant},
    info::*,
    metadata::PackMetadataGenerator,
    recipes::*,
    registries::*,
    structures::*,
    tags::*,
    *,
};
use crate::nbt::{Compound, Tag};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

fn id(path: &str) -> Identifier {
    Identifier::parse(path).unwrap()
}
fn item(path: &str) -> Ingredient {
    Ingredient::Item(id(path))
}
fn tag(path: &str) -> Ingredient {
    Ingredient::Tag(id(path))
}
fn stack(path: &str, count: u8) -> ItemStack {
    ItemStack::new(id(path), count)
}

#[derive(Default)]
struct Memory(BTreeMap<PathBuf, Vec<u8>>);

impl CachedOutput for Memory {
    fn write_if_needed(&mut self, path: &Path, bytes: &[u8]) -> io::Result<bool> {
        self.0.insert(path.into(), bytes.into());
        Ok(true)
    }
}

impl Memory {
    fn json(&self, path: &str) -> Value {
        serde_json::from_slice(&self.0[Path::new(path)]).unwrap()
    }
}

struct ExampleProvider(&'static [(&'static str, &'static str)]);

impl DataProvider for ExampleProvider {
    fn name(&self) -> &str {
        "Example"
    }
    fn run(&self, output: &PackOutput, sink: &mut dyn CachedOutput) -> io::Result<()> {
        for (file, value) in self.0 {
            sink.write_if_needed(&output.file(file)?, value.as_bytes())?;
        }
        Ok(())
    }
}

#[test]
fn paths_match_canvas_targets_and_registry_layouts() {
    let output = PackOutput::new("generated");
    assert_eq!(output.target(Target::DataPack), Path::new("generated/data"));
    assert_eq!(
        output.target(Target::ResourcePack),
        Path::new("generated/assets")
    );
    assert_eq!(
        output.target(Target::Reports),
        Path::new("generated/reports")
    );
    let registry = id("mod:worldgen/biome");
    let element = id("sample:mountain/edge");
    assert_eq!(
        output.registry_elements(&registry).unwrap().json(&element),
        Path::new("generated/data/sample/worldgen/biome/mountain/edge.json")
    );
    assert_eq!(
        output.registry_tags(&registry).unwrap().json(&element),
        Path::new("generated/data/sample/tags/worldgen/biome/mountain/edge.json")
    );
    assert_eq!(
        output
            .registry_components(&registry)
            .unwrap()
            .json(&element),
        Path::new("generated/reports/sample/components/worldgen/biome/mountain/edge.json")
    );
    for bad in [
        "../x", "x/../x", "x//x", "x/./x", "/etc", "C:\\x", "other:/x",
    ] {
        assert!(output.file(bad).is_err(), "{bad}");
        assert!(Identifier::parse(bad).is_err(), "{bad}");
    }
    assert!(
        output
            .registry_elements(&registry)
            .unwrap()
            .file(&element, "../json")
            .is_err()
    );
}

#[test]
fn cached_harness_tracks_sha1_versions_and_stale_files() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let run = |version, force, enabled, files| {
        let mut generator = DataGenerator::cached(root, version, force);
        let mut pack = generator.vanilla_pack(enabled);
        pack.add_provider(ExampleProvider(files)).unwrap();
        assert!(pack.add_provider(ExampleProvider(&[])).is_err());
        generator.run().unwrap()
    };
    assert_eq!(
        run(
            "26.3",
            true,
            true,
            &[("data/a", "abc"), ("data/old", "old")]
        )
        .written,
        2
    );
    let manifest = cache::walk_files(&root.join(".cache"))
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(
        manifest,
        Path::new("38a513f43f8a701551903e6683b0fca72889bd17")
    );
    let manifest = fs::read_to_string(root.join(".cache").join(manifest)).unwrap();
    assert!(manifest.starts_with("// 26.3\t"));
    assert!(manifest.contains("\tvanilla/Example\n"));
    assert!(manifest.contains("a9993e364706816aba3e25717850c26c9cd0d89d data/a\n"));
    assert_eq!(run("26.3", false, true, &[]).skipped_providers, 1);
    assert_eq!(run("26.4", true, false, &[]).removed, 0);
    assert_eq!(
        run("26.4", false, true, &[("data/a", "abc")]),
        CacheStats {
            written: 0,
            removed: 1,
            skipped_providers: 0
        }
    );
    fs::remove_file(root.join("data/a")).unwrap();
    assert_eq!(run("26.4", true, true, &[("data/a", "abc")]).written, 1);
    assert_eq!(run("26.4", true, true, &[("data/a", "abcd")]).written, 1);
}

#[test]
fn cache_rejects_escape_and_reserved_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = HashCache::new(dir.path(), "26.3", ["example".into()]).unwrap();
    for bad in ["../escape", "data/../escape", ".cache/payload"] {
        let result = cache.update("example", |writer| {
            writer.write_if_needed(&dir.path().join(bad), b"no")?;
            Ok(())
        });
        assert!(result.is_err(), "{bad}");
    }
    assert!(cache.should_run("example"));
    #[cfg(unix)]
    {
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), dir.path().join("data")).unwrap();
        assert!(
            cache
                .update("example", |writer| {
                    writer.write_if_needed(&dir.path().join("data/payload"), b"no")?;
                    Ok(())
                })
                .is_err()
        );
        assert!(!other.path().join("payload").exists());
    }
}

#[test]
fn stable_json_matches_canvas_field_order_and_null_behavior() {
    let document = json!({"x":null,"group":{"z":null,"type":"x","b":"<&\u{2028}"},"type":"demo","parent":"root","a":[null,1]});
    let expected = "{\n  \"type\": \"demo\",\n  \"parent\": \"root\",\n  \"a\": [\n    null,\n    1\n  ],\n  \"group\": {\n    \"type\": \"x\",\n    \"b\": \"<&\\u2028\"\n  }\n}";
    assert_eq!(stable_json(&document).unwrap(), expected.as_bytes());
}

#[test]
fn block_families_preserve_flags_and_alternate_crafting_bases() {
    let families = BlockFamilies::vanilla();
    assert_eq!(families.iter().len(), 109);
    let oak = families.get(&id("oak_planks")).unwrap();
    assert_eq!(oak.get(Variant::HangingSign), Some(&id("oak_hanging_sign")));
    assert_eq!(oak.get(Variant::StrippedLog), Some(&id("stripped_oak_log")));
    assert_eq!(Variant::Chiseled.crafting_base(), Some(Variant::Slab));
    assert_eq!(
        Variant::HangingSign.crafting_base(),
        Some(Variant::StrippedLog)
    );
    assert_eq!(Variant::Cut.prefixed_recipe_group("copper"), "copper");
    assert_eq!(
        Variant::CustomFenceGate.prefixed_recipe_group("wooden"),
        "wooden_fence_gate"
    );
    let mut custom = BlockFamilies::default();
    let base = BlockFamily::new(id("example:block")).variant(Variant::Cut, id("example:cut_block"));
    custom.insert(base.clone()).unwrap();
    assert!(custom.insert(base).is_err());
}

#[test]
fn feature_metadata_and_builtin_pack_match_canvas() {
    let output = PackOutput::new("generated");
    let mut data = Memory::default();
    let generator = PackMetadataGenerator::feature_pack(
        json!({"translate":"dataPack.trade_rebalance.description"}),
        [id("trade_rebalance")],
    );
    generator.run(&output, &mut data).unwrap();
    assert_eq!(
        data.json("generated/pack.mcmeta"),
        json!({"features":{"enabled":["minecraft:trade_rebalance"]},
        "pack":{"description":{"translate":"dataPack.trade_rebalance.description"},"min_format":121,"max_format":121}})
    );
    let root = tempfile::tempdir().unwrap();
    let mut runner = DataGenerator::uncached(root.path());
    let mut pack = runner.builtin_datapack(true, "trade_rebalance").unwrap();
    pack.add_provider(generator).unwrap();
    assert_eq!(runner.run().unwrap().written, 1);
    assert!(
        root.path()
            .join("data/minecraft/datapacks/trade_rebalance/pack.mcmeta")
            .is_file()
    );
    assert!(runner.builtin_datapack(true, "../bad").is_err());
}

#[test]
fn all_seven_report_providers_emit_canvas_data() {
    let output = PackOutput::new("");
    let mut sink = Memory::default();
    let reports: [&dyn DataProvider; 7] = [
        &BiomeParametersDumpReport,
        &BlockListReport,
        &CommandsReport,
        &DatapackStructureReport,
        &PacketReport,
        &RegistryComponentsReport,
        &RegistryDumpReport,
    ];
    for report in reports {
        report.run(&output, &mut sink).unwrap();
    }
    assert_eq!(sink.0.len(), 1665);
    assert_eq!(sink.json("reports/commands.json")["type"], "root");
    assert_eq!(
        sink.json("reports/blocks.json")["minecraft:air"]["states"][0]["id"],
        0
    );
    assert_eq!(
        sink.json("reports/datapack.json")["others"]["function"]["format"],
        "mcfunction"
    );
    assert_eq!(
        sink.json("reports/registries.json")["minecraft:block"]["default"],
        "minecraft:air"
    );
    assert_eq!(
        sink.json("reports/packets.json")["handshake"]["serverbound"]["minecraft:intention"]["protocol_id"],
        0
    );
    assert_eq!(
        sink.json("reports/biome_parameters/minecraft/nether.json")["biomes"][0]["biome"],
        "minecraft:nether_wastes"
    );
    assert!(sink.json("reports/minecraft/components/item/stone.json")["components"].is_object());
}

#[test]
fn shaped_and_shapeless_builders_match_recipes_and_unlocks() {
    let vanilla = VanillaRecipeProvider::recipes().unwrap();
    let mut crafting =
        ShapedRecipeBuilder::new(RecipeCategory::Decorations, stack("crafting_table", 1));
    crafting.define('#', tag("planks")).unwrap();
    crafting.pattern("##").unwrap().pattern("##").unwrap();
    assert!(crafting.build(&id("crafting_table")).is_err());
    crafting
        .unlocked_by("unlock_right_away", json!({"trigger": "minecraft:tick"}))
        .show_notification(false);
    let recipe_id = id("crafting_table");
    let (recipe, advancement) = crafting.build(&recipe_id).unwrap();
    assert_eq!(recipe, vanilla.recipes[&recipe_id]);
    let advancement = advancement.unwrap();
    assert_eq!(advancement.document, vanilla.advancements[&advancement.id]);

    let mut planks =
        ShapelessRecipeBuilder::new(RecipeCategory::BuildingBlocks, stack("oak_planks", 4));
    assert!(planks.build(&id("oak_planks")).is_err());
    let logs = tag("oak_logs");
    planks
        .requires(logs.clone(), 1)
        .unwrap()
        .group("planks")
        .unlocked_by("has_logs", has_item(&logs).unwrap());
    let mut recipes = RecipeSet::default();
    planks.save(&mut recipes).unwrap();
    assert_eq!(
        recipes.recipes[&id("oak_planks")],
        vanilla.recipes[&id("oak_planks")]
    );
    assert_eq!(
        recipes.advancements,
        BTreeMap::from([(
            id("recipes/building_blocks/oak_planks"),
            vanilla.advancements[&id("recipes/building_blocks/oak_planks")].clone()
        )])
    );
    assert!(planks.save(&mut recipes).is_err());
    assert!(planks.save_named(&mut recipes, "oak_planks").is_err());

    let mut invalid = ShapedRecipeBuilder::new(RecipeCategory::Misc, stack("stone", 1));
    invalid.unlocked_by("has_stone", json!({"trigger":"minecraft:tick"}));
    assert!(invalid.build(&id("stone")).is_err());
    invalid.pattern("   ").unwrap();
    assert!(invalid.build(&id("stone")).is_err());
    assert!(invalid.define(' ', item("stone")).is_err());
    assert!(invalid.pattern("##").is_err());
}

#[test]
fn cooking_smithing_single_special_and_transmute_match_canvas() {
    fn check(recipe: &dyn RecipeBuilder, name: &str) {
        let path = format!("data/minecraft/recipe/{name}.json");
        let expected = &vanilla::REGISTRIES["vanilla/Registries for reloadable"][&path];
        assert_eq!(
            stable_json(&recipe.build(&id(name)).unwrap().0).unwrap(),
            expected.as_bytes()
        );
    }
    let criterion = json!({"trigger":"minecraft:tick"});
    let mut cooking = SimpleCookingRecipeBuilder::new(
        CookingKind::Smelting,
        RecipeCategory::Misc,
        CookingBookCategory::Misc,
        item("iron_ore"),
        stack("iron_ingot", 1),
        0.7,
        200,
    );
    cooking
        .group("iron_ingot")
        .unlocked_by("has_ore", criterion.clone());
    check(&cooking, "iron_ingot_from_smelting_iron_ore");
    let mut stone = SingleItemRecipeBuilder::stonecutting(
        RecipeCategory::BuildingBlocks,
        item("copper_block"),
        stack("cut_copper", 4),
    );
    stone.unlocked_by("has_copper", criterion.clone());
    check(&stone, "cut_copper_from_copper_block_stonecutting");
    let mut smithing = SmithingTransformRecipeBuilder::new(
        RecipeCategory::Combat,
        item("netherite_upgrade_smithing_template"),
        item("diamond_sword"),
        tag("netherite_tool_materials"),
        stack("netherite_sword", 1),
    );
    smithing.unlocked_by("has_template", criterion.clone());
    check(&smithing, "netherite_sword_smithing");
    let mut trim = SmithingTrimRecipeBuilder::new(
        RecipeCategory::Combat,
        item("sentry_armor_trim_smithing_template"),
        tag("trimmable_armor"),
        tag("trim_materials"),
        id("sentry"),
    );
    trim.unlocked_by("has_template", criterion.clone());
    check(&trim, "sentry_armor_trim_smithing_template_smithing_trim");
    let mut transmute = TransmuteRecipeBuilder::new(
        RecipeCategory::Tools,
        tag("bundles"),
        item("brown_dye"),
        Some(id("brown_bundle")),
    );
    transmute
        .group("bundle_dye")
        .unlocked_by("has_bundle", criterion);
    check(&transmute, "brown_bundle");
    let special = SpecialRecipeBuilder::new(
        id("crafting_special_firework_rocket"),
        Map::from_iter([
            ("fuel".into(), json!("minecraft:gunpowder")),
            ("star".into(), json!("minecraft:firework_star")),
            ("shell".into(), json!("minecraft:paper")),
            (
                "result".into(),
                stack("firework_rocket", 3).encode().unwrap(),
            ),
        ]),
    );
    check(&special, "firework_rocket");
}

#[test]
fn all_generated_brewing_recipes_match_canvas() {
    let mut actual = RecipeSet::default();
    VanillaBrewingProvider::build(&mut actual).unwrap();
    let expected = &vanilla::REGISTRIES["vanilla/Registries for reloadable"];
    assert_eq!(
        actual.recipes.len(),
        expected
            .keys()
            .filter(|path| path.starts_with("data/minecraft/recipe/brewing/"))
            .count()
    );
    for (id, recipe) in actual.recipes {
        let file = format!("data/{}/recipe/{}.json", id.namespace(), id.path());
        assert_eq!(
            stable_json(&recipe).unwrap(),
            expected[&file].as_bytes(),
            "{id}"
        );
    }
    assert!(actual.advancements.is_empty());
}

#[test]
fn tags_validate_required_links_and_encode_replace() {
    let mut provider = TagsProvider::new(id("item"), [id("stone")]);
    provider.parent_tags.insert(id("parent"));
    provider
        .tag(id("example:child"))
        .add(id("stone"))
        .add_tag(id("parent"))
        .add_optional(id("other:stone"))
        .add_optional_tag(id("other:rocks"))
        .set_replace(true);
    let mut data = Memory::default();
    let output = PackOutput::new("");
    provider.run(&output, &mut data).unwrap();
    let json = data.json("data/example/tags/item/child.json");
    assert_eq!(
        json,
        json!({"replace":true,"values":["minecraft:stone","#minecraft:parent",{"id":"other:stone","required":false},{"id":"#other:rocks","required":false}]})
    );
    assert_eq!(
        TagAppender::decode(&json).unwrap(),
        provider.tags[&id("example:child")]
    );
    provider
        .tag(id("example:child"))
        .add_tag(id("other:missing"));
    assert!(provider.run(&output, &mut data).is_err());
}

#[test]
fn vanilla_tag_providers_and_shared_block_item_definitions() {
    let output = PackOutput::new("");
    let mut data = Memory::default();
    FluidTagsProvider.run(&output, &mut data).unwrap();
    TradeRebalanceTradeTagsProvider
        .run(&output, &mut data)
        .unwrap();
    assert_eq!(
        data.json("data/minecraft/tags/fluid/water.json"),
        json!({"values":["minecraft:water","minecraft:flowing_water"]})
    );
    assert_eq!(
        data.json("data/minecraft/tags/villager_trade/librarian/level_1.json")["replace"],
        true
    );
    let mut blocks = TagsProvider::new(id("block"), []);
    VanillaBlockItemTagsProvider::populate(&mut BlockItemTagsProvider {
        side: BlockItemSide::Block,
        provider: &mut blocks,
    })
    .unwrap();
    assert_eq!(
        blocks.tags[&id("planks")].values.first().unwrap().id,
        id("oak_planks")
    );
    let mut enchantments = EnchantmentTagsProvider::new([id("unbreaking"), id("mending")]);
    assert!(enchantments.tooltip_order(vec![id("mending")]).is_err());
    enchantments
        .tooltip_order(vec![id("mending"), id("unbreaking")])
        .unwrap();
    assert_eq!(
        enchantments.0.tags[&id("tooltip_order")].values[0].id,
        id("mending")
    );
}

#[test]
fn registry_layers_and_trade_patch_preserve_full_and_patch_views() {
    let world = VanillaRegistries::world().unwrap();
    let reloadable = VanillaRegistries::reloadable().unwrap();
    assert!(world.get(&id("worldgen/biome"), &id("plains")).is_some());
    assert!(reloadable.get(&id("recipe"), &id("oak_planks")).is_some());
    VanillaRegistries::validate_biome_filters(&world).unwrap();
    let patched = TradeRebalanceRegistries::world(&world).unwrap();
    assert!(
        patched
            .full
            .get(&id("worldgen/biome"), &id("plains"))
            .is_some()
    );
    assert!(
        patched
            .patches
            .get(&id("worldgen/biome"), &id("plains"))
            .is_none()
    );
    assert!(patched.patches.entries.contains_key(&id("villager_trade")));
}

const EMPTY_SNBT: &str = concat!(
    "{\n    DataVersion: 5023,\n    size: [1, 1, 1],\n    data: [\n",
    "        {pos: [0, 0, 0], state: \"minecraft:air\"}\n",
    "    ],\n    entities: [],\n    palette: [\n        \"minecraft:air\"\n    ]\n}\n",
);

#[test]
fn structure_converters_roundtrip_canvas_template() {
    let tag = snbt_to_structure(EMPTY_SNBT).unwrap();
    let nbt = SnbtToNbt::new(Vec::new())
        .convert("empty", EMPTY_SNBT)
        .unwrap();
    assert_eq!(read_nbt(nbt.as_slice()).unwrap(), tag);
    assert_eq!(
        NbtToSnbt::new(Vec::new()).convert(nbt.as_slice()).unwrap(),
        EMPTY_SNBT
    );
    assert_eq!(
        StructureUpdater::default().update(tag.clone()).unwrap(),
        tag
    );
    assert_eq!(
        SnbtToNbt::new(Vec::new())
            .convert("empty", EMPTY_SNBT)
            .unwrap(),
        nbt
    );
}

#[test]
fn structure_palette_properties_positions_and_version_fix() {
    let source = r#"{DataVersion: 5005, size: [2, 2, 2], data: [
        {pos: [1, 1, 0], state: "minecraft:observer{powered:false,facing:north}"},
        {pos: [0, 0, 0], state: "minecraft:stone"}
    ], palette: ["minecraft:observer{powered:false,facing:north}", "minecraft:stone"]}"#;
    let parsed = snbt_to_structure(source).unwrap();
    let fixed = StructureUpdater::default().update(parsed).unwrap();
    let result = structure_to_snbt(fixed).unwrap();
    assert!(result.contains("DataVersion: 5023"));
    assert!(result.contains("minecraft:observer{facing:north,powered:false}"));
    assert!(result.find("pos: [0, 0, 0]").unwrap() < result.find("pos: [1, 1, 0]").unwrap());
    assert!(snbt_to_structure(r#"{data:[{state:"x"}],palette:["stone"]}"#).is_err());

    let updater = StructureUpdater::with_fixer(|mut tag: Compound, from, to| {
        assert_eq!((from, to), (500, 5023));
        tag.insert("migrated", Tag::Byte(1));
        Ok(tag)
    });
    assert_eq!(
        updater.migrate(Compound::new()).unwrap().get("migrated"),
        Some(&Tag::Byte(1))
    );
}

#[test]
fn converter_providers_use_relative_paths_in_both_directions() {
    let input = tempfile::tempdir().unwrap();
    let compiled = tempfile::tempdir().unwrap();
    let unpacked = tempfile::tempdir().unwrap();
    fs::create_dir(input.path().join("nested")).unwrap();
    fs::write(input.path().join("nested/empty.snbt"), EMPTY_SNBT).unwrap();
    let mut generator = DataGenerator::cached(compiled.path(), "26.3", true);
    generator
        .vanilla_pack(true)
        .add_provider(SnbtToNbt::new(vec![input.path().into()]))
        .unwrap();
    assert_eq!(generator.run().unwrap().written, 1);
    assert_eq!(generator.run().unwrap().written, 0);
    let mut reverse = DataGenerator::uncached(unpacked.path());
    reverse
        .vanilla_pack(true)
        .add_provider(NbtToSnbt::new(vec![compiled.path().into()]))
        .unwrap();
    assert_eq!(reverse.run().unwrap().written, 1);
    assert_eq!(
        fs::read_to_string(unpacked.path().join("nested/empty.snbt")).unwrap(),
        EMPTY_SNBT
    );
}

#[test]
fn command_line_selects_canvas_pack_modes() {
    let mut help = Vec::new();
    assert!(main::run([], &mut help).unwrap().is_none());
    assert!(String::from_utf8(help).unwrap().contains("--reports"));
    let options = main::Options::parse(
        [
            "--all",
            "--input",
            "one",
            "--input=two",
            "--output",
            "generated_data",
        ]
        .map(str::to_owned),
    )
    .unwrap();
    assert!(options.server && options.dev && options.reports);
    assert_eq!(options.inputs, [PathBuf::from("one"), PathBuf::from("two")]);
    assert_eq!(options.output, Path::new("generated_data"));
    assert!(main::Options::parse(["--input", "--reports"].map(str::to_owned)).is_err());
}

#[test]
fn reports_encode_caller_supplied_registry_and_command_data() {
    let report =
        DatapackStructureReport::document([id("item")], [id("dimension")], [id("recipe")]).unwrap();
    assert_eq!(
        report["registries"]["minecraft:item"],
        json!({"elements":false,"tags":true,"stable":true})
    );
    assert_eq!(
        report["registries"]["minecraft:dimension"],
        json!({"elements":true,"tags":true,"stable":false})
    );
    assert!(DatapackStructureReport::document([id("item")], [], [id("item")]).is_err());

    let node = CommandNode {
        kind: CommandNodeKind::Argument {
            parser: id("brigadier:integer"),
            properties: Map::from_iter([("min".into(), json!(1))]),
        },
        children: BTreeMap::new(),
        executable: true,
        permissions: None,
        redirect: vec!["other".into()],
    };
    assert_eq!(
        CommandsReport::document(&node),
        json!({"type":"argument","parser":"brigadier:integer","properties":{"min":1},"executable":true,"redirect":["other"]})
    );
}

#[test]
fn cache_drops_manifests_with_escaping_entries() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("generated");
    let outside = directory.path().join("outside");
    fs::write(&outside, "outside").unwrap();
    let mut generator = DataGenerator::cached(&root, "26.3", false);
    generator
        .vanilla_pack(true)
        .add_provider(ExampleProvider(&[("data/a", "abc")]))
        .unwrap();
    generator.run().unwrap();
    let manifest = root.join(".cache/38a513f43f8a701551903e6683b0fca72889bd17");
    fs::write(manifest, "// 26.3\t2026-12-15T08:00:00\tvanilla/Example\na9993e364706816aba3e25717850c26c9cd0d89d ../outside\n").unwrap();
    assert_eq!(generator.run().unwrap().written, 1);
    assert_eq!(fs::read_to_string(outside).unwrap(), "outside");
}

#[test]
fn block_family_recipe_helpers_match_canvas() {
    let families = BlockFamilies::vanilla();
    let mut recipes = RecipeSet::default();
    let mut provider = RecipeProvider {
        output: &mut recipes,
    };
    provider
        .generate_family(families, families.get(&id("oak_planks")).unwrap(), |_| true)
        .unwrap();
    provider
        .planks_from_logs(stack("oak_planks", 4), id("oak_logs"), "has_logs")
        .unwrap();
    provider
        .netherite_smithing(
            id("diamond_sword"),
            RecipeCategory::Combat,
            id("netherite_sword"),
        )
        .unwrap();
    let vanilla = VanillaRecipeProvider::recipes().unwrap();
    for (id, recipe) in recipes.recipes {
        assert_eq!(recipe, vanilla.recipes[&id], "{id}");
    }
    for (id, advancement) in recipes.advancements {
        assert_eq!(advancement, vanilla.advancements[&id], "{id}");
    }
}
