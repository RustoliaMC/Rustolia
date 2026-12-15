//! Vanilla's shared property definitions. Identical names may belong to distinct domains.

use std::sync::LazyLock;

use crate::phys::{Axis, Direction};

use super::enums::*;
use super::property::{BooleanProperty, EnumProperty, IntegerProperty, PropertyKey};

pub const MAX_AGE_1: i32 = 1;
pub const MAX_AGE_2: i32 = 2;
pub const MAX_AGE_3: i32 = 3;
pub const MAX_AGE_4: i32 = 4;
pub const MAX_AGE_5: i32 = 5;
pub const MAX_AGE_7: i32 = 7;
pub const MAX_AGE_15: i32 = 15;
pub const MAX_AGE_25: i32 = 25;
pub const MAX_DISTANCE: i32 = 7;
pub const MIN_LEVEL: i32 = 0;
pub const MIN_LEVEL_CAULDRON: i32 = 1;
pub const MAX_LEVEL_3: i32 = 3;
pub const MAX_LEVEL_8: i32 = 8;
pub const MAX_LEVEL_15: i32 = 15;
pub const STABILITY_MAX_DISTANCE: i32 = 7;
pub const MIN_RESPAWN_ANCHOR_CHARGES: i32 = 0;
pub const MAX_RESPAWN_ANCHOR_CHARGES: i32 = 4;

macro_rules! properties {
    ($($field:ident : $ty:ty = $init:expr;)+) => {
        $(pub static $field: LazyLock<$ty> = LazyLock::new(|| $init);)+

        /// Pairs of Java field names and properties, in declaration order.
        pub fn all() -> impl ExactSizeIterator<Item = (&'static str, &'static PropertyKey)> {
            [$( (stringify!($field), $field.key()) ),+].into_iter()
        }
    };
}

