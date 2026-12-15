use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use serde_json::json;

use crate::block_state::block_set::{
    BlockSetType, BlockSoundType, PressurePlateSensitivity, WoodType,
};
use crate::block_state::block_state_properties as props;
use crate::block_state::enums::*;
use crate::block_state::pattern::{
    BlockInWorld, BlockPatternBuilder, PatternError, PatternWorld, translate_and_rotate,
};
use crate::block_state::piston_math::PistonMath;
use crate::block_state::predicate::{BlockPredicate, BlockStatePredicate};
use crate::block_state::property::{
    BooleanProperty, EnumProperty, EnumValue, IntegerProperty, PropertyError,
};
use crate::block_state::solid_debugger::{Reason, SolidDebugger};
use crate::block_state::sounds::*;
use crate::block_state::state_definition::{DefinitionError, StateDefinition, decode_state};
use crate::block_state::state_holder::StateError;
use crate::phys::{Aabb, BlockPos, Direction};
use crate::random::{LegacyPositionalRandomFactory, LegacyRandomSource, RandomSource};
use crate::registry::BlockState;

#[test]
fn cartesian_order_factory_and_neighbor_transitions() {
    let flag = BooleanProperty::create("active");
    let level = IntegerProperty::create("level", 1, 3).unwrap();
    let mut builder = StateDefinition::builder("minecraft:test");
    builder.add(&level).unwrap().add(&flag).unwrap();
    let definition = builder
        .create_with(|_, values| values[1].1.to_owned())
        .unwrap();

    assert_eq!(
        definition
            .possible_states()
            .map(|state| (state.value(&flag).unwrap(), state.value(&level).unwrap()))
            .collect::<Vec<_>>(),
        [
            (true, 1),
            (true, 2),
            (true, 3),
            (false, 1),
            (false, 2),
            (false, 3)
        ]
    );
    let start = definition.any();
    assert_eq!(start.data(), "1");
    assert_eq!(start.to_string(), "minecraft:test[active=true,level=1]");
    assert_eq!(
        start
            .neighbors(level.key())
            .unwrap()
            .map(|s| s.index())
            .collect::<Vec<_>>(),
        [0, 1, 2]
    );
    for state in definition.possible_states() {
        let after = state.cycle(flag.key()).unwrap();
        assert_eq!(after.value(&flag).unwrap(), !state.value(&flag).unwrap());
        assert_eq!(after.value(&level), state.value(&level));
        assert_eq!(after.cycle(flag.key()).unwrap(), state);
        let end = state.set_value(&level, 3).unwrap();
        assert_eq!(end.data(), "3");
        assert_eq!(end.cycle(level.key()).unwrap().value(&level), Ok(1));
    }
    let other = BooleanProperty::create("active");
    assert_eq!(start.value(&other), Err(StateError::MissingProperty));
    assert!(!start.has_property(other.key()));
    assert!(start.value_or(&other, true));
    assert_eq!(start.try_set_value(Some(&other), false), Ok(start));
    assert_eq!(start.try_set_value::<bool>(None, false), Ok(start));
    assert_eq!(
        start.try_set_value(Some(&level), 0),
        Err(StateError::InvalidValue)
    );
    assert_eq!(start.set_value(&flag.clone(), true), Ok(start));
    assert_eq!(start.parse_value(level.key(), "+０3").unwrap().data(), "3");

    let singleton = StateDefinition::builder("minecraft:air").create().unwrap();
    assert_eq!(singleton.possible_states().len(), 1);
    assert_eq!(singleton.any().to_string(), "minecraft:air");
    assert!(singleton.is_singleton_state());
    assert_ne!(
        singleton.any(),
        StateDefinition::builder("minecraft:air")
            .create()
            .unwrap()
            .any()
    );
}

