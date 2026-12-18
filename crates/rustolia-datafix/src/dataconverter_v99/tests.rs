use super::{DataTypeId::*, NbtValue as Tag, *};
use std::collections::BTreeSet;

macro_rules! map {
    ($($key:literal : $value:expr),* $(,)?) => {
        [$(($key, Tag::from($value))),*].into_iter().collect::<MapTag>()
    };
}

macro_rules! compounds {
    ($($value:expr),* $(,)?) => {
        Tag::List(vec![$($value),*])
    };
}

fn update(kind: DataTypeId, input: MapTag, from: i32, to: i32) -> MapTag {
    VersionRegistry::new().update_compound(kind, input, from, to)
}

#[test]
fn source_inventory_and_canvas_registrations_match() {
    let registry = VersionRegistry::new();
    assert_eq!(
        registry.versions(),
        &[
            99, 100, 101, 102, 105, 106, 107, 108, 109, 110, 111, 113, 135, 143, 147, 165, 501,
            502, 505, 700, 701, 702, 703, 704, 705, 804, 806, 808, 813, 816, 820, 1022, 1125, 1344,
            1446, 1450, 1451, 1456, 1458, 1460, 1466, 1470, 1474, 1475, 1480, 1483, 1484, 1486,
            1487, 1488, 1490, 1492, 1494, 1496, 1500, 1501, 1502, 1506, 1510, 1514, 1515, 1624,
            1800, 1801, 1802, 1803, 1904, 1905, 1906, 1909, 1911, 1914, 1917, 1918, 1920, 1925,
            1928, 1929, 1931, 1936, 1946, 1948, 1953, 1955, 1961, 1963,
        ]
    );
    let mut entries = registry
        .registrations()
        .map(|entry| {
            format!(
                "{:?}\t{}\t{}\t{:?}\t{}",
                entry.data_type,
                entry.version.data_version,
                entry.version.step,
                entry.kind,
                entry.id.unwrap_or("-")
            )
        })
        .collect::<Vec<_>>();
    entries.sort_unstable();
    // Extracted from the populated Canvas MCTypeRegistry, including copied walkers.
    assert_eq!(
        entries,
        include_str!("tables/registrations.tsv")
            .lines()
            .collect::<Vec<_>>()
    );
    let registered: BTreeSet<_> = registry
        .registrations()
        .map(|entry| entry.version.data_version)
        .collect();
    let empty: Vec<_> = registry
        .versions()
        .iter()
        .copied()
        .filter(|n| !registered.contains(n))
        .collect();
    assert_eq!(empty, [501, 1801, 1931]);
}

#[test]
fn pre_19_villager_and_equipment_reach_114() {
    let input = map! {
        "id": "Villager", "Profession": 1, "Career": 2, "CustomName": "Bob",
        "Equipment": compounds![map! {"id": 276i16, "Count": 1i8, "Damage": 5i16}.into()],
        "UUID": "ffffffff-0000-4444-a111-aaaaaaaaaaaa", "Health": 20i16,
    };
    let expected = map! {
        "id": "minecraft:villager",
        "CanPickUpLoot": true, "CustomName": r#"{"text":"Bob"}"#, "Health": 20.0f32,
        "UUIDMost": -4294949820i64, "UUIDLeast": -6840498709014598998i64,
        "HandItems": compounds![map! {"id": "minecraft:diamond_sword", "Count": 1i8, "tag": map! {"Damage": 5}}.into(), MapTag::new().into()],
        "VillagerData": map! {"type": "minecraft:plains", "profession": "minecraft:cartographer", "level": 1},
        "Xp": 0,
    };
    assert_eq!(update(Entity, input, 99, 1963), expected);
}

#[test]
fn riding_inversion_runs_before_walking_nested_stacks() {
    let input = map! {
        "id": "Pig", "Saddle": 1i8,
        "Riding": map! { "id": "Minecart", "Type": 1, "Items": compounds![map! {"id": 35i16, "Count": 1i8, "Damage": 14i16}.into()] },
    };
    assert_eq!(
        update(Entity, input, 99, 1963),
        map! {
            "id": "Minecart", "Type": 1, "Passengers": compounds![map! {"id": "minecraft:pig", "Saddle": 1i8}.into()],
            "Items": compounds![map! {"id": "minecraft:red_wool", "Count": 1i8}.into()],
        }
    );
}

