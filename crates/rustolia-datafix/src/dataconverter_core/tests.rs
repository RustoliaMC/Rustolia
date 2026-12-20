use super::{
    DataKind, Error, MCDataConverter, MCTypeRegistry, SaveUpgradePipeline,
    adapter::FileFixDataFixer,
    benchmark::Benchmark,
    component, converters,
    hooks::{correct_namespace, enforce_namespaced_id, enforce_namespaced_value, unchanged},
    types::{self, MapType, ObjectType, Types, Value},
    versions::{self, CURRENT_VERSION, MCVersionRegistry, encode_version, end_of_version},
    walkers::{DataWalkerListPaths, DataWalkerTypePaths, WalkerUtils, game_event_listener},
};
use crate::{
    dataconverter_core::adapter::{DataFixer, DataType},
    nbt::{Compound, NbtString, Tag},
};
use serde_json::json;
use std::sync::Arc;

#[test]
fn save_pipeline_upgrades_json_advancements_without_changing_payloads() {
    let pipeline = SaveUpgradePipeline::new().unwrap();
    let done = json!({
        "done": true,
        "criteria": {"use_lodestone": "2025-01-02 03:04:05 +0000"},
        "plugin": [null, false, 0, 1.5],
    });
    let partial = json!({"done": false, "criteria": {}});
    let old = json!({
        "DataVersion": 4310,
        "minecraft:nether/use_lodestone": done,
        "minecraft:recipes/building_blocks/quartz_slab_from_stonecutting": partial,
    });
    let expected = json!({
        "DataVersion": 4310,
        "minecraft:adventure/use_lodestone": done,
        "minecraft:recipes/building_blocks/quartz_slab_from_quartz_block_stonecutting": partial,
    });
    assert_eq!(
        pipeline
            .convert_json(DataKind::Advancements, old, 4310, CURRENT_VERSION)
            .unwrap(),
        expected
    );

    let mut recent = expected;
    recent["DataVersion"] = 4903.into();
    assert_eq!(
        pipeline
            .convert_json(
                DataKind::Advancements,
                recent.clone(),
                4903,
                CURRENT_VERSION
            )
            .unwrap(),
        recent
    );
}

#[test]
fn save_pipeline_upgrades_legacy_and_modern_json_stats() {
    let pipeline = SaveUpgradePipeline::new().unwrap();
    let legacy = json!({"stat.mineBlock.minecraft.wool": 4, "stat.playOneMinute": 7});
    assert_eq!(
        pipeline
            .convert_json(DataKind::Stats, legacy, 1343, CURRENT_VERSION)
            .unwrap(),
        json!({"stats": {
            "minecraft:mined": {"minecraft:white_wool": 4},
            "minecraft:custom": {"minecraft:play_time": 7}
        }})
    );

    let old = json!({"DataVersion": 3680, "stats": {
        "minecraft:mined": {"minecraft:grass": 2, "minecraft:short_grass": 5},
        "minecraft:used": {"minecraft:grass": i32::MAX, "minecraft:short_grass": 1},
        "minecraft:picked_up": {"minecraft:scute": false, "minecraft:turtle_scute": 3},
        "minecraft:custom": {"minecraft:grass": 9},
        "test:category": {"minecraft:grass": [true, 1.5]},
    }});
    let expected = json!({"DataVersion": 3680, "stats": {
        "minecraft:mined": {"minecraft:short_grass": 7},
        "minecraft:used": {"minecraft:short_grass": i32::MAX},
        "minecraft:picked_up": {"minecraft:turtle_scute": false},
        "minecraft:custom": {"minecraft:grass": 9},
        "test:category": {"minecraft:grass": [true, 1.5]},
    }});
    assert_eq!(
        pipeline
            .convert_json(DataKind::Stats, old, 3680, CURRENT_VERSION)
            .unwrap(),
        expected
    );

    let mut recent = expected;
    recent["DataVersion"] = 4903.into();
    assert_eq!(
        pipeline
            .convert_json(DataKind::Stats, recent.clone(), 4903, CURRENT_VERSION)
            .unwrap(),
        recent
    );
}

#[test]
fn save_pipeline_rejects_future_json_versions_before_noop() {
    let pipeline = SaveUpgradePipeline::new().unwrap();
    let future = CURRENT_VERSION + 1;
    for (from, to) in [(future, CURRENT_VERSION), (CURRENT_VERSION, future)] {
        assert!(matches!(
            pipeline.convert_json(DataKind::Stats, json!({}), from, to),
            Err(Error::UnsupportedVersion(version)) if version == future
        ));
    }
}

