#![allow(deprecated)]

use std::collections::{BTreeMap, BTreeSet};

use super::{values::*, *};

#[test]
fn paper_catalog_and_inheritance() {
    let mut expected = BTreeMap::new();
    let mut packages = BTreeSet::new();
    let mut counts = BTreeMap::new();
    for line in include_str!("paper_sources.tsv").lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let [status, path, parents] = fields.as_slice() else {
            panic!("invalid source row {line:?}");
        };
        *counts.entry(*status).or_insert(0) += 1;
        if path.ends_with("package-info.java") {
            assert!(packages.insert(*path));
        } else {
            let name = path
                .rsplit('/')
                .next()
                .unwrap()
                .strip_suffix(".java")
                .unwrap();
            assert!(
                expected
                    .insert(
                        name,
                        (*path, parents.split_terminator(',').collect::<Vec<_>>())
                    )
                    .is_none()
            );
        }
    }
    assert_eq!(counts, BTreeMap::from([("partial", 20), ("unmapped", 106)]));
    assert_eq!(packages, PACKAGE_SOURCES.iter().copied().collect());
    assert_eq!(Interface::ALL.len(), 124);
    assert_eq!(expected.len(), Interface::ALL.len());

    let mut visited = BTreeSet::new();
    for &interface in Interface::ALL {
        assert!(visited.insert(interface.name()));
        let (path, parents) = &expected[interface.name()];
        assert_eq!(interface.source_file(), *path);
        assert_eq!(
            interface
                .parents()
                .iter()
                .map(|parent| parent.name())
                .collect::<Vec<_>>(),
            *parents
        );

        let mut ancestors = BTreeSet::new();
        let mut pending = vec![interface.name()];
        while let Some(name) = pending.pop() {
            if ancestors.insert(name) {
                pending.extend(expected[name].1.iter().copied());
            }
        }
        assert!(ancestors.contains("BlockData"));
        for &candidate in Interface::ALL {
            assert_eq!(
                interface.extends(candidate),
                ancestors.contains(candidate.name()),
                "{} extends {}",
                interface.name(),
                candidate.name()
            );
        }
    }
}

macro_rules! enum_contract {
    ($ty:path, $($name:literal),+ $(,)?) => {{
        type Value = $ty;
        let names = &[$($name),+];
        assert_eq!(Value::ALL.len(), names.len(), "{}", stringify!($ty));
        for (ordinal, (&variant, &name)) in Value::ALL.iter().zip(names).enumerate() {
            assert_eq!(variant.java_name(), name);
            assert_eq!(variant.ordinal(), ordinal);
            assert_eq!(Value::from_ordinal(ordinal), Some(variant));
            assert_eq!(Value::from_java_name(name), Some(variant));
            assert_eq!(variant.to_string().parse::<Value>().unwrap(), variant);
        }
        assert_eq!(Value::from_ordinal(names.len()), None);
        assert_eq!(Value::from_ordinal(usize::MAX), None);
        assert_eq!(Value::from_java_name("unknown"), None);
        assert!("unknown".parse::<Value>().is_err());
    }};
}