#[test]
fn potion_and_spawn_egg_numeric_ids() {
    let potion = map! {"id": 373i16, "Count": 1i8, "Damage": 16389i16};
    assert_eq!(
        update(ItemStack, potion, 99, 1450),
        map! {
            "id": "minecraft:splash_potion", "Count": 1i8, "Damage": 0i16, "tag": map! {"Potion": "minecraft:healing"},
        }
    );
    let egg = map! {"id": 383i16, "Count": 1i8, "Damage": 98i16};
    assert_eq!(
        update(ItemStack, egg, 99, 1963),
        map! {
            "id": "minecraft:ocelot_spawn_egg", "Count": 1i8,
            "tag": map! {"EntityTag": map! {"id": "minecraft:ocelot"}},
        }
    );
}

#[test]
fn item_block_entity_id_and_nested_inventory() {
    let input = map! {"id": 54i16, "Count": 1i8, "tag": map! {
        "BlockEntityTag": map! {"Items": compounds![map! {"id": 35i16, "Count": 1i8, "Damage": 14i16}.into()]},
    }};
    assert_eq!(
        update(ItemStack, input, 99, 1963),
        map! {"id": "minecraft:chest", "Count": 1i8, "tag": map! {
            "BlockEntityTag": map! {"id": "minecraft:chest", "Items": compounds![map! {"id": "minecraft:red_wool", "Count": 1i8}.into()]},
        }}
    );
}

#[test]
fn flattening_substeps_preserve_map_damage_until_step_four() {
    let registry = VersionRegistry::new();
    let mut item = Tag::from(map! {"id": "minecraft:filled_map", "Count": 1i8, "Damage": 42i16});
    let third = Version::new(1451, 3);
    registry.update_steps(ItemStack, &mut item, Version::end(1450), third);
    assert_eq!(
        item,
        map! {
            "id": "minecraft:filled_map", "Count": 1i8, "Damage": 42i16, "tag": map! {"map": 42},
        }
        .into()
    );
    registry.update_steps(ItemStack, &mut item, third, Version::new(1451, 4));
    assert_eq!(
        item,
        map! {"id": "minecraft:filled_map", "Count": 1i8, "tag": map! {"map": 42}}.into()
    );

    let mut shulker = Tag::from(map! {"id": "minecraft:shulker"});
    registry.update_steps(
        Entity,
        &mut shulker,
        Version::new(808, 0),
        Version::new(808, 1),
    );
    assert_eq!(
        shulker,
        map! {"id": "minecraft:shulker", "Color": 10i8}.into()
    );
}

#[test]
fn flattening_block_state_and_structure_legacy_fields() {
    assert_eq!(
        update(
            BlockState,
            map! {"Name": "minecraft:stone", "Properties": map! {"variant": "smooth_granite"}},
            1449,
            1450
        ),
        map! {"Name": "minecraft:polished_granite"}
    );
    assert_eq!(
        update(
            TileEntity,
            map! {"id": "minecraft:piston", "blockId": 35, "blockData": 14},
            1450,
            1451
        ),
        map! {"id": "minecraft:piston", "blockState": map! {"Name": "minecraft:red_wool"}}
    );
    assert_eq!(
        update(
            Entity,
            map! {"id": "minecraft:falling_block", "Block": "minecraft:log", "Data": 9i8},
            1450,
            1963
        ),
        map! {"id": "minecraft:falling_block", "BlockState": map! {"Name": "minecraft:spruce_log", "Properties": map! {"axis": "z"}}}
    );
    let input =
        map! {"id": "Village", "Children": compounds![map! {"id": "ViF", "CA": 5, "CB": 2}.into()]};
    assert_eq!(
        update(StructureFeature, input, 1450, 1963),
        map! {
            "id": "Village", "Children": compounds![map! {"id": "ViF",
                "CA": map! {"Name": "minecraft:oak_planks"},
                "CB": map! {"Name": "minecraft:grass_block", "Properties": map! {"snowy": "false"}},
            }.into()],
        }
    );
}

