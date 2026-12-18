//! Rust traits for the generated wrappers' Bukkit BlockData interfaces.
//!
//! Property access is shared across classes. Setters report invalid states,
//! unsupported directions, and out-of-range indices as errors.

use super::{
    CraftBlockData, ProjectionClass, TypedBlockData,
    projection::{self, Access, Result},
    types::*,
};

macro_rules! read {
    ($method:ident, $ty:ty, $key:literal) => {
        fn $method(&self) -> Result<$ty> {
            projection::get(self.data(), $key)
        }
    };
}

macro_rules! write {
    ($method:ident, $ty:ty, $key:literal) => {
        fn $method(&mut self, value: $ty) -> Result<()> {
            projection::set(self.data_mut(), $key, value)
        }
    };
}

macro_rules! bounds {
    ($method:ident, $key:literal, $field:tt) => {
        fn $method(&self) -> Result<i32> {
            Ok(projection::bounds(self.data(), $key)?.$field)
        }
    };
}

macro_rules! choices {
    ($method:ident, $ty:ty, $key:literal) => {
        fn $method(&self) -> Result<Vec<$ty>> {
            projection::choices(self.data(), $key)
        }
    };
}

macro_rules! face_read {
    ($method:ident, $ty:ty, $boolean:literal) => {
        fn $method(&self, face: BlockFace) -> Result<$ty> {
            let key = projection::face_key(self.data(), face, $boolean)?;
            projection::get(self.data(), key)
        }
    };
}

macro_rules! face_write {
    ($method:ident, $ty:ty, $boolean:literal) => {
        fn $method(&mut self, face: BlockFace, value: $ty) -> Result<()> {
            let key = projection::face_key(self.data(), face, $boolean)?;
            projection::set(self.data_mut(), key, value)
        }
    };
}

macro_rules! interfaces {
    ($($name:ident : [$($parent:ident),*] { $($methods:tt)* })*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Interface { $($name),* }

        impl Interface {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$name => stringify!($name)),* }
            }

            pub const fn parents(self) -> &'static [Self] {
                match self { $(Self::$name => &[$(Self::$parent),*]),* }
            }

            pub fn extends(self, other: Self) -> bool {
                self == other || self.parents().iter().any(|parent| parent.extends(other))
            }
        }

        $(pub trait $name: Access $(+ $parent)* { $($methods)* })*
    };
}

const BOTTLES: &[&str] = &["has_bottle_0", "has_bottle_1", "has_bottle_2"];
const BOOKSHELF_SLOTS: &[&str] = &[
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
];