#[test]
fn paper_nested_enum_names_ordinals_and_tokens() {
    enum_contract!(values::bisected::Half, "TOP", "BOTTOM");
    enum_contract!(
        values::face_attachable::AttachedFace,
        "FLOOR",
        "WALL",
        "CEILING"
    );
    enum_contract!(
        values::rail::Shape,
        "NORTH_SOUTH",
        "EAST_WEST",
        "ASCENDING_EAST",
        "ASCENDING_WEST",
        "ASCENDING_NORTH",
        "ASCENDING_SOUTH",
        "SOUTH_EAST",
        "SOUTH_WEST",
        "NORTH_WEST",
        "NORTH_EAST"
    );
    enum_contract!(
        values::side_chaining::ChainPart,
        "UNCONNECTED",
        "RIGHT",
        "CENTER",
        "LEFT"
    );
    enum_contract!(values::bamboo::Leaves, "NONE", "SMALL", "LARGE");
    enum_contract!(values::bed::Part, "HEAD", "FOOT");
    enum_contract!(
        values::bell::Attachment,
        "FLOOR",
        "CEILING",
        "SINGLE_WALL",
        "DOUBLE_WALL"
    );
    enum_contract!(
        values::big_dripleaf::Tilt,
        "NONE",
        "UNSTABLE",
        "PARTIAL",
        "FULL"
    );
    enum_contract!(values::chest::Type, "SINGLE", "LEFT", "RIGHT");
    enum_contract!(values::comparator::Mode, "COMPARE", "SUBTRACT");
    enum_contract!(
        values::copper_golem_statue::Pose,
        "STANDING",
        "SITTING",
        "RUNNING",
        "STAR"
    );
    enum_contract!(
        values::crafter::Orientation,
        "DOWN_EAST",
        "DOWN_NORTH",
        "DOWN_SOUTH",
        "DOWN_WEST",
        "UP_EAST",
        "UP_NORTH",
        "UP_SOUTH",
        "UP_WEST",
        "WEST_UP",
        "EAST_UP",
        "NORTH_UP",
        "SOUTH_UP"
    );
    enum_contract!(
        values::creaking_heart::State,
        "UPROOTED",
        "DORMANT",
        "AWAKE"
    );
    enum_contract!(values::door::Hinge, "LEFT", "RIGHT");
    enum_contract!(
        values::jigsaw::Orientation,
        "DOWN_EAST",
        "DOWN_NORTH",
        "DOWN_SOUTH",
        "DOWN_WEST",
        "UP_EAST",
        "UP_NORTH",
        "UP_SOUTH",
        "UP_WEST",
        "WEST_UP",
        "EAST_UP",
        "NORTH_UP",
        "SOUTH_UP"
    );
    enum_contract!(values::mossy_carpet::Height, "NONE", "LOW", "TALL");
    enum_contract!(
        values::potent_sulfur::State,
        "DRY",
        "WET",
        "DORMANT",
        "ERUPTING",
        "CONTINUOUS"
    );
    enum_contract!(values::redstone_wire::Connection, "UP", "SIDE", "NONE");
    enum_contract!(
        values::sculk_sensor::Phase,
        "INACTIVE",
        "ACTIVE",
        "COOLDOWN"
    );
    enum_contract!(values::slab::Type, "TOP", "BOTTOM", "DOUBLE");
    enum_contract!(
        values::speleothem::Thickness,
        "TIP_MERGE",
        "TIP",
        "FRUSTUM",
        "MIDDLE",
        "BASE"
    );
    enum_contract!(
        values::stairs::Shape,
        "STRAIGHT",
        "INNER_LEFT",
        "INNER_RIGHT",
        "OUTER_LEFT",
        "OUTER_RIGHT"
    );
    enum_contract!(
        values::structure_block::Mode,
        "SAVE",
        "LOAD",
        "CORNER",
        "DATA"
    );
    enum_contract!(values::switch::Face, "FLOOR", "WALL", "CEILING");
    enum_contract!(values::technical_piston::Type, "NORMAL", "STICKY");
    enum_contract!(values::test_block::Mode, "START", "LOG", "FAIL", "ACCEPT");
    enum_contract!(
        values::trial_spawner::State,
        "INACTIVE",
        "WAITING_FOR_PLAYERS",
        "ACTIVE",
        "WAITING_FOR_REWARD_EJECTION",
        "EJECTING_REWARD",
        "COOLDOWN"
    );
    enum_contract!(
        values::vault::State,
        "INACTIVE",
        "ACTIVE",
        "UNLOCKING",
        "EJECTING"
    );
    enum_contract!(values::wall::Height, "NONE", "LOW", "TALL");
}

#[derive(Clone)]
struct Fixture(BlockDataState);

impl BlockData for Fixture {
    type SoundGroup = ();
    type ItemStack = f32;
    type Block = ();
    type Location = ();
    type CollisionShape = ();
    type Color = ();
    type BlockState = BlockDataState;

