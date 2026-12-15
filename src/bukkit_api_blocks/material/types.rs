//! Legacy cap and stem textures.
use super::BlockFace;
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum MushroomBlockTexture {
    AllPores = 0,
    CapNorthWest = 1,
    CapNorth = 2,
    CapNorthEast = 3,
    CapWest = 4,
    CapTop = 5,
    CapEast = 6,
    CapSouthWest = 7,
    CapSouth = 8,
    CapSouthEast = 9,
    StemSides = 10,
    AllCap = 14,
    AllStem = 15,
}
impl MushroomBlockTexture {
    pub const ALL: [Self; 13] = [
        Self::AllPores,
        Self::CapNorthWest,
        Self::CapNorth,
        Self::CapNorthEast,
        Self::CapWest,
        Self::CapTop,
        Self::CapEast,
        Self::CapSouthWest,
        Self::CapSouth,
        Self::CapSouthEast,
        Self::StemSides,
        Self::AllCap,
        Self::AllStem,
    ];
    pub const fn data(self) -> u8 {
        self as u8
    }
    pub const fn cap_face(self) -> Option<BlockFace> {
        match self {
            Self::AllPores => None,
            Self::CapNorthWest => Some(BlockFace::NorthWest),
            Self::CapNorth => Some(BlockFace::North),
            Self::CapNorthEast => Some(BlockFace::NorthEast),
            Self::CapWest => Some(BlockFace::West),
            Self::CapTop => Some(BlockFace::Up),
            Self::CapEast => Some(BlockFace::East),
            Self::CapSouthWest => Some(BlockFace::SouthWest),
            Self::CapSouth => Some(BlockFace::South),
            Self::CapSouthEast => Some(BlockFace::SouthEast),
            Self::StemSides => None,
            Self::AllCap => Some(BlockFace::SelfFace),
            Self::AllStem => None,
        }
    }
    pub fn from_data(data: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|texture| texture.data() == data)
    }
    pub fn from_cap_face(face: impl Into<Option<BlockFace>>) -> Option<Self> {
        let face = face.into();
        // The later null-face entries replace earlier ones in Paper's lookup.
        Self::ALL
            .into_iter()
            .rfind(|texture| texture.cap_face() == face)
    }
}