fn tag(text: &str) -> Tag {
    Tag::Compound(crate::nbt::snbt::compound(text).unwrap())
}

fn map(text: &str) -> MapType {
    let Value::Map(map) = types::from_nbt(&tag(text)).unwrap() else {
        unreachable!()
    };
    map
}

fn as_tag(map: MapType) -> Tag {
    types::to_nbt(&Value::Map(map)).unwrap()
}

fn version(major: i32) -> i64 {
    encode_version(major, 0)
}

#[test]
fn nbt_map_list_round_trip_preserves_bits_and_utf16() {
    let broken = NbtString::from_utf16(&[0xd800]);
    let compound: Compound = [
        (broken.clone(), Tag::String(broken)),
        (
            "values".into(),
            Tag::List(vec![
                Tag::Byte(-1),
                Tag::Long(i64::MAX),
                Tag::Float(0x7fc0_1234),
                Tag::IntArray(vec![1, -2]),
            ]),
        ),
    ]
    .into_iter()
    .collect();
    let nbt = Tag::Compound(compound);
    let value = types::from_nbt(&nbt).unwrap();
    let list = value.as_map().unwrap().list("values").unwrap();
    assert_eq!(types::uniform_type(list), Some(ObjectType::Mixed));
    assert_eq!(types::uniform_type(&list[..1]), Some(ObjectType::Byte));
    assert_eq!(types::uniform_type(&[]), None);
    assert_eq!(types::to_nbt(&value).unwrap(), nbt);
    assert!(types::to_json(&value).is_err());
}

#[test]
fn json_map_list_round_trip_and_compression() {
    let raw: serde_json::Value =
        serde_json::from_str(r#"{"items":[1,true,"23",null,{"big":18446744073709551616}]}"#)
            .unwrap();
    let wrapped = types::from_json(&raw).unwrap();
    let values = wrapped.as_map().unwrap().list("items").unwrap();
    assert_eq!(values[1].as_i32(), Some(1));
    assert_eq!(Types::JsonCompressed.integer(&values[2]), Some(23));
    assert_eq!(Types::Json.integer(&values[2]), None);
    assert_eq!(
        Types::JsonCompressed.string(&values[0]).as_deref(),
        Some("1")
    );
    assert_eq!(types::to_json(&wrapped).unwrap(), raw);
    assert!(types::to_nbt(&wrapped).is_err());
}

#[test]
fn type_catalog_and_version_tables_match_canvas() {
    assert_eq!(DataKind::ALL.len(), 43);
    assert_eq!(MCTypeRegistry::BLOCK_ENTITY.name(), "TileEntity");
    assert_eq!(
        MCTypeRegistry::by_name("SavedData/IdCounts"),
        Some(DataKind::SavedDataMapIndex)
    );
    assert_eq!(
        MCTypeRegistry::by_name("DC_Custom/Command"),
        Some(DataKind::DataconverterCustomTypeCommand)
    );
    assert_eq!(CURRENT_VERSION, 5023);
    assert_eq!(versions::V5016, 5016);
    assert_eq!(MCVersionRegistry::versions().next_back(), Some(5023));
    assert_eq!(MCVersionRegistry::name(99), Some("pre_converter"));
    assert_eq!(MCVersionRegistry::name(5023), Some("26.3"));
    assert_eq!(versions::BREAKPOINTS.len(), 12);
    assert!(
        versions::BREAKPOINTS
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    );
    assert_eq!(encode_version(1451, 7), 0x05ab_0007);
    assert_eq!(
        encode_version(i32::MAX, -1),
        (i64::from(i32::MAX) << 16) + 65_535
    );
    assert_eq!(versions::version_step(encode_version(-1, -2)), 65_534);
    assert_eq!(
        versions::major_version(encode_version(i32::MIN, u16::MAX.into())),
        i32::MIN
    );
    assert!(MCVersionRegistry::has_converter_step(encode_version(
        1451, 7
    )));
    assert!(!MCVersionRegistry::has_converter_step(encode_version(
        1451, 8
    )));
    assert!(MCVersionRegistry::data_versions().is_sorted());
}

#[test]
fn namespaces_validate_without_rewriting_custom_or_invalid_ids() {
    for (input, expected) in [
        ("stone", "minecraft:stone"),
        (":stone", "minecraft:stone"),
        ("a/b-c_1.2", "minecraft:a/b-c_1.2"),
        ("", "minecraft:"),
        ("other:stone", "other:stone"),
        ("Bad:Stone", "Bad:Stone"),
        ("a:b:c", "a:b:c"),
    ] {
        assert_eq!(correct_namespace(input), expected);
    }
}

#[test]
fn map_pipeline_orders_versions_hooks_and_id_walkers() {
    let mut registry = MCTypeRegistry::new();
    let kind = DataKind::Entity;
    let mutate = |key, n| {
        move |value: &mut Value, _: &super::Conversion<'_>| {
            let fields = value.as_map_mut().unwrap();
            let list = fields.list_mut(key).unwrap();
            list.push(Value::Int(n));
            Ok(())
        }
    };
    registry.add_hook(kind, version(705), enforce_namespaced_id("id"), unchanged);
    registry.add_hook(kind, version(705), mutate("trace", 1), mutate("trace", 4));
    registry.add_hook(kind, version(705), mutate("trace", 2), mutate("trace", 3));
    registry
        .add_converter_for_id(kind, encode_version(1451, 3), "minecraft:new", |map, _| {
            map.insert("resolved", Value::Boolean(true));
            Ok(())
        })
        .unwrap();
    registry
        .add_converter_for_id(kind, encode_version(1451, 1), "minecraft:old", |map, _| {
            map.insert("id", "minecraft:new".into());
            Ok(())
        })
        .unwrap();
    registry.add_walker_for_id(
        kind,
        encode_version(1451, 2),
        "minecraft:new",
        mutate("trace", 5),
    );
    assert!(registry.has_walkers_for_id(kind, "minecraft:new"));
    registry.copy_walkers_for_id(
        kind,
        encode_version(1451, 7),
        "minecraft:new",
        "minecraft:alias",
    );
    assert!(registry.has_walkers_for_id(kind, "minecraft:alias"));
    let converter = MCDataConverter::new(registry);
    let actual = converter
        .convert_json(kind, &json!({"id":"old","trace":[]}), false, 1450, 1451)
        .unwrap();
    assert_eq!(
        actual,
        json!({"id":"minecraft:new","resolved":true,"trace":[1,2,3,4,1,2,3,4,1,2,3,4,1,2,5,3,4]})
    );
}