#[test]
fn flattening_stats_objectives_advancements_and_recipe_keys() {
    let legacy = map! {
        "stat.mineBlock.minecraft.wool": 4, "stat.craftItem.minecraft.melon": 3,
        "stat.swimOneCm": 20, "stat.killEntity.VillagerGolem": 1,
    };
    assert_eq!(
        update(Stats, legacy, 1450, 1963),
        map! {"stats": map! {
            "minecraft:crafted": map! {"minecraft:melon_slice": 3},
            "minecraft:mined": map! {"minecraft:white_wool": 4},
            "minecraft:custom": map! {"minecraft:walk_on_water_one_cm": 20},
            "minecraft:killed": map! {"VillagerGolem": 1},
        }}
    );
    assert_eq!(
        update(
            Objective,
            map! {"CriteriaName": "stat.swimOneCm", "DisplayName": "Swim"},
            1450,
            1963
        ),
        map! {
            "CriteriaName": "minecraft.custom:minecraft.walk_on_water_one_cm",
            "DisplayName": r#"{"text":"Swim"}"#, "RenderType": "integer",
        }
    );
    let advancement = map! {"minecraft:recipes/brewing/speckled_melon": map! {"done": true}};
    assert_eq!(
        update(Advancements, advancement, 1125, 1963),
        map! {
            "minecraft:recipes/brewing/glistering_melon_slice": map! {"done": true},
        }
    );
    let mut recipe = Tag::from("minecraft:oak_bark");
    VersionRegistry::new().update(Recipe, &mut recipe, 1509, 1510);
    assert_eq!(recipe, "minecraft:oak_wood".into());
}

#[test]
fn flat_generator_layers_and_biome() {
    let legacy = map! {"generatorName": "flat", "generatorOptions": "3;minecraft:bedrock,2*minecraft:dirt,minecraft:grass;2;village(size=1)"};
    assert_eq!(
        update(Level, legacy, 1450, 1963),
        map! {
            "generatorName": "flat",
            "generatorOptions": map! {
                "biome": "minecraft:desert",
                "layers": compounds![
                    map! {"block": "minecraft:bedrock", "height": 1}.into(),
                    map! {"block": "minecraft:dirt", "height": 2}.into(),
                    map! {"block": "minecraft:grass_block", "height": 1}.into(),
                ],
                "structures": map! {"village": map! {"size": "1"}},
            },
        }
    );
}

#[test]
fn packed_chunk_uses_legacy_metadata_and_keeps_wire_widths() {
    let mut blocks = vec![0u8; 4096];
    blocks[0] = 35;
    blocks[1] = 5;
    let mut metadata = vec![0; 2048];
    metadata[0] = 0x1e;
    let input = map! {"Level": map! {"Sections": compounds![map! {
        "Y": 0i8, "Blocks": Tag::ByteArray(blocks), "Data": Tag::ByteArray(metadata),
    }.into()]}};
    let mut output = update(Chunk, input, 1450, 1451);
    let level = output.map_mut("Level").unwrap();
    let section = level.maps_mut("Sections").next().unwrap();
    assert_eq!(
        *section,
        map! {
            "Y": 0i8,
            "Palette": compounds![map! {"Name": "minecraft:air"}.into(), map! {"Name": "minecraft:red_wool"}.into(),
                map! {"Name": "minecraft:spruce_planks"}.into()],
            "BlockStates": [vec![0x21i64], vec![0; 255]].concat(),
        }
    );
    assert_eq!(
        level.map("UpgradeData"),
        Some(&map! {"Sides": 0i8, "Indices": map! {"0": Vec::<i32>::new()}})
    );
}

