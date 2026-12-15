//! Block support, orientation, placement, and voxel geometry.

pub use crate::block_state::enums::{AttachFace, Half, SlabType, StairsShape};
use crate::phys::shapes::{BooleanOp, OctahedralRotation, Shapes, VoxelShape};

use super::transform::{Mirror, Rotation};
use super::{Axis, BlockPos, Direction, relative};

pub(crate) fn cuboid(min: [f64; 3], max: [f64; 3]) -> VoxelShape {
    Shapes::create(min.map(|n| n / 16.0), max.map(|n| n / 16.0))
}

pub(crate) fn column(x: f64, z: f64, bottom: f64, top: f64) -> VoxelShape {
    cuboid(
        [8.0 - x / 2.0, bottom, 8.0 - z / 2.0],
        [8.0 + x / 2.0, top, 8.0 + z / 2.0],
    )
}

pub(crate) const fn horizontal_rotation(facing: Direction) -> OctahedralRotation {
    match facing {
        Direction::East => OctahedralRotation::Y_90,
        Direction::South => OctahedralRotation::Y_180,
        Direction::West => OctahedralRotation::Y_270,
        _ => OctahedralRotation::IDENTITY,
    }
}

pub(crate) fn orient_north(shape: &VoxelShape, facing: Direction) -> VoxelShape {
    let rotation = match facing {
        Direction::Up => OctahedralRotation::X_270,
        Direction::Down => OctahedralRotation::X_90,
        _ => horizontal_rotation(facing),
    };
    Shapes::rotate(shape, rotation)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RenderShape {
    Invisible,
    #[default]
    Model,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupportType {
    Full,
    Center,
    Rigid,
}

impl SupportType {
    pub fn is_supporting(self, support_shape: &VoxelShape, direction: Direction) -> bool {
        let face = support_shape.get_face_shape(direction);
        let required = match self {
            Self::Full => return face.is_full_block(),
            Self::Center => column(2.0, 2.0, 0.0, 10.0),
            Self::Rigid => Shapes::join(
                &Shapes::block(),
                &column(12.0, 12.0, 0.0, 16.0),
                BooleanOp::ONLY_FIRST,
            )
            .expect("bounded boolean operation"),
        };
        matches!(
            Shapes::join_is_not_empty(&face, &required, BooleanOp::ONLY_SECOND),
            Ok(false)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectionalBlock(pub Direction);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HorizontalDirectionalBlock(Direction);

impl HorizontalDirectionalBlock {
    pub const NORTH: Self = Self(Direction::North);

    pub const fn new(facing: Direction) -> Option<Self> {
        match facing.axis() {
            Axis::Y => None,
            _ => Some(Self(facing)),
        }
    }

    pub const fn facing(self) -> Direction {
        self.0
    }

    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self(rotation.rotate(self.0))
    }

    pub const fn mirror(self, mirror: Mirror) -> Self {
        Self(mirror.mirror(self.0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FaceAttachedHorizontalDirectionalBlock {
    pub face: AttachFace,
    pub facing: HorizontalDirectionalBlock,
}

impl FaceAttachedHorizontalDirectionalBlock {
    pub const fn connected_direction(self) -> Direction {
        match self.face {
            AttachFace::Floor => Direction::Up,
            AttachFace::Ceiling => Direction::Down,
            AttachFace::Wall => self.facing.facing(),
        }
    }

    pub fn can_attach(
        pos: BlockPos,
        direction: Direction,
        sturdy: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        relative(pos, direction).is_some_and(|at| sturdy(at, direction.opposite()))
    }

    pub fn can_survive(
        self,
        pos: BlockPos,
        sturdy: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        Self::can_attach(pos, self.connected_direction().opposite(), sturdy)
    }

    pub fn placement(
        pos: BlockPos,
        nearest: impl IntoIterator<Item = Direction>,
        facing: HorizontalDirectionalBlock,
        mut sturdy: impl FnMut(BlockPos, Direction) -> bool,
    ) -> Option<Self> {
        nearest.into_iter().find_map(|direction| {
            let state = match direction {
                Direction::Up => Self {
                    face: AttachFace::Ceiling,
                    facing,
                },
                Direction::Down => Self {
                    face: AttachFace::Floor,
                    facing,
                },
                _ => Self {
                    face: AttachFace::Wall,
                    facing: HorizontalDirectionalBlock(direction.opposite()),
                },
            };
            state.can_survive(pos, &mut sturdy).then_some(state)
        })
    }

    pub fn survives_update(
        self,
        pos: BlockPos,
        from: Direction,
        sturdy: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        from != self.connected_direction().opposite() || self.can_survive(pos, sturdy)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RotatedPillarBlock(pub Axis);

impl Default for RotatedPillarBlock {
    fn default() -> Self {
        Self(Axis::Y)
    }
}

impl RotatedPillarBlock {
    pub const fn placement(face: Direction) -> Self {
        Self(face.axis())
    }

    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self(rotation.rotate(Direction::from_axis(self.0, true)).axis())
    }
}

fn placement_half(face: Direction, hit_y: f64) -> Half {
    match face {
        Direction::Down => Half::Top,
        Direction::Up => Half::Bottom,
        _ if hit_y > 0.5 => Half::Top,
        _ => Half::Bottom,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlabBlock {
    pub slab_type: SlabType,
    pub waterlogged: bool,
}

impl Default for SlabBlock {
    fn default() -> Self {
        Self {
            slab_type: SlabType::Bottom,
            waterlogged: false,
        }
    }
}

impl SlabBlock {
    pub fn placement(replacing_same: bool, face: Direction, hit_y: f64, water: bool) -> Self {
        if replacing_same {
            return Self {
                slab_type: SlabType::Double,
                waterlogged: false,
            };
        }
        let slab_type = match placement_half(face, hit_y) {
            Half::Top => SlabType::Top,
            Half::Bottom => SlabType::Bottom,
        };
        Self {
            slab_type,
            waterlogged: water,
        }
    }

    pub fn can_replace(
        self,
        same_item: bool,
        replacing_clicked: bool,
        face: Direction,
        hit_y: f64,
    ) -> bool {
        if !same_item || self.slab_type == SlabType::Double {
            return false;
        }
        if !replacing_clicked {
            return true;
        }
        let above = hit_y > 0.5;
        let side = face.axis() != Axis::Y;
        match self.slab_type {
            SlabType::Bottom => face == Direction::Up || above && side,
            SlabType::Top => face == Direction::Down || !above && side,
            SlabType::Double => false,
        }
    }

    pub fn shape(self) -> VoxelShape {
        match self.slab_type {
            SlabType::Double => Shapes::block(),
            SlabType::Bottom => column(16.0, 16.0, 0.0, 8.0),
            SlabType::Top => column(16.0, 16.0, 8.0, 16.0),
        }
    }

    pub fn uses_shape_for_light(self) -> bool {
        self.slab_type != SlabType::Double
    }
    pub fn water_pathfindable(self) -> bool {
        self.waterlogged
    }
    pub fn can_place_liquid(self, water: bool) -> bool {
        self.slab_type != SlabType::Double && water
    }
    pub fn place_water(self) -> Option<Self> {
        (self.can_place_liquid(true) && !self.waterlogged).then_some(Self {
            waterlogged: true,
            ..self
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StairBlock {
    pub facing: HorizontalDirectionalBlock,
    pub half: Half,
    pub shape: StairsShape,
    pub waterlogged: bool,
}

impl Default for StairBlock {
    fn default() -> Self {
        Self {
            facing: HorizontalDirectionalBlock::NORTH,
            half: Half::Bottom,
            shape: StairsShape::Straight,
            waterlogged: false,
        }
    }
}

impl StairBlock {
    pub fn placement(
        pos: BlockPos,
        facing: HorizontalDirectionalBlock,
        face: Direction,
        hit_y: f64,
        waterlogged: bool,
        stairs_at: impl FnMut(BlockPos) -> Option<Self>,
    ) -> Self {
        Self {
            facing,
            half: placement_half(face, hit_y),
            waterlogged,
            ..Self::default()
        }
        .update_corner(pos, stairs_at)
    }

    pub fn update_corner(
        mut self,
        pos: BlockPos,
        mut stairs_at: impl FnMut(BlockPos) -> Option<Self>,
    ) -> Self {
        self.shape = self.corner(|direction| relative(pos, direction).and_then(&mut stairs_at));
        self
    }

    pub fn corner(self, mut neighbor: impl FnMut(Direction) -> Option<Self>) -> StairsShape {
        use StairsShape::*;
        let facing = self.facing.facing();
        for (lookup, outer) in [(facing, true), (facing.opposite(), false)] {
            let Some(turn) = neighbor(lookup) else {
                continue;
            };
            let turn_facing = turn.facing.facing();
            if turn.half != self.half || turn_facing.axis() == facing.axis() {
                continue;
            }
            let side = if outer {
                turn_facing.opposite()
            } else {
                turn_facing
            };
            if neighbor(side)
                .is_some_and(|other| other.facing == self.facing && other.half == self.half)
            {
                continue;
            }
            let left = turn_facing == Rotation::Counterclockwise90.rotate(facing);
            return match (outer, left) {
                (true, true) => OuterLeft,
                (true, false) => OuterRight,
                (false, true) => InnerLeft,
                (false, false) => InnerRight,
            };
        }
        Straight
    }

    pub fn update_neighbor(
        self,
        pos: BlockPos,
        from: Direction,
        stairs_at: impl FnMut(BlockPos) -> Option<Self>,
    ) -> Self {
        if from.axis() == Axis::Y {
            self
        } else {
            self.update_corner(pos, stairs_at)
        }
    }

    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self {
            facing: self.facing.rotate(rotation),
            ..self
        }
    }

    pub fn mirror(self, mirror: Mirror) -> Self {
        use StairsShape::*;
        let rotation = mirror.get_rotation(self.facing.facing());
        if rotation == Rotation::None {
            return self;
        }
        let shape = match (mirror, self.shape) {
            (_, OuterLeft) => OuterRight,
            (_, OuterRight) => OuterLeft,
            (Mirror::LeftRight, InnerLeft) => InnerRight,
            (Mirror::LeftRight, InnerRight) => InnerLeft,
            _ => self.shape,
        };
        Self {
            shape,
            ..self.rotate(rotation)
        }
    }

    pub fn voxel_shape(self) -> VoxelShape {
        use StairsShape::*;
        let (count, turn) = match self.shape {
            Straight => (2, Rotation::None),
            OuterLeft => (1, Rotation::None),
            OuterRight => (1, Rotation::Clockwise90),
            InnerLeft => (3, Rotation::Counterclockwise90),
            InnerRight => (3, Rotation::None),
        };
        let (base, step) = if self.half == Half::Bottom {
            (0.0, 8.0)
        } else {
            (8.0, 0.0)
        };
        let mut shape = column(16.0, 16.0, base, base + 8.0);
        let quarter = cuboid([0.0, step, 0.0], [8.0, step + 8.0, 8.0]);
        let mut direction = turn.rotate(self.facing.facing());
        for _ in 0..count {
            shape = Shapes::or(&shape, &orient_north(&quarter, direction));
            direction = Rotation::Clockwise90.rotate(direction);
        }
        shape
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentableBlock {
    amount: u8,
    pub facing: HorizontalDirectionalBlock,
}

impl SegmentableBlock {
    pub const MIN_SEGMENT: u8 = 1;
    pub const MAX_SEGMENT: u8 = 4;
    pub fn new(amount: u8, facing: HorizontalDirectionalBlock) -> Option<Self> {
        (Self::MIN_SEGMENT..=Self::MAX_SEGMENT)
            .contains(&amount)
            .then_some(Self { amount, facing })
    }
    pub const fn amount(self) -> u8 {
        self.amount
    }

    pub fn placement(existing: Option<Self>, player_facing: HorizontalDirectionalBlock) -> Self {
        existing.map_or(
            Self {
                amount: 1,
                facing: HorizontalDirectionalBlock(player_facing.facing().opposite()),
            },
            |state| Self {
                amount: (state.amount + 1).min(Self::MAX_SEGMENT),
                ..state
            },
        )
    }

    pub fn can_replace(self, secondary_use: bool, same_item: bool) -> bool {
        !secondary_use && same_item && self.amount < Self::MAX_SEGMENT
    }

    pub fn shape(self, height: f64) -> VoxelShape {
        let quarter = cuboid([0.0; 3], [8.0, height, 8.0]);
        let mut direction = self.facing.facing();
        let mut shape = Shapes::empty();
        for _ in 0..self.amount {
            shape = Shapes::or(&shape, &orient_north(&quarter, direction));
            direction = Rotation::Counterclockwise90.rotate(direction);
        }
        shape.single_encompassing()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Connections([bool; 6]);

impl Connections {
    pub fn from_directions(directions: impl IntoIterator<Item = Direction>) -> Self {
        let mut result = Self::default();
        for direction in directions {
            result.0[direction as usize] = true;
        }
        result
    }

    pub const fn contains(self, direction: Direction) -> bool {
        self.0[direction as usize]
    }

    pub fn directions(self) -> impl Iterator<Item = Direction> {
        Direction::ALL
            .into_iter()
            .filter(move |d| self.contains(*d))
    }

    pub fn rotate(self, rotation: Rotation) -> Self {
        Self::from_directions(self.directions().map(|d| rotation.rotate(d)))
    }

    pub fn mirror(self, mirror: Mirror) -> Self {
        Self::from_directions(self.directions().map(|d| mirror.mirror(d)))
    }
}

pub struct PipeBlock {
    pub size: f64,
}

impl PipeBlock {
    pub fn shape(&self, connections: Connections) -> VoxelShape {
        let radius = self.size / 2.0;
        let arm = cuboid(
            [8.0 - radius, 8.0 - radius, 0.0],
            [8.0 + radius, 8.0 + radius, 8.0],
        );
        let core = column(self.size, self.size, 8.0 - radius, 8.0 + radius);
        connections.directions().fold(core, |shape, facing| {
            Shapes::or(&shape, &orient_north(&arm, facing))
        })
    }
}

pub struct CrossCollisionBlock {
    pub post_width: f64,
    pub post_height: f64,
    pub wall_width: f64,
    pub wall_height: f64,
    pub collision_height: f64,
}

impl CrossCollisionBlock {
    pub fn shape(&self, connections: Connections, collision: bool) -> VoxelShape {
        let (post, wall) = if collision {
            (self.collision_height, self.collision_height)
        } else {
            (self.post_height, self.wall_height)
        };
        let core = column(self.post_width, self.post_width, 0.0, post);
        let radius = self.wall_width / 2.0;
        let arm = cuboid([8.0 - radius, 0.0, 0.0], [8.0 + radius, wall, 8.0]);
        connections
            .directions()
            .filter(|f| f.axis() != Axis::Y)
            .fold(core, |shape, facing| {
                Shapes::or(&shape, &orient_north(&arm, facing))
            })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RodBlock(pub Direction);

impl RodBlock {
    pub fn shape(self) -> VoxelShape {
        orient_north(&column(4.0, 16.0, 6.0, 10.0), self.0)
    }
    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self(rotation.rotate(self.0))
    }
    pub const fn mirror(self, mirror: Mirror) -> Self {
        Self(mirror.mirror(self.0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightGeometry {
    Air,
    HalfTransparent,
    Transparent,
    TintedGlass,
    WaterloggedTransparent { waterlogged: bool },
    Barrier { waterlogged: bool },
}

impl LightGeometry {
    pub const fn render_shape(self) -> RenderShape {
        match self {
            Self::Air | Self::Barrier { .. } => RenderShape::Invisible,
            _ => RenderShape::Model,
        }
    }

    pub const fn skip_rendering(self, same_block: bool, inherited: bool) -> bool {
        inherited
            || same_block
                && matches!(
                    self,
                    Self::HalfTransparent
                        | Self::Transparent
                        | Self::TintedGlass
                        | Self::WaterloggedTransparent { .. }
                )
    }

    pub const fn propagates_skylight(self, inherited: bool) -> bool {
        match self {
            Self::Transparent | Self::WaterloggedTransparent { .. } => true,
            Self::TintedGlass => false,
            Self::Barrier { waterlogged } => !waterlogged,
            _ => inherited,
        }
    }

    pub const fn light_dampening(self, inherited: u8) -> u8 {
        if matches!(self, Self::TintedGlass) {
            15
        } else {
            inherited
        }
    }

    pub const fn shade_brightness(self, inherited: f32) -> f32 {
        match self {
            Self::Transparent
            | Self::TintedGlass
            | Self::WaterloggedTransparent { .. }
            | Self::Barrier { .. } => 1.0,
            _ => inherited,
        }
    }

    pub fn outline(self, inherited: impl FnOnce() -> VoxelShape) -> VoxelShape {
        if self == Self::Air {
            Shapes::empty()
        } else {
            inherited()
        }
    }

    pub fn visual_shape(self, inherited: impl FnOnce() -> VoxelShape) -> VoxelShape {
        match self {
            Self::Transparent | Self::TintedGlass | Self::WaterloggedTransparent { .. } => {
                Shapes::empty()
            }
            _ => inherited(),
        }
    }

    /// The contained source's falling flag.
    pub const fn water_source(self) -> Option<bool> {
        match self {
            Self::WaterloggedTransparent { waterlogged: true } => Some(true),
            Self::Barrier { waterlogged: true } => Some(false),
            _ => None,
        }
    }

    pub const fn allows_bucket(self, creative_player: bool) -> bool {
        !matches!(self, Self::Barrier { .. }) || creative_player
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Direction::*;
    use StairsShape::*;

    fn stair(facing: Direction) -> StairBlock {
        StairBlock {
            facing: HorizontalDirectionalBlock::new(facing).unwrap(),
            ..StairBlock::default()
        }
    }

    #[test]
    fn corners_prefer_outer_and_respect_side_guard() {
        let current = stair(North);
        assert_eq!(
            current.corner(|d| match d {
                North => Some(stair(West)),
                South => Some(stair(East)),
                _ => None,
            }),
            OuterLeft
        );
        assert_eq!(
            current.corner(|d| match d {
                North => Some(stair(West)),
                East => Some(current),
                South => Some(stair(West)),
                _ => None,
            }),
            InnerLeft
        );
        assert_eq!(
            current.corner(|d| (d == North).then_some(stair(East))),
            OuterRight
        );
        assert_eq!(
            current.corner(|d| (d == South).then_some(stair(West))),
            InnerLeft
        );
        assert_eq!(
            current.corner(|d| (d == South).then_some(stair(East))),
            InnerRight
        );
        assert_eq!(
            current.corner(|d| (d == North).then_some(StairBlock {
                half: Half::Top,
                ..stair(West)
            })),
            Straight
        );
    }

    #[test]
    fn slab_and_stair_support_shapes() {
        let lower = SlabBlock::placement(false, East, 0.5, true);
        assert!(lower.can_replace(true, true, Up, 0.0));
        assert!(!lower.can_replace(true, true, East, 0.5));
        assert!(SupportType::Full.is_supporting(&lower.shape(), Down));
        assert!(!SupportType::Full.is_supporting(&lower.shape(), Up));
        let center = column(2.0, 2.0, 0.0, 10.0);
        assert!(SupportType::Center.is_supporting(&center, Down));
        assert!(!SupportType::Rigid.is_supporting(&center, Down));
        let ring = Shapes::join(
            &Shapes::block(),
            &column(12.0, 12.0, 0.0, 16.0),
            BooleanOp::ONLY_FIRST,
        )
        .unwrap();
        assert!(SupportType::Rigid.is_supporting(&ring, Up));
        assert!(!SupportType::Full.is_supporting(&ring, Up));
        let shape = stair(North).voxel_shape();
        assert!(shape.contains([0.75, 0.75, 0.25].into()));
        assert!(!shape.contains([0.25, 0.75, 0.75].into()));
    }

    #[test]
    fn placement_checks_support_face_and_bounds() {
        let state = FaceAttachedHorizontalDirectionalBlock::placement(
            [0; 3],
            [Up, West],
            HorizontalDirectionalBlock::NORTH,
            |pos, side| pos == [-1, 0, 0] && side == East,
        )
        .unwrap();
        assert_eq!(state.face, AttachFace::Wall);
        assert_eq!(state.connected_direction(), East);
        assert!(!FaceAttachedHorizontalDirectionalBlock::can_attach(
            [i32::MIN, 0, 0],
            West,
            |_, _| true
        ));
        assert!(Shapes::equal(
            &RodBlock(East).shape(),
            &RodBlock(West).shape()
        ));
    }
}
