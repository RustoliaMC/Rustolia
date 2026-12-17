use super::terrain::{Knot, Spline, TerrainInput};
use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn get<'a>(data: &'a Registries, registry: Registry, id: &str) -> &'a Value {
    data.get(&registry.key(id).unwrap()).unwrap()
}

#[test]
fn bootstrap_resolves_forward_and_self_holders_but_rejects_unbound_keys() {
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    let alpha = ResourceKey::parse("first", "example:self").unwrap();
    let beta = ResourceKey::parse("second", "example:later").unwrap();
    assert_eq!(
        context.lookup(&alpha.registry).err(),
        Some(Error::MissingRegistry(alpha.registry.clone()))
    );
    context.declare(alpha.registry.clone());
    context.declare(beta.registry.clone());
    assert_eq!(context.reference(alpha.clone()), Ok(alpha.clone()));
    assert_eq!(context.reference(beta.clone()), Ok(beta.clone()));
    assert_eq!(context.lookup(&beta.registry).unwrap().get(&beta.id), None);
    context
        .register(alpha.clone(), json!({"next": beta.id.to_string()}))
        .unwrap();
    assert_eq!(
        context.clone().finish().unwrap_err(),
        Error::Unbound(vec![beta.clone()])
    );
    context.register(beta.clone(), json!(17)).unwrap();
    assert_eq!(
        context.register(beta.clone(), json!(0)),
        Err(Error::Duplicate(beta.clone()))
    );
    assert_eq!(context.finish().unwrap().get(&beta), Some(&json!(17)));
}

#[test]
fn bootstrap_context_enumerates_base_and_patches_only_generated_keys() {
    let default = Registries::default();
    let mut seed = BootstrapContext::new(&default);
    let key = ResourceKey::parse("test:registry", "example:source").unwrap();
    seed.declare(key.registry.clone());
    seed.register(key.clone(), json!(1)).unwrap();
    let base = seed.finish().unwrap();
    let mut patch = BootstrapContext::new(&base);
    patch.declare(key.registry.clone());
    patch.register(key.clone(), json!(2)).unwrap();
    assert_eq!(
        patch.lookup(&key.registry).unwrap().get(&key.id),
        Some(&json!(2))
    );
    assert_eq!(
        patch
            .list_context_elements(&key.registry)
            .unwrap()
            .get(&key.id),
        Some(&json!(1))
    );
    let patch = patch.finish().unwrap();
    assert_eq!(base.with_overlay(patch).get(&key), Some(&json!(2)));
    assert_eq!(
        Identifier::parse(":stone"),
        Identifier::parse("minecraft:stone")
    );
    assert!(Identifier::parse("MOD:stone").is_err());
}

#[test]
fn canvas_inventory_identifies_all_68_unmapped_sources() {
    let mut counts = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for source in UNMAPPED_SOURCES.lines() {
        assert!(seen.insert(source));
        *counts.entry(source.split('/').next().unwrap()).or_insert(0) += 1;
    }
    assert_eq!(
        counts,
        BTreeMap::from([("worldgen", 45), ("loot", 15), ("advancements", 8)])
    );
}

#[test]
fn vanilla_providers_register_every_canvas_entry() {
    let vanilla = vanilla().unwrap();
    let worldgen_counts = [
        4, 4, 240, 273, 52, 21, 40, 245, 67, 64, 42, 8, 8, 0, 0, 0, 0,
    ];
    let expected = Registry::WORLDGEN
        .into_iter()
        .zip(worldgen_counts)
        .chain([(Registry::LootTable, 1447), (Registry::Advancement, 126)]);
    for (registry, count) in expected {
        let entries = definitions(Pack::Vanilla, registry)
            .collect::<Result<Vec<_>>>()
            .unwrap();
        assert_eq!(entries.len(), count, "{}", registry.path());
        for definition in entries {
            assert_eq!(
                vanilla.get(&definition.key),
                Some(&definition.value),
                "{}",
                definition.key
            );
        }
    }
    assert_eq!(vanilla.iter().count(), 2641);

    let patch = trade_rebalance(&vanilla).unwrap();
    let base_and_patch = vanilla.clone().with_overlay(patch.clone());
    assert_eq!(patch.iter().count(), 5);
    assert_eq!(base_and_patch.iter().count(), vanilla.iter().count());
    for definition in definitions(Pack::TradeRebalance, Registry::LootTable) {
        let definition = definition.unwrap();
        assert_eq!(patch.get(&definition.key), Some(&definition.value));
        assert_ne!(vanilla.get(&definition.key), Some(&definition.value));
    }
}

