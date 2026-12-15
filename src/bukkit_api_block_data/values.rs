//! Enum values and Rust module names for Java's nested types.
//!
//! Enum ordinals and Java names follow the pinned declarations. String parsing
//! accepts the serialized state tokens, with the Java name available separately.

use std::{fmt, str::FromStr};

use super::{BlockDataError, PropertyValue, Result};

/// A string with no corresponding variant in the requested enum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseEnumError {
    pub enum_name: &'static str,
    pub value: String,
}

impl fmt::Display for ParseEnumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown {} value {:?}", self.enum_name, self.value)
    }
}

impl std::error::Error for ParseEnumError {}

pub(super) trait StateValue: Copy + fmt::Display {
    fn decode(value: PropertyValue) -> Option<Self>;
    fn candidates(self) -> &'static [&'static str] {
        &[]
    }
    fn encode(self) -> PropertyValue;
}

macro_rules! enums {
    ($($(#[$attr:meta])* $name:ident {
        $($variant:ident => ($java:literal, $token:literal $(, $alias:literal)*),)+
    })+) => {
        $(
            $(#[$attr])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub enum $name { $($variant),+ }

            #[allow(deprecated)]
            impl $name {
                pub const ALL: &'static [Self] = &[$(Self::$variant),+];

                pub const fn ordinal(self) -> usize { self as usize }

                pub fn from_ordinal(ordinal: usize) -> Option<Self> {
                    Self::ALL.get(ordinal).copied()
                }

                pub const fn java_name(self) -> &'static str {
                    match self { $(Self::$variant => $java),+ }
                }

                pub fn from_java_name(name: &str) -> Option<Self> {
                    match name { $($java => Some(Self::$variant),)+ _ => None }
                }

                pub const fn as_str(self) -> &'static str {
                    match self { $(Self::$variant => $token),+ }
                }
            }

            #[allow(deprecated)]
            impl FromStr for $name {
                type Err = ParseEnumError;

                fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
                    match text {
                        $($token $(| $alias)* => Ok(Self::$variant),)+
                        _ => Err(ParseEnumError { enum_name: stringify!($name), value: text.into() }),
                    }
                }
            }

            #[allow(deprecated)]
            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str(self.as_str())
                }
            }

            #[allow(deprecated)]
            impl StateValue for $name {
                fn decode(value: PropertyValue) -> Option<Self> {
                    match value {
                        PropertyValue::Enum(text) => text.parse().ok(),
                        _ => None,
                    }
                }

                fn candidates(self) -> &'static [&'static str] {
                    match self { $(Self::$variant => &[$token $(, $alias)*]),+ }
                }

                fn encode(self) -> PropertyValue {
                    PropertyValue::Enum(self.as_str())
                }
            }
        )+
    };
}