#[test]
fn chunk_status_transitions_biome_ticks_light_and_village() {
    let root = map! {"Level": map! {
        "TerrainPopulated": true, "LightPopulated": true, "isLightOn": true,
        "Biomes": Tag::ByteArray(vec![1, 255]),
        "TileTicks": compounds![map! {"i": "minecraft:portal", "x": 18, "y": 35, "z": 4}.into()],
        "Structures": map! {
            "Starts": map! {"New_Village": map! {"id": "new_village"}, "Village": map! {"id": "Village"}},
            "References": map! {"Village": vec![45i64], "New_Village": vec![37i64]},
        },
    }};
    let out = update(Chunk, root, 1451, 1963);
    let level = out.map("Level").unwrap();
    assert_eq!(level.str("Status"), "spawn");
    assert!(level.boolean("hasLegacyStructureData"));
    assert!(!level.contains_key("isLightOn"));
    assert_eq!(
        level.get("Biomes"),
        Some(&Tag::IntArray([vec![1, 255], vec![0; 254]].concat()))
    );
    assert_eq!(
        level.list("ToBeTicked").unwrap()[2],
        Tag::List(vec![1074i16.into()])
    );
    assert_eq!(
        level.map("Structures"),
        Some(&map! {
            "Starts": map! {"Village": map! {"id": "minecraft:village"}},
            "References": map! {"New_Village": vec![37i64]},
        })
    );
    let root = map! {"Level": map! {"Status": "postprocessed"}};
    let old = update(Chunk, root, 1904, 1905);
    assert_eq!(old.map("Level").unwrap().str("Status"), "fullchunk");
    let new = update(Chunk, old, 1905, 1911);
    assert_eq!(new.map("Level").unwrap().str("Status"), "full");
}

#[test]
fn villagers_cats_and_poi_records() {
    let villager = map! {"id": "minecraft:villager", "Profession": 3, "Career": 2, "CareerLevel": 3,
    "Gossips": compounds![map! {"Type": "golem"}.into(), map! {"Type": "minor_positive"}.into()]};
    assert_eq!(
        update(Entity, villager, 1917, 1963),
        map! {
            "id": "minecraft:villager", "VillagerData": map! {
                "type": "minecraft:plains", "profession": "minecraft:weaponsmith", "level": 3,
            },
            "Xp": 50, "Gossips": compounds![map! {"Type": "minor_positive"}.into()],
        }
    );
    assert_eq!(
        update(
            Entity,
            map! {"id": "minecraft:ocelot", "CatType": 2, "OwnerUUID": "abc"},
            1903,
            1963
        ),
        map! {"id": "minecraft:cat", "CatType": 2, "OwnerUUID": "abc"}
    );
    let home = vec![Tag::from(
        map! {"type": "minecraft:home", "free_tickets": 1},
    )];
    assert_eq!(
        update(PoiChunk, map! {"0": home.clone(), "16": 22}, 1945, 1963),
        map! {
            "16": 22, "Sections": map! {"0": map! {"Records": home}},
        }
    );
}

#[test]
fn options_and_map_wrapping() {
    let input = map! {"lang": "EN_US", "key_a": "30", "key_attack": "-100", "chatOpacity": "0.75"};
    assert_eq!(
        update(Options, input, 99, 1963),
        map! {
            "lang": "en_us", "key_a": "key.keyboard.a", "key_attack": "key.mouse.left",
            "chatOpacity": "0.75", "textBackgroundOpacity": "0.3875", "useVbo": "true",
        }
    );
    let input = map! {"scale": 1i8, "dimension": 0};
    assert_eq!(
        update(SavedDataMapData, input.clone(), 1924, 1963),
        map! {"data": input}
    );
}