#[test]
fn dimensions_match_canvas_attributes_and_light_settings() {
    let data = worldgen::vanilla().unwrap();
    let get_dimension = |id| get(&data, Registry::DimensionType, id);
    let overworld = get_dimension("overworld");
    let caves = get_dimension("overworld_caves");
    let nether = get_dimension("the_nether");
    let end = get_dimension("the_end");
    assert_eq!(overworld["min_y"], -64);
    assert_eq!(overworld["height"], 384);
    assert_eq!(overworld["default_clock"], "minecraft:overworld");
    assert_eq!(overworld["monster_spawn_light_level"]["max_inclusive"], 7);
    assert_eq!(
        overworld["attributes"]["minecraft:visual/fog_color"],
        "#c0d8ff"
    );
    assert_eq!(overworld["attributes"], caves["attributes"]);
    assert_eq!(caves["has_ceiling"], true);
    assert_eq!(nether["coordinate_scale"].as_f64(), Some(8.0));
    assert_eq!(nether["logical_height"], 128);
    assert_eq!(nether["monster_spawn_block_light_limit"], 15);
    assert_eq!(nether["timelines"], "#minecraft:in_nether");
    assert_eq!(end["skybox"], "end");
    assert_eq!(end["has_ender_dragon_fight"], true);
    assert_eq!(end["monster_spawn_light_level"], 15);
}

#[test]
fn noise_parameters_match_all_canvas_octaves_and_normalizations() {
    for definition in definitions(Pack::Vanilla, Registry::Noise) {
        let definition = definition.unwrap();
        let noise: worldgen::NoiseParameters = serde_json::from_value(definition.value).unwrap();
        let amplitudes = if noise.amplitude_modifiers.is_empty() {
            vec![1.0; noise.octave_count as usize]
        } else {
            noise.amplitude_modifiers.clone()
        };
        assert_eq!(
            worldgen::NoiseParameters::parity(noise.base_octave, &amplitudes).unwrap(),
            noise,
            "{}",
            definition.key
        );
    }
    let shift = worldgen::NoiseParameters::parity(-3, &[1.0, 1.0, 1.0, 0.0]).unwrap();
    assert_eq!(shift.base_amplitude, 0.9381732587751005);
    assert!(worldgen::NoiseParameters::parity(-10, &[]).is_err());
    assert!(worldgen::NoiseParameters::parity(-10, &[f64::NAN]).is_err());
}

#[test]
fn pools_and_processors_preserve_weighted_elements_and_rule_order() {
    let data = worldgen::vanilla().unwrap();
    let empty_pool = get(&data, Registry::TemplatePool, "empty");
    assert_eq!(
        empty_pool,
        &json!({"elements": [], "fallback": "minecraft:empty"})
    );
    assert_eq!(
        get(&data, Registry::ProcessorList, "empty"),
        &json!({"processors": []})
    );
    let bastion = get(&data, Registry::TemplatePool, "bastion/starts");
    let elements = bastion["elements"].as_array().unwrap();
    assert_eq!(elements.len(), 4);
    assert_eq!(
        elements[0]["element"]["location"],
        "minecraft:bastion/units/air_base"
    );
    assert_eq!(elements[0]["weight"], 1);
    let zombie_plains = get(&data, Registry::ProcessorList, "zombie_plains");
    let first_rule = &zombie_plains["processors"][0]["rules"][0];
    assert_eq!(first_rule["output_state"], "minecraft:mossy_cobblestone");
    assert_eq!(
        first_rule["input_predicate"]["probability"].as_f64(),
        Some(0.8)
    );
    assert_eq!(
        source_definitions(
            Pack::Vanilla,
            Registry::TemplatePool,
            "worldgen/BastionBridgePools.java"
        )
        .count(),
        7
    );
    assert_eq!(
        source_definitions(
            Pack::Vanilla,
            Registry::TemplatePool,
            "worldgen/VillagePools.java"
        )
        .count(),
        62
    );
}