    fn state(&self) -> &BlockDataState {
        &self.0
    }
    fn state_mut(&mut self) -> &mut BlockDataState {
        &mut self.0
    }
    fn get_sound_group(&self) {}
    fn get_light_emission(&self) -> i32 {
        0
    }
    fn is_occluding(&self) -> bool {
        false
    }
    fn requires_correct_tool_for_drops(&self) -> bool {
        false
    }
    fn is_preferred_tool(&self, _: &f32) -> bool {
        true
    }
    fn get_piston_move_reaction(&self) -> PistonMoveReaction {
        PistonMoveReaction::Move
    }
    fn is_supported(&self, _: &()) -> bool {
        true
    }
    fn is_supported_at(&self, _: &()) -> bool {
        true
    }
    fn is_face_sturdy(&self, _: BlockFace, _: BlockSupport) -> bool {
        false
    }
    fn get_collision_shape(&self, _: &()) {}
    fn get_map_color(&self) {}
    fn get_placement_material(&self) -> &'static str {
        self.get_material()
    }
    fn rotate(&mut self, _: StructureRotation) {}
    fn mirror(&mut self, _: Mirror) {}
    fn create_block_state(&self) -> BlockDataState {
        self.0.clone()
    }
    fn get_destroy_speed_with_enchantments(&self, item: &f32, consider_enchantments: bool) -> f32 {
        if consider_enchantments {
            item + 2.0
        } else {
            *item
        }
    }
    fn is_randomly_ticked(&self) -> bool {
        false
    }
    fn is_replaceable(&self) -> bool {
        false
    }
}

impl Fixture {
    fn default_for(schema: &'static BlockSchema) -> Self {
        Self(BlockDataState::new(schema).unwrap())
    }

    fn parse(schema: &'static BlockSchema, input: &str) -> Self {
        Self(BlockDataState::parse(schema, input).unwrap())
    }
}

macro_rules! impl_traits {
    ($($trait:ident),+ $(,)?) => { $(impl $trait for Fixture {})+ };
}

impl_traits!(
    Ageable,
    AnaloguePowerable,
    AttachableDirectional,
    Bisected,
    BrewingStand,
    CaveVinesPlant,
    ChiseledBookshelf,
    CreakingHeart,
    Directional,
    FaceAttachable,
    FlowerBed,
    Hatchable,
    Lightable,
    MossyCarpet,
    MultipleFacing,
    NoteBlock,
    Orientable,
    PointedDripstone,
    Powerable,
    Rail,
    RedstoneWire,
    Rotatable,
    SculkSensor,
    Segmentable,
    Speleothem,
    Switch,
    TurtleEgg,
    Vault,
    Wall,
    Waterlogged,
);

static CHEST: BlockSchema = BlockSchema {
    material: "minecraft:chest",
    properties: &[
        Property::enumeration("facing", &["north", "south", "east", "west"], "north")
            .with_shared_key("horizontal_facing"),
        Property::enumeration("type", &["single", "left", "right"], "single"),
        Property::boolean("waterlogged", false).with_shared_key("waterlogged"),
    ],
};

static FURNACE: BlockSchema = BlockSchema {
    material: "minecraft:furnace",
    properties: &[
        Property::enumeration("facing", &["north", "south", "east", "west"], "north")
            .with_shared_key("horizontal_facing"),
        Property::boolean("lit", false),
    ],
};

#[test]
fn serialization_clone_merge_and_directional_matching() {
    let parsed = Fixture::parse(&CHEST, "chest[waterlogged=true]");
    let mut explicit = Fixture::default_for(&CHEST);
    assert_eq!(explicit.get_material(), "minecraft:chest");
    assert_eq!(
        explicit.get_as_string(),
        "minecraft:chest[facing=north,type=single,waterlogged=false]"
    );
    assert_eq!(
        explicit.get_as_string_with_options(true),
        explicit.get_as_string()
    );
    assert_eq!(
        parsed.get_as_string_with_options(true),
        "minecraft:chest[waterlogged=true]"
    );
    assert_eq!(
        parsed.get_as_string(),
        "minecraft:chest[facing=north,type=single,waterlogged=true]"
    );

    explicit.set_facing(BlockFace::East).unwrap();
    let merged = explicit.merge(&parsed).unwrap();
    assert_eq!(merged.get_facing(), Ok(BlockFace::East));
    assert_eq!(merged.is_waterlogged(), Ok(true));
    assert_eq!(explicit.is_waterlogged(), Ok(false));
    assert_eq!(
        merged.get_as_string_with_options(true),
        merged.get_as_string()
    );
    assert!(merged.matches(Some(&parsed)));
    assert!(!parsed.matches(Some(&merged)));
    assert!(!merged.matches(None::<&Fixture>));
    assert!(merged.matches(Some(&merged.clone_data())));

    let mut modified = parsed.clone_data();
    assert_eq!(
        modified.get_as_string_with_options(true),
        parsed.get_as_string_with_options(true)
    );
    modified.set_waterlogged(true).unwrap();
    assert!(matches!(
        explicit.merge(&modified),
        Err(BlockDataError::MergeRequiresParsedData)
    ));
    let other_material = Fixture::parse(&FURNACE, "furnace");
    assert!(matches!(
        explicit.merge(&other_material),
        Err(BlockDataError::DifferentMaterial { .. })
    ));
    assert!(!merged.matches(Some(&other_material)));
    let empty = Fixture::parse(&CHEST, "chest[]");
    assert!(merged.matches(Some(&empty)));
    assert_eq!(empty.get_as_string_with_options(true), "minecraft:chest");
}

