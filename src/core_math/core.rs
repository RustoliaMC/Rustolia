//! Coordinate, asset, and collection types used by the core packages.
use std::io::{self, Read};
use std::ops::{Deref, DerefMut};

use crate::phys::{BlockPos, Direction, Vec3};

pub use super::transform::BlockMath;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontAndTop {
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

impl FrontAndTop {
    pub const ALL: [Self; 12] = [
        Self::DownEast,
        Self::DownNorth,
        Self::DownSouth,
        Self::DownWest,
        Self::UpEast,
        Self::UpNorth,
        Self::UpSouth,
        Self::UpWest,
        Self::WestUp,
        Self::EastUp,
        Self::NorthUp,
        Self::SouthUp,
    ];

    const FACES: [(Direction, Direction, &'static str); 12] = {
        use Direction::*;
        [
            (Down, East, "down_east"),
            (Down, North, "down_north"),
            (Down, South, "down_south"),
            (Down, West, "down_west"),
            (Up, East, "up_east"),
            (Up, North, "up_north"),
            (Up, South, "up_south"),
            (Up, West, "up_west"),
            (West, Up, "west_up"),
            (East, Up, "east_up"),
            (North, Up, "north_up"),
            (South, Up, "south_up"),
        ]
    };

    pub const fn front(self) -> Direction {
        Self::FACES[self as usize].0
    }
    pub const fn top(self) -> Direction {
        Self::FACES[self as usize].1
    }
    pub const fn serialized_name(self) -> &'static str {
        Self::FACES[self as usize].2
    }
    pub fn from_front_and_top(front: Direction, top: Direction) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|value| value.front() == front && value.top() == top)
    }
}

pub trait Directional {
    fn step(&self) -> BlockPos;
    fn step_x(&self) -> i32 {
        self.step()[0]
    }
    fn step_y(&self) -> i32 {
        self.step()[1]
    }
    fn step_z(&self) -> i32 {
        self.step()[2]
    }
}