#[test]
fn definitions_validate_names_values_and_identity() {
    let mut b = StateDefinition::builder("minecraft:test");
    assert_eq!(
        b.add(&BooleanProperty::create("Bad")).unwrap_err(),
        DefinitionError::InvalidPropertyName("Bad".into())
    );
    assert_eq!(
        b.add(&BooleanProperty::create("")).unwrap_err(),
        DefinitionError::InvalidPropertyName("".into())
    );
    let flag = BooleanProperty::create("flag");
    b.add(&flag).unwrap();
    assert_eq!(
        b.add(&BooleanProperty::create("flag")).unwrap_err(),
        DefinitionError::DuplicateProperty("flag".into())
    );
    assert_eq!(
        IntegerProperty::create("age", 1, 1),
        Err(PropertyError::InvalidIntegerRange)
    );
    assert_eq!(
        IntegerProperty::create("age", -1, 2),
        Err(PropertyError::InvalidIntegerRange)
    );
    assert_eq!(
        EnumProperty::<Half>::with_values("half", []),
        Err(PropertyError::EmptyEnum)
    );
    assert_eq!(
        EnumProperty::with_values("half", [Half::Top, Half::Top]),
        Err(PropertyError::DuplicateValueName)
    );
    let singleton = EnumProperty::with_values("half", [Half::Top]).unwrap();
    assert_eq!(
        b.add(&singleton).unwrap_err(),
        DefinitionError::TooFewValues("half".into())
    );

    #[derive(Clone, Copy, Eq, PartialEq)]
    enum Bad {
        Fine,
        Invalid,
    }
    impl EnumValue for Bad {
        const ALL: &'static [Self] = &[Self::Fine, Self::Invalid];
        fn serialized_name(self) -> &'static str {
            match self {
                Self::Fine => "fine",
                Self::Invalid => "no-dash",
            }
        }
    }
    assert_eq!(
        b.add(&EnumProperty::<Bad>::create("enum").unwrap())
            .unwrap_err(),
        DefinitionError::InvalidValueName {
            property: "enum".into(),
            value: "no-dash".into()
        }
    );
}

#[test]
fn state_map_codec_uses_owner_default_and_strings() {
    let mut builder = StateDefinition::builder("minecraft:cauldron");
    builder
        .add(&props::LEVEL_CAULDRON)
        .unwrap()
        .add(&props::WATERLOGGED)
        .unwrap();
    let mut states = builder.create().unwrap();
    states.set_default(3).unwrap();
    assert_eq!(
        states
            .default_state()
            .serialized_values()
            .collect::<Vec<_>>(),
        [("level", "2"), ("waterlogged", "false")]
    );

    let raw = json!({"id": "minecraft:cauldron", "properties": {"level": "+03", "waterlogged": true, "ignored": "yes"}});
    let resolve =
        |id: &serde_json::Value| (id.as_str() == Some("minecraft:cauldron")).then_some(&states);
    let parsed = decode_state(raw.as_object().unwrap(), resolve).unwrap();
    assert_eq!(parsed.value(&props::LEVEL_CAULDRON), Ok(3));
    assert_eq!(parsed.value(&props::WATERLOGGED), Ok(false));
    let encoded = parsed.encode_state(|owner| json!(owner));
    assert_eq!(
        json!(encoded),
        json!({"id": "minecraft:cauldron", "properties": {"level": "3", "waterlogged": "false"}})
    );
    for properties in [json!(null), json!([]), json!({"level": "4"})] {
        let raw = json!({"id": "minecraft:cauldron", "properties": properties});
        assert_eq!(
            decode_state(raw.as_object().unwrap(), resolve),
            Some(states.default_state())
        );
    }

    let plain = StateDefinition::builder("minecraft:air").create().unwrap();
    assert_eq!(
        json!(plain.any().encode_state(|owner| json!(owner))),
        json!({"id": "minecraft:air"})
    );
}