enums! {
    Axis {
        X => ("X", "x"),
        Y => ("Y", "y"),
        Z => ("Z", "z"),
    }
    BlockFace {
        North => ("NORTH", "north"),
        East => ("EAST", "east"),
        South => ("SOUTH", "south"),
        West => ("WEST", "west"),
        Up => ("UP", "up"),
        Down => ("DOWN", "down"),
        NorthEast => ("NORTH_EAST", "north_east"),
        NorthWest => ("NORTH_WEST", "north_west"),
        SouthEast => ("SOUTH_EAST", "south_east"),
        SouthWest => ("SOUTH_WEST", "south_west"),
        WestNorthWest => ("WEST_NORTH_WEST", "west_north_west"),
        NorthNorthWest => ("NORTH_NORTH_WEST", "north_north_west"),
        NorthNorthEast => ("NORTH_NORTH_EAST", "north_north_east"),
        EastNorthEast => ("EAST_NORTH_EAST", "east_north_east"),
        EastSouthEast => ("EAST_SOUTH_EAST", "east_south_east"),
        SouthSouthEast => ("SOUTH_SOUTH_EAST", "south_south_east"),
        SouthSouthWest => ("SOUTH_SOUTH_WEST", "south_south_west"),
        WestSouthWest => ("WEST_SOUTH_WEST", "west_south_west"),
        SelfFace => ("SELF", "self"),
    }
    BlockSupport {
        Full => ("FULL", "full"),
        Center => ("CENTER", "center"),
        Rigid => ("RIGID", "rigid"),
    }
    Instrument {
        Piano => ("PIANO", "harp"),
        BassDrum => ("BASS_DRUM", "basedrum"),
        SnareDrum => ("SNARE_DRUM", "snare"),
        Sticks => ("STICKS", "hat"),
        BassGuitar => ("BASS_GUITAR", "bass"),
        Flute => ("FLUTE", "flute"),
        Bell => ("BELL", "bell"),
        Guitar => ("GUITAR", "guitar"),
        Chime => ("CHIME", "chime"),
        Xylophone => ("XYLOPHONE", "xylophone"),
        IronXylophone => ("IRON_XYLOPHONE", "iron_xylophone"),
        CowBell => ("COW_BELL", "cow_bell"),
        Didgeridoo => ("DIDGERIDOO", "didgeridoo"),
        Bit => ("BIT", "bit"),
        Banjo => ("BANJO", "banjo"),
        Pling => ("PLING", "pling"),
        Trumpet => ("TRUMPET", "trumpet"),
        TrumpetExposed => ("TRUMPET_EXPOSED", "trumpet_exposed"),
        TrumpetOxidized => ("TRUMPET_OXIDIZED", "trumpet_oxidized"),
        TrumpetWeathered => ("TRUMPET_WEATHERED", "trumpet_weathered"),
        Zombie => ("ZOMBIE", "zombie"),
        Skeleton => ("SKELETON", "skeleton"),
        Creeper => ("CREEPER", "creeper"),
        Dragon => ("DRAGON", "dragon"),
        WitherSkeleton => ("WITHER_SKELETON", "wither_skeleton"),
        Piglin => ("PIGLIN", "piglin"),
        CustomHead => ("CUSTOM_HEAD", "custom_head"),
    }
    Orientation {
        DownEast => ("DOWN_EAST", "down_east"),
        DownNorth => ("DOWN_NORTH", "down_north"),
        DownSouth => ("DOWN_SOUTH", "down_south"),
        DownWest => ("DOWN_WEST", "down_west"),
        UpEast => ("UP_EAST", "up_east"),
        UpNorth => ("UP_NORTH", "up_north"),
        UpSouth => ("UP_SOUTH", "up_south"),
        UpWest => ("UP_WEST", "up_west"),
        WestUp => ("WEST_UP", "west_up"),
        EastUp => ("EAST_UP", "east_up"),
        NorthUp => ("NORTH_UP", "north_up"),
        SouthUp => ("SOUTH_UP", "south_up"),
    }
    PistonMoveReaction {
        Move => ("MOVE", "move"),
        PushOnly => ("PUSH_ONLY", "push_only"),
        Break => ("BREAK", "break"),
        Block => ("BLOCK", "block"),
        Ignore => ("IGNORE", "ignore"),
    }
    StructureRotation {
        None => ("NONE", "none"),
        Clockwise90 => ("CLOCKWISE_90", "clockwise_90"),
        Clockwise180 => ("CLOCKWISE_180", "clockwise_180"),
        Counterclockwise90 => ("COUNTERCLOCKWISE_90", "counterclockwise_90"),
    }
    Mirror {
        None => ("NONE", "none"),
        LeftRight => ("LEFT_RIGHT", "left_right"),
        FrontBack => ("FRONT_BACK", "front_back"),
    }
    Half {
        Top => ("TOP", "top", "upper"),
        Bottom => ("BOTTOM", "bottom", "lower"),
    }
    AttachedFace {
        Floor => ("FLOOR", "floor"),
        Wall => ("WALL", "wall"),
        Ceiling => ("CEILING", "ceiling"),
    }
    RailShape {
        NorthSouth => ("NORTH_SOUTH", "north_south"),
        EastWest => ("EAST_WEST", "east_west"),
        AscendingEast => ("ASCENDING_EAST", "ascending_east"),
        AscendingWest => ("ASCENDING_WEST", "ascending_west"),
        AscendingNorth => ("ASCENDING_NORTH", "ascending_north"),
        AscendingSouth => ("ASCENDING_SOUTH", "ascending_south"),
        SouthEast => ("SOUTH_EAST", "south_east"),
        SouthWest => ("SOUTH_WEST", "south_west"),
        NorthWest => ("NORTH_WEST", "north_west"),
        NorthEast => ("NORTH_EAST", "north_east"),
    }
    ChainPart {
        Unconnected => ("UNCONNECTED", "unconnected"),
        Right => ("RIGHT", "right"),
        Center => ("CENTER", "center"),
        Left => ("LEFT", "left"),
    }
    BambooLeaves {
        None => ("NONE", "none"),
        Small => ("SMALL", "small"),
        Large => ("LARGE", "large"),
    }
    BedPart {
        Head => ("HEAD", "head"),
        Foot => ("FOOT", "foot"),
    }
    BellAttachment {
        Floor => ("FLOOR", "floor"),
        Ceiling => ("CEILING", "ceiling"),
        SingleWall => ("SINGLE_WALL", "single_wall"),
        DoubleWall => ("DOUBLE_WALL", "double_wall"),
    }
    Tilt {
        None => ("NONE", "none"),
        Unstable => ("UNSTABLE", "unstable"),
        Partial => ("PARTIAL", "partial"),
        Full => ("FULL", "full"),
    }
    ChestType {
        Single => ("SINGLE", "single"),
        Left => ("LEFT", "left"),
        Right => ("RIGHT", "right"),
    }
    ComparatorMode {
        Compare => ("COMPARE", "compare"),
        Subtract => ("SUBTRACT", "subtract"),
    }
    CopperGolemStatuePose {
        Standing => ("STANDING", "standing"),
        Sitting => ("SITTING", "sitting"),
        Running => ("RUNNING", "running"),
        Star => ("STAR", "star"),
    }
    CreakingHeartState {
        Uprooted => ("UPROOTED", "uprooted"),
        Dormant => ("DORMANT", "dormant"),
        Awake => ("AWAKE", "awake"),
    }
    DoorHinge {
        Left => ("LEFT", "left"),
        Right => ("RIGHT", "right"),
    }
    PotentSulfurState {
        Dry => ("DRY", "dry"),
        Wet => ("WET", "wet"),
        Dormant => ("DORMANT", "dormant"),
        Erupting => ("ERUPTING", "erupting"),
        Continuous => ("CONTINUOUS", "continuous"),
    }
    RedstoneConnection {
        Up => ("UP", "up"),
        Side => ("SIDE", "side"),
        None => ("NONE", "none"),
    }
    SculkSensorPhase {
        Inactive => ("INACTIVE", "inactive"),
        Active => ("ACTIVE", "active"),
        Cooldown => ("COOLDOWN", "cooldown"),
    }
    SlabType {
        Top => ("TOP", "top"),
        Bottom => ("BOTTOM", "bottom"),
        Double => ("DOUBLE", "double"),
    }
    SpeleothemThickness {
        TipMerge => ("TIP_MERGE", "tip_merge"),
        Tip => ("TIP", "tip"),
        Frustum => ("FRUSTUM", "frustum"),
        Middle => ("MIDDLE", "middle"),
        Base => ("BASE", "base"),
    }
    StairsShape {
        Straight => ("STRAIGHT", "straight"),
        InnerLeft => ("INNER_LEFT", "inner_left"),
        InnerRight => ("INNER_RIGHT", "inner_right"),
        OuterLeft => ("OUTER_LEFT", "outer_left"),
        OuterRight => ("OUTER_RIGHT", "outer_right"),
    }
    StructureBlockMode {
        Save => ("SAVE", "save"),
        Load => ("LOAD", "load"),
        Corner => ("CORNER", "corner"),
        Data => ("DATA", "data"),
    }
    #[deprecated(since = "1.15.2", note = "Use AttachedFace.")]
    SwitchFace {
        Floor => ("FLOOR", "floor"),
        Wall => ("WALL", "wall"),
        Ceiling => ("CEILING", "ceiling"),
    }
    TechnicalPistonType {
        Normal => ("NORMAL", "normal"),
        Sticky => ("STICKY", "sticky"),
    }
    TestBlockMode {
        Start => ("START", "start"),
        Log => ("LOG", "log"),
        Fail => ("FAIL", "fail"),
        Accept => ("ACCEPT", "accept"),
    }
    TrialSpawnerState {
        Inactive => ("INACTIVE", "inactive"),
        WaitingForPlayers => ("WAITING_FOR_PLAYERS", "waiting_for_players"),
        Active => ("ACTIVE", "active"),
        WaitingForRewardEjection => ("WAITING_FOR_REWARD_EJECTION", "waiting_for_reward_ejection"),
        EjectingReward => ("EJECTING_REWARD", "ejecting_reward"),
        Cooldown => ("COOLDOWN", "cooldown"),
    }
    VaultState {
        Inactive => ("INACTIVE", "inactive"),
        Active => ("ACTIVE", "active"),
        Unlocking => ("UNLOCKING", "unlocking"),
        Ejecting => ("EJECTING", "ejecting"),
    }
    WallHeight {
        None => ("NONE", "none"),
        Low => ("LOW", "low"),
        Tall => ("TALL", "tall"),
    }
}

