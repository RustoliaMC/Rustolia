use std::collections::BTreeSet;

use super::{
    interfaces::{
        AnaloguePowerable, AttachableDirectional, Bisected, BrewingStand, ChiseledBookshelf,
        CopperGolemStatue, CreakingHeart, Directional, FaceAttachable, MultipleFacing, NoteBlock,
        Orientable, Rail, RedstoneWire, Rotatable, SideChaining, Speleothem, Stairs, TrialSpawner,
        Vault, Wall, Waterlogged,
    },
    types::{
        AttachedFace, Axis, ChainPart, CopperGolemStatuePose, CreakingHeartState, Half, Instrument,
        RailShape, RedstoneConnection, StairsShape, TrialSpawnerState, VaultState, WallHeight,
    },
    *,
};

fn digest(lines: impl IntoIterator<Item = String>) -> u64 {
    lines
        .into_iter()
        .flat_map(|line| line.into_bytes().into_iter().chain(*b"\n"))
        .fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
}

fn names(interfaces: &[Interface]) -> String {
    interfaces
        .iter()
        .map(|interface| interface.name())
        .collect::<Vec<_>>()
        .join(",")
}

fn possible_values(kind: PropertyKind) -> Vec<PropertyValue> {
    match kind {
        PropertyKind::Boolean => vec![PropertyValue::Boolean(true), PropertyValue::Boolean(false)],
        PropertyKind::Integer { min, max } => (min..=max).map(PropertyValue::Integer).collect(),
        PropertyKind::Enum(choices) => choices.iter().copied().map(PropertyValue::Enum).collect(),
    }
}

