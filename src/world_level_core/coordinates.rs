use std::fmt;

/// A block location ordered X, Y, Z.
pub type BlockPos = [i32; 3];
pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Direction {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    pub const fn step(self) -> BlockPos {
        match self {
            Self::Down => [0, -1, 0],
            Self::Up => [0, 1, 0],
            Self::North => [0, 0, -1],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::East => [1, 0, 0],
        }
    }

    pub fn offset(self, pos: BlockPos) -> BlockPos {
        let step = self.step();
        std::array::from_fn(|i| pos[i].wrapping_add(step[i]))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const ZERO: Self = Self::new(0, 0);
    pub const INVALID_CHUNK_POS: i64 = Self::pack(1_875_066, 1_875_066);
    pub const REGION_SIZE: i32 = 32;
    pub const REGION_MAX_INDEX: i32 = 31;
    pub const MAX_CHUNK_COORDINATE: i32 = 2_097_061;

    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    pub const fn containing([x, _, z]: BlockPos) -> Self {
        Self::new(x >> 4, z >> 4)
    }

    pub const fn unpack(key: i64) -> Self {
        Self::new(key as i32, (key >> 32) as i32)
    }

    pub const fn pack(x: i32, z: i32) -> i64 {
        (x as u32 as i64) | ((z as i64) << 32)
    }

    pub const fn as_long(self) -> i64 {
        Self::pack(self.x, self.z)
    }

    pub const fn to_wire_bytes(self) -> [u8; 8] {
        self.as_long().to_be_bytes()
    }

    pub const fn from_wire_bytes(bytes: [u8; 8]) -> Self {
        Self::unpack(i64::from_be_bytes(bytes))
    }

    pub fn from_coordinates(coordinates: &[i32]) -> Option<Self> {
        let &[x, z] = coordinates else { return None };
        Some(Self::new(x, z))
    }

    pub const fn from_section_node(node: i64) -> Self {
        Self::new((node >> 42) as i32, (node << 22 >> 42) as i32)
    }

    pub const fn min_from_region(x: i32, z: i32) -> Self {
        Self::new(x << 5, z << 5)
    }

    pub const fn max_from_region(x: i32, z: i32) -> Self {
        Self::new((x << 5) | 31, (z << 5) | 31)
    }

    pub const fn is_valid(self) -> bool {
        self.x.unsigned_abs() <= Self::MAX_CHUNK_COORDINATE as u32
            && self.z.unsigned_abs() <= Self::MAX_CHUNK_COORDINATE as u32
    }

    pub const fn region(self) -> Self {
        Self::new(self.x >> 5, self.z >> 5)
    }

    pub const fn region_local(self) -> Self {
        Self::new(self.x & 31, self.z & 31)
    }

    pub const fn block_at(self, x: i32, y: i32, z: i32) -> BlockPos {
        [
            (self.x << 4).wrapping_add(x),
            y,
            (self.z << 4).wrapping_add(z),
        ]
    }

    pub const fn middle_block(self, y: i32) -> BlockPos {
        self.block_at(8, y, 8)
    }

    pub const fn world_position(self) -> BlockPos {
        self.block_at(0, 0, 0)
    }

    pub const fn contains(self, pos: BlockPos) -> bool {
        let [min_x, _, min_z] = self.world_position();
        let [max_x, _, max_z] = self.block_at(15, 0, 15);
        pos[0] >= min_x && pos[0] <= max_x && pos[2] >= min_z && pos[2] <= max_z
    }

    pub fn chessboard_distance(self, other: Self) -> i32 {
        self.x
            .wrapping_sub(other.x)
            .wrapping_abs()
            .max(self.z.wrapping_sub(other.z).wrapping_abs())
    }

    pub const fn distance_squared(self, other: Self) -> i32 {
        let x = other.x.wrapping_sub(self.x);
        let z = other.z.wrapping_sub(self.z);
        x.wrapping_mul(x).wrapping_add(z.wrapping_mul(z))
    }

    pub const fn java_hash(self) -> i32 {
        const fn mix(x: i32) -> i32 {
            x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
        }
        mix(self.x) ^ mix(self.z ^ -559_038_737)
    }

    pub fn range_closed(from: Self, to: Self) -> impl Iterator<Item = Self> {
        let mut next = Some(from);
        std::iter::from_fn(move || {
            let pos = next?;
            next = if pos.x != to.x {
                Some(Self::new(step_toward(pos.x, to.x), pos.z))
            } else if pos.z != to.z {
                Some(Self::new(from.x, step_toward(pos.z, to.z)))
            } else {
                None
            };
            Some(pos)
        })
    }

    pub fn range_around(self, radius: i32) -> impl Iterator<Item = Self> {
        Self::range_closed(
            Self::new(self.x.wrapping_sub(radius), self.z.wrapping_sub(radius)),
            Self::new(self.x.wrapping_add(radius), self.z.wrapping_add(radius)),
        )
    }
}

fn step_toward(value: i32, end: i32) -> i32 {
    if value < end { value + 1 } else { value - 1 }
}

impl fmt::Display for ChunkPos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}, {}]", self.x, self.z)
    }
}

pub trait LevelHeightAccessor {
    fn min_y(&self) -> i32;
    fn height(&self) -> i32;

    fn max_y(&self) -> i32 {
        (i64::from(self.min_y()) + i64::from(self.height()) - 1)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    fn min_section_y(&self) -> i32 {
        self.min_y() >> 4
    }
    fn max_section_y(&self) -> i32 {
        self.max_y() >> 4
    }

    fn sections_count(&self) -> i32 {
        if self.height() > 0 {
            self.max_section_y() - self.min_section_y() + 1
        } else {
            0
        }
    }

    fn is_inside_build_height(&self, y: i32) -> bool {
        self.height() > 0 && (self.min_y()..=self.max_y()).contains(&y)
    }

    fn is_outside_build_height(&self, y: i32) -> bool {
        !self.is_inside_build_height(y)
    }

    fn section_index(&self, y: i32) -> i32 {
        self.section_index_from_section_y(y >> 4)
    }

    fn section_index_from_section_y(&self, y: i32) -> i32 {
        y.wrapping_sub(self.min_section_y())
    }

    fn section_y_from_section_index(&self, index: i32) -> i32 {
        index.wrapping_add(self.min_section_y())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LevelHeight {
    pub min_y: i32,
    pub height: i32,
}

impl LevelHeightAccessor for LevelHeight {
    fn min_y(&self) -> i32 {
        self.min_y
    }
    fn height(&self) -> i32 {
        self.height
    }
}