#[test]
fn malformed_tags_do_not_panic_and_raw_keys_are_preserved() {
    let registry = VersionRegistry::new();
    let kinds: BTreeSet<_> = registry
        .registrations()
        .map(|rule| rule.data_type)
        .collect();
    let malformed = map! {
        "id": Tag::List(Vec::new()), "tag": false, "Level": map! {
            "TerrainPopulated": 1i8, "Sections": compounds![map! {"Y": 0, "Blocks": Tag::ByteArray(vec![1])}.into()],
            "TileTicks": compounds![map! {"y": i32::MAX}.into(), map! {"y": i32::MIN}.into()],
        },
        "Equipment": vec![Tag::Int(i32::MAX), Tag::ByteArray(Vec::new())],
        "Properties": Tag::Float(f32::NAN.to_bits()), "Facing": "oops", "Direction": i32::MIN,
        "Items": 12, "Damage": i32::MIN, "generatorOptions": "3;minecraft",
    };
    for kind in kinds {
        for mut tag in [Tag::End, Tag::List(vec![]), Tag::from(malformed.clone())] {
            registry.update(kind, &mut tag, 99, 1963);
        }
    }
    for rule in registry
        .registrations()
        .filter(|rule| rule.kind == RegistrationKind::Converter)
    {
        let mut malformed = malformed.clone();
        if let Some(id) = rule.id {
            malformed.set("id", id);
        }
        let Version { data_version, step } = rule.version;
        let previous = if step == 0 {
            Version::end(data_version - 1)
        } else {
            Version::new(data_version, step - 1)
        };
        registry.update_steps(
            rule.data_type,
            &mut malformed.into(),
            previous,
            rule.version,
        );
    }

    let mut extra = map! {"id": "minecraft:pig"};
    extra.insert_utf16(&[0xd800], Tag::from_utf16(&[0xdfff]));
    let new = update(Entity, extra, 99, 1963);
    assert_eq!(
        new.raw_keys().next(),
        Some((&[0xd800][..], &Tag::Utf16(vec![0xdfff])))
    );
}

#[test]
fn buffet_keeps_canvas_numeric_widths() {
    let root = map! {
        "generatorName": "buffet",
        "generatorOptions": r#"{"whole":2.0,"decimal":2.5,"enabled":true,"list":[4,5]}"#,
    };
    assert_eq!(
        update(Level, root, 1505, 1506),
        map! {
            "generatorName": "buffet",
            "generatorOptions": map! {"whole": 2i8, "decimal": 2.5f64, "enabled": true,
                "list": Tag::List(vec![4i8.into(), 5i8.into()])},
        }
    );
}

#[test]
fn leaf_distances_and_trapped_chest_ids() {
    let palette = Tag::List(vec![
        map! {"Name": "minecraft:air"}.into(),
        map! {"Name": "minecraft:oak_log", "Properties": map! {"axis": "y"}}.into(),
        map! {"Name": "minecraft:oak_leaves", "Properties": map! {"decayable": "false"}}.into(),
        map! {"Name": "minecraft:trapped_chest"}.into(),
    ]);
    let mut packed = vec![0i64; 256];
    packed[0] = 0x3221;
    let input = map! {"Level": map! {
        "Sections": compounds![map! {"Y": 0i8, "Palette": palette, "BlockStates": packed}.into()],
        "TileEntities": compounds![map! {"id": "minecraft:chest", "x": 3, "y": 0, "z": 0}.into()],
    }};
    let result = update(Chunk, input, 1495, 1624);
    let level = result.map("Level").unwrap();
    let sections = level.list("Sections").unwrap();
    let section = sections[0].as_map().unwrap();
    let palette = section.list("Palette").unwrap();
    assert_eq!(
        palette[2],
        map! {"Name": "minecraft:oak_leaves",
        "Properties": map! {"persistent": "true", "distance": "7"}}
        .into()
    );
    assert_eq!(
        palette[4],
        map! {"Name": "minecraft:oak_leaves",
        "Properties": map! {"persistent": "true", "distance": "1"}}
        .into()
    );
    assert_eq!(
        palette[5],
        map! {"Name": "minecraft:oak_leaves",
        "Properties": map! {"persistent": "true", "distance": "2"}}
        .into()
    );
    assert_eq!(
        section.get("BlockStates"),
        Some(&Tag::LongArray([vec![0x3541], vec![0; 255]].concat()))
    );
    assert_eq!(level.map("UpgradeData").unwrap().int("Sides"), 1);
    assert_eq!(
        level.list("TileEntities"),
        Some(
            &[Tag::from(map! {
                "id": "minecraft:trapped_chest", "x": 3, "y": 0, "z": 0,
            })][..]
        )
    );
}