impl Directional for Direction {
    fn step(&self) -> BlockPos {
        (*self).step()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompositeDirection {
    directions: u8,
    step: BlockPos,
}

impl CompositeDirection {
    pub const NORTH: Self = Self::single(Direction::North);
    pub const EAST: Self = Self::single(Direction::East);
    pub const SOUTH: Self = Self::single(Direction::South);
    pub const WEST: Self = Self::single(Direction::West);
    pub const UP: Self = Self::single(Direction::Up);
    pub const DOWN: Self = Self::single(Direction::Down);
    pub const NORTH_EAST: Self = Self::NORTH.compose(&Self::EAST);
    pub const SOUTH_EAST: Self = Self::SOUTH.compose(&Self::EAST);
    pub const SOUTH_WEST: Self = Self::SOUTH.compose(&Self::WEST);
    pub const NORTH_WEST: Self = Self::NORTH.compose(&Self::WEST);
    pub const NORTH_UP: Self = Self::NORTH.compose(&Self::UP);
    pub const EAST_UP: Self = Self::EAST.compose(&Self::UP);
    pub const SOUTH_UP: Self = Self::SOUTH.compose(&Self::UP);
    pub const WEST_UP: Self = Self::WEST.compose(&Self::UP);
    pub const NORTH_EAST_UP: Self = Self::NORTH_EAST.compose(&Self::UP);
    pub const SOUTH_EAST_UP: Self = Self::SOUTH_EAST.compose(&Self::UP);
    pub const SOUTH_WEST_UP: Self = Self::SOUTH_WEST.compose(&Self::UP);
    pub const NORTH_WEST_UP: Self = Self::NORTH_WEST.compose(&Self::UP);
    pub const NORTH_DOWN: Self = Self::NORTH.compose(&Self::DOWN);
    pub const EAST_DOWN: Self = Self::EAST.compose(&Self::DOWN);
    pub const SOUTH_DOWN: Self = Self::SOUTH.compose(&Self::DOWN);
    pub const WEST_DOWN: Self = Self::WEST.compose(&Self::DOWN);
    pub const NORTH_EAST_DOWN: Self = Self::NORTH_EAST.compose(&Self::DOWN);
    pub const SOUTH_EAST_DOWN: Self = Self::SOUTH_EAST.compose(&Self::DOWN);
    pub const SOUTH_WEST_DOWN: Self = Self::SOUTH_WEST.compose(&Self::DOWN);
    pub const NORTH_WEST_DOWN: Self = Self::NORTH_WEST.compose(&Self::DOWN);

    const fn single(direction: Direction) -> Self {
        Self {
            directions: 1 << direction as u8,
            step: direction.step(),
        }
    }

    pub fn new(directions: impl IntoIterator<Item = Direction>) -> Option<Self> {
        let mut composite = Self::with_step(directions, [0; 3])?;
        for direction in composite.directions() {
            for (coordinate, delta) in composite.step.iter_mut().zip(direction.step()) {
                *coordinate += delta;
            }
        }
        Some(composite)
    }

    pub fn with_step(
        directions: impl IntoIterator<Item = Direction>,
        step: BlockPos,
    ) -> Option<Self> {
        let directions = directions
            .into_iter()
            .fold(0_u8, |set, direction| set | (1 << direction as u8));
        (directions != 0).then_some(Self { directions, step })
    }

    pub fn directions(self) -> impl Iterator<Item = Direction> {
        Direction::ALL
            .into_iter()
            .filter(move |direction| self.directions & (1 << *direction as u8) != 0)
    }

    pub const fn compose(&self, other: &Self) -> Self {
        Self {
            directions: self.directions | other.directions,
            step: [
                self.step[0].wrapping_add(other.step[0]),
                self.step[1].wrapping_add(other.step[1]),
                self.step[2].wrapping_add(other.step[2]),
            ],
        }
    }
}

impl Directional for CompositeDirection {
    fn step(&self) -> BlockPos {
        self.step
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction8 {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl Direction8 {
    pub const ALL: [Self; 8] = [
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
    ];

    pub const fn composite(self) -> CompositeDirection {
        use CompositeDirection as C;
        [
            C::NORTH,
            C::NORTH_EAST,
            C::EAST,
            C::SOUTH_EAST,
            C::SOUTH,
            C::SOUTH_WEST,
            C::WEST,
            C::NORTH_WEST,
        ][self as usize]
    }

    pub fn directions(self) -> impl Iterator<Item = Direction> {
        self.composite().directions()
    }
}

impl Directional for Direction8 {
    fn step(&self) -> BlockPos {
        self.composite().step()
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorBoundary {
    Inside,
    Face,
    Edge,
    Corner,
}

#[derive(Clone, Debug)]
pub struct Cursor3D {
    origin: BlockPos,
    size: [i32; 3],
    end: i32,
    index: i32,
    offset: BlockPos,
}

impl Cursor3D {
    pub fn new(min: BlockPos, max: BlockPos) -> Self {
        let size = std::array::from_fn(|i| max[i].wrapping_sub(min[i]).wrapping_add(1));
        let end = size.into_iter().fold(1_i32, i32::wrapping_mul);
        Self {
            origin: min,
            size,
            end,
            index: 0,
            offset: [0; 3],
        }
    }
    pub fn advance(&mut self) -> bool {
        if self.index == self.end {
            return false;
        }
        let [width, height, _] = self.size;
        let slice = self.index.wrapping_div(width);
        self.offset = [
            self.index.wrapping_rem(width),
            slice.wrapping_rem(height),
            slice.wrapping_div(height),
        ];
        self.index = self.index.wrapping_add(1);
        true
    }
    pub fn current_pos(&self) -> BlockPos {
        std::array::from_fn(|i| self.origin[i].wrapping_add(self.offset[i]))
    }
    pub fn boundary(&self) -> CursorBoundary {
        let count = self
            .offset
            .into_iter()
            .zip(self.size)
            .filter(|&(at, size)| at == 0 || at == size.wrapping_sub(1))
            .count();
        [
            CursorBoundary::Inside,
            CursorBoundary::Face,
            CursorBoundary::Edge,
            CursorBoundary::Corner,
        ][count]
    }
}

impl Iterator for Cursor3D {
    type Item = (BlockPos, CursorBoundary);
    fn next(&mut self) -> Option<Self::Item> {
        self.advance()
            .then(|| (self.current_pos(), self.boundary()))
    }
}

pub struct QuartPos;
impl QuartPos {
    pub const BITS: u32 = 2;
    pub const SIZE: i32 = 4;
    pub const MASK: i32 = 3;
    pub const fn from_block(block: i32) -> i32 {
        block >> Self::BITS
    }
    pub const fn quart_local(block: i32) -> i32 {
        block & Self::MASK
    }
    pub const fn to_block(quart: i32) -> i32 {
        quart << Self::BITS
    }
    pub const fn from_section(section: i32) -> i32 {
        section << Self::BITS
    }
    pub const fn to_section(quart: i32) -> i32 {
        quart >> Self::BITS
    }
}

pub trait Position {
    fn x(&self) -> f64;
    fn y(&self) -> f64;
    fn z(&self) -> f64;
}

impl Position for Vec3 {
    fn x(&self) -> f64 {
        self.x
    }
    fn y(&self) -> f64 {
        self.y
    }
    fn z(&self) -> f64 {
        self.z
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PositionAndRotation {
    pub position: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
}

impl PositionAndRotation {
    pub const fn new(position: Vec3, y_rot: f32, x_rot: f32) -> Self {
        Self {
            position,
            y_rot,
            x_rot,
        }
    }
    pub fn is(self, position: Vec3, y_rot: f32, x_rot: f32) -> bool {
        self == Self::new(position, y_rot, x_rot)
    }
    pub fn read_stream(input: &mut impl Read) -> io::Result<Self> {
        Ok(Self::new(
            Vec3::read_stream(input)?,
            f32::from_be_bytes(read_bytes(input)?),
            f32::from_be_bytes(read_bytes(input)?),
        ))
    }
    pub fn write_stream(self, output: &mut Vec<u8>) {
        self.position.write_stream(output);
        output.extend(self.y_rot.to_be_bytes());
        output.extend(self.x_rot.to_be_bytes());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MutablePositionAndRotation(PositionAndRotation);

impl MutablePositionAndRotation {
    pub fn immutable(self) -> PositionAndRotation {
        self.0
    }
    pub fn set(&mut self, position: Vec3, y_rot: f32, x_rot: f32) {
        self.0 = PositionAndRotation::new(position, y_rot, x_rot);
    }
    pub fn add_delta(&mut self, delta: Vec3) {
        self.0.position = self.0.position + delta;
    }
    pub fn add_rotation(&mut self, y_rot: f32, x_rot: f32) {
        self.0.y_rot += y_rot;
        self.0.x_rot += x_rot;
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GlobalPos {
    #[serde(deserialize_with = "deserialize_identifier")]
    pub dimension: String,
    pub pos: BlockPos,
}

impl GlobalPos {
    pub fn is_close_enough(&self, dimension: &str, pos: BlockPos, maximum: i32) -> bool {
        self.dimension == dimension
            && self
                .pos
                .into_iter()
                .zip(pos)
                .map(|(a, b)| a.wrapping_sub(b).wrapping_abs())
                .max()
                .unwrap()
                <= maximum
    }
    pub fn read_stream(input: &mut impl Read) -> io::Result<Self> {
        let dimension = read_identifier(input)?;
        let packed = i64::from_be_bytes(read_bytes(input)?);
        Ok(Self {
            dimension,
            pos: crate::protocol::unpack_position(packed),
        })
    }
    pub fn write_stream(&self, output: &mut Vec<u8>) {
        write_identifier(&self.dimension, output);
        let packed = crate::protocol::pack_position(self.pos);
        output.extend(packed.to_be_bytes());
    }
}

pub trait ClientAsset {
    fn id(&self) -> &str;
}
pub trait Texture: ClientAsset {
    fn texture_path(&self) -> &str;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DownloadedTexture {
    pub texture_path: String,
    pub url: String,
}
impl ClientAsset for DownloadedTexture {
    fn id(&self) -> &str {
        &self.texture_path
    }
}
impl Texture for DownloadedTexture {
    fn texture_path(&self) -> &str {
        &self.texture_path
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceTexture {
    pub id: String,
    pub texture_path: String,
}

impl ResourceTexture {
    pub fn new(id: &str) -> Option<Self> {
        let id = normalize_identifier(id)?;
        let (namespace, path) = id.split_once(':')?;
        Some(Self {
            texture_path: format!("{namespace}:textures/{path}.png"),
            id,
        })
    }
    pub fn read_stream(input: &mut impl Read) -> io::Result<Self> {
        let id = read_identifier(input)?;
        Ok(Self::new(&id).expect("validated identifier"))
    }
    pub fn write_stream(&self, output: &mut Vec<u8>) {
        write_identifier(&self.id, output);
    }
}

impl ClientAsset for ResourceTexture {
    fn id(&self) -> &str {
        &self.id
    }
}
impl Texture for ResourceTexture {
    fn texture_path(&self) -> &str {
        &self.texture_path
    }
}

/// The asset_id field form used by records that include a resource texture.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResourceTextureField {
    pub asset_id: ResourceTexture,
}

impl serde::Serialize for ResourceTexture {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.id)
    }
}
impl<'de> serde::Deserialize<'de> for ResourceTexture {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = <String as serde::Deserialize>::deserialize(deserializer)?;
        Self::new(&id).ok_or_else(|| serde::de::Error::custom("invalid texture identifier"))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NonNullList<T> {
    values: Vec<T>,
    default: Option<T>,
}
impl<T> NonNullList<T> {
    pub fn new() -> Self {
        Self::with_capacity(0)
    }
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            values: Vec::with_capacity(capacity),
            default: None,
        }
    }
    pub fn of(default: T, values: Vec<T>) -> Self {
        Self {
            values,
            default: Some(default),
        }
    }
    pub fn set(&mut self, index: usize, value: T) -> T {
        std::mem::replace(&mut self.values[index], value)
    }
    pub fn insert(&mut self, index: usize, value: T) {
        self.values.insert(index, value);
    }
    pub fn push(&mut self, value: T) {
        self.values.push(value);
    }
    pub fn remove(&mut self, index: usize) -> T {
        self.values.remove(index)
    }
}
impl<T: Clone> NonNullList<T> {
    pub fn with_size(size: usize, default: T) -> Self {
        Self::of(default.clone(), vec![default; size])
    }
    pub fn clear(&mut self) {
        if let Some(default) = &self.default {
            self.values.fill(default.clone());
        } else {
            self.values.clear();
        }
    }
}
impl<T> Default for NonNullList<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T> Deref for NonNullList<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.values
    }
}
impl<T> DerefMut for NonNullList<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.values
    }
}

pub mod cauldron {
    //! Cauldron interactions use the server's existing block and item types.
}

pub mod dispenser {
    //! Sulfur cube item dispensing and its event/fallback ordering.
    use crate::phys::{Aabb, BlockPos, Direction};

    pub enum DispenseEvent<T> {
        Prevent,
        Equip(T),
    }

    pub trait SulfurCubeDispenseContext<T> {
        type Cube;
        fn cubes_in(&mut self, bounds: Aabb) -> Vec<Self::Cube>;
        fn can_equip(&self, cube: &Self::Cube, stack: &T) -> bool;
        fn dispense_event(
            &mut self,
            source: BlockPos,
            target: BlockPos,
            stack: &T,
        ) -> DispenseEvent<T>;
        fn equip(&mut self, cube: Self::Cube, stack: T);
        fn shrink_one(&mut self, stack: &mut T);
        fn dispense_default(&mut self, source: BlockPos, stack: &mut T);
    }

    pub struct SulfurCubeBlockDispenseItemBehavior;
    impl SulfurCubeBlockDispenseItemBehavior {
        pub fn execute<T>(
            context: &mut impl SulfurCubeDispenseContext<T>,
            source: BlockPos,
            facing: Direction,
            stack: &mut T,
        ) {
            let target = std::array::from_fn(|axis| source[axis].wrapping_add(facing.step()[axis]));
            if !Self::dispense_block(context, source, target, stack) {
                context.dispense_default(source, stack);
            }
        }

        pub fn dispense_block<T>(
            context: &mut impl SulfurCubeDispenseContext<T>,
            source: BlockPos,
            target: BlockPos,
            stack: &mut T,
        ) -> bool {
            for cube in context.cubes_in(Aabb::from_block(target)) {
                if context.can_equip(&cube, stack) {
                    if let DispenseEvent::Equip(event_stack) =
                        context.dispense_event(source, target, stack)
                    {
                        context.equip(cube, event_stack);
                        context.shrink_one(stack);
                    }
                    return true;
                }
            }
            false
        }
    }
}

pub mod particles {
    //! Explosion particle parameters and named particle limits.
    use std::io::{self, Read};

    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct ExplosionParticleInfo<P> {
        pub particle: P,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        pub scaling: f32,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        pub speed: f32,
    }
    fn one() -> f32 {
        1.0
    }
    fn is_one(value: &f32) -> bool {
        *value == 1.0
    }

    impl<P> ExplosionParticleInfo<P> {
        pub fn read_stream<R: Read>(
            input: &mut R,
            read_particle: impl FnOnce(&mut R) -> io::Result<P>,
        ) -> io::Result<Self> {
            use super::read_bytes;
            Ok(Self {
                particle: read_particle(input)?,
                scaling: f32::from_be_bytes(read_bytes(input)?),
                speed: f32::from_be_bytes(read_bytes(input)?),
            })
        }
        pub fn write_stream(
            &self,
            output: &mut Vec<u8>,
            write_particle: impl FnOnce(&P, &mut Vec<u8>),
        ) {
            write_particle(&self.particle, output);
            output.extend(self.scaling.to_be_bytes());
            output.extend(self.speed.to_be_bytes());
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct ParticleLimit(pub i32);
    impl ParticleLimit {
        pub const SPORE_BLOSSOM: Self = Self(1000);
    }
}

pub(crate) fn normalize_identifier(input: &str) -> Option<String> {
    let (namespace, path) = input.split_once(':').unwrap_or(("minecraft", input));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let valid = |byte: u8| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
    };
    (namespace.bytes().all(valid) && path.bytes().all(|byte| valid(byte) || byte == b'/'))
        .then(|| format!("{namespace}:{path}"))
}

pub(crate) fn deserialize_identifier<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(deserializer)?;
    normalize_identifier(&value).ok_or_else(|| serde::de::Error::custom("invalid identifier"))
}

pub(crate) fn read_bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn read_var(input: &mut impl Read, max_bytes: u32) -> io::Result<u64> {
    let mut result = 0;
    for shift in (0..max_bytes * 7).step_by(7) {
        let [byte] = read_bytes(input)?;
        result |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Ok(result);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "oversized VarInt or VarLong",
    ))
}

pub(crate) fn write_var(mut value: u64, output: &mut Vec<u8>) {
    while value >= 128 {
        output.push(value as u8 | 128);
        value >>= 7;
    }
    output.push(value as u8);
}

fn read_identifier(input: &mut impl Read) -> io::Result<String> {
    let length = crate::protocol::varint(input, 5)? as usize;
    if length > 32767 * 3 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized identifier",
        ));
    }
    let mut bytes = vec![0; length];
    input.read_exact(&mut bytes)?;
    std::str::from_utf8(&bytes)
        .ok()
        .filter(|id| id.len() <= 32767)
        .and_then(normalize_identifier)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid identifier"))
}

fn write_identifier(id: &str, output: &mut Vec<u8>) {
    crate::protocol::put_string(output, id);
}