pub mod bisected {
    pub use super::Half;
}

pub mod face_attachable {
    pub use super::AttachedFace;
}

pub mod rail {
    pub use super::RailShape as Shape;
}

pub mod side_chaining {
    pub use super::ChainPart;
}

pub mod bamboo {
    pub use super::BambooLeaves as Leaves;
}

pub mod bed {
    pub use super::BedPart as Part;
}

pub mod bell {
    pub use super::BellAttachment as Attachment;
}

pub mod big_dripleaf {
    pub use super::Tilt;
}

pub mod chest {
    pub use super::ChestType as Type;
}

pub mod comparator {
    pub use super::ComparatorMode as Mode;
}

pub mod copper_golem_statue {
    pub use super::CopperGolemStatuePose as Pose;
}

pub mod crafter {
    #[deprecated(note = "Use Orientation.")]
    pub type Orientation = super::Orientation;
}

pub mod creaking_heart {
    pub use super::CreakingHeartState as State;
}

pub mod door {
    pub use super::DoorHinge as Hinge;
}

pub mod jigsaw {
    #[deprecated(note = "Use Orientation.")]
    pub type Orientation = super::Orientation;
}

pub mod mossy_carpet {
    #[deprecated(note = "Use WallHeight.")]
    pub type Height = super::WallHeight;
}

