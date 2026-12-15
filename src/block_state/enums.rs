//! Serialized enums used by vanilla block properties.

use std::fmt;

use crate::phys::{Axis, Direction};

use super::property::EnumValue;

macro_rules! named_enum {
    ($name:ident $(, $display:ident)? { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name {
            $($variant),+
        }

        impl EnumValue for $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn serialized_name(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                named_enum!(@display f, self $(, $display)?)
            }
        }

        impl std::str::FromStr for $name {
            type Err = UnknownEnumValue;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::from_serialized_name(text).ok_or(UnknownEnumValue)
            }
        }
    };
    (@display $f:ident, $value:ident) => {
        $f.write_str($value.serialized_name())
    };
    (@display $f:ident, $value:ident, uppercase) => {
        $f.write_str(&$value.serialized_name().to_ascii_uppercase())
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnknownEnumValue;

impl fmt::Display for UnknownEnumValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown serialized enum value")
    }
}

impl std::error::Error for UnknownEnumValue {}

impl EnumValue for Axis {
    const ALL: &'static [Self] = &Self::ALL;

    fn serialized_name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}

impl EnumValue for Direction {
    const ALL: &'static [Self] = &Self::ALL;

    fn serialized_name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::North => "north",
            Self::South => "south",
            Self::West => "west",
            Self::East => "east",
        }
    }
}

named_enum!(AttachFace, uppercase {
    Floor => "floor",
    Wall => "wall",
    Ceiling => "ceiling",
});

named_enum!(BambooLeaves {
    None => "none",
    Small => "small",
    Large => "large",
});

named_enum!(BellAttachType, uppercase {
    Floor => "floor",
    Ceiling => "ceiling",
    SingleWall => "single_wall",
    DoubleWall => "double_wall",
});

named_enum!(ChestType, uppercase {
    Single => "single",
    Left => "left",
    Right => "right",
});

named_enum!(ComparatorMode {
    Compare => "compare",
    Subtract => "subtract",
});

named_enum!(CreakingHeartState {
    Uprooted => "uprooted",
    Dormant => "dormant",
    Awake => "awake",
});

named_enum!(DoorHingeSide {
    Left => "left",
    Right => "right",
});

named_enum!(DoubleBlockHalf {
    Upper => "upper",
    Lower => "lower",
});

named_enum!(Half {
    Top => "top",
    Bottom => "bottom",
});

named_enum!(PistonType {
    Default => "normal",
    Sticky => "sticky",
});

named_enum!(RailShape {
    NorthSouth => "north_south",
    EastWest => "east_west",
    AscendingEast => "ascending_east",
    AscendingWest => "ascending_west",
    AscendingNorth => "ascending_north",
    AscendingSouth => "ascending_south",
    SouthEast => "south_east",
    SouthWest => "south_west",
    NorthWest => "north_west",
    NorthEast => "north_east",
});

named_enum!(RedstoneSide {
    Up => "up",
    Side => "side",
    None => "none",
});

named_enum!(SlabType {
    Top => "top",
    Bottom => "bottom",
    Double => "double",
});

named_enum!(SpeleothemThickness {
    TipMerge => "tip_merge",
    Tip => "tip",
    Frustum => "frustum",
    Middle => "middle",
    Base => "base",
});

named_enum!(StairsShape {
    Straight => "straight",
    InnerLeft => "inner_left",
    InnerRight => "inner_right",
    OuterLeft => "outer_left",
    OuterRight => "outer_right",
});

named_enum!(StructureMode, uppercase {
    Save => "save",
    Load => "load",
    Corner => "corner",
    Data => "data",
});

named_enum!(TestBlockMode, uppercase {
    Start => "start",
    Log => "log",
    Fail => "fail",
    Accept => "accept",
});

named_enum!(Tilt {
    None => "none",
    Unstable => "unstable",
    Partial => "partial",
    Full => "full",
});

named_enum!(WallSide {
    None => "none",
    Low => "low",
    Tall => "tall",
});

named_enum!(BedPart {
    Head => "head",
    Foot => "foot",
});