properties! {
    ATTACHED: BooleanProperty = BooleanProperty::create("attached");
    BERRIES: BooleanProperty = BooleanProperty::create("berries");
    BLOOM: BooleanProperty = BooleanProperty::create("bloom");
    BOTTOM: BooleanProperty = BooleanProperty::create("bottom");
    CAN_SUMMON: BooleanProperty = BooleanProperty::create("can_summon");
    CONDITIONAL: BooleanProperty = BooleanProperty::create("conditional");
    DISARMED: BooleanProperty = BooleanProperty::create("disarmed");
    DRAG: BooleanProperty = BooleanProperty::create("drag");
    ENABLED: BooleanProperty = BooleanProperty::create("enabled");
    EXTENDED: BooleanProperty = BooleanProperty::create("extended");
    EYE: BooleanProperty = BooleanProperty::create("eye");
    FALLING: BooleanProperty = BooleanProperty::create("falling");
    HANGING: BooleanProperty = BooleanProperty::create("hanging");
    HAS_BOTTLE_0: BooleanProperty = BooleanProperty::create("has_bottle_0");
    HAS_BOTTLE_1: BooleanProperty = BooleanProperty::create("has_bottle_1");
    HAS_BOTTLE_2: BooleanProperty = BooleanProperty::create("has_bottle_2");
    HAS_RECORD: BooleanProperty = BooleanProperty::create("has_record");
    HAS_BOOK: BooleanProperty = BooleanProperty::create("has_book");
    INVERTED: BooleanProperty = BooleanProperty::create("inverted");
    IN_WALL: BooleanProperty = BooleanProperty::create("in_wall");
    LIT: BooleanProperty = BooleanProperty::create("lit");
    LOCKED: BooleanProperty = BooleanProperty::create("locked");
    NATURAL: BooleanProperty = BooleanProperty::create("natural");
    OCCUPIED: BooleanProperty = BooleanProperty::create("occupied");
    OPEN: BooleanProperty = BooleanProperty::create("open");
    PERSISTENT: BooleanProperty = BooleanProperty::create("persistent");
    POWERED: BooleanProperty = BooleanProperty::create("powered");
    SHORT: BooleanProperty = BooleanProperty::create("short");
    SHRIEKING: BooleanProperty = BooleanProperty::create("shrieking");
    SIGNAL_FIRE: BooleanProperty = BooleanProperty::create("signal_fire");
    SNOWY: BooleanProperty = BooleanProperty::create("snowy");
    TIP: BooleanProperty = BooleanProperty::create("tip");
    TRIGGERED: BooleanProperty = BooleanProperty::create("triggered");
    UNSTABLE: BooleanProperty = BooleanProperty::create("unstable");
    WATERLOGGED: BooleanProperty = BooleanProperty::create("waterlogged");
    HORIZONTAL_AXIS: EnumProperty<Axis> = EnumProperty::<Axis>::with_values("axis", [Axis::X, Axis::Z]).unwrap();
    AXIS: EnumProperty<Axis> = EnumProperty::<Axis>::create("axis").unwrap();
    UP: BooleanProperty = BooleanProperty::create("up");
    DOWN: BooleanProperty = BooleanProperty::create("down");
    NORTH: BooleanProperty = BooleanProperty::create("north");
    EAST: BooleanProperty = BooleanProperty::create("east");
    SOUTH: BooleanProperty = BooleanProperty::create("south");
    WEST: BooleanProperty = BooleanProperty::create("west");
    FACING: EnumProperty<Direction> = EnumProperty::<Direction>::with_values(
        "facing",
        [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
            Direction::Up,
            Direction::Down,
        ],
    )
    .unwrap();
    FACING_HOPPER: EnumProperty<Direction> = EnumProperty::<Direction>::filtered("facing", |&direction| direction != Direction::Up).unwrap();
    HORIZONTAL_FACING: EnumProperty<Direction> = EnumProperty::<Direction>::filtered("facing", |direction| direction.axis() != Axis::Y).unwrap();
    FLOWER_AMOUNT: IntegerProperty = IntegerProperty::create("flower_amount", 1, 4).unwrap();
    SEGMENT_AMOUNT: IntegerProperty = IntegerProperty::create("segment_amount", 1, 4).unwrap();
    ORIENTATION: EnumProperty<FrontAndTop> = EnumProperty::<FrontAndTop>::create("orientation").unwrap();
    ATTACH_FACE: EnumProperty<AttachFace> = EnumProperty::<AttachFace>::create("face").unwrap();
    BELL_ATTACHMENT: EnumProperty<BellAttachType> = EnumProperty::<BellAttachType>::create("attachment").unwrap();
    EAST_WALL: EnumProperty<WallSide> = EnumProperty::<WallSide>::create("east").unwrap();
    NORTH_WALL: EnumProperty<WallSide> = EnumProperty::<WallSide>::create("north").unwrap();
    SOUTH_WALL: EnumProperty<WallSide> = EnumProperty::<WallSide>::create("south").unwrap();
    WEST_WALL: EnumProperty<WallSide> = EnumProperty::<WallSide>::create("west").unwrap();
    EAST_REDSTONE: EnumProperty<RedstoneSide> = EnumProperty::<RedstoneSide>::create("east").unwrap();
    NORTH_REDSTONE: EnumProperty<RedstoneSide> = EnumProperty::<RedstoneSide>::create("north").unwrap();
    SOUTH_REDSTONE: EnumProperty<RedstoneSide> = EnumProperty::<RedstoneSide>::create("south").unwrap();
    WEST_REDSTONE: EnumProperty<RedstoneSide> = EnumProperty::<RedstoneSide>::create("west").unwrap();
    DOUBLE_BLOCK_HALF: EnumProperty<DoubleBlockHalf> = EnumProperty::<DoubleBlockHalf>::create("half").unwrap();
    HALF: EnumProperty<Half> = EnumProperty::<Half>::create("half").unwrap();
    SIDE_CHAIN_PART: EnumProperty<SideChainPart> = EnumProperty::<SideChainPart>::create("side_chain").unwrap();
    RAIL_SHAPE: EnumProperty<RailShape> = EnumProperty::<RailShape>::create("shape").unwrap();
    RAIL_SHAPE_STRAIGHT: EnumProperty<RailShape> = EnumProperty::<RailShape>::filtered("shape", |shape| !shape.is_curve()).unwrap();
    AGE_1: IntegerProperty = IntegerProperty::create("age", 0, 1).unwrap();
    AGE_2: IntegerProperty = IntegerProperty::create("age", 0, 2).unwrap();
    AGE_3: IntegerProperty = IntegerProperty::create("age", 0, 3).unwrap();
    AGE_4: IntegerProperty = IntegerProperty::create("age", 0, 4).unwrap();
    AGE_5: IntegerProperty = IntegerProperty::create("age", 0, 5).unwrap();
    AGE_7: IntegerProperty = IntegerProperty::create("age", 0, 7).unwrap();
    AGE_15: IntegerProperty = IntegerProperty::create("age", 0, 15).unwrap();
    AGE_25: IntegerProperty = IntegerProperty::create("age", 0, 25).unwrap();
    BITES: IntegerProperty = IntegerProperty::create("bites", 0, 6).unwrap();
    CANDLES: IntegerProperty = IntegerProperty::create("candles", 1, 4).unwrap();
    DELAY: IntegerProperty = IntegerProperty::create("delay", 1, 4).unwrap();
    DISTANCE: IntegerProperty = IntegerProperty::create("distance", 1, 7).unwrap();
    EGGS: IntegerProperty = IntegerProperty::create("eggs", 1, 4).unwrap();
    HATCH: IntegerProperty = IntegerProperty::create("hatch", 0, 2).unwrap();
    LAYERS: IntegerProperty = IntegerProperty::create("layers", 1, 8).unwrap();
    LEVEL_CAULDRON: IntegerProperty = IntegerProperty::create("level", 1, 3).unwrap();
    LEVEL_COMPOSTER: IntegerProperty = IntegerProperty::create("level", 0, 8).unwrap();
    LEVEL_FLOWING: IntegerProperty = IntegerProperty::create("level", 1, 8).unwrap();
    LEVEL_HONEY: IntegerProperty = IntegerProperty::create("honey_level", 0, 5).unwrap();
    LEVEL: IntegerProperty = IntegerProperty::create("level", 0, 15).unwrap();
    MOISTURE: IntegerProperty = IntegerProperty::create("moisture", 0, 7).unwrap();
    NOTE: IntegerProperty = IntegerProperty::create("note", 0, 24).unwrap();
    PICKLES: IntegerProperty = IntegerProperty::create("pickles", 1, 4).unwrap();
    POWER: IntegerProperty = IntegerProperty::create("power", 0, 15).unwrap();
    STAGE: IntegerProperty = IntegerProperty::create("stage", 0, 1).unwrap();
    STABILITY_DISTANCE: IntegerProperty = IntegerProperty::create("distance", 0, 7).unwrap();
    RESPAWN_ANCHOR_CHARGES: IntegerProperty = IntegerProperty::create("charges", 0, 4).unwrap();
    DRIED_GHAST_HYDRATION_LEVELS: IntegerProperty = IntegerProperty::create("hydration", 0, 3).unwrap();
    ROTATION_16: IntegerProperty = IntegerProperty::create("rotation", 0, RotationSegment::MAX_SEGMENT_INDEX).unwrap();
    BED_PART: EnumProperty<BedPart> = EnumProperty::<BedPart>::create("part").unwrap();
    CHEST_TYPE: EnumProperty<ChestType> = EnumProperty::<ChestType>::create("type").unwrap();
    MODE_COMPARATOR: EnumProperty<ComparatorMode> = EnumProperty::<ComparatorMode>::create("mode").unwrap();
    DOOR_HINGE: EnumProperty<DoorHingeSide> = EnumProperty::<DoorHingeSide>::create("hinge").unwrap();
    NOTEBLOCK_INSTRUMENT: EnumProperty<NoteBlockInstrument> = EnumProperty::<NoteBlockInstrument>::create("instrument").unwrap();
    PISTON_TYPE: EnumProperty<PistonType> = EnumProperty::<PistonType>::create("type").unwrap();
    SLAB_TYPE: EnumProperty<SlabType> = EnumProperty::<SlabType>::create("type").unwrap();
    STAIRS_SHAPE: EnumProperty<StairsShape> = EnumProperty::<StairsShape>::create("shape").unwrap();
    STRUCTUREBLOCK_MODE: EnumProperty<StructureMode> = EnumProperty::<StructureMode>::create("mode").unwrap();
    BAMBOO_LEAVES: EnumProperty<BambooLeaves> = EnumProperty::<BambooLeaves>::create("leaves").unwrap();
    TILT: EnumProperty<Tilt> = EnumProperty::<Tilt>::create("tilt").unwrap();
    VERTICAL_DIRECTION: EnumProperty<Direction> = EnumProperty::<Direction>::with_values("vertical_direction", [Direction::Up, Direction::Down]).unwrap();
    SPELEOTHEM_THICKNESS: EnumProperty<SpeleothemThickness> = EnumProperty::<SpeleothemThickness>::create("thickness").unwrap();
    SCULK_SENSOR_PHASE: EnumProperty<SculkSensorPhase> = EnumProperty::<SculkSensorPhase>::create("sculk_sensor_phase").unwrap();
    SLOT_0_OCCUPIED: BooleanProperty = BooleanProperty::create("slot_0_occupied");
    SLOT_1_OCCUPIED: BooleanProperty = BooleanProperty::create("slot_1_occupied");
    SLOT_2_OCCUPIED: BooleanProperty = BooleanProperty::create("slot_2_occupied");
    SLOT_3_OCCUPIED: BooleanProperty = BooleanProperty::create("slot_3_occupied");
    SLOT_4_OCCUPIED: BooleanProperty = BooleanProperty::create("slot_4_occupied");
    SLOT_5_OCCUPIED: BooleanProperty = BooleanProperty::create("slot_5_occupied");
    DUSTED: IntegerProperty = IntegerProperty::create("dusted", 0, 3).unwrap();
    CRACKED: BooleanProperty = BooleanProperty::create("cracked");
    CRAFTING: BooleanProperty = BooleanProperty::create("crafting");
    TRIAL_SPAWNER_STATE: EnumProperty<TrialSpawnerState> = EnumProperty::<TrialSpawnerState>::create("trial_spawner_state").unwrap();
    VAULT_STATE: EnumProperty<VaultState> = EnumProperty::<VaultState>::create("vault_state").unwrap();
    CREAKING_HEART_STATE: EnumProperty<CreakingHeartState> = EnumProperty::<CreakingHeartState>::create("creaking_heart_state").unwrap();
    OMINOUS: BooleanProperty = BooleanProperty::create("ominous");
    TEST_BLOCK_MODE: EnumProperty<TestBlockMode> = EnumProperty::<TestBlockMode>::create("mode").unwrap();
    MAP: BooleanProperty = BooleanProperty::create("map");
    COPPER_GOLEM_POSE: EnumProperty<CopperGolemPose> = EnumProperty::<CopperGolemPose>::create("copper_golem_pose").unwrap();
    POTENT_SULFUR_STATE: EnumProperty<PotentSulfurState> = EnumProperty::<PotentSulfurState>::create("potent_sulfur_state").unwrap();
}