#[test]
fn all_nineteen_enum_domains_round_trip_in_declaration_order() {
    fn domain<T: EnumValue>(expected: &[&str]) {
        let property = EnumProperty::<T>::create("test").unwrap();
        assert_eq!(property.key().value_names(), expected);
        for (index, &name) in expected.iter().enumerate() {
            let value = property.parse(name).unwrap();
            assert_eq!(property.internal_index(value), Some(index));
            assert_eq!(property.value(value).unwrap().value_name(), name);
            assert_eq!(
                property.value(value).unwrap().to_string(),
                format!("test={name}")
            );
            assert!(property.parse(&name.to_ascii_uppercase()).is_none());
        }
    }

    domain::<AttachFace>(&["floor", "wall", "ceiling"]);
    domain::<BambooLeaves>(&["none", "small", "large"]);
    domain::<BellAttachType>(&["floor", "ceiling", "single_wall", "double_wall"]);
    domain::<ChestType>(&["single", "left", "right"]);
    domain::<ComparatorMode>(&["compare", "subtract"]);
    domain::<CreakingHeartState>(&["uprooted", "dormant", "awake"]);
    domain::<DoorHingeSide>(&["left", "right"]);
    domain::<DoubleBlockHalf>(&["upper", "lower"]);
    domain::<Half>(&["top", "bottom"]);
    domain::<PistonType>(&["normal", "sticky"]);
    domain::<RailShape>(&[
        "north_south",
        "east_west",
        "ascending_east",
        "ascending_west",
        "ascending_north",
        "ascending_south",
        "south_east",
        "south_west",
        "north_west",
        "north_east",
    ]);
    domain::<RedstoneSide>(&["up", "side", "none"]);
    domain::<SlabType>(&["top", "bottom", "double"]);
    domain::<SpeleothemThickness>(&["tip_merge", "tip", "frustum", "middle", "base"]);
    domain::<StairsShape>(&[
        "straight",
        "inner_left",
        "inner_right",
        "outer_left",
        "outer_right",
    ]);
    domain::<StructureMode>(&["save", "load", "corner", "data"]);
    domain::<TestBlockMode>(&["start", "log", "fail", "accept"]);
    domain::<Tilt>(&["none", "unstable", "partial", "full"]);
    domain::<WallSide>(&["none", "low", "tall"]);

    assert_eq!(ChestType::Left.opposite(), ChestType::Right);
    assert_eq!(ChestType::Left.to_string(), "LEFT");
    assert_eq!(ChestType::Left.serialized_name(), "left");
    assert_eq!(DoubleBlockHalf::Upper.direction_to_other(), Direction::Down);
    assert_eq!(DoubleBlockHalf::Upper.other_half(), DoubleBlockHalf::Lower);
    assert!(RailShape::AscendingEast.is_slope());
    assert!(RailShape::NorthEast.is_curve());
    assert!(RedstoneSide::Up.is_connected());
    assert!(!RedstoneSide::None.is_connected());
    assert!(!Tilt::Unstable.causes_vibration());
    assert!(Tilt::None.causes_vibration());
    assert_eq!(
        StructureMode::from_legacy_name("CORNER"),
        Some(StructureMode::Corner)
    );
    assert_eq!(StructureMode::from_legacy_name("corner"), None);
    assert_eq!(
        StructureMode::Corner.display_key(),
        "structure_block.mode_info.corner"
    );
    assert_eq!(
        TestBlockMode::Accept.detailed_message_key(),
        "test_block.mode_info.accept"
    );
    let mut bytes = Vec::new();
    TestBlockMode::Fail.write_stream(&mut bytes);
    assert_eq!(bytes, [2]);
    assert_eq!(
        TestBlockMode::read_stream(&mut bytes.as_slice()).unwrap(),
        TestBlockMode::Fail
    );
    assert_eq!(
        TestBlockMode::read_stream(&mut &[0xff, 0xff, 0xff, 0xff, 0x0f][..]).unwrap(),
        TestBlockMode::Start
    );
}