#[test]
fn value_hooks_only_run_during_value_conversion_and_chain_replacements() {
    let mut registry = MCTypeRegistry::new();
    registry.add_hook(
        DataKind::ItemName,
        version(99),
        enforce_namespaced_value,
        unchanged,
    );
    let rename = |before, after| -> converters::Renamer {
        Arc::new(move |id| (id == before).then(|| String::from(after)))
    };
    converters::register_item_rename(
        &mut registry,
        version(100),
        rename("minecraft:stone", "example:a"),
    )
    .unwrap();
    converters::register_item_rename(
        &mut registry,
        version(101),
        rename("example:a", "example:b"),
    )
    .unwrap();
    let converter = MCDataConverter::new(registry);
    assert_eq!(
        converter
            .convert_json(DataKind::ItemName, &json!("stone"), false, 99, 101)
            .unwrap(),
        json!("example:b")
    );
    assert_eq!(
        converter
            .convert_json(DataKind::ItemName, &json!("stone"), false, 101, 102)
            .unwrap(),
        json!("stone")
    );
}

#[test]
fn walker_paths_and_nested_game_events_replace_values() {
    let mut registry = MCTypeRegistry::new();
    for kind in [
        DataKind::BlockName,
        DataKind::ItemName,
        DataKind::BlockState,
        DataKind::GameEventName,
    ] {
        registry
            .add_converter(kind, version(101), |value, _| {
                if *value == Value::from("old") {
                    *value = "new".into();
                }
                Ok(())
            })
            .unwrap();
    }
    for kind in [DataKind::ItemStack, DataKind::TileEntity] {
        registry
            .add_map_converter(kind, version(101), |map, _| {
                map.insert("walked", Value::Boolean(true));
                Ok(())
            })
            .unwrap();
    }
    for walker in [
        DataWalkerTypePaths::block_names(&["block"]),
        DataWalkerTypePaths::item_names(&["item_name"]),
        DataWalkerTypePaths::items(&["item"]),
        DataWalkerTypePaths::block_states(&["state"]),
        DataWalkerTypePaths::tile_entities(&["tile"]),
        DataWalkerTypePaths::new(DataKind::ItemName, &["generic"]),
    ] {
        registry.add_walker(DataKind::Level, version(99), move |value, ctx| {
            walker.walk(value, ctx)
        });
    }
    for walker in [
        DataWalkerListPaths::item_lists(&["inventory"]),
        DataWalkerListPaths::new(DataKind::BlockState, &["states"]),
    ] {
        registry.add_walker(DataKind::Level, version(99), move |value, ctx| {
            walker.walk(value, ctx)
        });
    }
    registry.add_walker(DataKind::Level, version(99), game_event_listener);
    registry.add_walker(DataKind::Level, version(99), |value, ctx| {
        let map = value.as_map_mut().unwrap();
        WalkerUtils::list_path(DataKind::ItemStack, map, "nested", &["outer", "item"], ctx)?;
        WalkerUtils::keys(DataKind::ItemName, map.map_mut("keys").unwrap(), ctx)?;
        WalkerUtils::values(DataKind::TileEntity, map.map_mut("values").unwrap(), ctx)
    });
    let converter = MCDataConverter::new(registry);
    let input = json!({
        "block":"old","item_name":"old","generic":"old","item":{},"state":"old","tile":{},
        "inventory":[{},5],"states":["old"],"listener":{"event":{"game_event":"old"}},
        "nested":[{},{"outer":{"item":{}}}],"keys":{"old":4},"values":{"tile":{}}
    });
    let expected = json!({
        "block":"new","item_name":"new","generic":"new","item":{"walked":true},"state":"new","tile":{"walked":true},
        "inventory":[{"walked":true},5],"states":["new"],"listener":{"event":{"game_event":"new"}},
        "nested":[{},{"outer":{"item":{"walked":true}}}],"keys":{"new":4},"values":{"tile":{"walked":true}}
    });
    assert_eq!(
        converter
            .convert_json(DataKind::Level, &input, false, 99, 101)
            .unwrap(),
        expected
    );
}