#[test]
fn copy_to_uses_shared_property_definitions_and_keeps_other_properties() {
    let source = Fixture::parse(&CHEST, "chest[facing=west,waterlogged=true]");
    let mut target = Fixture::parse(&FURNACE, "furnace[lit=true]");
    source.copy_to(&mut target);
    assert_eq!(target.get_facing(), Ok(BlockFace::West));
    assert_eq!(target.is_lit(), Ok(true));
    assert_eq!(
        target.is_waterlogged(),
        Err(BlockDataError::UnknownProperty("waterlogged".into()))
    );
    assert_eq!(
        target.get_as_string_with_options(true),
        target.get_as_string()
    );

    static UNRELATED: BlockSchema = BlockSchema {
        material: "fixture:unrelated",
        properties: &[Property::boolean("waterlogged", false)],
    };
    let mut unrelated = Fixture::default_for(&UNRELATED);
    source.copy_to(&mut unrelated);
    assert_eq!(unrelated.is_waterlogged(), Ok(false));

    let mut same = Fixture::default_for(&CHEST);
    source.copy_to(&mut same);
    assert_eq!(same.state(), source.state());
    assert_eq!(
        source.get_as_string_with_options(true),
        "minecraft:chest[facing=west,waterlogged=true]"
    );
}

#[test]
fn parser_handles_paper_syntax_and_validation() {
    let parsed = Fixture::parse(&CHEST, ":chest[ 'type' = \"left\", facing = west,]");
    assert_eq!(
        parsed.get_as_string_with_options(true),
        "minecraft:chest[type=left,facing=west]"
    );
    assert!(matches!(
        BlockDataState::parse(&CHEST, "minecraft:chest[type=left,type=right]"),
        Err(BlockDataError::DuplicateProperty("type"))
    ));
    assert!(matches!(
        BlockDataState::parse(&CHEST, "chest[unknown=true]"),
        Err(BlockDataError::UnknownProperty(_))
    ));
    assert!(matches!(
        BlockDataState::parse(&CHEST, "chest[waterlogged=TRUE]"),
        Err(BlockDataError::InvalidValue {
            property: "waterlogged",
            ..
        })
    ));
    for input in [
        "chest[",
        "chest[] trailing",
        "chest[type=left, ]",
        "chest[type='left]",
        "chest[type left]",
    ] {
        assert!(BlockDataState::parse(&CHEST, input).is_err(), "{input}");
    }
    static INVALID: BlockSchema = BlockSchema {
        material: "minecraft:invalid",
        properties: &[Property::integer("age", 1, 3, 0)],
    };
    static DUPLICATE: BlockSchema = BlockSchema {
        material: "minecraft:invalid",
        properties: &[
            Property::boolean("open", true),
            Property::boolean("open", false),
        ],
    };
    assert!(matches!(
        BlockDataState::new(&INVALID),
        Err(BlockDataError::InvalidSchema("age"))
    ));
    assert!(matches!(
        BlockDataState::new(&DUPLICATE),
        Err(BlockDataError::InvalidSchema("open"))
    ));
}