#[test]
fn vanilla_property_catalog_and_rotation_conventions() {
    assert_eq!(props::all().len(), 124);
    assert_eq!(
        props::all()
            .map(|(field, _)| field)
            .collect::<HashSet<_>>()
            .len(),
        124
    );
    for (property, name, min, max) in [
        (&props::AGE_1, "age", 0, 1),
        (&props::AGE_25, "age", 0, 25),
        (&props::LEVEL_CAULDRON, "level", 1, 3),
        (&props::LEVEL_COMPOSTER, "level", 0, 8),
        (&props::LEVEL_FLOWING, "level", 1, 8),
        (&props::LEVEL_HONEY, "honey_level", 0, 5),
        (&props::LEVEL, "level", 0, 15),
        (&props::DISTANCE, "distance", 1, 7),
        (&props::STABILITY_DISTANCE, "distance", 0, 7),
        (&props::ROTATION_16, "rotation", 0, 15),
        (&props::DRIED_GHAST_HYDRATION_LEVELS, "hydration", 0, 3),
        (&props::SEGMENT_AMOUNT, "segment_amount", 1, 4),
    ] {
        assert_eq!(property.name(), name);
        assert_eq!((property.min(), property.max()), (min, max));
        assert_eq!(property.possible_values(), (min..=max).collect::<Vec<_>>());
    }

    assert_eq!(
        props::FACING.key().value_names(),
        ["north", "east", "south", "west", "up", "down"]
    );
    assert_eq!(
        props::FACING_HOPPER.key().value_names(),
        ["down", "north", "south", "west", "east"]
    );
    assert_eq!(
        props::HORIZONTAL_FACING.key().value_names(),
        ["north", "south", "west", "east"]
    );
    assert_eq!(props::HORIZONTAL_AXIS.key().value_names(), ["x", "z"]);
    assert_eq!(props::AXIS.key().value_names(), ["x", "y", "z"]);
    assert_eq!(
        props::VERTICAL_DIRECTION.key().value_names(),
        ["up", "down"]
    );
    assert_eq!(props::RAIL_SHAPE_STRAIGHT.possible_values().len(), 6);
    assert_eq!(
        props::POTENT_SULFUR_STATE.key().value_names(),
        ["dry", "wet", "dormant", "erupting", "continuous"]
    );
    assert_eq!(props::NOTEBLOCK_INSTRUMENT.possible_values().len(), 27);
    assert_eq!(props::SLOT_5_OCCUPIED.name(), "slot_5_occupied");

    assert_eq!(RotationSegment::from_direction(Direction::North), 8);
    assert_eq!(RotationSegment::to_direction(8), Some(Direction::South));
    assert_eq!(RotationSegment::to_direction(16), None);
    assert_eq!(RotationSegment::from_direction(Direction::Down), 0);
    assert_eq!(RotationSegment::from_degrees(-11.25), 0);
    assert_eq!(RotationSegment::from_degrees(11.25), 1);
    assert_eq!(RotationSegment::to_degrees(24), -180.0);
    assert_eq!(RotationSegment::to_degrees(-1), -22.5);
}

#[test]
fn block_set_and_wood_registries() {
    assert_eq!(
        BlockSetType::values().map(|v| v.name).collect::<Vec<_>>(),
        [
            "iron",
            "copper",
            "gold",
            "stone",
            "polished_blackstone",
            "oak",
            "spruce",
            "birch",
            "acacia",
            "cherry",
            "jungle",
            "dark_oak",
            "pale_oak",
            "poplar",
            "crimson",
            "warped",
            "mangrove",
            "bamboo",
        ]
    );
    assert_eq!(
        WoodType::values().map(|v| v.name).collect::<Vec<_>>(),
        [
            "oak", "spruce", "birch", "acacia", "cherry", "jungle", "dark_oak", "pale_oak",
            "poplar", "crimson", "warped", "mangrove", "bamboo",
        ]
    );
    for wood in WoodType::values() {
        assert_eq!(Some(wood.set_type), BlockSetType::by_name(wood.name));
        assert_eq!(
            serde_json::from_value::<WoodType>(json!(wood)).unwrap(),
            wood
        );
    }
    for set in BlockSetType::values() {
        assert_eq!(
            serde_json::from_value::<BlockSetType>(json!(set)).unwrap(),
            set
        );
    }
    assert!(serde_json::from_value::<WoodType>(json!("minecraft:oak")).is_err());
    let gold = BlockSetType::by_name("gold").unwrap();
    assert!(!gold.can_open_by_hand);
    assert!(gold.can_open_by_wind_charge);
    assert_eq!(gold.sound_type, BlockSoundType::Metal);
    assert_eq!(gold.door_open, "minecraft:block.iron_door.open");
    assert_eq!(
        BlockSetType::STONE.pressure_plate_sensitivity,
        PressurePlateSensitivity::Mobs
    );
    assert_eq!(
        WoodType::WARPED.hanging_sign_sound_type,
        BlockSoundType::NetherWoodHangingSign
    );
    assert_eq!(
        WoodType::BAMBOO.fence_gate_close,
        "minecraft:block.bamboo_wood_fence_gate.close"
    );
}