#[test]
fn deeply_nested_input_and_recursive_walkers_return_errors() {
    let mut registry = MCTypeRegistry::new();
    registry.add_walker(DataKind::Level, version(99), |value, ctx| {
        ctx.walk(DataKind::Level, value)
    });
    let converter = MCDataConverter::new(registry);
    assert_eq!(
        converter.convert_json(DataKind::Level, &json!({}), false, 99, 100),
        Err(Error::DepthLimit)
    );
    let mut deep = Tag::Int(1);
    for _ in 0..=types::MAX_DEPTH {
        deep = Tag::List(vec![deep]);
    }
    assert_eq!(types::from_nbt(&deep), Err(Error::DepthLimit));
    assert_eq!(
        converter.convert_tag(DataKind::Level, &deep, 100, 99),
        Err(Error::DepthLimit)
    );
}

#[test]
fn block_and_item_rename_follow_canvas_schema_forms() {
    let mut registry = MCTypeRegistry::new();
    converters::register_block_rename(
        &mut registry,
        version(100),
        Arc::new(|name| (name == "minecraft:grass").then(|| "minecraft:grass_block".into())),
    )
    .unwrap();
    let converter = MCDataConverter::new(registry);
    for (kind, source, expected) in [
        (
            DataKind::BlockName,
            json!("minecraft:grass"),
            json!("minecraft:grass_block"),
        ),
        (
            DataKind::BlockState,
            json!({"Name":"minecraft:grass","Properties":{"snowy":"false"}}),
            json!({"Name":"minecraft:grass_block","Properties":{"snowy":"false"}}),
        ),
        (
            DataKind::BlockState,
            json!("minecraft:grass"),
            json!("minecraft:grass"),
        ),
        (
            DataKind::FlatBlockState,
            json!("minecraft:grass[snowy=false]{data:1}"),
            json!("minecraft:grass_block[snowy=false]{data:1}"),
        ),
    ] {
        assert_eq!(
            converter
                .convert_json(kind, &source, false, 99, 100)
                .unwrap(),
            expected
        );
    }
}