#[test]
fn range_bounds_are_material_specific_and_failed_writes_are_atomic() {
    static LITTER: BlockSchema = BlockSchema {
        material: "minecraft:leaf_litter",
        properties: &[Property::integer("segment_amount", 1, 4, 1)],
    };
    let mut litter = Fixture::parse(&LITTER, "leaf_litter[segment_amount=\"٢\"]");
    assert_eq!(litter.get_minimum_segment_amount(), Ok(1));
    assert_eq!(litter.get_maximum_segment_amount(), Ok(4));
    for amount in [i32::MIN, 0, 5, i32::MAX] {
        assert!(matches!(
            litter.set_segment_amount(amount),
            Err(BlockDataError::InvalidValue { .. })
        ));
    }
    assert_eq!(litter.get_segment_amount(), Ok(2));
    assert_eq!(
        litter.get_as_string_with_options(true),
        "minecraft:leaf_litter[segment_amount=2]"
    );
    assert!(litter.set_segment_amount(4).is_ok());
    assert!(litter.set_segment_amount(1).is_ok());
    assert!(BlockDataState::parse(&LITTER, "leaf_litter[segment_amount=2147483648]").is_err());

    static EGGS: BlockSchema = BlockSchema {
        material: "minecraft:turtle_egg",
        properties: &[
            Property::integer("eggs", 1, 4, 1),
            Property::integer("hatch", 0, 2, 0),
        ],
    };
    let mut eggs = Fixture::default_for(&EGGS);
    assert_eq!(eggs.get_minimum_eggs(), Ok(1));
    assert_eq!(eggs.get_maximum_eggs(), Ok(4));
    assert_eq!(eggs.get_maximum_hatch(), Ok(2));
    assert_eq!(eggs.set_hatch(2), Ok(()));
    assert!(eggs.set_hatch(3).is_err());
    assert!(eggs.set_eggs(0).is_err());
    assert_eq!(eggs.get_hatch(), Ok(2));
}

#[test]
fn facing_choices_rotation_and_face_properties() {
    let mut chest = Fixture::default_for(&CHEST);
    assert_eq!(
        Directional::get_faces(&chest).unwrap(),
        BTreeSet::from([
            BlockFace::North,
            BlockFace::South,
            BlockFace::East,
            BlockFace::West,
        ])
    );
    assert_eq!(
        chest.set_facing(BlockFace::Up),
        Err(BlockDataError::InvalidFace(BlockFace::Up))
    );

    static VINE: BlockSchema = BlockSchema {
        material: "minecraft:vine",
        properties: &[
            Property::boolean("north", false),
            Property::boolean("up", true),
        ],
    };
    let mut vine = Fixture::default_for(&VINE);
    assert_eq!(
        MultipleFacing::get_allowed_faces(&vine),
        BTreeSet::from([BlockFace::North, BlockFace::Up])
    );
    assert_eq!(
        MultipleFacing::get_faces(&vine),
        BTreeSet::from([BlockFace::Up])
    );
    MultipleFacing::set_face(&mut vine, BlockFace::North, true).unwrap();
    assert!(vine.has_face(BlockFace::North).unwrap());
    assert_eq!(
        vine.has_face(BlockFace::East),
        Err(BlockDataError::InvalidFace(BlockFace::East))
    );

    static WIRE: BlockSchema = BlockSchema {
        material: "minecraft:redstone_wire",
        properties: &[Property::enumeration(
            "north",
            &["none", "side", "up"],
            "none",
        )],
    };
    let mut wire = Fixture::default_for(&WIRE);
    assert_eq!(
        RedstoneWire::get_allowed_faces(&wire),
        BTreeSet::from([BlockFace::North])
    );
    RedstoneWire::set_face(&mut wire, BlockFace::North, RedstoneConnection::Up).unwrap();
    assert_eq!(
        RedstoneWire::get_face(&wire, BlockFace::North),
        Ok(RedstoneConnection::Up)
    );
    assert_eq!(
        RedstoneWire::get_face(&wire, BlockFace::Up),
        Err(BlockDataError::InvalidFace(BlockFace::Up))
    );

    static SIGN: BlockSchema = BlockSchema {
        material: "minecraft:oak_sign",
        properties: &[Property::integer("rotation", 0, 15, 0)],
    };
    let mut sign = Fixture::default_for(&SIGN);
    assert_eq!(sign.get_rotation(), Ok(BlockFace::South));
    for &face in BlockFace::ALL {
        if matches!(face, BlockFace::Up | BlockFace::Down | BlockFace::SelfFace) {
            assert_eq!(
                sign.set_rotation(face),
                Err(BlockDataError::InvalidFace(face))
            );
        } else {
            sign.set_rotation(face).unwrap();
            assert_eq!(sign.get_rotation(), Ok(face));
        }
        assert_eq!(face.opposite().opposite(), face);
    }
    sign.set_rotation(BlockFace::North).unwrap();
    assert_eq!(sign.0.get("rotation"), Ok(PropertyValue::Integer(8)));
}