#[derive(Default)]
struct PatternFixture {
    states: HashMap<BlockPos, char>,
    loaded: Cell<bool>,
    reads: Cell<usize>,
    entities: Cell<usize>,
}

impl PatternWorld for PatternFixture {
    type State = char;
    type BlockEntity = ();

    fn has_chunk_at(&self, _pos: BlockPos) -> bool {
        self.loaded.get()
    }
    fn block_state(&self, pos: BlockPos) -> Option<&char> {
        self.reads.set(self.reads.get() + 1);
        self.states.get(&pos)
    }
    fn block_entity(&self, _pos: BlockPos) -> Option<&()> {
        self.entities.set(self.entities.get() + 1);
        None
    }
}

#[test]
fn pattern_finds_rotated_multi_aisle_and_caches_block_reads() {
    let mut builder = BlockPatternBuilder::<PatternFixture>::start();
    assert!(matches!(builder.aisle(&[]), Err(PatternError::EmptyAisle)));
    assert!(matches!(
        builder.aisle(&["AA", "B"]),
        Err(PatternError::WrongWidth {
            expected: 2,
            actual: 1
        })
    ));
    builder
        .aisle(&["AB", "C "])
        .unwrap()
        .aisle(&["D ", " E"])
        .unwrap();
    assert!(matches!(
        builder.aisle(&["AA"]),
        Err(PatternError::WrongHeight {
            expected: 2,
            actual: 1
        })
    ));
    assert!(
        matches!(builder.build(), Err(PatternError::MissingPredicates(symbols)) if symbols.len() == 5)
    );
    for symbol in ['A', 'B', 'C', 'D', 'E'] {
        let test = BlockInWorld::<PatternFixture>::has_state(move |state| state == Some(&symbol));
        builder.where_symbol(symbol as u16, move |block| test(Some(block)));
    }

    let pattern = builder.build().unwrap();
    assert_eq!(pattern.dimensions(), [2, 2, 2]);
    let world = PatternFixture {
        states: HashMap::from([
            ([11, 20, 30], 'A'),
            ([11, 20, 29], 'B'),
            ([10, 20, 30], 'C'),
            ([11, 21, 30], 'D'),
            ([10, 21, 29], 'E'),
        ]),
        ..Default::default()
    };
    assert!(pattern.find(&world, [10, 20, 30]).is_none());
    assert_eq!(world.reads.get(), 0);
    world.loaded.set(true);
    let matched = pattern.find(&world, [10, 20, 30]).unwrap();
    assert_eq!(matched.front_top_left(), [11, 20, 30]);
    assert_eq!(matched.forwards(), Direction::Up);
    assert_eq!(matched.up(), Direction::East);
    assert_eq!(matched.dimensions(), [2, 2, 2]);
    let reads = world.reads.get();
    let block = matched.block(1, 1, 1);
    assert_eq!(block.pos(), [10, 21, 29]);
    assert_eq!(block.state(), Some(&'E'));
    assert_eq!(world.reads.get(), reads);
    assert_eq!(block.entity(), None);
    assert_eq!(matched.block(1, 1, 1).entity(), None);
    assert_eq!(world.entities.get(), 1);
    assert!(matches!(
        pattern.matches(&world, [0; 3], Direction::North, Direction::South),
        Err(PatternError::InvalidOrientation)
    ));

    assert_eq!(
        translate_and_rotate([0; 3], Direction::North, Direction::Up, [1, 1, 1]),
        Ok([1, -1, -1])
    );
    let block = BlockInWorld::new(&world, [11, 20, 30], true);
    world.loaded.set(false);
    assert_eq!(block.state(), Some(&'A'));
}