named_enum!(NoteBlockInstrument {
    Harp => "harp",
    Basedrum => "basedrum",
    Snare => "snare",
    Hat => "hat",
    Bass => "bass",
    Flute => "flute",
    Bell => "bell",
    Guitar => "guitar",
    Chime => "chime",
    Xylophone => "xylophone",
    IronXylophone => "iron_xylophone",
    CowBell => "cow_bell",
    Didgeridoo => "didgeridoo",
    Bit => "bit",
    Banjo => "banjo",
    Pling => "pling",
    Trumpet => "trumpet",
    TrumpetExposed => "trumpet_exposed",
    TrumpetOxidized => "trumpet_oxidized",
    TrumpetWeathered => "trumpet_weathered",
    Zombie => "zombie",
    Skeleton => "skeleton",
    Creeper => "creeper",
    Dragon => "dragon",
    WitherSkeleton => "wither_skeleton",
    Piglin => "piglin",
    CustomHead => "custom_head",
});

named_enum!(PotentSulfurState {
    Dry => "dry",
    Wet => "wet",
    Dormant => "dormant",
    Erupting => "erupting",
    Continuous => "continuous",
});

named_enum!(SculkSensorPhase {
    Inactive => "inactive",
    Active => "active",
    Cooldown => "cooldown",
});

named_enum!(SideChainPart {
    Unconnected => "unconnected",
    Right => "right",
    Center => "center",
    Left => "left",
});

named_enum!(FrontAndTop {
    DownEast => "down_east",
    DownNorth => "down_north",
    DownSouth => "down_south",
    DownWest => "down_west",
    UpEast => "up_east",
    UpNorth => "up_north",
    UpSouth => "up_south",
    UpWest => "up_west",
    WestUp => "west_up",
    EastUp => "east_up",
    NorthUp => "north_up",
    SouthUp => "south_up",
});

named_enum!(TrialSpawnerState {
    Inactive => "inactive",
    WaitingForPlayers => "waiting_for_players",
    Active => "active",
    WaitingForRewardEjection => "waiting_for_reward_ejection",
    EjectingReward => "ejecting_reward",
    Cooldown => "cooldown",
});

named_enum!(VaultState {
    Inactive => "inactive",
    Active => "active",
    Unlocking => "unlocking",
    Ejecting => "ejecting",
});

named_enum!(CopperGolemPose {
    Standing => "standing",
    Sitting => "sitting",
    Running => "running",
    Star => "star",
});

impl NoteBlockInstrument {
    pub const fn sound(self) -> &'static str {
        match self {
            Self::Harp => "minecraft:block.note_block.harp",
            Self::Basedrum => "minecraft:block.note_block.basedrum",
            Self::Snare => "minecraft:block.note_block.snare",
            Self::Hat => "minecraft:block.note_block.hat",
            Self::Bass => "minecraft:block.note_block.bass",
            Self::Flute => "minecraft:block.note_block.flute",
            Self::Bell => "minecraft:block.note_block.bell",
            Self::Guitar => "minecraft:block.note_block.guitar",
            Self::Chime => "minecraft:block.note_block.chime",
            Self::Xylophone => "minecraft:block.note_block.xylophone",
            Self::IronXylophone => "minecraft:block.note_block.iron_xylophone",
            Self::CowBell => "minecraft:block.note_block.cow_bell",
            Self::Didgeridoo => "minecraft:block.note_block.didgeridoo",
            Self::Bit => "minecraft:block.note_block.bit",
            Self::Banjo => "minecraft:block.note_block.banjo",
            Self::Pling => "minecraft:block.note_block.pling",
            Self::Trumpet => "minecraft:block.note_block.trumpet",
            Self::TrumpetExposed => "minecraft:block.note_block.trumpet_exposed",
            Self::TrumpetOxidized => "minecraft:block.note_block.trumpet_oxidized",
            Self::TrumpetWeathered => "minecraft:block.note_block.trumpet_weathered",
            Self::Zombie => "minecraft:block.note_block.imitate.zombie",
            Self::Skeleton => "minecraft:block.note_block.imitate.skeleton",
            Self::Creeper => "minecraft:block.note_block.imitate.creeper",
            Self::Dragon => "minecraft:block.note_block.imitate.ender_dragon",
            Self::WitherSkeleton => "minecraft:block.note_block.imitate.wither_skeleton",
            Self::Piglin => "minecraft:block.note_block.imitate.piglin",
            Self::CustomHead => "minecraft:ui.button.click",
        }
    }
}