pub mod potent_sulfur {
    pub use super::PotentSulfurState as State;
}

pub mod redstone_wire {
    pub use super::RedstoneConnection as Connection;
}

pub mod sculk_sensor {
    pub use super::SculkSensorPhase as Phase;
}

pub mod slab {
    pub use super::SlabType as Type;
}

pub mod speleothem {
    pub use super::SpeleothemThickness as Thickness;
}

pub mod stairs {
    pub use super::StairsShape as Shape;
}

pub mod structure_block {
    pub use super::StructureBlockMode as Mode;
}

pub mod switch {
    #[allow(deprecated)]
    pub use super::SwitchFace as Face;
}

pub mod technical_piston {
    pub use super::TechnicalPistonType as Type;
}

pub mod test_block {
    pub use super::TestBlockMode as Mode;
}

pub mod trial_spawner {
    pub use super::TrialSpawnerState as State;
}

pub mod vault {
    pub use super::VaultState as State;
}

pub mod wall {
    pub use super::WallHeight as Height;
}
pub mod pointed_dripstone {
    pub use super::SpeleothemThickness as Thickness;
}

impl StateValue for bool {
    fn decode(value: PropertyValue) -> Option<Self> {
        match value {
            PropertyValue::Boolean(value) => Some(value),
            _ => None,
        }
    }

    fn encode(self) -> PropertyValue {
        PropertyValue::Boolean(self)
    }
}

impl StateValue for i32 {
    fn decode(value: PropertyValue) -> Option<Self> {
        match value {
            PropertyValue::Integer(value) => Some(value),
            _ => None,
        }
    }

    fn encode(self) -> PropertyValue {
        PropertyValue::Integer(self)
    }
}

impl BlockFace {
    pub const fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::East => Self::West,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::NorthEast => Self::SouthWest,
            Self::NorthWest => Self::SouthEast,
            Self::SouthEast => Self::NorthWest,
            Self::SouthWest => Self::NorthEast,
            Self::WestNorthWest => Self::EastSouthEast,
            Self::NorthNorthWest => Self::SouthSouthEast,
            Self::NorthNorthEast => Self::SouthSouthWest,
            Self::EastNorthEast => Self::WestSouthWest,
            Self::EastSouthEast => Self::WestNorthWest,
            Self::SouthSouthEast => Self::NorthNorthWest,
            Self::SouthSouthWest => Self::NorthNorthEast,
            Self::WestSouthWest => Self::EastNorthEast,
            Self::SelfFace => Self::SelfFace,
        }
    }
}

#[allow(deprecated)]
impl From<SwitchFace> for AttachedFace {
    fn from(face: SwitchFace) -> Self {
        match face {
            SwitchFace::Floor => Self::Floor,
            SwitchFace::Wall => Self::Wall,
            SwitchFace::Ceiling => Self::Ceiling,
        }
    }
}

#[allow(deprecated)]
impl From<AttachedFace> for SwitchFace {
    fn from(face: AttachedFace) -> Self {
        match face {
            AttachedFace::Floor => Self::Floor,
            AttachedFace::Wall => Self::Wall,
            AttachedFace::Ceiling => Self::Ceiling,
        }
    }
}

/// Bukkit's chromatic note ID, from F-sharp at octave 0 through F-sharp at octave 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Note(i32);

impl Note {
    pub fn new(id: i32) -> Result<Self> {
        (0..=24)
            .contains(&id)
            .then_some(Self(id))
            .ok_or(BlockDataError::InvalidNote(id))
    }

    pub const fn id(self) -> i32 {
        self.0
    }

    pub const fn octave(self) -> i32 {
        self.0 / 12
    }

    pub fn sharped(self) -> Result<Self> {
        Self::new(self.0 + 1)
    }

    pub fn flattened(self) -> Result<Self> {
        Self::new(self.0 - 1)
    }

    pub fn pitch(self) -> f32 {
        2_f32.powf((self.0 - 12) as f32 / 12.0)
    }
}

impl TryFrom<i32> for Note {
    type Error = BlockDataError;

    fn try_from(id: i32) -> Result<Self> {
        Self::new(id)
    }
}

impl From<Note> for i32 {
    fn from(note: Note) -> Self {
        note.id()
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl StateValue for Note {
    fn decode(value: PropertyValue) -> Option<Self> {
        i32::decode(value).and_then(|id| Self::new(id).ok())
    }

    fn encode(self) -> PropertyValue {
        PropertyValue::Integer(self.0)
    }
}