interfaces! {
    Ageable: [BlockData] {
        read!(get_age, i32, "age");
        bounds!(get_maximum_age, "age", 1);
        write!(set_age, i32, "age");
    }
    AmethystCluster: [Directional, Waterlogged] {}
    AnaloguePowerable: [BlockData] {
        bounds!(get_maximum_power, "power", 1);
        read!(get_power, i32, "power");
        write!(set_power, i32, "power");
    }
    Attachable: [BlockData] {
        read!(is_attached, bool, "attached");
        write!(set_attached, bool, "attached");
    }
    AttachableDirectional: [FaceAttachable, Directional] {
        fn get_attached_block_face(&self) -> Result<BlockFace> {
            Ok(match self.get_attached_face()? {
                AttachedFace::Floor => BlockFace::Down,
                AttachedFace::Ceiling => BlockFace::Up,
                AttachedFace::Wall => self.get_facing()?.opposite(),
            })
        }
    }
    Bamboo: [Ageable, Sapling] {
        read!(get_leaves, BambooLeaves, "leaves");
        write!(set_leaves, BambooLeaves, "leaves");
    }
    Barrel: [Directional, Openable] {}
    Bed: [Directional] {
        read!(get_part, BedPart, "part");
        read!(is_occupied, bool, "occupied");
        write!(set_occupied, bool, "occupied");
        write!(set_part, BedPart, "part");
    }
    Beehive: [Directional] {
        read!(get_honey_level, i32, "honey_level");
        bounds!(get_maximum_honey_level, "honey_level", 1);
        write!(set_honey_level, i32, "honey_level");
    }
    Bell: [Directional, Powerable] {
        read!(get_attachment, BellAttachment, "attachment");
        write!(set_attachment, BellAttachment, "attachment");
    }
    BigDripleaf: [Dripleaf] {
        read!(get_tilt, Tilt, "tilt");
        write!(set_tilt, Tilt, "tilt");
    }
    Bisected: [BlockData] {
        read!(get_half, Half, "half");
        write!(set_half, Half, "half");
    }
    BlockData: [] {
        fn block_data(&self) -> &CraftBlockData {
            self.data()
        }
    }
    BrewingStand: [BlockData] {
        fn get_bottles(&self) -> Vec<i32> {
            projection::set_indices(self.data(), BOTTLES)
        }
        fn get_maximum_bottles(&self) -> i32 {
            BOTTLES.len() as i32
        }
        fn has_bottle(&self, index: i32) -> Result<bool> {
            let key = projection::index_key(index, BOTTLES)?;
            projection::get(self.data(), key)
        }
        fn set_bottle(&mut self, index: i32, value: bool) -> Result<()> {
            let key = projection::index_key(index, BOTTLES)?;
            projection::set(self.data_mut(), key, value)
        }
    }
    Brushable: [BlockData] {
        read!(get_dusted, i32, "dusted");
        bounds!(get_maximum_dusted, "dusted", 1);
        write!(set_dusted, i32, "dusted");
    }
    BubbleColumn: [BlockData] {
        read!(is_drag, bool, "drag");
        write!(set_drag, bool, "drag");
    }
    Cake: [BlockData] {
        read!(get_bites, i32, "bites");
        bounds!(get_maximum_bites, "bites", 1);
        write!(set_bites, i32, "bites");
    }
    CalibratedSculkSensor: [Directional, SculkSensor] {}
    Campfire: [Directional, Lightable, Waterlogged] {
        read!(is_signal_fire, bool, "signal_fire");
        write!(set_signal_fire, bool, "signal_fire");
    }
    Candle: [Lightable, Waterlogged] {
        read!(get_candles, i32, "candles");
        bounds!(get_maximum_candles, "candles", 1);
        bounds!(get_minimum_candles, "candles", 0);
        write!(set_candles, i32, "candles");
    }
    CaveVines: [Ageable, CaveVinesPlant] {}
    CaveVinesPlant: [BlockData] {
        read!(has_berries, bool, "berries");
        fn is_berries(&self) -> Result<bool> {
            self.has_berries()
        }
        write!(set_berries, bool, "berries");
    }
    Chain: [Orientable, Waterlogged] {}
    Chest: [Directional, Waterlogged] {
        read!(get_type, ChestType, "type");
        write!(set_type, ChestType, "type");
    }
    ChiseledBookshelf: [Directional] {
        fn get_maximum_occupied_slots(&self) -> i32 {
            BOOKSHELF_SLOTS.len() as i32
        }
        fn get_occupied_slots(&self) -> Vec<i32> {
            projection::set_indices(self.data(), BOOKSHELF_SLOTS)
        }
        fn is_slot_occupied(&self, index: i32) -> Result<bool> {
            let key = projection::index_key(index, BOOKSHELF_SLOTS)?;
            projection::get(self.data(), key)
        }
        fn set_slot_occupied(&mut self, index: i32, value: bool) -> Result<()> {
            let key = projection::index_key(index, BOOKSHELF_SLOTS)?;
            projection::set(self.data_mut(), key, value)
        }
    }
    Cocoa: [Ageable, Directional] {}
    CommandBlock: [Directional] {
        read!(is_conditional, bool, "conditional");
        write!(set_conditional, bool, "conditional");
    }
    Comparator: [Directional, Powerable] {
        read!(get_mode, ComparatorMode, "mode");
        write!(set_mode, ComparatorMode, "mode");
    }
    CopperBulb: [Lightable, Powerable] {}
    CopperGolemStatue: [BlockData, Directional, Waterlogged] {
        read!(get_copper_golem_pose, CopperGolemStatuePose, "copper_golem_pose");
        write!(set_copper_golem_pose, CopperGolemStatuePose, "copper_golem_pose");
    }
    CoralWallFan: [Directional, Waterlogged] {}
    Crafter: [BlockData] {
        read!(get_orientation, Orientation, "orientation");
        read!(is_crafting, bool, "crafting");
        read!(is_triggered, bool, "triggered");
        write!(set_crafting, bool, "crafting");
        write!(set_orientation, Orientation, "orientation");
        write!(set_triggered, bool, "triggered");
    }
    CreakingHeart: [Orientable] {
        read!(get_creaking_heart_state, CreakingHeartState, "creaking_heart_state");
        fn is_active(&self) -> Result<bool> {
            Ok(self.get_creaking_heart_state()? != CreakingHeartState::Uprooted)
        }
        read!(is_natural, bool, "natural");
        fn set_active(&mut self, active: bool) -> Result<()> {
            self.set_creaking_heart_state(if active {
                CreakingHeartState::Awake
            } else {
                CreakingHeartState::Uprooted
            })
        }
        write!(set_creaking_heart_state, CreakingHeartState, "creaking_heart_state");
        write!(set_natural, bool, "natural");
    }
    DaylightDetector: [AnaloguePowerable] {
        read!(is_inverted, bool, "inverted");
        write!(set_inverted, bool, "inverted");
    }
    DecoratedPot: [Directional, Waterlogged] {
        read!(is_cracked, bool, "cracked");
        write!(set_cracked, bool, "cracked");
    }
    Directional: [BlockData] {
        choices!(get_faces, BlockFace, "facing");
        read!(get_facing, BlockFace, "facing");
        fn set_facing(&mut self, face: BlockFace) -> Result<()> {
            projection::set_direction(self.data_mut(), "facing", face)
        }
    }
    Dispenser: [Directional] {
        read!(is_triggered, bool, "triggered");
        write!(set_triggered, bool, "triggered");
    }
    Door: [Bisected, Directional, Openable, Powerable] {
        read!(get_hinge, DoorHinge, "hinge");
        write!(set_hinge, DoorHinge, "hinge");
    }
    DriedGhast: [Directional, Waterlogged] {
        read!(get_hydration, i32, "hydration");
        bounds!(get_maximum_hydration, "hydration", 1);
        write!(set_hydration, i32, "hydration");
    }
    Dripleaf: [Directional, Waterlogged] {}
    EndPortalFrame: [Directional] {
        read!(has_eye, bool, "eye");
        write!(set_eye, bool, "eye");
    }
    EnderChest: [Directional, Waterlogged] {}
    FaceAttachable: [BlockData] {
        read!(get_attached_face, AttachedFace, "face");
        write!(set_attached_face, AttachedFace, "face");
    }
    Farmland: [BlockData] {
        bounds!(get_maximum_moisture, "moisture", 1);
        read!(get_moisture, i32, "moisture");
        write!(set_moisture, i32, "moisture");
    }
    Fence: [MultipleFacing, Waterlogged] {}
    Fire: [Ageable, MultipleFacing] {}
    FlowerBed: [Directional] {
        read!(get_flower_amount, i32, "flower_amount");
        bounds!(get_maximum_flower_amount, "flower_amount", 1);
        bounds!(get_minimum_flower_amount, "flower_amount", 0);
        write!(set_flower_amount, i32, "flower_amount");
    }
    Furnace: [Directional, Lightable] {}
    Gate: [Directional, Openable, Powerable] {
        read!(is_in_wall, bool, "in_wall");
        write!(set_in_wall, bool, "in_wall");
    }
    GlassPane: [MultipleFacing, Waterlogged] {}
    GlowLichen: [MultipleFacing, Waterlogged] {}
    Grindstone: [AttachableDirectional] {}
    Hangable: [BlockData] {
        read!(is_hanging, bool, "hanging");
        write!(set_hanging, bool, "hanging");
    }
    HangingMoss: [BlockData] {
        read!(is_tip, bool, "tip");
        write!(set_tip, bool, "tip");
    }
    HangingSign: [Attachable, Rotatable, Waterlogged] {}
    Hatchable: [BlockData] {
        read!(get_hatch, i32, "hatch");
        bounds!(get_maximum_hatch, "hatch", 1);
        write!(set_hatch, i32, "hatch");
    }
    Hopper: [Directional] {
        read!(is_enabled, bool, "enabled");
        write!(set_enabled, bool, "enabled");
    }
    Jigsaw: [BlockData] {
        read!(get_orientation, Orientation, "orientation");
        write!(set_orientation, Orientation, "orientation");
    }
    Jukebox: [BlockData] {
        read!(has_record, bool, "has_record");
        write!(set_has_record, bool, "has_record");
    }
    Ladder: [Directional, Waterlogged] {}
    Lantern: [Hangable, Waterlogged] {}
    LeafLitter: [Segmentable, Directional] {}
    Leaves: [Waterlogged] {
        read!(get_distance, i32, "distance");
        bounds!(get_maximum_distance, "distance", 1);
        bounds!(get_minimum_distance, "distance", 0);
        read!(is_persistent, bool, "persistent");
        write!(set_distance, i32, "distance");
        write!(set_persistent, bool, "persistent");
    }
    Lectern: [Directional, Powerable] {
        read!(has_book, bool, "has_book");
        write!(set_has_book, bool, "has_book");
    }
    Levelled: [BlockData] {
        read!(get_level, i32, "level");
        bounds!(get_maximum_level, "level", 1);
        bounds!(get_minimum_level, "level", 0);
        write!(set_level, i32, "level");
    }
    Light: [Levelled, Waterlogged] {}
    Lightable: [BlockData] {
        read!(is_lit, bool, "lit");
        write!(set_lit, bool, "lit");
    }
    LightningRod: [Directional, Powerable, Waterlogged] {}
    MangrovePropagule: [Ageable, Hangable, Sapling, Waterlogged] {}
    MossyCarpet: [BlockData] {
        face_read!(get_height, WallHeight, false);
        read!(is_bottom, bool, "bottom");
        write!(set_bottom, bool, "bottom");
        face_write!(set_height, WallHeight, false);
    }
    MultipleFacing: [BlockData] {
        fn get_allowed_faces(&self) -> Vec<BlockFace> {
            projection::faces(self.data(), true, false)
        }
        fn get_faces(&self) -> Vec<BlockFace> {
            projection::faces(self.data(), true, true)
        }
        face_read!(has_face, bool, true);
        face_write!(set_face, bool, true);
    }
    NoteBlock: [Powerable] {
        read!(get_instrument, Instrument, "instrument");
        read!(get_note, Note, "note");
        write!(set_instrument, Instrument, "instrument");
        write!(set_note, Note, "note");
    }
    Observer: [Directional, Powerable] {}
    Openable: [BlockData] {
        read!(is_open, bool, "open");
        write!(set_open, bool, "open");
    }
    Orientable: [BlockData] {
        choices!(get_axes, Axis, "axis");
        read!(get_axis, Axis, "axis");
        write!(set_axis, Axis, "axis");
    }
    Piston: [Directional] {
        read!(is_extended, bool, "extended");
        write!(set_extended, bool, "extended");
    }
    PistonHead: [TechnicalPiston] {
        read!(is_short, bool, "short");
        write!(set_short, bool, "short");
    }
    PitcherCrop: [Ageable, Bisected] {}
    PotentSulfur: [BlockData] {
        read!(get_potent_sulfur_state, PotentSulfurState, "potent_sulfur_state");
        write!(set_potent_sulfur_state, PotentSulfurState, "potent_sulfur_state");
    }
    Powerable: [BlockData] {
        read!(is_powered, bool, "powered");
        write!(set_powered, bool, "powered");
    }
    Rail: [Waterlogged] {
        read!(get_shape, RailShape, "shape");
        choices!(get_shapes, RailShape, "shape");
        write!(set_shape, RailShape, "shape");
    }
    RedstoneRail: [Powerable, Rail] {}
    RedstoneWallTorch: [Directional, Lightable] {}
    RedstoneWire: [AnaloguePowerable] {
        fn get_allowed_faces(&self) -> Vec<BlockFace> {
            projection::faces(self.data(), false, false)
        }
        face_read!(get_face, RedstoneConnection, false);
        face_write!(set_face, RedstoneConnection, false);
    }
    Repeater: [Directional, Powerable] {
        read!(get_delay, i32, "delay");
        bounds!(get_maximum_delay, "delay", 1);
        bounds!(get_minimum_delay, "delay", 0);
        read!(is_locked, bool, "locked");
        write!(set_delay, i32, "delay");
        write!(set_locked, bool, "locked");
    }
    ResinClump: [MultipleFacing, Waterlogged] {}
    RespawnAnchor: [BlockData] {
        read!(get_charges, i32, "charges");
        bounds!(get_maximum_charges, "charges", 1);
        write!(set_charges, i32, "charges");
    }
    Rotatable: [BlockData] {
        fn get_rotation(&self) -> Result<BlockFace> {
            projection::get_rotation(self.data())
        }
        fn set_rotation(&mut self, face: BlockFace) -> Result<()> {
            projection::set_rotation(self.data_mut(), face)
        }
    }
    Sapling: [BlockData] {
        bounds!(get_maximum_stage, "stage", 1);
        read!(get_stage, i32, "stage");
        write!(set_stage, i32, "stage");
    }
    Scaffolding: [Waterlogged] {
        read!(get_distance, i32, "distance");
        bounds!(get_maximum_distance, "distance", 1);
        read!(is_bottom, bool, "bottom");
        write!(set_bottom, bool, "bottom");
        write!(set_distance, i32, "distance");
    }
    SculkCatalyst: [BlockData] {
        read!(is_bloom, bool, "bloom");
        write!(set_bloom, bool, "bloom");
    }
    SculkSensor: [AnaloguePowerable, Waterlogged] {
        fn get_phase(&self) -> Result<SculkSensorPhase> {
            self.get_sculk_sensor_phase()
        }
        read!(get_sculk_sensor_phase, SculkSensorPhase, "sculk_sensor_phase");
        fn set_phase(&mut self, phase: SculkSensorPhase) -> Result<()> {
            self.set_sculk_sensor_phase(phase)
        }
        write!(set_sculk_sensor_phase, SculkSensorPhase, "sculk_sensor_phase");
    }
    SculkShrieker: [Waterlogged] {
        read!(is_can_summon, bool, "can_summon");
        read!(is_shrieking, bool, "shrieking");
        write!(set_can_summon, bool, "can_summon");
        write!(set_shrieking, bool, "shrieking");
    }
    SculkVein: [MultipleFacing, Waterlogged] {}
    SeaPickle: [Waterlogged] {
        bounds!(get_maximum_pickles, "pickles", 1);
        bounds!(get_minimum_pickles, "pickles", 0);
        read!(get_pickles, i32, "pickles");
        write!(set_pickles, i32, "pickles");
    }
    Segmentable: [BlockData] {
        bounds!(get_maximum_segment_amount, "segment_amount", 1);
        bounds!(get_minimum_segment_amount, "segment_amount", 0);
        read!(get_segment_amount, i32, "segment_amount");
        write!(set_segment_amount, i32, "segment_amount");
    }
    Shelf: [Directional, SideChaining, Waterlogged, Powerable] {}
    ShelfMushroom: [Ageable, Directional] {}
    SideChaining: [BlockData] {
        read!(get_side_chain, ChainPart, "side_chain");
        write!(set_side_chain, ChainPart, "side_chain");
    }
    Sign: [Rotatable, Waterlogged] {}
    Skull: [Powerable, Rotatable] {}
    Slab: [Waterlogged] {
        read!(get_type, SlabType, "type");
        write!(set_type, SlabType, "type");
    }
    SmallDripleaf: [Dripleaf, Bisected] {}
    Snow: [BlockData] {
        read!(get_layers, i32, "layers");
        bounds!(get_maximum_layers, "layers", 1);
        bounds!(get_minimum_layers, "layers", 0);
        write!(set_layers, i32, "layers");
    }
    Snowable: [BlockData] {
        read!(is_snowy, bool, "snowy");
        write!(set_snowy, bool, "snowy");
    }
    Speleothem: [Waterlogged] {
        read!(get_thickness, SpeleothemThickness, "thickness");
        read!(get_vertical_direction, BlockFace, "vertical_direction");
        choices!(get_vertical_directions, BlockFace, "vertical_direction");
        write!(set_thickness, SpeleothemThickness, "thickness");
        fn set_vertical_direction(&mut self, face: BlockFace) -> Result<()> {
            projection::set_direction(self.data_mut(), "vertical_direction", face)
        }
    }
    Stairs: [Bisected, Directional, Waterlogged] {
        read!(get_shape, StairsShape, "shape");
        write!(set_shape, StairsShape, "shape");
    }
    StructureBlock: [BlockData] {
        read!(get_mode, StructureBlockMode, "mode");
        write!(set_mode, StructureBlockMode, "mode");
    }
    Switch: [AttachableDirectional, Powerable] {
        read!(get_face, SwitchFace, "face");
        write!(set_face, SwitchFace, "face");
    }
    TNT: [BlockData] {
        read!(is_unstable, bool, "unstable");
        write!(set_unstable, bool, "unstable");
    }
    TechnicalPiston: [Directional] {
        read!(get_type, TechnicalPistonType, "type");
        write!(set_type, TechnicalPistonType, "type");
    }
    TestBlock: [BlockData] {
        read!(get_mode, TestBlockMode, "mode");
        write!(set_mode, TestBlockMode, "mode");
    }
    TrapDoor: [Bisected, Directional, Openable, Powerable, Waterlogged] {}
    TrialSpawner: [BlockData] {
        read!(get_trial_spawner_state, TrialSpawnerState, "trial_spawner_state");
        read!(is_ominous, bool, "ominous");
        write!(set_ominous, bool, "ominous");
        write!(set_trial_spawner_state, TrialSpawnerState, "trial_spawner_state");
    }
    Tripwire: [Attachable, MultipleFacing, Powerable] {
        read!(is_disarmed, bool, "disarmed");
        write!(set_disarmed, bool, "disarmed");
    }
    TripwireHook: [Attachable, Directional, Powerable] {}
    TurtleEgg: [Hatchable] {
        read!(get_eggs, i32, "eggs");
        bounds!(get_maximum_eggs, "eggs", 1);
        bounds!(get_minimum_eggs, "eggs", 0);
        write!(set_eggs, i32, "eggs");
    }
    Vault: [Directional] {
        fn get_trial_spawner_state(&self) -> Result<VaultState> {
            self.get_vault_state()
        }
        read!(get_vault_state, VaultState, "vault_state");
        read!(is_ominous, bool, "ominous");
        write!(set_ominous, bool, "ominous");
        fn set_trial_spawner_state(&mut self, state: VaultState) -> Result<()> {
            self.set_vault_state(state)
        }
        write!(set_vault_state, VaultState, "vault_state");
    }
    Wall: [Waterlogged] {
        face_read!(get_height, WallHeight, false);
        read!(is_up, bool, "up");
        face_write!(set_height, WallHeight, false);
        write!(set_up, bool, "up");
    }
    WallHangingSign: [Directional, Waterlogged] {}
    WallSign: [Directional, Waterlogged] {}
    WallSkull: [Directional, Powerable] {}
    Waterlogged: [BlockData] {
        read!(is_waterlogged, bool, "waterlogged");
        write!(set_waterlogged, bool, "waterlogged");
    }
}

impl<C: ProjectionClass> BlockData for TypedBlockData<C> {}
