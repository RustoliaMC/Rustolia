//! Live blocks, captured block states, registry keys, and tile-state contracts.
//!
//! The host owns world data and supplies implementations of the live interfaces.
//! The values in this module can also be used without a running world.

pub mod banner;
mod contracts;
mod face;
mod registry;
pub mod sign;
pub mod spawner;
pub mod structure;
mod tiles;

pub use banner::{Pattern, PatternType};
pub use contracts::*;
pub use face::BlockFace;
pub use registry::*;
pub use sign::{Side, Sign, SignSide};
pub use structure::{Mirror, Structure, StructureRotation, UsageMode};
pub use tiles::*;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BlockSupport {
    Full,
    Center,
    Rigid,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(i32)]
pub enum PistonMoveReaction {
    Move = 0,
    PushOnly = 1,
    Break = 2,
    Block = 3,
    Ignore = 4,
}

impl PistonMoveReaction {
    pub const ALL: [Self; 5] = [
        Self::Move,
        Self::PushOnly,
        Self::Break,
        Self::Block,
        Self::Ignore,
    ];
    pub const fn id(self) -> i32 {
        self as i32
    }
    pub fn from_id(id: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(id).ok()?).copied()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Orientation {
    DownEast,
    DownNorth,
    DownSouth,
    DownWest,
    UpEast,
    UpNorth,
    UpSouth,
    UpWest,
    WestUp,
    EastUp,
    NorthUp,
    SouthUp,
}
impl Orientation {
    pub const fn faces(self) -> (BlockFace, BlockFace) {
        use BlockFace::*;
        match self {
            Self::DownEast => (Down, East),
            Self::DownNorth => (Down, North),
            Self::DownSouth => (Down, South),
            Self::DownWest => (Down, West),
            Self::UpEast => (Up, East),
            Self::UpNorth => (Up, North),
            Self::UpSouth => (Up, South),
            Self::UpWest => (Up, West),
            Self::WestUp => (West, Up),
            Self::EastUp => (East, Up),
            Self::NorthUp => (North, Up),
            Self::SouthUp => (South, Up),
        }
    }
}
