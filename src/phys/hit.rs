use std::io::{self, Read};

use super::{BlockPos, Direction, Vec3, read_bytes};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HitType {
    Miss,
    Block,
    Entity,
}

pub trait HitResult {
    fn location(&self) -> Vec3;
    fn hit_type(&self) -> HitType;

    /// The Java hit result reports squared distance to the entity position.
    fn distance_to(&self, entity_position: Vec3) -> f64 {
        entity_position.distance_squared(self.location())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockHitResult {
    pub location: Vec3,
    pub direction: Direction,
    pub block_pos: BlockPos,
    miss: bool,
    pub inside: bool,
    pub world_border_hit: bool,
}

impl BlockHitResult {
    pub const fn new(
        location: Vec3,
        direction: Direction,
        block_pos: BlockPos,
        inside: bool,
    ) -> Self {
        Self {
            location,
            direction,
            block_pos,
            miss: false,
            inside,
            world_border_hit: false,
        }
    }

    pub const fn miss(location: Vec3, direction: Direction, block_pos: BlockPos) -> Self {
        Self {
            miss: true,
            ..Self::new(location, direction, block_pos, false)
        }
    }

    pub const fn with_direction(self, direction: Direction) -> Self {
        Self { direction, ..self }
    }
    pub const fn with_position(self, block_pos: BlockPos) -> Self {
        Self { block_pos, ..self }
    }
    pub const fn hit_border(self) -> Self {
        Self {
            world_border_hit: true,
            ..self
        }
    }

    pub fn write_stream(self, output: &mut Vec<u8>) {
        output.extend(crate::protocol::pack_position(self.block_pos).to_be_bytes());
        crate::protocol::put_varint(output, self.direction as usize);
        for (value, block) in self.location.to_array().into_iter().zip(self.block_pos) {
            output.extend(((value - f64::from(block)) as f32).to_be_bytes());
        }
        output.extend([u8::from(self.inside), u8::from(self.world_border_hit)]);
    }

    pub fn read_stream(input: &mut impl Read) -> io::Result<Self> {
        let pos = crate::protocol::unpack_position(i64::from_be_bytes(read_bytes(input)?));
        let id = crate::protocol::varint(input, 5)?;
        let direction = Direction::ALL[(id as i32).rem_euclid(6) as usize];
        let x = f32::from_be_bytes(read_bytes(input)?);
        let y = f32::from_be_bytes(read_bytes(input)?);
        let z = f32::from_be_bytes(read_bytes(input)?);
        let [inside, world_border_hit] = read_bytes(input)?;
        Ok(Self {
            world_border_hit: world_border_hit != 0,
            ..Self::new(
                Vec3::from(pos) + Vec3::from([x, y, z]),
                direction,
                pos,
                inside != 0,
            )
        })
    }
}

impl HitResult for BlockHitResult {
    fn location(&self) -> Vec3 {
        self.location
    }
    fn hit_type(&self) -> HitType {
        if self.miss {
            HitType::Miss
        } else {
            HitType::Block
        }
    }
}

/// The entity value can be a handle, ID, or borrowed world entity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityHitResult<E> {
    pub entity: E,
    pub location: Vec3,
}

impl<E> EntityHitResult<E> {
    pub const fn new(entity: E, location: Vec3) -> Self {
        Self { entity, location }
    }

    pub fn at_entity(entity: E, position: impl FnOnce(&E) -> Vec3) -> Self {
        let location = position(&entity);
        Self::new(entity, location)
    }
}

impl<E> HitResult for EntityHitResult<E> {
    fn location(&self) -> Vec3 {
        self.location
    }
    fn hit_type(&self) -> HitType {
        HitType::Entity
    }
}