#[test]
fn enum_setters_enforce_material_domains_and_serialized_aliases() {
    static RAIL: BlockSchema = BlockSchema {
        material: "minecraft:powered_rail",
        properties: &[Property::enumeration(
            "shape",
            &["north_south", "east_west"],
            "north_south",
        )],
    };
    let mut rail = Fixture::default_for(&RAIL);
    assert_eq!(
        rail.get_shapes(),
        Ok(BTreeSet::from([RailShape::NorthSouth, RailShape::EastWest]))
    );
    assert_eq!(rail.set_shape(RailShape::EastWest), Ok(()));
    assert!(rail.set_shape(RailShape::NorthEast).is_err());
    assert_eq!(rail.get_shape(), Ok(RailShape::EastWest));

    static DOOR: BlockSchema = BlockSchema {
        material: "minecraft:oak_door",
        properties: &[Property::enumeration("half", &["upper", "lower"], "lower")],
    };
    let mut door = Fixture::default_for(&DOOR);
    assert_eq!(door.get_half(), Ok(Half::Bottom));
    assert_eq!(door.set_half(Half::Top), Ok(()));
    assert_eq!(door.get_as_string(), "minecraft:oak_door[half=upper]");
    assert!("upper".parse::<Half>().is_ok());
    assert!(BlockDataState::parse(&DOOR, "oak_door[half=top]").is_err());

    static NOTE: BlockSchema = BlockSchema {
        material: "minecraft:note_block",
        properties: &[
            Property::enumeration("instrument", &["harp", "snare", "trumpet_oxidized"], "harp"),
            Property::integer("note", 0, 24, 0),
        ],
    };
    let mut note = Fixture::default_for(&NOTE);
    assert_eq!(note.get_instrument(), Ok(Instrument::Piano));
    note.set_instrument(Instrument::TrumpetOxidized).unwrap();
    assert_eq!(note.get_instrument(), Ok(Instrument::TrumpetOxidized));
    assert_eq!(
        Instrument::from_java_name("SNARE_DRUM"),
        Some("snare".parse().unwrap())
    );
    assert_eq!(note.get_note().unwrap().id(), 0);
    note.set_note(Note::new(24).unwrap()).unwrap();
    assert!((note.get_note().unwrap().pitch() - 2.0).abs() < f32::EPSILON);
    assert!(Note::new(24).unwrap().sharped().is_err());
    assert!(Note::new(0).unwrap().flattened().is_err());
    assert_eq!(
        Note::new(i32::MIN),
        Err(BlockDataError::InvalidNote(i32::MIN))
    );
    assert_eq!(
        Note::new(i32::MAX),
        Err(BlockDataError::InvalidNote(i32::MAX))
    );
}