#[test]
fn legacy_item_entity_and_stats_converters_use_pinned_lookup_tables() {
    let converter = MCDataConverter::new(MCTypeRegistry::with_core_rules().unwrap());
    for (kind, from, to, input, expected) in [
        (
            DataKind::ItemStack,
            1450,
            1451,
            "{id:'minecraft:wool',Damage:14s,Count:2b}",
            "{id:'minecraft:red_wool',Count:2b}",
        ),
        (
            DataKind::ItemStack,
            1450,
            1451,
            "{id:'minecraft:diamond_sword',Damage:42s,Count:1b}",
            "{id:'minecraft:diamond_sword',Count:1b,tag:{Damage:42}}",
        ),
        (
            DataKind::ItemStack,
            1450,
            1451,
            "{id:'minecraft:spawn_egg',tag:{EntityTag:{id:'minecraft:bat'}}}",
            "{id:'minecraft:bat_spawn_egg',tag:{EntityTag:{id:'minecraft:bat'}}}",
        ),
        (
            DataKind::Entity,
            1450,
            1451,
            "{id:'minecraft:arrow',inTile:'minecraft:stone',inData:3b}",
            "{id:'minecraft:arrow',inBlockState:{Name:'minecraft:diorite'}}",
        ),
        (
            DataKind::Stats,
            1450,
            1451,
            "{'stat.playOneMinute':42,'stat.useItem.minecraft.wool':5,'stat.killEntity.Zombie':8,invalid:5}",
            "{stats:{'minecraft:custom':{'minecraft:play_one_minute':42},'minecraft:used':{'minecraft:white_wool':5},'minecraft:killed':{'minecraft:zombie':8}}}",
        ),
    ] {
        assert_eq!(
            converter.convert_tag(kind, &tag(input), from, to).unwrap(),
            tag(expected),
            "{input}"
        );
    }
    assert_eq!(
        converters::legacy::item_name(276),
        Some("minecraft:diamond_sword")
    );
    assert_eq!(converters::legacy::spawn_name(54), Some("Zombie"));
    assert_eq!(
        converters::legacy::potion_name(1),
        Some("minecraft:regeneration")
    );
}

#[test]
fn chunk_flattening_and_blending_preserve_section_payloads() {
    let mut section = map("{Y:0b,BlockLight:[B;1b]}");
    let mut blocks = vec![0; 4096];
    blocks[0] = 1;
    blocks[4095] = 1;
    section.insert("Blocks", Value::ByteArray(blocks));
    let mut root = map("{Level:{xPos:1,zPos:-2,Status:'full'}}");
    root.map_mut("Level")
        .unwrap()
        .insert("Sections", Value::List(vec![Value::Map(section)]));
    converters::chunk::flatten_chunk(&mut root).unwrap();
    let level = root.map("Level").unwrap();
    let section = level.list("Sections").unwrap()[0].as_map().unwrap();
    assert_eq!(section.list("Palette").unwrap().len(), 2);
    assert_eq!(section.get("BlockLight"), Some(&Value::ByteArray(vec![1])));
    assert!(section.get("Blocks").is_none());
    let Some(Value::LongArray(words)) = section.get("BlockStates") else {
        panic!("missing packed block indices")
    };
    assert_eq!(words.len(), 256);
    assert_eq!((words[0], words[255]), (1, 1 << 60));
    let mut chunk = map(
        "{__context:{dimension:'minecraft:overworld'},Status:'empty',below_zero_retrogen:{target_status:'full'}}",
    );
    converters::chunk::add_blending_data(&mut chunk);
    assert_eq!(
        chunk.map("blending_data"),
        Some(&map("{min_section:0,max_section:16}"))
    );
}

#[test]
fn item_components_preserve_custom_data_and_hide_tooltips() {
    let input = map(
        "{id:'minecraft:diamond_sword',Count:1b,tag:{Damage:4,HideFlags:5,Unbreakable:1b,Enchantments:[{id:'minecraft:sharpness',lvl:300s}],extra:42}}",
    );
    let expected = tag(
        "{id:'minecraft:diamond_sword',count:1,components:{'minecraft:damage':4,'minecraft:unbreakable':{show_in_tooltip:0b},'minecraft:enchantments':{levels:{'minecraft:sharpness':255},show_in_tooltip:0b},'minecraft:custom_data':{extra:42}}}",
    );
    assert_eq!(
        as_tag(converters::components::convert_item(&input)),
        expected
    );
    let particle = converters::particle::convert_particle("block oak_log[axis=x]");
    assert_eq!(
        particle,
        map(
            "{type:'minecraft:block',block_state:{Name:'minecraft:oak_log',Properties:{axis:'x'}}}"
        )
    );
}