#[test]
fn block_state_predicate_requires_block_and_matching_properties() {
    let mut b = StateDefinition::builder("minecraft:farmland");
    b.add(&props::MOISTURE).unwrap();
    let definition = b.create().unwrap();
    let mut predicate = BlockStatePredicate::for_block(&definition);
    predicate
        .where_value(&props::MOISTURE, |moisture| moisture >= 5)
        .unwrap();
    let dry = definition.any();
    let wet = dry.set_value(&props::MOISTURE, 7).unwrap();
    assert!(predicate.test(Some(wet)));
    assert!(!predicate.test(Some(dry)));
    assert!(!predicate.test(None));
    assert!(BlockStatePredicate::<&str>::any(None));
    assert!(matches!(
        predicate.where_value(&props::LEVEL, |_| true),
        Err(StateError::MissingProperty)
    ));
    assert!(matches!(
        predicate.where_value(&IntegerProperty::create("moisture", 0, 7).unwrap(), |_| {
            true
        }),
        Err(StateError::MissingProperty)
    ));
    let registered = BlockState {
        name: "minecraft:farmland".into(),
        properties: vec![("moisture".into(), "6".into())],
    };
    assert!(predicate.test_registry(Some(&registered)));
    predicate
        .where_value(&props::MOISTURE, |moisture| moisture == 0)
        .unwrap();
    assert!(predicate.test(Some(dry)));
    assert!(!predicate.test_registry(Some(&registered)));
    let block = BlockPredicate::for_block("minecraft:farmland");
    assert!(block.test(Some(wet)));
    assert!(block.test_registry(Some(&registered)));
    assert!(!block.test_registry(None));
}

#[test]
fn piston_math_sweeps_only_the_leading_face_on_each_axis() {
    let box_ = Aabb::new([1., 2., 3.], [4., 6., 8.]);
    let expected = [
        ([1., 1.25, 3.], [4., 2., 8.]),
        ([1., 6., 3.], [4., 6.75, 8.]),
        ([1., 2., 2.25], [4., 6., 3.]),
        ([1., 2., 8.], [4., 6., 8.75]),
        ([0.25, 2., 3.], [1., 6., 8.]),
        ([4., 2., 3.], [4.75, 6., 8.]),
    ];
    for (direction, (min, max)) in Direction::ALL.into_iter().zip(expected) {
        let result = PistonMath::movement_area(box_, direction, 0.75);
        assert_eq!((result.min, result.max), (min, max));
    }
    assert_eq!(
        PistonMath::movement_area(box_, Direction::West, -2.).max,
        [3., 6., 8.]
    );
    assert_eq!(
        PistonMath::movement_area(box_, Direction::Up, 0.).min,
        [1., 6., 3.]
    );
    let nan = PistonMath::movement_area(box_, Direction::North, f64::NAN);
    assert!(nan.min[2].is_nan() && nan.max[2].is_nan());
}

struct ScriptedRandom {
    engine: LegacyRandomSource,
    rolls: VecDeque<(i32, i32)>,
}

impl Clone for ScriptedRandom {
    fn clone(&self) -> Self {
        Self {
            engine: self.engine.clone(),
            rolls: self.rolls.clone(),
        }
    }
}

impl ScriptedRandom {
    fn new(rolls: impl IntoIterator<Item = (i32, i32)>) -> Self {
        Self {
            engine: LegacyRandomSource::new(0),
            rolls: rolls.into_iter().collect(),
        }
    }
}

impl RandomSource for ScriptedRandom {
    type Fork = LegacyRandomSource;
    type Factory = LegacyPositionalRandomFactory;
    type State = Self;

    fn state(&self) -> Self {
        self.clone()
    }
    fn from_state(state: Self) -> Option<Self> {
        Some(state)
    }
    fn fork(&mut self) -> Self::Fork {
        self.engine.fork()
    }
    fn fork_positional(&mut self) -> Self::Factory {
        self.engine.fork_positional()
    }
    fn set_seed(&mut self, seed: i64) {
        self.engine.set_seed(seed);
    }
    fn next_bits(&mut self, bits: u32) -> u32 {
        self.engine.next_bits(bits)
    }
    fn gaussian_cache(&mut self) -> &mut Option<f64> {
        self.engine.gaussian_cache()
    }

