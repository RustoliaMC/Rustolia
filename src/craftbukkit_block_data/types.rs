//! Typed Bukkit values shared by block-data interfaces.

use super::{
    BlockDataError, PropertyDescriptor, PropertyValue,
    projection::{Choice, Result, Value},
};

macro_rules! choices {
    ($($name:ident { $($variant:ident => [$($token:literal),+]),+ $(,)? })+) => {
        $(
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub enum $name { $($variant),+ }

            impl Choice for $name {
                fn from_token(token: &str) -> Option<Self> {
                    match token {
                        $($($token)|+ => Some(Self::$variant),)+
                        _ => None,
                    }
                }

                fn tokens(self) -> &'static [&'static str] {
                    match self { $(Self::$variant => &[$($token),+]),+ }
                }
            }
        )+
    };
}

choices! {
    AttachedFace {
        Floor => ["floor"],
        Wall => ["wall"],
        Ceiling => ["ceiling"],
    }
    Axis {
        X => ["x"],
        Y => ["y"],
        Z => ["z"],
    }
    BambooLeaves {
        None => ["none"],
        Small => ["small"],
        Large => ["large"],
    }
    BedPart {
        Head => ["head"],
        Foot => ["foot"],
    }
    BellAttachment {
        Floor => ["floor"],
        Ceiling => ["ceiling"],
        SingleWall => ["single_wall"],
        DoubleWall => ["double_wall"],
    }
    BlockFace {
        North => ["north"],
        East => ["east"],
        South => ["south"],
        West => ["west"],
        Up => ["up"],
        Down => ["down"],
        NorthEast => ["north_east"],
        NorthWest => ["north_west"],
        SouthEast => ["south_east"],
        SouthWest => ["south_west"],
        WestNorthWest => ["west_north_west"],
        NorthNorthWest => ["north_north_west"],
        NorthNorthEast => ["north_north_east"],
        EastNorthEast => ["east_north_east"],
        EastSouthEast => ["east_south_east"],
        SouthSouthEast => ["south_south_east"],
        SouthSouthWest => ["south_south_west"],
        WestSouthWest => ["west_south_west"],
        SelfFace => ["self"],
    }
    ChainPart {
        Unconnected => ["unconnected"],
        Right => ["right"],
        Center => ["center"],
        Left => ["left"],
    }
    ChestType {
        Single => ["single"],
        Left => ["left"],
        Right => ["right"],
    }
    ComparatorMode {
        Compare => ["compare"],
        Subtract => ["subtract"],
    }
    CopperGolemStatuePose {
        Standing => ["standing"],
        Sitting => ["sitting"],
        Running => ["running"],
        Star => ["star"],
    }
    CreakingHeartState {
        Uprooted => ["uprooted"],
        Dormant => ["dormant"],
        Awake => ["awake"],
    }
    DoorHinge {
        Left => ["left"],
        Right => ["right"],
    }
    Half {
        Top => ["top", "upper"],
        Bottom => ["bottom", "lower"],
    }
    Instrument {
        Piano => ["harp"],
        BassDrum => ["basedrum"],
        SnareDrum => ["snare"],
        Sticks => ["hat"],
        BassGuitar => ["bass"],
        Flute => ["flute"],
        Bell => ["bell"],
        Guitar => ["guitar"],
        Chime => ["chime"],
        Xylophone => ["xylophone"],
        IronXylophone => ["iron_xylophone"],
        CowBell => ["cow_bell"],
        Didgeridoo => ["didgeridoo"],
        Bit => ["bit"],
        Banjo => ["banjo"],
        Pling => ["pling"],
        Trumpet => ["trumpet"],
        TrumpetExposed => ["trumpet_exposed"],
        TrumpetOxidized => ["trumpet_oxidized"],
        TrumpetWeathered => ["trumpet_weathered"],
        Zombie => ["zombie"],
        Skeleton => ["skeleton"],
        Creeper => ["creeper"],
        Dragon => ["dragon"],
        WitherSkeleton => ["wither_skeleton"],
        Piglin => ["piglin"],
        CustomHead => ["custom_head"],
    }
    Orientation {
        DownEast => ["down_east"],
        DownNorth => ["down_north"],
        DownSouth => ["down_south"],
        DownWest => ["down_west"],
        UpEast => ["up_east"],
        UpNorth => ["up_north"],
        UpSouth => ["up_south"],
        UpWest => ["up_west"],
        WestUp => ["west_up"],
        EastUp => ["east_up"],
        NorthUp => ["north_up"],
        SouthUp => ["south_up"],
    }
    PotentSulfurState {
        Dry => ["dry"],
        Wet => ["wet"],
        Dormant => ["dormant"],
        Erupting => ["erupting"],
        Continuous => ["continuous"],
    }
    RailShape {
        NorthSouth => ["north_south"],
        EastWest => ["east_west"],
        AscendingEast => ["ascending_east"],
        AscendingWest => ["ascending_west"],
        AscendingNorth => ["ascending_north"],
        AscendingSouth => ["ascending_south"],
        SouthEast => ["south_east"],
        SouthWest => ["south_west"],
        NorthWest => ["north_west"],
        NorthEast => ["north_east"],
    }
    RedstoneConnection {
        Up => ["up"],
        Side => ["side"],
        None => ["none"],
    }
    SculkSensorPhase {
        Inactive => ["inactive"],
        Active => ["active"],
        Cooldown => ["cooldown"],
    }
    SlabType {
        Top => ["top"],
        Bottom => ["bottom"],
        Double => ["double"],
    }
    SpeleothemThickness {
        TipMerge => ["tip_merge"],
        Tip => ["tip"],
        Frustum => ["frustum"],
        Middle => ["middle"],
        Base => ["base"],
    }
    StairsShape {
        Straight => ["straight"],
        InnerLeft => ["inner_left"],
        InnerRight => ["inner_right"],
        OuterLeft => ["outer_left"],
        OuterRight => ["outer_right"],
    }
    StructureBlockMode {
        Save => ["save"],
        Load => ["load"],
        Corner => ["corner"],
        Data => ["data"],
    }
    SwitchFace {
        Floor => ["floor"],
        Wall => ["wall"],
        Ceiling => ["ceiling"],
    }
    TechnicalPistonType {
        Normal => ["normal"],
        Sticky => ["sticky"],
    }
    TestBlockMode {
        Start => ["start"],
        Log => ["log"],
        Fail => ["fail"],
        Accept => ["accept"],
    }
    Tilt {
        None => ["none"],
        Unstable => ["unstable"],
        Partial => ["partial"],
        Full => ["full"],
    }
    TrialSpawnerState {
        Inactive => ["inactive"],
        WaitingForPlayers => ["waiting_for_players"],
        Active => ["active"],
        WaitingForRewardEjection => ["waiting_for_reward_ejection"],
        EjectingReward => ["ejecting_reward"],
        Cooldown => ["cooldown"],
    }
    VaultState {
        Inactive => ["inactive"],
        Active => ["active"],
        Unlocking => ["unlocking"],
        Ejecting => ["ejecting"],
    }
    WallHeight {
        None => ["none"],
        Low => ["low"],
        Tall => ["tall"],
    }
}

impl BlockFace {
    pub fn opposite(self) -> Self {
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

/// Bukkit's chromatic note ID, from 0 through 24.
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
}

impl Value for Note {
    fn decode(value: PropertyValue) -> Option<Self> {
        i32::decode(value).and_then(|id| Self::new(id).ok())
    }

    fn encode(self, _: &PropertyDescriptor) -> Result<PropertyValue> {
        Ok(PropertyValue::Integer(self.id()))
    }
}
