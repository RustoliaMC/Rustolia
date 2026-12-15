//! Bukkit block-data traits and their source catalog.

use std::collections::BTreeSet;

use super::{BlockDataError, BlockDataState, PropertyKind, PropertyValue, Result, values::*};

/// An editable, detached Bukkit block state.
///
/// Associated types bind API values supplied by the server, such as an item
/// stack or a world location. Property validation uses the wrapper's
/// [`BlockDataState`]. World queries and state transformations use the server's
/// material registry and world rules.
pub trait BlockData: Clone {
    type SoundGroup;
    type ItemStack;
    type Block;
    type Location;
    type CollisionShape;
    type Color;
    type BlockState;

    fn state(&self) -> &BlockDataState;
    fn state_mut(&mut self) -> &mut BlockDataState;

    fn get_material(&self) -> &'static str {
        self.state().schema().material
    }

    /// Serializes all properties in state order.
    fn get_as_string(&self) -> String {
        self.get_as_string_with_options(false)
    }

    /// Optionally omits unspecified properties of a state created by parsing.
    fn get_as_string_with_options(&self, hide_unspecified: bool) -> String {
        self.state().as_string(hide_unspecified)
    }

    /// Applies explicitly parsed properties of the same material to a copy.
    fn merge(&self, other: &impl BlockData) -> Result<Self> {
        let state = self.state().merge(other.state())?;
        let mut result = self.clone_data();
        *result.state_mut() = state;
        Ok(result)
    }

    /// Checks equality or matches the properties explicitly parsed in `other`.
    fn matches(&self, other: Option<&impl BlockData>) -> bool {
        self.state().matches(other.map(BlockData::state))
    }

    fn clone_data(&self) -> Self {
        self.clone()
    }

    fn get_sound_group(&self) -> Self::SoundGroup;
    fn get_light_emission(&self) -> i32;
    fn is_occluding(&self) -> bool;
    fn requires_correct_tool_for_drops(&self) -> bool;
    fn is_preferred_tool(&self, tool: &Self::ItemStack) -> bool;
    fn get_piston_move_reaction(&self) -> PistonMoveReaction;

    /// Checks survival if the state were placed at the specified world block.
    fn is_supported(&self, block: &Self::Block) -> bool;

    /// Checks survival if the state were placed at the block at this location.
    fn is_supported_at(&self, location: &Self::Location) -> bool;

    /// Tests whether the face can support neighbors at the requested level.
    fn is_face_sturdy(&self, face: BlockFace, support: BlockSupport) -> bool;

    /// Computes the collision shape at a location without applying block updates.
    fn get_collision_shape(&self, location: &Self::Location) -> Self::CollisionShape;

    fn get_map_color(&self) -> Self::Color;

    /// Gets the item material used for placement, or air if there is none.
    fn get_placement_material(&self) -> &'static str;

    /// Rotates any applicable states using the block's rotation rules.
    fn rotate(&mut self, rotation: StructureRotation);

    /// Mirrors any applicable states using the block's mirroring rules.
    fn mirror(&mut self, mirror: Mirror);

    fn copy_to(&self, other: &mut impl BlockData) {
        self.state().copy_to(other.state_mut());
    }

    /// Creates a new state snapshot detached from a world location.
    fn create_block_state(&self) -> Self::BlockState;

    /// Gets the destroy speed for a player with default attributes and effects.
    fn get_destroy_speed(&self, item_stack: &Self::ItemStack) -> f32 {
        self.get_destroy_speed_with_enchantments(item_stack, false)
    }

    fn get_destroy_speed_with_enchantments(
        &self,
        item_stack: &Self::ItemStack,
        consider_enchantments: bool,
    ) -> f32;

    fn is_randomly_ticked(&self) -> bool;
    fn is_replaceable(&self) -> bool;
}

fn invalid_value(property: &'static str, value: impl ToString) -> BlockDataError {
    BlockDataError::InvalidValue {
        property,
        value: value.to_string(),
    }
}

fn read<T: StateValue>(state: &BlockDataState, key: &'static str) -> Result<T> {
    let value = state.get(key)?;
    T::decode(value).ok_or_else(|| invalid_value(key, value))
}

fn write<T: StateValue>(state: &mut BlockDataState, key: &'static str, value: T) -> Result<()> {
    let property = state
        .schema()
        .property(key)
        .ok_or_else(|| BlockDataError::UnknownProperty(key.into()))?;
    let encoded = value
        .candidates()
        .iter()
        .copied()
        .map(PropertyValue::Enum)
        .find(|&candidate| property.kind.accepts(candidate))
        .unwrap_or_else(|| value.encode());
    state.set(key, encoded)
}

fn kind(state: &BlockDataState, key: &'static str) -> Result<PropertyKind> {
    state
        .schema()
        .property(key)
        .map(|property| property.kind)
        .ok_or_else(|| BlockDataError::UnknownProperty(key.into()))
}