#[test]
fn feature_flags_poi_and_attribute_rules_cover_nested_records() {
    let mut level = map("{enabled_features:['remove','keep','remove'],removed_features:['prior']}");
    converters::remove_feature_flags(&mut level, &["remove"]);
    assert_eq!(
        level,
        map("{enabled_features:['keep'],removed_features:['prior','remove','remove']}")
    );

    let mut poi = map("{Sections:{'0':{Records:[{type:'old'},{type:'drop'},{type:'keep'}]}}}");
    converters::rename_poi(&mut poi, &|id| (id == "old").then(|| "new".into()));
    converters::delete_poi(&mut poi, |id| id == "drop");
    assert_eq!(
        poi,
        map("{Sections:{'0':{Records:[{type:'new'},{type:'keep'}]}}}")
    );

    let mut entity =
        map("{attributes:[{id:'generic.attack_damage',base:3.0d},{id:'other:test',base:2.0d}]}");
    converters::update_attribute_base(&mut entity, "minecraft:generic.attack_damage", |base| {
        base * 2.0
    });
    assert_eq!(
        entity,
        map("{attributes:[{id:'generic.attack_damage',base:6.0d},{id:'other:test',base:2.0d}]}")
    );
}

#[test]
fn filefix_bridge_delegates_future_versions_and_unregistered_saved_data() {
    struct Fallback;
    impl DataFixer for Fallback {
        fn update(&self, _: DataType, tag: Tag, from: i32, to: i32) -> std::io::Result<Tag> {
            let Tag::Compound(mut tag) = tag else {
                unreachable!()
            };
            tag.insert("from", Tag::Int(from));
            tag.insert("to", Tag::Int(to));
            Ok(Tag::Compound(tag))
        }
    }
    let converter = MCDataConverter::new(MCTypeRegistry::with_core_rules().unwrap());
    let fixer = FileFixDataFixer::new(&converter).with_fallback(&Fallback);
    let actual = fixer
        .update(DataType::Chunk, tag("{}"), 5020, 5024)
        .unwrap();
    assert_eq!(actual, tag("{from:5023,to:5024}"));
    assert!(fixer.used_fallback());
    let actual = fixer
        .update(
            DataType::SavedData("saved_data/game_rules"),
            tag("{}"),
            5020,
            5023,
        )
        .unwrap();
    assert_eq!(actual, tag("{from:5020,to:5023}"));
}