#[test]
fn slot_and_bottle_indices_check_both_bounds() {
    static BREWER: BlockSchema = BlockSchema {
        material: "minecraft:brewing_stand",
        properties: &[
            Property::boolean("has_bottle_0", false),
            Property::boolean("has_bottle_1", false),
            Property::boolean("has_bottle_2", false),
        ],
    };
    let mut brewer = Fixture::default_for(&BREWER);
    assert_eq!(brewer.get_maximum_bottles(), 3);
    brewer.set_bottle(0, true).unwrap();
    brewer.set_bottle(2, true).unwrap();
    assert_eq!(brewer.get_bottles(), Ok(BTreeSet::from([0, 2])));
    for index in [i32::MIN, -1, 3, i32::MAX] {
        assert_eq!(
            brewer.has_bottle(index),
            Err(BlockDataError::InvalidIndex { index, count: 3 })
        );
        assert!(brewer.set_bottle(index, true).is_err());
    }

    static SHELF: BlockSchema = BlockSchema {
        material: "minecraft:chiseled_bookshelf",
        properties: &[
            Property::boolean("slot_0_occupied", false),
            Property::boolean("slot_1_occupied", false),
            Property::boolean("slot_2_occupied", false),
            Property::boolean("slot_3_occupied", false),
            Property::boolean("slot_4_occupied", false),
            Property::boolean("slot_5_occupied", false),
        ],
    };
    let mut shelf = Fixture::default_for(&SHELF);
    assert_eq!(shelf.get_maximum_occupied_slots(), 6);
    shelf.set_slot_occupied(5, true).unwrap();
    assert_eq!(shelf.get_occupied_slots(), Ok(BTreeSet::from([5])));
    for index in [i32::MIN, -1, 6, i32::MAX] {
        assert_eq!(
            shelf.is_slot_occupied(index),
            Err(BlockDataError::InvalidIndex { index, count: 6 })
        );
        assert!(shelf.set_slot_occupied(index, true).is_err());
    }
}

#[test]
fn attached_face_default_and_legacy_switch_conversion() {
    static LEVER: BlockSchema = BlockSchema {
        material: "minecraft:lever",
        properties: &[
            Property::enumeration("face", &["floor", "wall", "ceiling"], "floor"),
            Property::enumeration("facing", &["north", "south", "east", "west"], "north"),
        ],
    };
    let mut lever = Fixture::default_for(&LEVER);
    assert_eq!(lever.get_attached_block_face(), Ok(BlockFace::Down));
    assert_eq!(Switch::get_face(&lever), Ok(SwitchFace::Floor));
    Switch::set_face(&mut lever, SwitchFace::Ceiling).unwrap();
    assert_eq!(lever.get_attached_block_face(), Ok(BlockFace::Up));
    lever.set_attached_face(AttachedFace::Wall).unwrap();
    for face in [
        BlockFace::North,
        BlockFace::South,
        BlockFace::East,
        BlockFace::West,
    ] {
        lever.set_facing(face).unwrap();
        assert_eq!(lever.get_attached_block_face(), Ok(face.opposite()));
        assert_eq!(Switch::get_face(&lever), Ok(SwitchFace::Wall));
    }
}

#[test]
fn legacy_state_defaults_and_destroy_speed_delegate() {
    static HEART: BlockSchema = BlockSchema {
        material: "minecraft:creaking_heart",
        properties: &[Property::enumeration(
            "creaking_heart_state",
            &["uprooted", "dormant", "awake"],
            "dormant",
        )],
    };
    let mut heart = Fixture::default_for(&HEART);
    assert_eq!(heart.is_active(), Ok(true));
    heart.set_active(false).unwrap();
    assert_eq!(
        heart.get_creaking_heart_state(),
        Ok(CreakingHeartState::Uprooted)
    );
    assert_eq!(heart.is_active(), Ok(false));
    heart.set_active(true).unwrap();
    assert_eq!(
        heart.get_creaking_heart_state(),
        Ok(CreakingHeartState::Awake)
    );

    static SENSOR: BlockSchema = BlockSchema {
        material: "minecraft:sculk_sensor",
        properties: &[Property::enumeration(
            "sculk_sensor_phase",
            &["inactive", "active", "cooldown"],
            "inactive",
        )],
    };
    let mut sensor = Fixture::default_for(&SENSOR);
    sensor.set_phase(SculkSensorPhase::Cooldown).unwrap();
    assert_eq!(
        sensor.get_sculk_sensor_phase(),
        Ok(SculkSensorPhase::Cooldown)
    );
    sensor
        .set_sculk_sensor_phase(SculkSensorPhase::Active)
        .unwrap();
    assert_eq!(sensor.get_phase(), Ok(SculkSensorPhase::Active));

    static VAULT: BlockSchema = BlockSchema {
        material: "minecraft:vault",
        properties: &[Property::enumeration(
            "vault_state",
            &["inactive", "active", "unlocking", "ejecting"],
            "inactive",
        )],
    };
    let mut vault = Fixture::default_for(&VAULT);
    vault
        .set_trial_spawner_state(VaultState::Unlocking)
        .unwrap();
    assert_eq!(vault.get_vault_state(), Ok(VaultState::Unlocking));
    vault.set_vault_state(VaultState::Ejecting).unwrap();
    assert_eq!(vault.get_trial_spawner_state(), Ok(VaultState::Ejecting));

    static VINES: BlockSchema = BlockSchema {
        material: "minecraft:cave_vines_plant",
        properties: &[Property::boolean("berries", false)],
    };
    let mut vines = Fixture::default_for(&VINES);
    assert_eq!(vines.has_berries(), Ok(false));
    vines.set_berries(true).unwrap();
    assert_eq!(vines.is_berries(), Ok(true));
    assert_eq!(vines.get_destroy_speed(&3.0), 3.0);
    assert_eq!(vines.get_destroy_speed_with_enchantments(&3.0, true), 5.0);
}