#[test]
fn terrain_splines_match_canvas_knots_gradients_and_samples_bit_for_bit() {
    const INITIAL: u64 = 1469598103934665603;
    fn add(hash: u64, bits: u32) -> u64 {
        (hash ^ u64::from(bits)).wrapping_mul(1099511628211)
    }
    fn tree_hash(hash: u64, spline: &Spline) -> u64 {
        let (axis, knots) = match spline.inspect() {
            Ok(points) => points,
            Err(value) => return add(add(hash, 0), value.to_bits()),
        };
        knots.iter().fold(
            add(add(add(hash, 1), axis as u32), knots.len() as u32),
            |hash, knot| {
                tree_hash(
                    add(
                        add(hash, knot.location.to_bits()),
                        knot.derivative.to_bits(),
                    ),
                    &knot.value,
                )
            },
        )
    }
    let oracle = [
        [
            (0x68ba5aa216b9a32b, 0xc0560fac2ff38a5f),
            (0x1e01f3173f42d15b, 0xd300dc48970c0462),
            (0xf00cff17a18769dd, 0xb07c497822370a89),
        ],
        [
            (0x0c0e8a41afb9a32b, 0x8e5297840a541b04),
            (0x4ec2ffc95293b559, 0x19b138ff0e4e55f1),
            (0x786c8eb65a8769dd, 0x1d01a577d0370a89),
        ],
    ];
    for (amplified, expected) in [false, true].into_iter().zip(oracle) {
        for (spline, (tree, sample_hash)) in [
            terrain::overworld_offset(amplified),
            terrain::overworld_factor(amplified),
            terrain::overworld_jaggedness(amplified),
        ]
        .into_iter()
        .zip(expected)
        {
            let spline = spline.unwrap();
            assert_eq!(tree_hash(INITIAL, &spline), tree);
            let mut hash = INITIAL;
            for i in -12..=12 {
                for j in -12..=12 {
                    for k in -12..=12 {
                        let input =
                            TerrainInput::new(i as f32 / 10.0, j as f32 / 10.0, k as f32 / 10.0);
                        hash = add(hash, spline.sample(input).unwrap().to_bits());
                    }
                }
            }
            assert_eq!(hash, sample_hash);
        }
    }
}

#[test]
fn spline_guards_knots_and_samples() {
    use terrain::Axis;
    let k = Knot {
        location: 0.0,
        value: Spline::constant(4.0).unwrap(),
        derivative: 2.0,
    };
    assert!(Spline::multipoint(Axis::Ridges, Vec::new()).is_err());
    assert!(Spline::multipoint(Axis::Ridges, vec![k.clone(), k.clone()]).is_err());
    let spline = Spline::multipoint(Axis::Erosion, vec![k]).unwrap();
    assert_eq!(
        spline.sample(TerrainInput::new(0.0, -2.0, 0.0)).unwrap(),
        0.0
    );
    assert!(
        spline
            .sample(TerrainInput::new(0.0, f32::NAN, 0.0))
            .is_err()
    );
    assert!(Spline::constant(f32::INFINITY).is_err());
}

#[test]
fn placement_count_matches_canvas_weighted_codec() {
    let data = worldgen::vanilla().unwrap();
    let trees = get(&data, Registry::PlacedFeature, "trees_plains");
    assert_eq!(
        worldgen::count_extra(0, 0.05, 1).unwrap(),
        trees["placement"][0]
    );
    assert!(worldgen::count_extra(0, 0.3, 1).is_err());
    assert!(worldgen::count_extra(0, 0.0, 1).is_err());
    assert!(worldgen::count_extra(i32::MAX, 0.5, 1).is_err());
}

#[test]
fn loot_provider_rejects_missing_required_references_cycles_and_duplicates() {
    use loot::{LootOutput, LootTableBuilder, LootTableProvider, SubProviderEntry};
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    let group = Identifier::parse("chest").unwrap();
    let provider = LootTableProvider {
        required_tables: BTreeSet::from([Identifier::parse("test:required").unwrap()]),
    };
    let empty = LootTableBuilder::default();
    assert!(matches!(
        provider.run(&mut context, &[]),
        Err(Error::Unbound(_))
    ));
    let reference = |id| {
        empty
            .clone()
            .with_pool(loot::single_roll([loot::table_reference(id)?]))
    };
    let missing = |output: &mut LootOutput<'_, '_>| {
        output.accept("test:required", reference("test:absent")?)?;
        Ok(())
    };
    let cycle = |output: &mut LootOutput<'_, '_>| {
        output.accept("test:required", reference("test:second")?)?;
        output.accept("test:second", reference("test:required")?)?;
        Ok(())
    };
    let duplicate = |output: &mut LootOutput<'_, '_>| {
        output.accept("test:required", empty.clone())?;
        output.accept("test:required", empty.clone())?;
        Ok(())
    };
    let group_entry = |provider| SubProviderEntry {
        parameters: group.clone(),
        provider,
    };
    assert!(matches!(
        provider.run(&mut context, &[group_entry(&missing)]),
        Err(Error::MissingEntry(_))
    ));
    assert!(matches!(
        provider.run(&mut context, &[group_entry(&cycle)]),
        Err(Error::Cycle(_))
    ));
    assert!(matches!(
        provider.run(&mut context, &[group_entry(&duplicate)]),
        Err(Error::Duplicate(_))
    ));
    assert_eq!(context.finish().unwrap().iter().count(), 0);
}