impl ChestType {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Single => Self::Single,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

impl DoubleBlockHalf {
    pub const fn other_half(self) -> Self {
        match self {
            Self::Upper => Self::Lower,
            Self::Lower => Self::Upper,
        }
    }

    pub const fn direction_to_other(self) -> Direction {
        match self {
            Self::Upper => Direction::Down,
            Self::Lower => Direction::Up,
        }
    }
}

impl RailShape {
    pub fn name(self) -> &'static str {
        self.serialized_name()
    }

    pub const fn is_slope(self) -> bool {
        matches!(
            self,
            Self::AscendingNorth | Self::AscendingEast | Self::AscendingSouth | Self::AscendingWest
        )
    }

    pub const fn is_curve(self) -> bool {
        matches!(
            self,
            Self::NorthEast | Self::NorthWest | Self::SouthEast | Self::SouthWest
        )
    }
}

impl RedstoneSide {
    pub const fn is_connected(self) -> bool {
        !matches!(self, Self::None)
    }
}

impl StructureMode {
    pub const fn legacy_name(self) -> &'static str {
        match self {
            Self::Save => "SAVE",
            Self::Load => "LOAD",
            Self::Corner => "CORNER",
            Self::Data => "DATA",
        }
    }

    pub fn from_legacy_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|mode| mode.legacy_name() == name)
    }

    pub fn display_key(self) -> String {
        format!("structure_block.mode_info.{}", self.serialized_name())
    }
}

impl TestBlockMode {
    pub const fn id(self) -> i32 {
        self as i32
    }

    pub fn by_id(id: i32) -> Self {
        Self::ALL.get(id as usize).copied().unwrap_or(Self::Start)
    }

    pub fn read_stream(input: &mut impl std::io::Read) -> std::io::Result<Self> {
        Ok(Self::by_id(crate::protocol::varint(input, 5)? as i32))
    }

    pub fn write_stream(self, output: &mut Vec<u8>) {
        crate::protocol::put_varint(output, self.id() as usize);
    }

    pub fn display_key(self) -> String {
        format!("test_block.mode.{}", self.serialized_name())
    }

    pub fn detailed_message_key(self) -> String {
        format!("test_block.mode_info.{}", self.serialized_name())
    }
}

impl Tilt {
    pub const fn causes_vibration(self) -> bool {
        !matches!(self, Self::Unstable)
    }
}

/// The 16 segments used by sign and skull rotations.
pub struct RotationSegment;

impl RotationSegment {
    pub const MAX_SEGMENT_INDEX: i32 = 15;

    pub const fn from_direction(direction: Direction) -> i32 {
        match direction {
            Direction::South | Direction::Down | Direction::Up => 0,
            Direction::West => 4,
            Direction::North => 8,
            Direction::East => 12,
        }
    }

    pub fn from_degrees(degrees: f32) -> i32 {
        let scaled = degrees * (16.0_f32 / 360.0);
        // Preserve Java Math.round(float)'s positive tie breaking.
        ((f64::from(scaled) + 0.5).floor() as i32) & Self::MAX_SEGMENT_INDEX
    }

    pub const fn to_direction(segment: i32) -> Option<Direction> {
        match segment {
            0 => Some(Direction::North),
            4 => Some(Direction::East),
            8 => Some(Direction::South),
            12 => Some(Direction::West),
            _ => None,
        }
    }

    pub fn to_degrees(segment: i32) -> f32 {
        let degrees = (segment & Self::MAX_SEGMENT_INDEX) as f32 * (360.0 / 16.0);
        if degrees >= 180.0 {
            degrees - 360.0
        } else {
            degrees
        }
    }
}
