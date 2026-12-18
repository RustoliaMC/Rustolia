mod canvas;

use super::{DataFix, Dynamic as D, FIXES, Options, Target, find};

#[test]
fn registers_the_exact_inventory_slice() {
    assert_eq!(FIXES.len(), 94);
    assert_eq!(
        FIXES.first().map(DataFix::name),
        Some("EntityPaintingMotiveFix")
    );
    assert_eq!(
        FIXES.last().map(DataFix::name),
        Some("ObjectiveRenderTypeFix")
    );
    assert!(FIXES.windows(2).all(|pair| pair[0].name() < pair[1].name()));

    // FNV-1a over the 94 sorted inventory filenames, each terminated by LF.
    let mut hash = 0xcbf29ce484222325u64;
    for fix in FIXES {
        let java = format!("{}.java", fix.name());
        assert_eq!(find(&java).map(DataFix::name), Some(fix.name()));
        assert!(!fix.targets().is_empty());
        for byte in java.bytes().chain(*b"\n") {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    assert_eq!(hash, 0xe7999538348c0452);
    assert!(find("EntityPaintingVariantFix").is_none());
}

#[test]
fn every_fix_can_run_on_missing_and_malformed_fields() {
    let malformed = D::compound([
        ("id", D::Int(-1)),
        ("Count", D::string("two")),
        ("tag", D::List(vec![D::Byte(-1), D::string("bogus")])),
        ("components", D::ByteArray(vec![0, 1])),
        ("Level", D::Long(i64::MIN)),
        ("Sections", D::LongArray(vec![0])),
        ("HiddenEffect", D::End),
    ]);
    for fix in FIXES {
        for &target in fix.targets() {
            for mut value in [D::End, D::empty_map(), malformed.clone()] {
                fix.apply(target, &mut value);
            }
        }
    }
}

#[test]
fn parameterized_adapters_use_the_declared_choice_and_filter() {
    let options = Options {
        choice: Some("minecraft:horse"),
        rewrite: Some(|tag| tag.rename("Old", "new")),
        ..Options::default()
    };
    let mut horse = D::compound([("id", D::string("horse")), ("Old", D::Int(1))]);
    let mut cow = D::compound([("id", D::string("cow")), ("Old", D::Int(2))]);
    let named = find("NamedEntityFix").unwrap();
    named.apply_with(Target::Entity, &mut horse, &options);
    named.apply_with(Target::Entity, &mut cow, &options);
    assert_eq!(horse.get("new"), Some(&D::Int(1)));
    assert_eq!(cow.get("Old"), Some(&D::Int(2)));

    let mut book = D::compound([
        ("id", D::string("book")),
        ("tag", D::compound([("Old", D::Int(1))])),
    ]);
    find("ItemStackTagRemainderFix").unwrap().apply_with(
        Target::ItemStack,
        &mut book,
        &Options {
            item_filter: Some(|id| id == "minecraft:book"),
            ..options
        },
    );
    assert_eq!(book.get("tag"), Some(&D::compound([("new", D::Int(1))])));

    let mut flat = D::string("old_block[axis=x]{data:1}");
    find("LegacyBlockRenameFix").unwrap().apply_with(
        Target::FlatBlockState,
        &mut flat,
        &Options {
            rename: Some(|block| block.replace("old", "new")),
            ..Options::default()
        },
    );
    assert_eq!(flat, D::string("new_block[axis=x]{data:1}"));
}

#[test]
fn fixes_only_the_selected_feature_flags_and_appends_removed_flags() {
    let mut level = D::compound([
        (
            "enabled_features",
            D::List(vec![
                D::string("minecraft:bundle"),
                D::string("minecraft:locator_bar"),
            ]),
        ),
        (
            "removed_features",
            D::List(vec![D::string("minecraft:update_1_20")]),
        ),
    ]);
    find("FeatureFlagRemoveFix").unwrap().apply_with(
        Target::LightweightLevel,
        &mut level,
        &Options {
            remove_flags: Some(&["minecraft:bundle"]),
            ..Options::default()
        },
    );
    assert_eq!(
        level.list("enabled_features"),
        &[D::string("minecraft:locator_bar")]
    );
    assert_eq!(
        level.list("removed_features"),
        &[
            D::string("minecraft:update_1_20"),
            D::string("minecraft:bundle")
        ]
    );
}

#[test]
fn converts_gossip_and_horse_armor() {
    let mut villager = D::compound([
        ("id", D::string("minecraft:villager")),
        (
            "Gossips",
            D::List(vec![D::compound([
                ("TargetMost", D::Long(3)),
                ("TargetLeast", D::Long(4)),
                ("Value", D::Int(2)),
            ])]),
        ),
    ]);
    find("GossipUUIDFix")
        .unwrap()
        .apply(Target::Entity, &mut villager);
    assert_eq!(
        villager.list("Gossips"),
        &[D::compound([
            ("Target", D::IntArray(vec![0, 3, 0, 4])),
            ("Value", D::Int(2))
        ])]
    );

    let armor = D::compound([
        ("id", D::string("minecraft:diamond_horse_armor")),
        ("Count", D::Byte(1)),
    ]);
    let mut horse = D::compound([
        ("id", D::string("minecraft:horse")),
        ("ArmorItem", armor.clone()),
        (
            "ArmorItems",
            D::List(vec![D::empty_map(), D::empty_map(), armor.clone()]),
        ),
        ("ArmorDropChances", D::List(vec![D::float(0.0); 4])),
    ]);
    find("HorseBodyArmorItemFix")
        .unwrap()
        .apply(Target::Entity, &mut horse);
    assert_eq!(horse.get("body_armor_item"), Some(&armor));
    assert_eq!(horse.get("body_armor_drop_chance"), Some(&D::float(2.0)));
    assert_eq!(horse.list("ArmorItems"), vec![D::empty_map(); 3].as_slice());
    assert_eq!(
        horse.list("ArmorDropChances").get(2),
        Some(&D::float(0.085))
    );
    assert!(horse.get("ArmorItem").is_none());
}

#[test]
fn handles_invalid_uuids_and_out_of_range_legacy_professions() {
    let mut entity = D::compound([
        ("id", D::string("Zombie")),
        ("UUID", D::string("invalid")),
        ("IsVillager", D::Byte(1)),
        ("VillagerProfession", D::Int(42)),
    ]);
    find("EntityStringUuidFix")
        .unwrap()
        .apply(Target::Entity, &mut entity);
    assert_eq!(entity.get("UUID"), Some(&D::string("invalid")));
    find("EntityZombieVillagerTypeFix").unwrap().apply_with(
        Target::Entity,
        &mut entity,
        &Options {
            zombie_profession: Some(|| 5),
            ..Options::default()
        },
    );
    assert_eq!(entity.get("ZombieType"), Some(&D::Int(5)));
    assert!(entity.get("IsVillager").is_none());
}

#[test]
fn fixes_locks_and_preserves_unrelated_components() {
    let mut components = D::compound([
        ("minecraft:lock", D::string("a\"b\\c")),
        ("minecraft:repair_cost", D::Int(8)),
    ]);
    find("LockComponentPredicateFix")
        .unwrap()
        .apply(Target::DataComponents, &mut components);
    assert_eq!(
        components.get("minecraft:lock"),
        Some(&D::compound([(
            "components",
            D::compound([("minecraft:custom_name", D::string("\"a\\\"b\\\\c\"")),])
        )]))
    );
    components.set(
        "minecraft:lock",
        D::compound([(
            "components",
            D::compound([("minecraft:custom_name", D::string("\"\""))]),
        )]),
    );
    find("InvalidLockComponentFix")
        .unwrap()
        .apply(Target::DataComponents, &mut components);
    assert_eq!(
        components,
        D::compound([("minecraft:repair_cost", D::Int(8))])
    );
}

#[test]
fn level_map_and_position_rules_agree_on_nbt_types() {
    let mut player = D::compound([
        ("SpawnX", D::Int(10)),
        ("SpawnY", D::Long(-10)),
        ("SpawnZ", D::Short(0)),
        ("SpawnForced", D::Byte(1)),
        ("SpawnDimension", D::string("minecraft:the_nether")),
    ]);
    find("InlineBlockPosFormatFix")
        .unwrap()
        .apply(Target::Player, &mut player);
    assert_eq!(
        player,
        D::compound([(
            "respawn",
            D::compound([
                ("pos", D::IntArray(vec![10, -10, 0])),
                ("forced", D::Byte(1)),
                ("dimension", D::string("minecraft:the_nether")),
            ])
        )])
    );
}

#[test]
fn preserves_missing_or_unrelated_fields_in_malformed_chains() {
    let mut stack = D::compound([
        ("id", D::string("stone")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([(
                "CanDestroy",
                D::List(vec![D::string("stone][a=b"), D::string("stone}{a:b")]),
            )]),
        ),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut stack);
    assert_eq!(stack.get("count"), Some(&D::Int(1)));
    let mut chunk = D::compound([(
        "Level",
        D::compound([(
            "Sections",
            D::List(vec![D::compound([
                ("Y", D::Int(i32::MIN)),
                (
                    "Palette",
                    D::List(vec![D::compound([(
                        "Name",
                        D::string("minecraft:oak_leaves"),
                    )])]),
                ),
                ("BlockStates", D::LongArray(vec![])),
            ])]),
        )]),
    )]);
    let original = chunk.clone();
    find("LeavesFix").unwrap().apply(Target::Chunk, &mut chunk);
    assert_eq!(chunk, original);
}

#[test]
fn shulker_box_uses_the_historical_silver_name_and_keeps_color_nbt() {
    let mut stack = D::compound([
        ("id", D::string("minecraft:shulker_box")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([("BlockEntityTag", D::compound([("Color", D::Int(8))]))]),
        ),
    ]);
    find("ItemShulkerBoxColorFix")
        .unwrap()
        .apply(Target::ItemStack, &mut stack);
    assert_eq!(
        stack.get("id"),
        Some(&D::string("minecraft:silver_shulker_box"))
    );
    assert_eq!(
        stack.get("tag").and_then(|tag| tag.get("BlockEntityTag")),
        Some(&D::compound([
            ("Color", D::Int(8)),
            ("id", D::string("minecraft:shulker_box"))
        ])),
    );
}