#[test]
fn block_builders_match_canvas_tables_and_validate_coverage() {
    use loot::{BlockLootSubProvider, LootOutput, LootTableProvider, SubProviderEntry};
    let data = vanilla().unwrap();
    let parameters = Identifier::parse("block").unwrap();
    let mut block = BlockLootSubProvider::default();
    for (id, built) in [
        ("stone", block.single_drop_with_silk_touch("stone", "cobblestone")),
        ("oak_door", block.door_drop("oak_door")),
        ("oak_slab", block.slab_drop("oak_slab")),
        ("glass", block.silk_touch_only("glass")),
        ("barrel", block.nameable_block_entity_drop("barrel")),
        ("diamond_ore", block.ore_drop("diamond_ore", "diamond")),
        ("copper_ore", block.copper_ore_drop("copper_ore")),
        ("lapis_ore", block.lapis_ore_drop("lapis_ore")),
        ("redstone_ore", block.redstone_ore_drop("redstone_ore")),
        ("bee_nest", block.bee_nest_drop("bee_nest")),
        ("beehive", block.beehive_drop("beehive")),
        ("white_banner", block.banner_drop("white_banner")),
        ("cave_vines", block.cave_vines_drop("cave_vines")),
        ("copper_golem_statue", block.copper_golem_statue_drop("copper_golem_statue")),
        ("brown_mushroom_block", block.mushroom_block_drop("brown_mushroom_block", "brown_mushroom")),
        ("short_grass", block.grass_drop("short_grass")),
        ("pumpkin_stem", block.stem_drop("pumpkin_stem", "pumpkin_seeds")),
        ("attached_pumpkin_stem", block.attached_stem_drop("attached_pumpkin_stem", "pumpkin_seeds")),
        ("glow_lichen", block.multiface_drop("glow_lichen", Some("minecraft:tool/can_shear".into()))),
        ("pale_moss_carpet", block.mossy_carpet_drop("pale_moss_carpet")),
        ("oak_leaves", block.oak_leaves_drop("oak_leaves", "oak_sapling", &loot::NORMAL_LEAVES_SAPLING_CHANCES)),
        ("spruce_leaves", block.leaves_drop("spruce_leaves", "spruce_sapling", &loot::NORMAL_LEAVES_SAPLING_CHANCES)),
        ("mangrove_leaves", block.mangrove_leaves_drop("mangrove_leaves")),
        ("wheat", block.crop_drop("wheat", "wheat", "wheat_seeds",
            json!({"type":"minecraft:match_block","blocks":"minecraft:wheat","state":{"age":"7"}}))),
        ("tall_grass", block.double_plant_seed_drop("tall_grass", "short_grass")),
        ("candle", block.candle_drop("candle")),
        ("pink_petals", block.segmented_drop("pink_petals", Some("flower_amount"))),
        ("candle_cake", BlockLootSubProvider::candle_cake_drop("candle")),
        ("weeping_vines", block.nether_vines_drop("weeping_vines")),
    ] {
        let id = format!("blocks/{id}");
        let value = built.unwrap().build(&Identifier::parse(&id).unwrap(), &parameters).unwrap();
        assert_eq!(&value, get(&data, Registry::LootTable, &id), "{id}");
    }
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    block
        .add("test:kept", block.single_drop("stone").unwrap())
        .unwrap();
    let provider = LootTableProvider::default();
    let emit = |output: &mut LootOutput<'_, '_>| block.emit([], output);
    assert!(matches!(
        provider.run(
            &mut context,
            &[SubProviderEntry {
                parameters: parameters.clone(),
                provider: &emit
            }]
        ),
        Err(Error::Unreferenced(_))
    ));
    let emit =
        |output: &mut LootOutput<'_, '_>| block.emit([Identifier::parse("test:absent")?], output);
    assert!(matches!(
        provider.run(
            &mut context,
            &[SubProviderEntry {
                parameters,
                provider: &emit
            }]
        ),
        Err(Error::Unbound(_))
    ));
}