fn bounds(state: &BlockDataState, key: &'static str) -> Result<(i32, i32)> {
    match kind(state, key)? {
        PropertyKind::Integer { min, max } => Ok((min, max)),
        _ => Err(invalid_value(key, "expected an integer property")),
    }
}

fn choices<T: StateValue + Ord>(state: &BlockDataState, key: &'static str) -> Result<BTreeSet<T>> {
    match kind(state, key)? {
        PropertyKind::Enum(tokens) => tokens
            .iter()
            .map(|&token| {
                T::decode(PropertyValue::Enum(token)).ok_or_else(|| invalid_value(key, token))
            })
            .collect(),
        _ => Err(invalid_value(key, "expected an enum property")),
    }
}

fn set_direction(state: &mut BlockDataState, key: &'static str, face: BlockFace) -> Result<()> {
    if !choices::<BlockFace>(state, key)?.contains(&face) {
        return Err(BlockDataError::InvalidFace(face));
    }
    write(state, key, face)
}

const CARTESIAN: [BlockFace; 6] = [
    BlockFace::North,
    BlockFace::East,
    BlockFace::South,
    BlockFace::West,
    BlockFace::Up,
    BlockFace::Down,
];

fn face_key(state: &BlockDataState, face: BlockFace, boolean: bool) -> Result<&'static str> {
    let key = face.as_str();
    let property = state.schema().property(key);
    let valid_faces = if boolean {
        &CARTESIAN[..]
    } else {
        &CARTESIAN[..4]
    };
    if !valid_faces.contains(&face)
        || !property.is_some_and(|property| {
            matches!(
                (boolean, property.kind),
                (true, PropertyKind::Boolean) | (false, PropertyKind::Enum(_))
            )
        })
    {
        return Err(BlockDataError::InvalidFace(face));
    }
    Ok(key)
}

fn faces(state: &BlockDataState, boolean: bool, only_set: bool) -> BTreeSet<BlockFace> {
    CARTESIAN
        .into_iter()
        .filter(|&face| {
            face_key(state, face, boolean)
                .is_ok_and(|key| !only_set || state.get(key) == Ok(PropertyValue::Boolean(true)))
        })
        .collect()
}