#[test]
fn vertical_direction_axis_and_wall_faces_are_scoped_to_their_property() {
    static SPELEOTHEM: BlockSchema = BlockSchema {
        material: "minecraft:pointed_dripstone",
        properties: &[
            Property::enumeration(
                "thickness",
                &["tip_merge", "tip", "frustum", "middle", "base"],
                "tip",
            ),
            Property::enumeration("vertical_direction", &["up", "down"], "up"),
            Property::boolean("waterlogged", false),
        ],
    };
    let mut spike = Fixture::default_for(&SPELEOTHEM);
    assert_eq!(
        spike.get_vertical_directions(),
        Ok(BTreeSet::from([BlockFace::Up, BlockFace::Down]))
    );
    assert_eq!(
        spike.set_vertical_direction(BlockFace::North),
        Err(BlockDataError::InvalidFace(BlockFace::North))
    );
    spike.set_vertical_direction(BlockFace::Down).unwrap();
    spike
        .set_thickness(values::pointed_dripstone::Thickness::TipMerge)
        .unwrap();
    assert_eq!(spike.get_thickness(), Ok(SpeleothemThickness::TipMerge));

    static NETHER_PORTAL: BlockSchema = BlockSchema {
        material: "minecraft:nether_portal",
        properties: &[Property::enumeration("axis", &["x", "z"], "x")],
    };
    let mut portal = Fixture::default_for(&NETHER_PORTAL);
    assert_eq!(portal.get_axes(), Ok(BTreeSet::from([Axis::X, Axis::Z])));
    assert!(portal.set_axis(Axis::Y).is_err());
    portal.set_axis(Axis::Z).unwrap();
    assert_eq!(portal.get_axis(), Ok(Axis::Z));

    static CARPET: BlockSchema = BlockSchema {
        material: "minecraft:pale_moss_carpet",
        properties: &[
            Property::boolean("bottom", true),
            Property::enumeration("north", &["none", "low", "tall"], "none"),
        ],
    };
    let mut carpet = Fixture::default_for(&CARPET);
    let height: values::mossy_carpet::Height = WallHeight::Tall;
    MossyCarpet::set_height(&mut carpet, BlockFace::North, height).unwrap();
    assert_eq!(
        MossyCarpet::get_height(&carpet, BlockFace::North),
        Ok(WallHeight::Tall)
    );
    assert_eq!(
        MossyCarpet::get_height(&carpet, BlockFace::Down),
        Err(BlockDataError::InvalidFace(BlockFace::Down))
    );
    assert!(carpet.is_bottom().unwrap());

    static WALL: BlockSchema = BlockSchema {
        material: "minecraft:cobblestone_wall",
        properties: &[
            Property::enumeration("north", &["none", "low", "tall"], "none"),
            Property::boolean("up", true),
        ],
    };
    let mut wall = Fixture::default_for(&WALL);
    assert!(wall.is_up().unwrap());
    assert_eq!(
        Wall::get_height(&wall, BlockFace::Up),
        Err(BlockDataError::InvalidFace(BlockFace::Up))
    );
    Wall::set_height(&mut wall, BlockFace::North, WallHeight::Low).unwrap();
    assert_eq!(
        Wall::get_height(&wall, BlockFace::North),
        Ok(WallHeight::Low)
    );
}
