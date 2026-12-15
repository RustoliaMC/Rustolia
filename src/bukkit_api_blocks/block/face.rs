#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum BlockFace {
    North,
    East,
    South,
    West,
    Up,
    Down,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
    WestNorthWest,
    NorthNorthWest,
    NorthNorthEast,
    EastNorthEast,
    EastSouthEast,
    SouthSouthEast,
    SouthSouthWest,
    WestSouthWest,
    SelfFace,
}
impl BlockFace {
    pub const ALL: [Self; 19] = [
        Self::North,
        Self::East,
        Self::South,
        Self::West,
        Self::Up,
        Self::Down,
        Self::NorthEast,
        Self::NorthWest,
        Self::SouthEast,
        Self::SouthWest,
        Self::WestNorthWest,
        Self::NorthNorthWest,
        Self::NorthNorthEast,
        Self::EastNorthEast,
        Self::EastSouthEast,
        Self::SouthSouthEast,
        Self::SouthSouthWest,
        Self::WestSouthWest,
        Self::SelfFace,
    ];
    pub const fn offset(self) -> [i32; 3] {
        match self {
            Self::North => [0, 0, -1],
            Self::East => [1, 0, 0],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::Up => [0, 1, 0],
            Self::Down => [0, -1, 0],
            Self::NorthEast => [1, 0, -1],
            Self::NorthWest => [-1, 0, -1],
            Self::SouthEast => [1, 0, 1],
            Self::SouthWest => [-1, 0, 1],
            Self::WestNorthWest => [-2, 0, -1],
            Self::NorthNorthWest => [-1, 0, -2],
            Self::NorthNorthEast => [1, 0, -2],
            Self::EastNorthEast => [2, 0, -1],
            Self::EastSouthEast => [2, 0, 1],
            Self::SouthSouthEast => [1, 0, 2],
            Self::SouthSouthWest => [-1, 0, 2],
            Self::WestSouthWest => [-2, 0, 1],
            Self::SelfFace => [0, 0, 0],
        }
    }
    pub const fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            Self::East => Self::West,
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
    pub const fn mod_x(self) -> i32 {
        self.offset()[0]
    }
    pub const fn mod_y(self) -> i32 {
        self.offset()[1]
    }
    pub const fn mod_z(self) -> i32 {
        self.offset()[2]
    }
    pub const fn is_cartesian(self) -> bool {
        matches!(
            self,
            Self::North | Self::East | Self::South | Self::West | Self::Up | Self::Down
        )
    }
    pub fn from_offset(offset: [i32; 3]) -> Option<Self> {
        Self::ALL.into_iter().find(|face| face.offset() == offset)
    }
    pub fn direction(self) -> [f64; 3] {
        let [x, y, z] = self.offset().map(f64::from);
        let length = (x * x + y * y + z * z).sqrt();
        if length == 0.0 {
            [0.0; 3]
        } else {
            [x / length, y / length, z / length]
        }
    }
}