#[test]
fn stable_components_and_benchmark_reset() {
    assert_eq!(
        component::convert_from_lenient("{\"z\":1,\"a\":2}"),
        r#"{"a":2,"z":1}"#
    );
    assert_eq!(component::convert_from_lenient("null"), component::EMPTY);
    assert_eq!(
        component::translation(r#"{"translate":"chat.type.text"}"#).as_deref(),
        Some("chat.type.text")
    );
    let benchmark = Benchmark::new(true);
    assert_eq!(
        benchmark.measure(DataKind::ItemStack, || Ok::<_, ()>(5)),
        Ok(5)
    );
    assert!(benchmark.reset(true, false).is_err());
    assert_eq!(
        benchmark
            .execute_reset(true, true, |summary| {
                assert_eq!(summary[&DataKind::ItemStack].count, 1);
            })
            .unwrap(),
        0
    );
    assert!(benchmark.reset(true, true).unwrap().is_empty());
    assert!(Benchmark::default().reset(false, false).is_err());
}

#[test]
fn subversion_boundaries_use_the_target_schema_for_each_interval() {
    let mut registry = MCTypeRegistry::new();
    for (step, expected) in [(0, "start"), (4, "before"), (5, "after")] {
        registry.add_walker(
            DataKind::Level,
            encode_version(3818, step),
            move |value, _| {
                value
                    .as_map_mut()
                    .unwrap()
                    .list_mut("schema")
                    .unwrap()
                    .push(expected.into());
                Ok(())
            },
        );
    }
    let converter = MCDataConverter::new(registry);
    let mut value = types::from_json(&json!({"schema":[]})).unwrap();
    converter
        .convert_with_subversion(
            DataKind::Level,
            &mut value,
            Types::Json,
            end_of_version(3817),
            encode_version(3818, 6),
        )
        .unwrap();
    assert_eq!(
        types::to_json(&value).unwrap(),
        json!({"schema":["before","after"]})
    );
}

#[test]
fn json_coercion_respects_wrapper_mode_and_nbt_integer_widths() {
    let source = json!({"number":23,"string":"-19","valid":true,"array":[1,"a"]});
    let value = types::from_json_with_compression(&source, true).unwrap();
    let fields = value.as_map().unwrap();
    assert_eq!(fields.integer("string"), Some(-19));
    assert_eq!(fields.string("number").as_deref(), Some("23"));
    assert!(fields.has_type("string", ObjectType::Number));
    assert!(fields.has_type("number", ObjectType::String));
    assert_eq!(
        fields.format().list_type(fields.list("array").unwrap()),
        ObjectType::Undefined
    );
    assert!(fields.typed_list("array", ObjectType::Map).is_some());

    let fields = map("{value:-1.5d,list:[1,'a']}");
    assert_eq!(fields.integer("value"), Some(-2));
    assert_eq!(fields.get("value").unwrap().as_i32(), Some(-1));
    assert!(fields.typed_list("list", ObjectType::String).is_none());

    let exact: serde_json::Value =
        serde_json::from_str(r#"{"a":127.000,"b":3.2e4,"c":-9223372036854775808.0,"nil":null}"#)
            .unwrap();
    let actual = types::to_nbt(&types::from_json(&exact).unwrap()).unwrap();
    assert_eq!(actual, tag("{a:127b,b:32000s,c:-9223372036854775808L}"));
}

#[test]
fn tile_entity_removal_dispatches_the_chunk_callback() {
    use std::sync::Mutex;
    let mut registry = MCTypeRegistry::new();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&events);
    converters::register_tile_entity_removal(
        &mut registry,
        version(101),
        "minecraft:test".into(),
        move |world, id, position, values| {
            captured.lock().unwrap().push((
                world.to_owned(),
                id.to_owned(),
                position,
                values.cloned(),
            ));
        },
    )
    .unwrap();
    let converter = MCDataConverter::new(registry);
    let input = tag(
        "{__context:{level_identifier:'example:test'},block_entities:[{id:'minecraft:test',x:1,y:2,z:3,PublicBukkitValues:{example:99}},{id:'minecraft:keep'}]}",
    );
    let expected =
        tag("{__context:{level_identifier:'example:test'},block_entities:[{id:'minecraft:keep'}]}");
    assert_eq!(
        converter
            .convert_tag(DataKind::Chunk, &input, 100, 101)
            .unwrap(),
        expected
    );
    assert_eq!(
        *events.lock().unwrap(),
        [(
            "example:test".into(),
            "minecraft:test".into(),
            [1, 2, 3],
            Some(map("{example:99}"))
        )]
    );
}

#[test]
fn malformed_legacy_arrays_and_component_text_are_bounded() {
    let mut invalid = map("{Level:{Sections:[{Y:0b,Blocks:[B;1b]}]}}");
    let old = invalid.clone();
    assert!(converters::chunk::flatten_chunk(&mut invalid).is_err());
    assert_eq!(invalid, old);
    assert_eq!(
        component::convert_from_lenient("{text:'old',extra:[1,,2],bold:TRUE}"),
        r#"{"bold":true,"extra":[1,null,2],"text":"old"}"#
    );
    assert_eq!(
        component::translation("{translate=>'old.key'}").as_deref(),
        Some("old.key")
    );
    assert!(!component::is_valid_json("{text:/* incomplete"));
    assert!(!component::is_valid_json(&format!(
        "{}0{}",
        "[".repeat(256),
        "]".repeat(256)
    )));
}

#[test]
fn equal_version_visits_the_schema_before_a_future_breakpoint() {
    let converter = MCDataConverter::new(MCTypeRegistry::with_core_rules().unwrap());
    assert_eq!(
        converter
            .convert_tag(DataKind::Entity, &tag("{id:'pig'}"), 705, 705)
            .unwrap(),
        tag("{id:'minecraft:pig'}")
    );
    assert_eq!(
        converter
            .convert_tag(DataKind::Entity, &tag("{id:'pig'}"), 5023, 5023)
            .unwrap(),
        tag("{id:'pig'}")
    );
}