#[test]
fn pinned_class_material_property_and_interface_catalog() {
    let mut materials = BTreeSet::new();
    let mut records = Vec::new();
    let mut property_count = 0;
    let mut integer_count = 0;
    assert_eq!(CLASSES.len(), 193);
    assert_eq!(Interface::ALL.len(), 123);
    for class in CLASSES {
        assert!(std::ptr::eq(class_by_name(class.name).unwrap(), class));
        assert!(class.implements(Interface::BlockData));
        for &interface in class.interfaces {
            assert!(class.implements(interface));
            for &parent in interface.parents() {
                assert!(class.implements(parent));
            }
        }
        records.push(format!(
            "{}\t{}\t{}",
            class.name,
            class.nms_class,
            names(class.interfaces)
        ));
        property_count += class.properties.len();
        integer_count += class
            .properties
            .iter()
            .filter(|property| matches!(property.kind, PropertyKind::Integer { .. }))
            .count();
        assert_eq!(
            class
                .properties
                .iter()
                .map(|property| property.key)
                .collect::<BTreeSet<_>>()
                .len(),
            class.properties.len(),
        );
        let schema = class
            .properties
            .iter()
            .map(|property| {
                assert!(property.kind.accepts(property.default));
                let kind = match property.kind {
                    PropertyKind::Boolean => "BooleanProperty",
                    PropertyKind::Integer { .. } => "IntegerProperty",
                    PropertyKind::Enum(_) => "EnumProperty",
                };
                let domain = possible_values(property.kind)
                    .into_iter()
                    .map(|value| value.to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                format!("{}:{kind}:{domain}", property.key)
            })
            .collect::<Vec<_>>()
            .join(",");
        for &material in class.materials {
            assert!(materials.insert(material), "{material}");
            assert!(std::ptr::eq(class_for_material(material).unwrap(), class));
            let data = CraftBlockData::for_material(material).unwrap();
            assert!(std::ptr::eq(data.class(), class));
            records.push(format!(
                "{material}\t{}\t{schema}",
                data.get_as_string(true)
            ));
        }
    }
    assert_eq!(materials.len(), 884);
    assert_eq!(property_count, 442);
    assert_eq!(integer_count, 62);
    // The metadata and interface fingerprints come from the pinned Java registry and interfaces.
    assert_eq!(digest(records), 0xb37cbaa4aede90dd);
    assert_eq!(
        digest(
            Interface::ALL.iter().map(|interface| {
                format!("{}\t{}", interface.name(), names(interface.parents()))
            })
        ),
        0x5d4cd530aaa9b7d3,
    );
}

#[test]
fn every_property_accepts_its_domain_and_rejects_invalid_values() {
    for class in CLASSES {
        let material = class.materials[0];
        for property in class.properties {
            for value in possible_values(property.kind) {
                let input = format!("{material}[{}={value}]", property.key);
                let mut data = CraftBlockData::parse(&input).unwrap();
                assert_eq!(data.get(property.key), Some(value), "{input}");
                assert_eq!(data.get_as_string(true), input);
                data.set(property.key, value).unwrap();
                assert_eq!(data.get_as_string(true), data.get_as_string(false));
            }
            let invalid = match property.kind {
                PropertyKind::Boolean => {
                    vec![PropertyValue::Integer(0), PropertyValue::Enum("TRUE")]
                }
                PropertyKind::Integer { min, max } => vec![
                    PropertyValue::Integer(min - 1),
                    PropertyValue::Integer(max + 1),
                    PropertyValue::Integer(i32::MIN),
                    PropertyValue::Integer(i32::MAX),
                    PropertyValue::Boolean(false),
                ],
                PropertyKind::Enum(_) => {
                    vec![PropertyValue::Integer(0), PropertyValue::Enum("invalid")]
                }
            };
            for value in invalid {
                let input = format!("{material}[{}={value}]", property.key);
                assert!(
                    matches!(
                        CraftBlockData::parse(&input),
                        Err(BlockDataError::InvalidValue { .. })
                    ),
                    "{input}"
                );

                let mut data = CraftBlockData::parse(material).unwrap();
                assert!(
                    matches!(
                        data.set(property.key, value),
                        Err(BlockDataError::InvalidValue { .. })
                    ),
                    "{input}"
                );
                assert_eq!(data.get(property.key), Some(property.default), "{input}");
                assert_eq!(data.get_as_string(true), material);
            }
        }
    }
}

#[test]
fn all_projected_full_states_match_the_pinned_java_registry() {
    let mut states = Vec::new();
    for class in CLASSES {
        for &material in class.materials {
            let mut combinations = vec![CraftBlockData::for_material(material).unwrap()];
            for property in class.properties {
                let domain = possible_values(property.kind);
                combinations = combinations
                    .into_iter()
                    .flat_map(|state| {
                        domain
                            .iter()
                            .map(|&value| {
                                let mut state = state.clone();
                                state.set(property.key, value).unwrap();
                                state
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect();
            }
            for state in combinations {
                let full = state.get_as_string(false);
                let parsed = CraftBlockData::parse(&full).unwrap();
                assert_eq!(parsed, state, "{full}");
                assert_eq!(parsed.get_as_string(true), full);
                assert!(state.matches(&parsed));
                states.push(full);
            }
        }
    }
    states.sort_unstable();
    assert_eq!(states.len(), 35_321);
    assert_eq!(digest(states), 0x4e92bb6a08029728);
}

// Input, partial serialization, and full serialization from the Java wrapper.
const JAVA_ROUND_TRIPS: &[(&str, &str, &str)] = &[
    (
        "redstone_wire[west=side,power=7,north=up]",
        "minecraft:redstone_wire[west=side,power=7,north=up]",
        "minecraft:redstone_wire[east=none,north=up,power=7,south=none,west=side]",
    ),
    (
        "oak_stairs[waterlogged=true,half=top,shape=inner_left]",
        "minecraft:oak_stairs[waterlogged=true,half=top,shape=inner_left]",
        "minecraft:oak_stairs[facing=north,half=top,shape=inner_left,waterlogged=true]",
    ),
    (
        "cobblestone_wall[west=tall,north=low,up=false]",
        "minecraft:cobblestone_wall[west=tall,north=low,up=false]",
        "minecraft:cobblestone_wall[east=none,north=low,south=none,up=false,waterlogged=false,west=tall]",
    ),
    (
        "trial_spawner[trial_spawner_state=active,ominous=true]",
        "minecraft:trial_spawner[trial_spawner_state=active,ominous=true]",
        "minecraft:trial_spawner[ominous=true,trial_spawner_state=active]",
    ),
    (
        "vault[vault_state=unlocking,facing=east]",
        "minecraft:vault[vault_state=unlocking,facing=east]",
        "minecraft:vault[facing=east,ominous=false,vault_state=unlocking]",
    ),
    (
        "oak_shelf[side_chain=right,powered=true]",
        "minecraft:oak_shelf[side_chain=right,powered=true]",
        "minecraft:oak_shelf[facing=north,powered=true,side_chain=right,waterlogged=false]",
    ),
    (
        "waxed_copper_golem_statue[waterlogged=true,copper_golem_pose=sitting]",
        "minecraft:waxed_copper_golem_statue[waterlogged=true,copper_golem_pose=sitting]",
        "minecraft:waxed_copper_golem_statue[copper_golem_pose=sitting,facing=north,waterlogged=true]",
    ),
    (
        "creaking_heart[natural=true,creaking_heart_state=awake]",
        "minecraft:creaking_heart[natural=true,creaking_heart_state=awake]",
        "minecraft:creaking_heart[axis=y,creaking_heart_state=awake,natural=true]",
    ),
    (
        "chiseled_bookshelf[slot_5_occupied=true,facing=south,slot_0_occupied=true]",
        "minecraft:chiseled_bookshelf[slot_5_occupied=true,facing=south,slot_0_occupied=true]",
        "minecraft:chiseled_bookshelf[facing=south,slot_0_occupied=true,slot_1_occupied=false,slot_2_occupied=false,slot_3_occupied=false,slot_4_occupied=false,slot_5_occupied=true]",
    ),
    (
        "note_block[note=24,instrument=banjo,powered=true]",
        "minecraft:note_block[note=24,instrument=banjo,powered=true]",
        "minecraft:note_block[instrument=banjo,note=24,powered=true]",
    ),
    (
        "redstone_wire[\"power\"='+07',]",
        "minecraft:redstone_wire[power=7]",
        "minecraft:redstone_wire[east=none,north=none,power=7,south=none,west=none]",
    ),
    (
        "redstone_wire[]",
        "minecraft:redstone_wire",
        "minecraft:redstone_wire[east=none,north=none,power=0,south=none,west=none]",
    ),
    (
        ":redstone_wire[power=3]",
        "minecraft:redstone_wire[power=3]",
        "minecraft:redstone_wire[east=none,north=none,power=3,south=none,west=none]",
    ),
];

#[test]
fn pinned_java_partial_serialization_matching_and_merging() {
    for &(input, partial, full) in JAVA_ROUND_TRIPS {
        let parsed = CraftBlockData::parse(input).unwrap();
        let base = CraftBlockData::for_material(parsed.material()).unwrap();
        assert_eq!(parsed.get_as_string(true), partial);
        assert_eq!(parsed.get_as_string(false), full);
        assert_eq!(
            parsed.get_as_string(true),
            parsed.clone().get_as_string(true)
        );
        let merged = base.merge(&parsed).unwrap();
        assert_eq!(merged.get_as_string(true), full);
        assert!(merged.matches(&parsed));
        assert!(parsed.matches(&merged));
        assert_eq!(base.matches(&parsed), base == parsed);
    }
}

#[test]
fn matching_is_directional_and_merge_requires_same_material_and_parsed_values() {
    let base = CraftBlockData::parse("oak_stairs[facing=east,waterlogged=true]").unwrap();
    let subset = CraftBlockData::parse("oak_stairs[waterlogged=true]").unwrap();
    assert!(base.matches(&subset));
    assert!(!subset.matches(&base));

    let patch = CraftBlockData::parse("oak_stairs[shape=outer_left]").unwrap();
    let merged = base.merge(&patch).unwrap();
    assert_eq!(
        merged.get_as_string(true),
        "minecraft:oak_stairs[facing=east,half=bottom,shape=outer_left,waterlogged=true]"
    );
    assert_eq!(
        base.get_as_string(true),
        "minecraft:oak_stairs[facing=east,waterlogged=true]"
    );
    assert!(merged.matches(&patch));
    assert!(!patch.matches(&merged));
    assert_eq!(
        base.merge(&merged),
        Err(BlockDataError::MergeRequiresParsedData)
    );

    let other = CraftBlockData::parse("birch_stairs[waterlogged=true]").unwrap();
    assert_eq!(other.class().name, base.class().name);
    assert!(!base.matches(&other));
    assert!(matches!(
        base.merge(&other),
        Err(BlockDataError::DifferentMaterial { .. })
    ));

    let wildcard = CraftBlockData::parse("oak_stairs").unwrap();
    assert!(base.matches(&wildcard));
    assert_eq!(base.merge(&wildcard).unwrap(), base);
}

#[test]
fn parser_handles_brigadier_tokens_and_rejects_invalid_inputs() {
    for input in [
        "redstone_wire[ power = '٠٧' ]",
        "redstone_wire[power='+07',]",
        "redstone_wire[\u{2003}power=07]",
    ] {
        assert_eq!(
            CraftBlockData::parse(input).unwrap().get_as_string(true),
            "minecraft:redstone_wire[power=7]"
        );
    }
    for input in [
        "",
        " redstone_wire",
        "redstone_wire ",
        "redstone_wire [power=3]",
        "unknown:redstone_wire",
        "minecraft:minecraft:redstone_wire",
        "#redstone_wire",
        "redstone_wire[power=]",
        "redstone_wire[power=3, ]",
        "redstone_wire[power=3,,]",
        "redstone_wire[power=3,power=4]",
        "redstone_wire[power=3",
        "redstone_wire[power=3]x",
        "redstone_wire[power='3]",
        "redstone_wire[power=\"\\3\"]",
        "redstone_wire{data:1}",
        "redstone_wire[power='𝟟']",
        "redstone_wire[power=2147483648]",
        "redstone_wire[does_not_exist=3]",
        "redstone_wire[power=3]\n",
    ] {
        assert!(CraftBlockData::parse(input).is_err(), "{input:?}");
    }
}

#[test]
fn typed_complex_projections_use_java_values_and_property_keys() {
    let mut wire =
        TypedBlockData::<classes::CraftRedstoneWire>::parse("redstone_wire[west=side]").unwrap();
    assert_eq!(wire.get_face(BlockFace::West), Ok(RedstoneConnection::Side));
    assert_eq!(wire.get_maximum_power(), Ok(15));
    wire.set_power(7).unwrap();
    wire.set_face(BlockFace::North, RedstoneConnection::Up)
        .unwrap();
    assert_eq!(
        wire.get_as_string(true),
        "minecraft:redstone_wire[east=none,north=up,power=7,south=none,west=side]"
    );

    let mut stairs = TypedBlockData::<classes::CraftStair>::for_material("oak_stairs").unwrap();
    stairs.set_half(Half::Top).unwrap();
    stairs.set_shape(StairsShape::InnerLeft).unwrap();
    stairs.set_waterlogged(true).unwrap();
    assert_eq!(stairs.get_as_string(false), JAVA_ROUND_TRIPS[1].2);

    let mut wall = TypedBlockData::<classes::CraftWall>::for_material("cobblestone_wall").unwrap();
    wall.set_height(BlockFace::North, WallHeight::Low).unwrap();
    wall.set_height(BlockFace::West, WallHeight::Tall).unwrap();
    wall.set_up(false).unwrap();
    assert_eq!(wall.get_as_string(false), JAVA_ROUND_TRIPS[2].2);

    let mut spawner =
        TypedBlockData::<classes::CraftTrialSpawner>::for_material("trial_spawner").unwrap();
    spawner
        .set_trial_spawner_state(TrialSpawnerState::Active)
        .unwrap();
    spawner.set_ominous(true).unwrap();
    assert_eq!(spawner.get_as_string(false), JAVA_ROUND_TRIPS[3].2);

    let mut vault = TypedBlockData::<classes::CraftVault>::for_material("vault").unwrap();
    vault
        .set_trial_spawner_state(VaultState::Unlocking)
        .unwrap();
    vault.set_facing(BlockFace::East).unwrap();
    assert_eq!(vault.get_as_string(false), JAVA_ROUND_TRIPS[4].2);

    let mut shelf =
        TypedBlockData::<classes::CraftShelf>::parse("oak_shelf[powered=true]").unwrap();
    shelf.set_side_chain(ChainPart::Right).unwrap();
    assert_eq!(shelf.get_as_string(false), JAVA_ROUND_TRIPS[5].2);

    let mut statue = TypedBlockData::<classes::CraftCopperGolemStatue>::for_material(
        "waxed_copper_golem_statue",
    )
    .unwrap();
    statue
        .set_copper_golem_pose(CopperGolemStatuePose::Sitting)
        .unwrap();
    statue.set_waterlogged(true).unwrap();
    assert_eq!(statue.get_as_string(false), JAVA_ROUND_TRIPS[6].2);
    let natural = TypedBlockData::<classes::CraftWeatheringCopperGolemStatue>::for_material(
        "copper_golem_statue",
    )
    .unwrap();
    assert_eq!(
        natural.get_copper_golem_pose(),
        Ok(CopperGolemStatuePose::Standing)
    );

    let mut heart =
        TypedBlockData::<classes::CraftCreakingHeart>::parse("creaking_heart[natural=true]")
            .unwrap();
    heart.set_active(true).unwrap();
    assert_eq!(
        heart.get_creaking_heart_state(),
        Ok(CreakingHeartState::Awake)
    );
    assert_eq!(heart.get_as_string(false), JAVA_ROUND_TRIPS[7].2);

    let mut bookshelf =
        TypedBlockData::<classes::CraftChiseledBookShelf>::for_material("chiseled_bookshelf")
            .unwrap();
    bookshelf.set_facing(BlockFace::South).unwrap();
    bookshelf.set_slot_occupied(0, true).unwrap();
    bookshelf.set_slot_occupied(5, true).unwrap();
    assert_eq!(bookshelf.get_occupied_slots(), [0, 5]);
    assert_eq!(bookshelf.get_as_string(false), JAVA_ROUND_TRIPS[8].2);

    let mut note_block =
        TypedBlockData::<classes::CraftNoteBlock>::parse("note_block[powered=true]").unwrap();
    note_block.set_note(Note::new(24).unwrap()).unwrap();
    note_block.set_instrument(Instrument::Banjo).unwrap();
    assert_eq!(note_block.get_note().unwrap().id(), 24);
    assert_eq!(note_block.get_as_string(false), JAVA_ROUND_TRIPS[9].2);
    note_block.set_instrument(Instrument::BassDrum).unwrap();
    assert_eq!(
        note_block.get("instrument"),
        Some(PropertyValue::Enum("basedrum"))
    );
}

#[test]
fn typed_face_and_enum_domains_enforce_class_specific_restrictions() {
    let mut rail =
        TypedBlockData::<classes::CraftPoweredRail>::for_material("powered_rail").unwrap();
    assert_eq!(rail.get_shapes().unwrap().len(), 6);
    assert!(rail.set_shape(RailShape::NorthEast).is_err());
    rail.set_shape(RailShape::AscendingWest).unwrap();

    let mut button = TypedBlockData::<classes::CraftButton>::for_material("oak_button").unwrap();
    assert_eq!(button.get_attached_block_face(), Ok(BlockFace::South));
    for face in [
        BlockFace::Up,
        BlockFace::Down,
        BlockFace::SouthWest,
        BlockFace::SelfFace,
    ] {
        assert_eq!(
            button.set_facing(face),
            Err(BlockDataError::InvalidFace(face))
        );
    }
    button.set_attached_face(AttachedFace::Ceiling).unwrap();
    assert_eq!(button.get_attached_block_face(), Ok(BlockFace::Up));

    let mut dripstone =
        TypedBlockData::<classes::CraftPointedDripstone>::for_material("pointed_dripstone")
            .unwrap();
    assert_eq!(
        dripstone.get_vertical_directions(),
        Ok(vec![BlockFace::Up, BlockFace::Down])
    );
    assert!(dripstone.set_vertical_direction(BlockFace::North).is_err());

    let mut hopper = TypedBlockData::<classes::CraftHopper>::for_material("hopper").unwrap();
    assert!(hopper.set_facing(BlockFace::Up).is_err());
    hopper.set_facing(BlockFace::Down).unwrap();

    let mut fence = TypedBlockData::<classes::CraftFence>::for_material("oak_fence").unwrap();
    assert_eq!(fence.get_allowed_faces().len(), 4);
    assert!(fence.set_face(BlockFace::Up, true).is_err());
    fence.set_face(BlockFace::East, true).unwrap();
    assert_eq!(fence.get_faces(), [BlockFace::East]);

    let mut wire =
        TypedBlockData::<classes::CraftRedstoneWire>::for_material("redstone_wire").unwrap();
    assert_eq!(wire.get_allowed_faces().len(), 4);
    assert!(wire.get_face(BlockFace::Up).is_err());
    assert!(
        wire.set_face(BlockFace::SelfFace, RedstoneConnection::Up)
            .is_err()
    );
    let mut wall = TypedBlockData::<classes::CraftWall>::for_material("cobblestone_wall").unwrap();
    assert!(wall.set_height(BlockFace::Up, WallHeight::Tall).is_err());

    let mut door = TypedBlockData::<classes::CraftDoor>::for_material("iron_door").unwrap();
    door.set_half(Half::Top).unwrap();
    assert_eq!(door.get("half"), Some(PropertyValue::Enum("upper")));
    assert_eq!(door.get_half(), Ok(Half::Top));

    let heart =
        TypedBlockData::<classes::CraftCreakingHeart>::for_material("creaking_heart").unwrap();
    assert_eq!(heart.get_axis(), Ok(Axis::Y));

    assert!(matches!(
        TypedBlockData::<classes::CraftCopperGolemStatue>::for_material("copper_golem_statue"),
        Err(BlockDataError::WrongClass { .. })
    ));
}

#[test]
fn rotations_and_indexed_properties_check_bounds() {
    let mut banner = TypedBlockData::<classes::CraftBanner>::for_material("white_banner").unwrap();
    let faces = [
        BlockFace::South,
        BlockFace::SouthSouthWest,
        BlockFace::SouthWest,
        BlockFace::WestSouthWest,
        BlockFace::West,
        BlockFace::WestNorthWest,
        BlockFace::NorthWest,
        BlockFace::NorthNorthWest,
        BlockFace::North,
        BlockFace::NorthNorthEast,
        BlockFace::NorthEast,
        BlockFace::EastNorthEast,
        BlockFace::East,
        BlockFace::EastSouthEast,
        BlockFace::SouthEast,
        BlockFace::SouthSouthEast,
    ];
    for (index, face) in faces.into_iter().enumerate() {
        banner.set_rotation(face).unwrap();
        assert_eq!(
            banner.get("rotation"),
            Some(PropertyValue::Integer(index as i32))
        );
        assert_eq!(banner.get_rotation(), Ok(face));
    }
    for face in [BlockFace::Up, BlockFace::Down, BlockFace::SelfFace] {
        assert_eq!(
            banner.set_rotation(face),
            Err(BlockDataError::InvalidFace(face))
        );
    }

    let mut stand =
        TypedBlockData::<classes::CraftBrewingStand>::for_material("brewing_stand").unwrap();
    assert_eq!(stand.get_maximum_bottles(), 3);
    assert!(stand.set_bottle(-1, true).is_err());
    assert!(stand.has_bottle(3).is_err());
    stand.set_bottle(2, true).unwrap();
    assert_eq!(stand.get_bottles(), [2]);

    let mut bookshelf =
        TypedBlockData::<classes::CraftChiseledBookShelf>::for_material("chiseled_bookshelf")
            .unwrap();
    assert_eq!(bookshelf.get_maximum_occupied_slots(), 6);
    assert!(bookshelf.is_slot_occupied(-1).is_err());
    assert!(bookshelf.set_slot_occupied(6, true).is_err());
    assert_eq!(Note::new(-1), Err(BlockDataError::InvalidNote(-1)));
    assert_eq!(Note::new(25), Err(BlockDataError::InvalidNote(25)));
}
