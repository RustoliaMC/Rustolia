//! Byte values and lookup tables used by the legacy material classes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum TreeSpecies {
    Generic = 0x0,
    Redwood = 0x1,
    Birch = 0x2,
    Jungle = 0x3,
    Acacia = 0x4,
    DarkOak = 0x5,
}
impl TreeSpecies {
    pub const ALL: [Self; 6] = [
        Self::Generic,
        Self::Redwood,
        Self::Birch,
        Self::Jungle,
        Self::Acacia,
        Self::DarkOak,
    ];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum CoalType {
    Coal = 0x0,
    Charcoal = 0x1,
}
impl CoalType {
    pub const ALL: [Self; 2] = [Self::Coal, Self::Charcoal];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum CropState {
    Seeded = 0x0,
    Germinated = 0x1,
    VerySmall = 0x2,
    Small = 0x3,
    Medium = 0x4,
    Tall = 0x5,
    VeryTall = 0x6,
    Ripe = 0x7,
}
impl CropState {
    pub const ALL: [Self; 8] = [
        Self::Seeded,
        Self::Germinated,
        Self::VerySmall,
        Self::Small,
        Self::Medium,
        Self::Tall,
        Self::VeryTall,
        Self::Ripe,
    ];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum GrassSpecies {
    Dead = 0x0,
    Normal = 0x1,
    FernLike = 0x2,
}
impl GrassSpecies {
    pub const ALL: [Self; 3] = [Self::Dead, Self::Normal, Self::FernLike];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum SandstoneType {
    Cracked = 0x0,
    Glyphed = 0x1,
    Smooth = 0x2,
}
impl SandstoneType {
    pub const ALL: [Self; 3] = [Self::Cracked, Self::Glyphed, Self::Smooth];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum DyeColor {
    White = 0x0,
    Orange = 0x1,
    Magenta = 0x2,
    LightBlue = 0x3,
    Yellow = 0x4,
    Lime = 0x5,
    Pink = 0x6,
    Gray = 0x7,
    LightGray = 0x8,
    Cyan = 0x9,
    Purple = 0xA,
    Blue = 0xB,
    Brown = 0xC,
    Green = 0xD,
    Red = 0xE,
    Black = 0xF,
}
impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
    pub const fn dye_data(self) -> u8 {
        15 - self.data()
    }
    pub fn from_dye_data(data: u8) -> Option<Self> {
        Self::from_data(15_u8.checked_sub(data)?)
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::White => "WHITE",
            Self::Orange => "ORANGE",
            Self::Magenta => "MAGENTA",
            Self::LightBlue => "LIGHT_BLUE",
            Self::Yellow => "YELLOW",
            Self::Lime => "LIME",
            Self::Pink => "PINK",
            Self::Gray => "GRAY",
            Self::LightGray => "LIGHT_GRAY",
            Self::Cyan => "CYAN",
            Self::Purple => "PURPLE",
            Self::Blue => "BLUE",
            Self::Brown => "BROWN",
            Self::Green => "GREEN",
            Self::Red => "RED",
            Self::Black => "BLACK",
        }
    }
    pub fn from_legacy_name(name: &str) -> Option<Self> {
        if name == "SILVER" {
            return Some(Self::LightGray);
        }
        Self::ALL.into_iter().find(|color| color.name() == name)
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum NetherWartsState {
    Seeded = 0,
    StageOne = 1,
    StageTwo = 2,
    Ripe = 3,
}
impl NetherWartsState {
    pub const ALL: [Self; 4] = [Self::Seeded, Self::StageOne, Self::StageTwo, Self::Ripe];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.get(data as usize).copied()
    }
}