    fn next_bounded(&mut self, bound: i32) -> i32 {
        let (expected, value) = self.rolls.pop_front().expect("unexpected random roll");
        assert_eq!(bound, expected);
        value
    }
}

#[derive(Default)]
struct SoundFixture {
    blocks: HashMap<BlockPos, &'static str>,
    tagged: HashSet<(BlockPos, &'static str)>,
    heights: HashMap<(i32, i32), i32>,
    played: Vec<(String, SoundOrigin)>,
}

impl AmbientWorld for SoundFixture {
    fn block_id(&self, pos: BlockPos) -> &str {
        self.blocks.get(&pos).copied().unwrap_or("minecraft:air")
    }

    fn has_block_tag(&self, pos: BlockPos, tag: &str) -> bool {
        self.tagged.contains(&(pos, tag))
    }

    fn world_surface_height(&self, x: i32, z: i32) -> i32 {
        self.heights.get(&(x, z)).copied().unwrap_or(65)
    }

    fn play_ambient(&mut self, sound: AmbientSound<'_>) {
        let event = match sound.event {
            SoundEventRef::Registered(id) | SoundEventRef::Direct { sound_id: id, .. } => id,
        };
        assert_eq!(
            (sound.volume, sound.pitch, sound.distance_delay),
            (1.0, 1.0, false)
        );
        self.played.push((event.into(), sound.origin));
    }
}

#[test]
fn ambient_sand_uses_exact_air_four_columns_and_vertical_fallback() {
    let mut world = SoundFixture::default();
    let pos = [0, 64, 0];
    let columns = [[0, 64, -8], [8, 64, 0], [0, 64, 8], [-8, 60, 0]];
    world.blocks.insert([0, 65, 0], "minecraft:cave_air");
    AmbientDesertBlockSoundsPlayer::play_ambient_sand_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([]),
    );
    world.blocks.remove(&[0, 65, 0]);
    for point in &columns[..3] {
        world.tagged.insert((*point, DESERT_SAND_TAG));
    }
    AmbientDesertBlockSoundsPlayer::play_ambient_sand_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(2100, 0)]),
    );
    assert!(world.played.is_empty());
    world.heights.insert((-8, 0), 80);
    world.tagged.insert((columns[3], DESERT_SAND_TAG));
    world.blocks.insert([-8, 61, 0], "minecraft:void_air");
    AmbientDesertBlockSoundsPlayer::play_ambient_sand_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(2100, 1)]),
    );
    assert!(world.played.is_empty());
    AmbientDesertBlockSoundsPlayer::play_ambient_sand_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(2100, 0)]),
    );
    assert_eq!(
        world.played,
        [("minecraft:block.sand.idle".into(), SoundOrigin::Local(pos))]
    );
}

#[test]
fn ambient_vegetation_checks_both_blocks_and_badlands_roll() {
    let mut world = SoundFixture::default();
    let pos = [0, 64, 0];
    world.tagged.insert(([0, 63, 0], DESERT_VEGETATION_TAG));
    AmbientDesertBlockSoundsPlayer::play_ambient_dry_grass_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(200, 0)]),
    );
    assert!(world.played.is_empty());
    world.tagged.insert(([0, 62, 0], DESERT_VEGETATION_TAG));
    AmbientDesertBlockSoundsPlayer::play_ambient_dry_grass_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(200, 0)]),
    );
    world.blocks.insert([0, 63, 0], "minecraft:red_sand");
    AmbientDesertBlockSoundsPlayer::play_ambient_dead_bush_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(130, 0), (3, 1)]),
    );
    assert_eq!(world.played.len(), 1);
    world
        .blocks
        .insert([0, 63, 0], "minecraft:orange_terracotta");
    world.tagged.insert(([0, 63, 0], TERRACOTTA_TAG));
    AmbientDesertBlockSoundsPlayer::play_ambient_dead_bush_sounds(
        &mut world,
        pos,
        &mut ScriptedRandom::new([(130, 0), (3, 0)]),
    );
    assert_eq!(
        world.played,
        [
            (
                "minecraft:block.dry_grass.ambient".into(),
                SoundOrigin::Player
            ),
            (
                "minecraft:block.deadbush.idle".into(),
                SoundOrigin::Local(pos)
            ),
        ]
    );
}