#[test]
fn entity_builders_match_canvas_sheep_and_frog_dispatch() {
    use loot::{
        EntityLootSubProvider, EntityType, LootOutput, LootTableBuilder, LootTableProvider,
        SubProviderEntry,
    };
    let data = vanilla().unwrap();
    let sheep = get(&data, Registry::LootTable, "entities/sheep");
    let expected = &sheep["pools"][1];
    let tables: BTreeMap<_, _> = expected["entries"][0]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|child| {
            (
                child["condition"]["predicate"]["minecraft:components"]["minecraft:sheep/color"]
                    .as_str()
                    .unwrap(),
                child["value"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        &EntityLootSubProvider::sheep_dispatch(&tables).unwrap(),
        expected
    );
    assert_eq!(
        EntityLootSubProvider::should_smelt_loot(),
        sheep["pools"][0]["entries"][0]["modifier"][1]["condition"]
    );
    let magma = get(&data, Registry::LootTable, "entities/magma_cube");
    assert_eq!(
        EntityLootSubProvider::killed_by_frog(Some("warm")).unwrap(),
        magma["pools"][0]["entries"][1]["condition"]
    );
    assert!(EntityLootSubProvider::sheep_dispatch(&BTreeMap::new()).is_err());

    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    let entity = EntityType {
        id: Identifier::parse("test:animal").unwrap(),
        allowed: true,
        required: true,
        default_table: Some(Identifier::parse("test:entities/animal").unwrap()),
    };
    let mut entity_provider = EntityLootSubProvider::default();
    let provider = LootTableProvider::default();
    let parameters = Identifier::parse("entity").unwrap();
    let emit = |output: &mut LootOutput<'_, '_>| {
        entity_provider.emit(std::slice::from_ref(&entity), output)
    };
    assert!(matches!(
        provider.run(
            &mut context,
            &[SubProviderEntry {
                parameters: parameters.clone(),
                provider: &emit
            }]
        ),
        Err(Error::MissingEntry(_))
    ));
    entity_provider
        .add_default(&entity, LootTableBuilder::default())
        .unwrap();
    let emit = |output: &mut LootOutput<'_, '_>| {
        entity_provider.emit(std::slice::from_ref(&entity), output)
    };
    assert_eq!(
        provider.run(
            &mut context,
            &[SubProviderEntry {
                parameters,
                provider: &emit
            }]
        ),
        Ok(Vec::new())
    );
}

#[test]
fn advancement_builder_matches_story_root_and_rejects_invalid_requirements() {
    use advancements::{AdvancementBuilder, Requirements};
    let data = vanilla().unwrap();
    let story = get(&data, Registry::Advancement, "story/root");
    let root = AdvancementBuilder::advancement()
        .display(story["display"].clone())
        .criterion(
            "crafting_table",
            "inventory_changed",
            Some(json!({"items":[{"items":"minecraft:crafting_table"}]})),
        )
        .unwrap();
    assert_eq!(root.clone().build().unwrap(), *story);
    assert!(
        root.clone()
            .criterion("crafting_table", "tick", None)
            .is_err()
    );
    assert!(
        root.requirements(Requirements::Groups(vec![vec!["unknown".into()]]))
            .build()
            .is_err()
    );
    assert!(AdvancementBuilder::advancement().build().is_err());
    let any = AdvancementBuilder::recipe_advancement()
        .criterion("first", "tick", None)
        .unwrap()
        .criterion("second", "tick", None)
        .unwrap()
        .requirements(Requirements::Any)
        .build()
        .unwrap();
    assert_eq!(any["requirements"], json!([["first", "second"]]));
    assert!(any.get("sends_telemetry_event").is_none());
}

#[test]
fn advancement_provider_handles_forward_parents_and_rejects_duplicate_ids() {
    use advancements::{AdvancementBuilder, AdvancementOutput, AdvancementProvider};
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    let builder = AdvancementBuilder::advancement()
        .criterion("test", "tick", None)
        .unwrap();
    let root = |output: &mut AdvancementOutput<'_, '_>| {
        builder.clone().save(output, "test:root")?;
        Ok(())
    };
    let child = |output: &mut AdvancementOutput<'_, '_>| {
        builder
            .clone()
            .parent("test:root")?
            .save(output, "test:child")?;
        Ok(())
    };
    assert!(matches!(
        AdvancementProvider(&[&root, &root]).run(&mut context),
        Err(Error::Duplicate(_))
    ));
    assert!(matches!(
        AdvancementProvider(&[&child]).run(&mut context),
        Err(Error::MissingEntry(_))
    ));
    assert_eq!(
        AdvancementProvider(&[&child, &root]).run(&mut context),
        Ok(())
    );
    assert_eq!(context.finish().unwrap().iter().count(), 2);
}

#[test]
fn biome_default_groups_resolve_and_plains_spawns_match_canvas() {
    use worldgen::biome::{BiomeGeneration, MobSpawns, default_feature_groups, sky_color};
    let data = worldgen::vanilla().unwrap();
    let mut context = BootstrapContext::new(&data);
    let names: BTreeSet<_> = default_feature_groups().collect();
    assert_eq!(names.len(), 84);
    for name in names {
        let mut generation = BiomeGeneration::default();
        generation.add_default(name).unwrap();
        generation.bind(&mut context).unwrap();
    }
    let mut generation = BiomeGeneration::default();
    generation.add_default("addDefaultCarversAndLakes").unwrap();
    generation.add_default("addDefaultOres:true").unwrap();
    assert_eq!(
        generation.carvers(),
        [
            "minecraft:cave",
            "minecraft:cave_extra_underground",
            "minecraft:canyon"
        ]
    );
    assert_eq!(generation.features()[6][15], "minecraft:ore_copper_large");
    assert_eq!(sky_color(0.8).unwrap(), 0xff78a7ff);
    let mut spawns = MobSpawns::default();
    spawns.plains_spawns().unwrap();
    let expected = &get(&data, Registry::Biome, "plains")["attributes"]["minecraft:gameplay/natural_mob_spawns"]
        ["argument"];
    assert_eq!(&spawns.build(), expected);
}

#[test]
fn pool_and_processor_builders_validate_holders_and_weight_ranges() {
    use worldgen::{WeightedPoolElement, register_pool, register_processor_list};
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    let pool = Registry::TemplatePool.key("test:empty").unwrap();
    let processors = Registry::ProcessorList.key("test:empty").unwrap();
    context.declare(pool.registry.clone());
    context.declare(processors.registry.clone());
    register_pool(&mut context, "test:empty", "test:empty", Vec::new()).unwrap();
    assert!(register_processor_list(&mut context, "test:wrong", vec![json!({})]).is_err());
    register_processor_list(&mut context, "test:empty", Vec::new()).unwrap();
    let element = json!({
        "element_type": "minecraft:single_pool_element", "location": "test:house",
        "projection": "rigid", "processors": "test:empty",
    });
    assert!(
        register_pool(
            &mut context,
            "test:house",
            "test:empty",
            vec![WeightedPoolElement {
                element: element.clone(),
                weight: 0,
            }]
        )
        .is_err()
    );
    register_pool(
        &mut context,
        "test:house",
        "test:empty",
        vec![WeightedPoolElement {
            element,
            weight: 42,
        }],
    )
    .unwrap();
    let data = context.finish().unwrap();
    assert_eq!(
        get(&data, Registry::TemplatePool, "test:house")["elements"][0]["weight"],
        42
    );
    assert!(
        data.datapack_files()
            .unwrap()
            .contains_key("data/test/worldgen/template_pool/house.json")
    );
}

#[test]
fn datapack_paths_reject_traversal_and_registry_path_collisions() {
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    let bad = ResourceKey::parse("worldgen/feature", "test:../escape").unwrap();
    context.declare(bad.registry.clone());
    context.register(bad, json!({})).unwrap();
    assert!(context.finish().unwrap().datapack_files().is_err());
    let mut context = BootstrapContext::new(&base);
    for registry in ["test:worldgen/feature", "minecraft:worldgen/feature"] {
        let key = ResourceKey::parse(registry, "test:feature").unwrap();
        context.declare(key.registry.clone());
        context.register(key, json!({})).unwrap();
    }
    assert!(context.finish().unwrap().datapack_files().is_err());
}