fn index_key(index: i32, keys: &[&'static str]) -> Result<&'static str> {
    usize::try_from(index)
        .ok()
        .and_then(|index| keys.get(index).copied())
        .ok_or(BlockDataError::InvalidIndex {
            index,
            count: keys.len() as i32,
        })
}

fn set_indices(state: &BlockDataState, keys: &[&'static str]) -> Result<BTreeSet<i32>> {
    let mut set = BTreeSet::new();
    for (index, key) in keys.iter().enumerate() {
        if read::<bool>(state, key)? {
            set.insert(index as i32);
        }
    }
    Ok(set)
}

const ROTATION_CYCLE: [BlockFace; 16] = [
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

const BOTTLES: &[&str] = &["has_bottle_0", "has_bottle_1", "has_bottle_2"];
const BOOKSHELF_SLOTS: &[&str] = &[
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
];

macro_rules! read {
    ($method:ident, $ty:ty, $key:literal) => {
        fn $method(&self) -> Result<$ty> {
            read(self.state(), $key)
        }
    };
}

macro_rules! write {
    ($method:ident, $ty:ty, $key:literal) => {
        fn $method(&mut self, value: $ty) -> Result<()> {
            write(self.state_mut(), $key, value)
        }
    };
}

macro_rules! bounds {
    ($method:ident, $key:literal, $end:tt) => {
        fn $method(&self) -> Result<i32> {
            Ok(bounds(self.state(), $key)?.$end)
        }
    };
}

macro_rules! choices {
    ($method:ident, $ty:ty, $key:literal) => {
        fn $method(&self) -> Result<BTreeSet<$ty>> {
            choices(self.state(), $key)
        }
    };
}

macro_rules! face_read {
    ($method:ident, $ty:ty, $boolean:literal) => {
        fn $method(&self, face: BlockFace) -> Result<$ty> {
            let key = face_key(self.state(), face, $boolean)?;
            read(self.state(), key)
        }
    };
}

macro_rules! face_write {
    ($method:ident, $ty:ty, $boolean:literal) => {
        fn $method(&mut self, face: BlockFace, value: $ty) -> Result<()> {
            let key = face_key(self.state(), face, $boolean)?;
            write(self.state_mut(), key, value)
        }
    };
}

macro_rules! interfaces {
    (
        common {
            $($(#[$common_attr:meta])* $common:ident : [$first:ident $(, $parent:ident)*] { $($body:tt)* })*
        }
        specialized {
            $($(#[$special_attr:meta])* $special:ident : [$first_base:ident $(, $base:ident)*] { $($methods:tt)* })*
        }
    ) => {
        $($(#[$common_attr])* pub trait $common: $first $(+ $parent)* { $($body)* })*

        pub mod specialized {
            use super::*;

            $($(#[$special_attr])* pub trait $special: $first_base $(+ $base)* { $($methods)* })*
        }

        #[allow(deprecated)]
        pub use specialized::*;

        /// One interface declared in the pinned Bukkit block-data packages.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Interface { BlockData, $($common,)* $($special,)* }

        impl Interface {
            pub const ALL: &'static [Self] = &[Self::BlockData, $(Self::$common,)* $(Self::$special,)*];

            pub const fn name(self) -> &'static str {
                match self {
                    Self::BlockData => "BlockData",
                    $(Self::$common => stringify!($common),)*
                    $(Self::$special => stringify!($special),)*
                }
            }

            /// Source path relative to the Java block-data package.
            pub const fn source_file(self) -> &'static str {
                match self {
                    Self::BlockData => "BlockData.java",
                    $(Self::$common => concat!(stringify!($common), ".java"),)*
                    $(Self::$special => concat!("type/", stringify!($special), ".java"),)*
                }
            }

            /// Direct Java superinterfaces within the block-data packages.
            pub const fn parents(self) -> &'static [Self] {
                match self {
                    Self::BlockData => &[],
                    $(Self::$common => &[Self::$first $(, Self::$parent)*],)*
                    $(Self::$special => &[Self::$first_base $(, Self::$base)*],)*
                }
            }

            pub fn extends(self, other: Self) -> bool {
                self == other || self.parents().iter().any(|parent| parent.extends(other))
            }
        }
    };
}

/// Package declarations in addition to the interface sources in [`Interface::ALL`].
pub const PACKAGE_SOURCES: &[&str] = &["package-info.java", "type/package-info.java"];

interfaces! {
    common {
        /// `age` represents the different growth stages that a crop-like block can go through.
        Ageable: [BlockData] {
            read!(get_age, i32, "age");
            bounds!(get_maximum_age, "age", 1);
            write!(set_age, i32, "age");
        }
        /// A block with a variable redstone power level.
        AnaloguePowerable: [BlockData] {
            bounds!(get_maximum_power, "power", 1);
            read!(get_power, i32, "power");
            write!(set_power, i32, "power");
        }
        /// `attached` denotes whether a tripwire hook or string forms a complete tripwire circuit and is ready to trigger.
        Attachable: [BlockData] {
            read!(is_attached, bool, "attached");
            write!(set_attached, bool, "attached");
        }
        /// A directional block mounted on a face of another block.
        AttachableDirectional: [FaceAttachable, Directional] {
            fn get_attached_block_face(&self) -> Result<BlockFace> {
                Ok(match self.get_attached_face()? {
                    AttachedFace::Floor => BlockFace::Down,
                    AttachedFace::Ceiling => BlockFace::Up,
                    AttachedFace::Wall => self.get_facing()?.opposite(),
                })
            }
        }
        /// `half` denotes which half of a two block tall material this block is.
        Bisected: [BlockData] {
            read!(get_half, Half, "half");
            write!(set_half, Half, "half");
        }
        /// `dusted` represents how far uncovered by brush the block is.
        Brushable: [BlockData] {
            read!(get_dusted, i32, "dusted");
            bounds!(get_maximum_dusted, "dusted", 1);
            write!(set_dusted, i32, "dusted");
        }
        /// A block that can face in a material-dependent set of directions.
        Directional: [BlockData] {
            choices!(get_faces, BlockFace, "facing");
            read!(get_facing, BlockFace, "facing");
            fn set_facing(&mut self, face: BlockFace) -> Result<()> {
                set_direction(self.state_mut(), "facing", face)
            }
        }
        /// A block mounted on a floor, wall, or ceiling.
        FaceAttachable: [BlockData] {
            read!(get_attached_face, AttachedFace, "face");
            write!(set_attached_face, AttachedFace, "face");
        }
        /// `hanging` denotes whether the lantern is hanging from a block.
        Hangable: [BlockData] {
            read!(is_hanging, bool, "hanging");
            write!(set_hanging, bool, "hanging");
        }
        /// A block with a material-dependent hatch stage.
        Hatchable: [BlockData] {
            read!(get_hatch, i32, "hatch");
            bounds!(get_maximum_hatch, "hatch", 1);
            write!(set_hatch, i32, "hatch");
        }
        /// A block with a material-dependent level. For water and lava, 0 is a source,
        /// levels 1–7 are progressively lower, and 8–15 represent falling fluid.
        Levelled: [BlockData] {
            read!(get_level, i32, "level");
            bounds!(get_maximum_level, "level", 1);
            bounds!(get_minimum_level, "level", 0);
            write!(set_level, i32, "level");
        }
        /// A block that can be lit or unlit.
        Lightable: [BlockData] {
            read!(is_lit, bool, "lit");
            write!(set_lit, bool, "lit");
        }
        /// A block with independently enabled faces. Only faces in its allowed set can be accessed.
        MultipleFacing: [BlockData] {
            fn get_allowed_faces(&self) -> BTreeSet<BlockFace> {
                faces(self.state(), true, false)
            }
            fn get_faces(&self) -> BTreeSet<BlockFace> {
                faces(self.state(), true, true)
            }
            face_read!(has_face, bool, true);
            face_write!(set_face, bool, true);
        }
        /// `open` denotes whether this block is currently opened.
        Openable: [BlockData] {
            read!(is_open, bool, "open");
            write!(set_open, bool, "open");
        }
        /// A block oriented along one of its allowed axes.
        Orientable: [BlockData] {
            choices!(get_axes, Axis, "axis");
            read!(get_axis, Axis, "axis");
            write!(set_axis, Axis, "axis");
        }
        /// A block with a boolean redstone power state.
        Powerable: [BlockData] {
            read!(is_powered, bool, "powered");
            write!(set_powered, bool, "powered");
        }
        /// A rail whose possible shapes depend on the material.
        Rail: [Waterlogged] {
            read!(get_shape, RailShape, "shape");
            choices!(get_shapes, RailShape, "shape");
            write!(set_shape, RailShape, "shape");
        }
        /// `rotation` represents the current rotation of this block.
        Rotatable: [BlockData] {
            /// Resolves Minecraft's rotation segment to a horizontal Bukkit face.
            fn get_rotation(&self) -> Result<BlockFace> {
                let segment = read::<i32>(self.state(), "rotation")?;
                usize::try_from(segment).ok().and_then(|index| ROTATION_CYCLE.get(index).copied())
                    .ok_or_else(|| invalid_value("rotation", segment))
            }

            fn set_rotation(&mut self, face: BlockFace) -> Result<()> {
                let segment = ROTATION_CYCLE.iter().position(|&candidate| candidate == face)
                    .ok_or(BlockDataError::InvalidFace(face))?;
                write(self.state_mut(), "rotation", segment as i32)
            }
        }
        /// A block with a configurable number of segments.
        Segmentable: [BlockData] {
            bounds!(get_maximum_segment_amount, "segment_amount", 1);
            bounds!(get_minimum_segment_amount, "segment_amount", 0);
            read!(get_segment_amount, i32, "segment_amount");
            write!(set_segment_amount, i32, "segment_amount");
        }
        /// `side_chain` represents the current side of this block.
        SideChaining: [BlockData] {
            read!(get_side_chain, ChainPart, "side_chain");
            write!(set_side_chain, ChainPart, "side_chain");
        }
        /// `snowy` denotes whether this block has a snow covered side and top texture (normally because the block above is snow).
        Snowable: [BlockData] {
            read!(is_snowy, bool, "snowy");
            write!(set_snowy, bool, "snowy");
        }
        /// A block that can contain water.
        Waterlogged: [BlockData] {
            read!(is_waterlogged, bool, "waterlogged");
            write!(set_waterlogged, bool, "waterlogged");
        }
    }
    specialized {
        AmethystCluster: [Directional, Waterlogged] {}
        /// `leaves` represents the size of the leaves on this bamboo block.
        Bamboo: [Ageable, Sapling] {
            read!(get_leaves, BambooLeaves, "leaves");
            write!(set_leaves, BambooLeaves, "leaves");
        }
        Barrel: [Directional, Openable] {}
        /// Similar to `Bisected`, `part` denotes which half of the bed this block corresponds to.
        Bed: [Directional] {
            read!(get_part, BedPart, "part");
            read!(is_occupied, bool, "occupied");
            write!(set_occupied, bool, "occupied");
            write!(set_part, BedPart, "part");
        }
        /// `honey_level` represents the amount of honey stored in the hive.
        Beehive: [Directional] {
            read!(get_honey_level, i32, "honey_level");
            bounds!(get_maximum_honey_level, "honey_level", 1);
            write!(set_honey_level, i32, "honey_level");
        }
        /// `attachment` denotes how the bell is attached to its block.
        Bell: [Directional, Powerable] {
            read!(get_attachment, BellAttachment, "attachment");
            write!(set_attachment, BellAttachment, "attachment");
        }
        /// `tilt` indicates how far the leaf is tilted.
        BigDripleaf: [Dripleaf] {
            read!(get_tilt, Tilt, "tilt");
            write!(set_tilt, Tilt, "tilt");
        }
        /// A brewing stand with three zero-based bottle positions.
        BrewingStand: [BlockData] {
            fn get_bottles(&self) -> Result<BTreeSet<i32>> {
                set_indices(self.state(), BOTTLES)
            }
            fn get_maximum_bottles(&self) -> i32 {
                BOTTLES.len() as i32
            }
            fn has_bottle(&self, index: i32) -> Result<bool> {
                let key = index_key(index, BOTTLES)?;
                read(self.state(), key)
            }
            fn set_bottle(&mut self, index: i32, value: bool) -> Result<()> {
                let key = index_key(index, BOTTLES)?;
                write(self.state_mut(), key, value)
            }
        }
        /// `drag` indicates whether a force will be applied on entities moving through this block.
        BubbleColumn: [BlockData] {
            read!(is_drag, bool, "drag");
            write!(set_drag, bool, "drag");
        }
        /// `bites` represents the amount of bites which have been taken from this slice of cake.
        Cake: [BlockData] {
            read!(get_bites, i32, "bites");
            bounds!(get_maximum_bites, "bites", 1);
            write!(set_bites, i32, "bites");
        }
        CalibratedSculkSensor: [Directional, SculkSensor] {}
        /// `signal_fire` denotes whether the fire is extra smokey due to having a hay bale placed beneath it.
        Campfire: [Directional, Lightable, Waterlogged] {
            read!(is_signal_fire, bool, "signal_fire");
            write!(set_signal_fire, bool, "signal_fire");
        }
        /// `candles` represents the number of candles which are present.
        Candle: [Lightable, Waterlogged] {
            read!(get_candles, i32, "candles");
            bounds!(get_maximum_candles, "candles", 1);
            bounds!(get_minimum_candles, "candles", 0);
            write!(set_candles, i32, "candles");
        }
        CaveVines: [Ageable, CaveVinesPlant] {}
        /// `berries` indicates whether the block has berries.
        CaveVinesPlant: [BlockData] {
            read!(has_berries, bool, "berries");
            #[deprecated(note = "Use has_berries.")]
            fn is_berries(&self) -> Result<bool> {
                self.has_berries()
            }
            write!(set_berries, bool, "berries");
        }
        Chain: [Orientable, Waterlogged] {}
        /// `type` represents which part of a double chest this block is, or if it is a single chest.
        Chest: [Directional, Waterlogged] {
            read!(get_type, ChestType, "type");
            write!(set_type, ChestType, "type");
        }
        /// A chiseled bookshelf with six zero-based slots.
        ChiseledBookshelf: [Directional] {
            fn get_maximum_occupied_slots(&self) -> i32 {
                BOOKSHELF_SLOTS.len() as i32
            }
            fn get_occupied_slots(&self) -> Result<BTreeSet<i32>> {
                set_indices(self.state(), BOOKSHELF_SLOTS)
            }
            fn is_slot_occupied(&self, index: i32) -> Result<bool> {
                let key = index_key(index, BOOKSHELF_SLOTS)?;
                read(self.state(), key)
            }
            fn set_slot_occupied(&mut self, index: i32, value: bool) -> Result<()> {
                let key = index_key(index, BOOKSHELF_SLOTS)?;
                write(self.state_mut(), key, value)
            }
        }
        Cocoa: [Ageable, Directional] {}
        /// `conditional` denotes whether this command block is conditional or not, i.e.
        CommandBlock: [Directional] {
            read!(is_conditional, bool, "conditional");
            write!(set_conditional, bool, "conditional");
        }
        /// `mode` indicates what mode this comparator will operate in.
        Comparator: [Directional, Powerable] {
            read!(get_mode, ComparatorMode, "mode");
            write!(set_mode, ComparatorMode, "mode");
        }
        CopperBulb: [Lightable, Powerable] {}
        /// `copper_golem_pose` indicates the pose the statue stands.
        CopperGolemStatue: [BlockData, Directional, Waterlogged] {
            read!(get_copper_golem_pose, CopperGolemStatuePose, "copper_golem_pose");
            write!(set_copper_golem_pose, CopperGolemStatuePose, "copper_golem_pose");
        }
        CoralWallFan: [Directional, Waterlogged] {}
        /// `orientation` is the direction the block is facing.
        Crafter: [BlockData] {
            read!(get_orientation, Orientation, "orientation");
            read!(is_crafting, bool, "crafting");
            read!(is_triggered, bool, "triggered");
            write!(set_crafting, bool, "crafting");
            write!(set_orientation, Orientation, "orientation");
            write!(set_triggered, bool, "triggered");
        }
        /// `creaking_heart_state` is the state of the block depending on the time and its position.
        CreakingHeart: [Orientable] {
            read!(get_creaking_heart_state, CreakingHeartState, "creaking_heart_state");
            #[deprecated(since = "1.21.5", note = "Use get_creaking_heart_state.")]
            fn is_active(&self) -> Result<bool> {
                Ok(self.get_creaking_heart_state()? != CreakingHeartState::Uprooted)
            }
            read!(is_natural, bool, "natural");
            #[deprecated(since = "1.21.5", note = "Use set_creaking_heart_state.")]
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
        /// `inverted` denotes whether this daylight detector is in the inverted mode, i.e. activates in the absence of light rather than presence.
        DaylightDetector: [AnaloguePowerable] {
            read!(is_inverted, bool, "inverted");
            write!(set_inverted, bool, "inverted");
        }
        DecoratedPot: [Directional, Waterlogged] {
            read!(is_cracked, bool, "cracked");
            write!(set_cracked, bool, "cracked");
        }
        /// Similar to `Powerable`, `triggered` indicates whether or not the dispenser is currently activated.
        Dispenser: [Directional] {
            read!(is_triggered, bool, "triggered");
            write!(set_triggered, bool, "triggered");
        }
        /// `hinge` indicates which hinge this door is attached to and will rotate around when opened.
        Door: [Bisected, Directional, Openable, Powerable] {
            read!(get_hinge, DoorHinge, "hinge");
            write!(set_hinge, DoorHinge, "hinge");
        }
        /// Represents a dried ghast block data.
        DriedGhast: [Directional, Waterlogged] {
            read!(get_hydration, i32, "hydration");
            bounds!(get_maximum_hydration, "hydration", 1);
            write!(set_hydration, i32, "hydration");
        }
        Dripleaf: [Directional, Waterlogged] {}
        /// `eye` denotes whether this end portal frame has been activated by having an eye of ender placed in it.
        EndPortalFrame: [Directional] {
            read!(has_eye, bool, "eye");
            write!(set_eye, bool, "eye");
        }
        EnderChest: [Directional, Waterlogged] {}
        /// The `moisture` level of farmland indicates how close it is to a water source (if any).
        Farmland: [BlockData] {
            bounds!(get_maximum_moisture, "moisture", 1);
            read!(get_moisture, i32, "moisture");
            write!(set_moisture, i32, "moisture");
        }
        Fence: [MultipleFacing, Waterlogged] {}
        /// md_5's mixtape.
        Fire: [Ageable, MultipleFacing] {}
        /// `flower_amount` represents the number of flowers.
        FlowerBed: [Directional] {
            read!(get_flower_amount, i32, "flower_amount");
            bounds!(get_maximum_flower_amount, "flower_amount", 1);
            bounds!(get_minimum_flower_amount, "flower_amount", 0);
            write!(set_flower_amount, i32, "flower_amount");
        }
        Furnace: [Directional, Lightable] {}
        /// `in_wall` indicates if the fence gate is attached to a wall, and if true the texture is lowered by a small amount to blend in better.
        Gate: [Directional, Openable, Powerable] {
            read!(is_in_wall, bool, "in_wall");
            write!(set_in_wall, bool, "in_wall");
        }
        GlassPane: [MultipleFacing, Waterlogged] {}
        GlowLichen: [MultipleFacing, Waterlogged] {}
        Grindstone: [AttachableDirectional] {}
        /// `tip` indicates whether this block is a tip.
        HangingMoss: [BlockData] {
            read!(is_tip, bool, "tip");
            write!(set_tip, bool, "tip");
        }
        HangingSign: [Attachable, Rotatable, Waterlogged] {}
        /// A hopper, which is enabled when it receives no redstone power.
        Hopper: [Directional] {
            read!(is_enabled, bool, "enabled");
            write!(set_enabled, bool, "enabled");
        }
        /// `orientation` is the direction the block is facing.
        Jigsaw: [BlockData] {
            read!(get_orientation, Orientation, "orientation");
            write!(set_orientation, Orientation, "orientation");
        }
        /// `has_record` is a quick flag to check whether this jukebox has a record inside it.
        Jukebox: [BlockData] {
            read!(has_record, bool, "has_record");
            write!(set_has_record, bool, "has_record");
        }
        Ladder: [Directional, Waterlogged] {}
        Lantern: [Hangable, Waterlogged] {}
        LeafLitter: [Segmentable, Directional] {}
        /// `persistent` indicates whether or not leaves will be checked by the server to see if they are subject to decay or not.
        Leaves: [Waterlogged] {
            read!(get_distance, i32, "distance");
            bounds!(get_maximum_distance, "distance", 1);
            bounds!(get_minimum_distance, "distance", 0);
            read!(is_persistent, bool, "persistent");
            write!(set_distance, i32, "distance");
            write!(set_persistent, bool, "persistent");
        }
        /// `has_book` is a quick flag to check whether this lectern has a book inside it.
        Lectern: [Directional, Powerable] {
            read!(has_book, bool, "has_book");
            write!(set_has_book, bool, "has_book");
        }
        Light: [Levelled, Waterlogged] {}
        LightningRod: [Directional, Powerable, Waterlogged] {}
        MangrovePropagule: [Ageable, Hangable, Sapling, Waterlogged] {}
        /// This class encompasses the `north`, `east`, `south`, `west`, height flags which are used to set the height of a face.
        MossyCarpet: [BlockData] {
            face_read!(get_height, WallHeight, false);
            read!(is_bottom, bool, "bottom");
            write!(set_bottom, bool, "bottom");
            face_write!(set_height, WallHeight, false);
        }
        /// `instrument` is the type of sound made when this note block is activated.
        NoteBlock: [Powerable] {
            read!(get_instrument, Instrument, "instrument");
            read!(get_note, Note, "note");
            write!(set_instrument, Instrument, "instrument");
            write!(set_note, Note, "note");
        }
        Observer: [Directional, Powerable] {}
        /// `extended` denotes whether the piston head is currently extended or not.
        Piston: [Directional] {
            read!(is_extended, bool, "extended");
            write!(set_extended, bool, "extended");
        }
        /// `short` denotes this piston head is shorter than the usual amount because it is currently retracting.
        PistonHead: [TechnicalPiston] {
            read!(is_short, bool, "short");
            write!(set_short, bool, "short");
        }
        PitcherCrop: [Ageable, Bisected] {}
        /// The legacy name for speleothem data.
        #[deprecated(since = "26.2.0", note = "Use Speleothem.")]
        PointedDripstone: [Speleothem] {}
        /// `potent_sulfur_state` represents the environmental state of the block and whether it can form a geyser.
        PotentSulfur: [BlockData] {
            read!(get_potent_sulfur_state, PotentSulfurState, "potent_sulfur_state");
            write!(set_potent_sulfur_state, PotentSulfurState, "potent_sulfur_state");
        }
        /// A type of minecart rail which interacts with redstone in one way or another.
        RedstoneRail: [Powerable, Rail] {}
        RedstoneWallTorch: [Directional, Lightable] {}
        /// `north`, `east`, `south`, `west` represent the types of connections this redstone wire has to adjacent blocks.
        RedstoneWire: [AnaloguePowerable] {
            fn get_allowed_faces(&self) -> BTreeSet<BlockFace> {
                faces(self.state(), false, false)
            }
            face_read!(get_face, RedstoneConnection, false);
            face_write!(set_face, RedstoneConnection, false);
        }
        /// `delay` is the propagation delay of a repeater, i.e. how many ticks before it will be activated from a current change and propagate it to the next block.
        Repeater: [Directional, Powerable] {
            read!(get_delay, i32, "delay");
            bounds!(get_maximum_delay, "delay", 1);
            bounds!(get_minimum_delay, "delay", 0);
            read!(is_locked, bool, "locked");
            write!(set_delay, i32, "delay");
            write!(set_locked, bool, "locked");
        }
        ResinClump: [MultipleFacing, Waterlogged] {}
        /// `charges` represents the amount of times the anchor may still be used.
        RespawnAnchor: [BlockData] {
            read!(get_charges, i32, "charges");
            bounds!(get_maximum_charges, "charges", 1);
            write!(set_charges, i32, "charges");
        }
        /// `stage` represents the growth stage of a sapling.
        Sapling: [BlockData] {
            bounds!(get_maximum_stage, "stage", 1);
            read!(get_stage, i32, "stage");
            write!(set_stage, i32, "stage");
        }
        /// `bottom` indicates whether the scaffolding is floating or not.
        Scaffolding: [Waterlogged] {
            read!(get_distance, i32, "distance");
            bounds!(get_maximum_distance, "distance", 1);
            read!(is_bottom, bool, "bottom");
            write!(set_bottom, bool, "bottom");
            write!(set_distance, i32, "distance");
        }
        /// `bloom` indicates whether the sculk catalyst is actively spreading the sculk or not.
        SculkCatalyst: [BlockData] {
            read!(is_bloom, bool, "bloom");
            write!(set_bloom, bool, "bloom");
        }
        /// `sculk_sensor_phase` indicates the current operational phase of the sensor.
        SculkSensor: [AnaloguePowerable, Waterlogged] {
            #[deprecated(note = "Use get_sculk_sensor_phase.")]
            fn get_phase(&self) -> Result<SculkSensorPhase> {
                self.get_sculk_sensor_phase()
            }
            read!(get_sculk_sensor_phase, SculkSensorPhase, "sculk_sensor_phase");
            #[deprecated(note = "Use set_sculk_sensor_phase.")]
            fn set_phase(&mut self, phase: SculkSensorPhase) -> Result<()> {
                self.set_sculk_sensor_phase(phase)
            }
            write!(set_sculk_sensor_phase, SculkSensorPhase, "sculk_sensor_phase");
        }
        /// `can_summon` indicates whether the sculk shrieker can summon the warden.
        SculkShrieker: [Waterlogged] {
            read!(is_can_summon, bool, "can_summon");
            read!(is_shrieking, bool, "shrieking");
            write!(set_can_summon, bool, "can_summon");
            write!(set_shrieking, bool, "shrieking");
        }
        SculkVein: [MultipleFacing, Waterlogged] {}
        /// `pickles` indicates the number of pickles in this block.
        SeaPickle: [Waterlogged] {
            bounds!(get_maximum_pickles, "pickles", 1);
            bounds!(get_minimum_pickles, "pickles", 0);
            read!(get_pickles, i32, "pickles");
            write!(set_pickles, i32, "pickles");
        }
        Shelf: [Directional, SideChaining, Waterlogged, Powerable] {}
        ShelfMushroom: [Ageable, Directional] {}
        Sign: [Rotatable, Waterlogged] {}
        Skull: [Powerable, Rotatable] {}
        /// `type` represents what state the slab is in - either top, bottom, or a double slab occupying the full block.
        Slab: [Waterlogged] {
            read!(get_type, SlabType, "type");
            write!(set_type, SlabType, "type");
        }
        SmallDripleaf: [Dripleaf, Bisected] {}
        /// `layers` represents the amount of layers of snow which are present in this block.
        Snow: [BlockData] {
            read!(get_layers, i32, "layers");
            bounds!(get_maximum_layers, "layers", 1);
            bounds!(get_minimum_layers, "layers", 0);
            write!(set_layers, i32, "layers");
        }
        /// A formation with a thickness and a material-dependent vertical direction.
        Speleothem: [Waterlogged] {
            read!(get_thickness, SpeleothemThickness, "thickness");
            read!(get_vertical_direction, BlockFace, "vertical_direction");
            choices!(get_vertical_directions, BlockFace, "vertical_direction");
            write!(set_thickness, SpeleothemThickness, "thickness");
            fn set_vertical_direction(&mut self, face: BlockFace) -> Result<()> {
                set_direction(self.state_mut(), "vertical_direction", face)
            }
        }
        /// `shape` represents the texture and bounding box shape of these stairs.
        Stairs: [Bisected, Directional, Waterlogged] {
            read!(get_shape, StairsShape, "shape");
            write!(set_shape, StairsShape, "shape");
        }
        /// `mode` represents the different modes in which this structure block may operate.
        StructureBlock: [BlockData] {
            read!(get_mode, StructureBlockMode, "mode");
            write!(set_mode, StructureBlockMode, "mode");
        }
        Switch: [AttachableDirectional, Powerable] {
            // Java redeclares getAttachedFace and setAttachedFace here with
            // the same signature. Rust inherits them directly from FaceAttachable.
            #[allow(deprecated)]
            #[deprecated(since = "1.15.2", note = "Use get_attached_face.")]
            fn get_face(&self) -> Result<SwitchFace> {
                self.get_attached_face().map(SwitchFace::from)
            }

            #[allow(deprecated)]
            #[deprecated(since = "1.15.2", note = "Use set_attached_face.")]
            fn set_face(&mut self, face: SwitchFace) -> Result<()> {
                self.set_attached_face(face.into())
            }
        }
        /// `unstable` indicates whether this TNT will explode on punching.
        TNT: [BlockData] {
            read!(is_unstable, bool, "unstable");
            write!(set_unstable, bool, "unstable");
        }
        /// `type` represents the type of piston which this (technical) block corresponds to.
        TechnicalPiston: [Directional] {
            read!(get_type, TechnicalPistonType, "type");
            write!(set_type, TechnicalPistonType, "type");
        }
        /// `mode` is the reaction of the block to a redstone pulse or its supply.
        TestBlock: [BlockData] {
            read!(get_mode, TestBlockMode, "mode");
            write!(set_mode, TestBlockMode, "mode");
        }
        TrapDoor: [Bisected, Directional, Openable, Powerable, Waterlogged] {}
        /// `trial_spawner_state` indicates the current operational phase of the spawner.
        TrialSpawner: [BlockData] {
            read!(get_trial_spawner_state, TrialSpawnerState, "trial_spawner_state");
            read!(is_ominous, bool, "ominous");
            write!(set_ominous, bool, "ominous");
            write!(set_trial_spawner_state, TrialSpawnerState, "trial_spawner_state");
        }
        /// `disarmed` denotes that the tripwire was broken with shears and will not subsequently produce a current when destroyed.
        Tripwire: [Attachable, MultipleFacing, Powerable] {
            read!(is_disarmed, bool, "disarmed");
            write!(set_disarmed, bool, "disarmed");
        }
        TripwireHook: [Attachable, Directional, Powerable] {}
        /// `eggs` is the number of eggs which appear in this block.
        TurtleEgg: [Hatchable] {
            read!(get_eggs, i32, "eggs");
            bounds!(get_maximum_eggs, "eggs", 1);
            bounds!(get_minimum_eggs, "eggs", 0);
            write!(set_eggs, i32, "eggs");
        }
        /// `vault_state` indicates the current operational phase of the vault block.
        Vault: [Directional] {
            #[deprecated(since = "1.21.3", note = "Use get_vault_state.")]
            fn get_trial_spawner_state(&self) -> Result<VaultState> {
                self.get_vault_state()
            }
            read!(get_vault_state, VaultState, "vault_state");
            read!(is_ominous, bool, "ominous");
            write!(set_ominous, bool, "ominous");
            #[deprecated(since = "1.21.3", note = "Use set_vault_state.")]
            fn set_trial_spawner_state(&mut self, state: VaultState) -> Result<()> {
                self.set_vault_state(state)
            }
            write!(set_vault_state, VaultState, "vault_state");
        }
        /// This class encompasses the `north`, `east`, `south`, `west`, height flags which are used to set the height of a wall.
        Wall: [Waterlogged] {
            face_read!(get_height, WallHeight, false);
            read!(is_up, bool, "up");
            face_write!(set_height, WallHeight, false);
            write!(set_up, bool, "up");
        }
        WallHangingSign: [Directional, Waterlogged] {}
        WallSign: [Directional, Waterlogged] {}
        WallSkull: [Directional, Powerable] {}
    }
}