#[test]
fn ambient_leaves_codec_defaults_and_exact_prefix_counts() {
    let mut world = SoundFixture::default();
    let pos = [0, 64, 0];
    let leaves = "minecraft:jungle_leaves";
    AmbientLeavesBlockSoundPlayer::no_ambient_sound().play_ambient_leaves_sounds(
        &mut world,
        pos,
        leaves,
        &mut ScriptedRandom::new([]),
    );
    let data = json!({"ambient_sound": "block.leaves.test", "satisfying_blocks": "logs"});
    let player: AmbientLeavesBlockSoundPlayer = serde_json::from_value(data).unwrap();
    assert_eq!(player.chance, 300);
    assert_eq!(player.nearby_satisfying_blocks_required, 1);
    assert_eq!(player.nearby_same_leaves_required, 3);
    assert_eq!(
        json!(player),
        json!({"ambient_sound": "minecraft:block.leaves.test", "satisfying_blocks": "minecraft:logs"})
    );
    assert!(
        serde_json::from_value::<AmbientLeavesBlockSoundPlayer>(json!({"chance": -1})).is_err()
    );
    let direct: AmbientLeavesBlockSoundPlayer = serde_json::from_value(json!({
        "ambient_sound": {"sound_id": "block.leaves.test", "range": "invalid"}
    }))
    .unwrap();
    assert_eq!(
        direct.ambient_sound.unwrap(),
        SoundEvent::Direct {
            sound_id: "minecraft:block.leaves.test".into(),
            range: None
        }
    );

    let north = [0, 64, -1];
    let east = [1, 64, 0];
    let south = [0, 64, 1];
    let west = [-1, 64, 0];
    world.blocks.extend([
        (north, leaves),
        (east, leaves),
        (south, leaves),
        (west, "minecraft:jungle_log"),
    ]);
    world
        .tagged
        .extend([(north, "minecraft:logs"), (east, "minecraft:logs")]);
    player.play_ambient_leaves_sounds(
        &mut world,
        pos,
        leaves,
        &mut ScriptedRandom::new([(300, 0)]),
    );
    assert!(world.played.is_empty());
    world.tagged.remove(&(east, "minecraft:logs"));
    world.tagged.insert((west, "minecraft:logs"));
    player.play_ambient_leaves_sounds(
        &mut world,
        pos,
        leaves,
        &mut ScriptedRandom::new([(300, 1)]),
    );
    assert!(world.played.is_empty());
    player.play_ambient_leaves_sounds(
        &mut world,
        pos,
        leaves,
        &mut ScriptedRandom::new([(300, 0)]),
    );
    assert_eq!(
        world.played,
        [(
            "minecraft:block.leaves.test".into(),
            SoundOrigin::Local(pos)
        )]
    );
}

#[test]
fn solid_debugger_groups_first_reasons_and_reports_conflicts() {
    let output = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&output);
    SolidDebugger::run_and_dump(
        true,
        move |line| log.borrow_mut().push(line.to_owned()),
        || {
            assert!(SolidDebugger::log_and_get(
                "minecraft:stone",
                Reason::ForceSolidOn
            ));
            assert!(SolidDebugger::log_and_get(
                "minecraft:dirt",
                Reason::ForceSolidOn
            ));
            assert!(!SolidDebugger::log_and_get(
                "minecraft:stone",
                Reason::ForceSolidOff
            ));
            assert!(SolidDebugger::log_and_get(
                "minecraft:stone",
                Reason::LargeEnoughCollisionShape
            ));
        },
    );
    let output = output.borrow();
    assert_eq!(output.len(), 2);
    assert!(output[0].contains("Existing: true (forceSolidOn called on properties) New: false"));
    assert!(output[1].contains("\tminecraft:stone\n\tminecraft:dirt"));
}
