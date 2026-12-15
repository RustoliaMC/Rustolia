//! Discrete occupancy, continuous voxel geometry, and collision contexts.
mod boolean_op;
mod context;
mod discrete;
mod merger;
mod voxel;

pub use boolean_op::BooleanOp;
pub use context::{
    CollisionContext, CollisionEntity, CollisionFluid, EntityCollisionContext,
    MinecartCollisionContext, PositionCollisionContext, RailBlock, RailShape,
};
pub use discrete::{BitSetDiscreteVoxelShape, DiscreteVoxelShape, SubShape};
pub use merger::{
    CubePointRange, DiscreteCubeMerger, IdenticalMerger, IndexConsumer, IndexMerger,
    IndirectMerger, NonOverlappingMerger, OffsetDoubleList,
};
pub use voxel::{ArrayVoxelShape, CubeVoxelShape, SliceShape, VoxelShape};

use std::fmt;
use std::sync::{Arc, LazyLock};

use self::discrete::visit_join;
use self::merger::{MergedCoordinates, gcd};
pub use super::EPSILON;
use super::{Aabb, Axis, Direction, Vec3, round};

pub const BIG_EPSILON: f64 = 1.0e-6;
const BLOCK_CENTER: Vec3 = Vec3::splat(0.5);

static EMPTY: LazyLock<VoxelShape> = LazyLock::new(|| {
    let coords = OffsetDoubleList::unshifted([0.0]);
    VoxelShape::from_lists(
        Arc::new(BitSetDiscreteVoxelShape::new([0; 3])),
        std::array::from_fn(|_| coords.clone()),
    )
});
static BLOCK: LazyLock<VoxelShape> = LazyLock::new(|| {
    VoxelShape::from_lists(
        Arc::new(BitSetDiscreteVoxelShape::with_filled_bounds(
            [1; 3], [0; 3], [1; 3],
        )),
        std::array::from_fn(|_| Shapes::unit_coordinates()),
    )
});
static INFINITY: LazyLock<VoxelShape> =
    LazyLock::new(|| Shapes::create([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]));
// Moonrise compares coordinate storage by identity when merging. Keep ZERO_ONE
// separate from the first entry in PARTS_BY_BITS.
static UNIT_COORDINATES: LazyLock<OffsetDoubleList> =
    LazyLock::new(|| OffsetDoubleList::unshifted([0.0, 1.0]));
static CUBE_PARTS: LazyLock<[OffsetDoubleList; 4]> = LazyLock::new(|| {
    std::array::from_fn(|bits| {
        let parts = 1usize << bits;
        OffsetDoubleList::unshifted(
            (0..=parts)
                .map(|i| i as f64 / parts as f64)
                .collect::<Vec<_>>(),
        )
    })
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShapeError {
    InvertedBounds,
    AmbiguousBooleanOp,
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvertedBounds => "minimum exceeds maximum",
            Self::AmbiguousBooleanOp => "Boolean operation fills the space outside both shapes",
        })
    }
}

impl std::error::Error for ShapeError {}

pub struct Shapes;

impl Shapes {
    pub const EPSILON: f64 = EPSILON;
    pub const BIG_EPSILON: f64 = BIG_EPSILON;

    pub fn empty() -> VoxelShape {
        EMPTY.clone()
    }
    pub fn block() -> VoxelShape {
        BLOCK.clone()
    }
    pub fn infinity() -> VoxelShape {
        INFINITY.clone()
    }

    pub(super) fn unit_coordinates() -> OffsetDoubleList {
        UNIT_COORDINATES.clone()
    }

    pub fn box_shape(min: [f64; 3], max: [f64; 3]) -> Result<VoxelShape, ShapeError> {
        if (0..3).any(|i| min[i] > max[i]) {
            return Err(ShapeError::InvertedBounds);
        }
        Ok(Self::create(min, max))
    }

    pub fn from_aabb(bounds: Aabb) -> VoxelShape {
        Self::create(bounds.min, bounds.max)
    }

    pub fn create(min: [f64; 3], max: [f64; 3]) -> VoxelShape {
        if (0..3).any(|i| max[i] - min[i] < EPSILON) {
            return Self::empty();
        }
        let [x, y, z] = std::array::from_fn(|i| Self::find_bits(min[i], max[i]));
        if let [Some(x), Some(y), Some(z)] = [x, y, z] {
            if [x, y, z] == [0; 3] {
                return Self::block();
            }
            let bits = [x, y, z];
            let size = bits.map(|v| 1usize << v);
            let start = std::array::from_fn(|i| round(min[i] * size[i] as f64) as usize);
            let end = std::array::from_fn(|i| round(max[i] * size[i] as f64) as usize);
            return VoxelShape::from_lists(
                Arc::new(BitSetDiscreteVoxelShape::with_filled_bounds(
                    size, start, end,
                )),
                bits.map(|v| CUBE_PARTS[v].clone()),
            );
        }
        VoxelShape::from_lists(
            BLOCK.shared_grid(),
            std::array::from_fn(|i| {
                if min[i] == 0.0 && max[i] == 1.0 {
                    Self::unit_coordinates()
                } else {
                    OffsetDoubleList::unshifted([min[i], max[i]])
                }
            }),
        )
    }

    pub fn find_bits(min: f64, max: f64) -> Option<usize> {
        if min < -EPSILON || max > 1.0000001 {
            return None;
        }
        (0..=3).find(|&bits| {
            let parts = (1u32 << bits) as f64;
            let on_grid = |value| {
                let scaled: f64 = value * parts;
                (scaled - round(scaled) as f64).abs() < EPSILON * parts
            };
            on_grid(min) && on_grid(max)
        })
    }

    pub fn lcm(first: usize, second: usize) -> Option<usize> {
        if first == 0 || second == 0 {
            return Some(0);
        }
        first.checked_mul(second / gcd(first, second))
    }

    pub fn or(first: &VoxelShape, second: &VoxelShape) -> VoxelShape {
        Self::or_pair_unoptimized(first, second).optimize()
    }

    pub fn or_many(first: &VoxelShape, others: &[VoxelShape]) -> VoxelShape {
        if others.is_empty() {
            return first.clone();
        }
        let mut shapes = others.to_vec();
        shapes.push(first.clone());
        Self::union_pairs(shapes).optimize()
    }

    pub(super) fn union_pairs(mut shapes: Vec<VoxelShape>) -> VoxelShape {
        while shapes.len() > 1 {
            let mut write = 0;
            for read in (0..shapes.len()).step_by(2) {
                let shape = shapes.get(read + 1).map_or_else(
                    || shapes[read].clone(),
                    |second| Self::or_pair_unoptimized(&shapes[read], second),
                );
                shapes[write] = shape;
                write += 1;
            }
            shapes.truncate(write);
        }
        shapes.pop().unwrap_or_else(Self::empty)
    }

    pub(super) fn or_pair_unoptimized(first: &VoxelShape, second: &VoxelShape) -> VoxelShape {
        Self::join_valid(first, second, BooleanOp::OR)
    }

    pub fn join(
        first: &VoxelShape,
        second: &VoxelShape,
        op: BooleanOp,
    ) -> Result<VoxelShape, ShapeError> {
        Ok(Self::join_unoptimized(first, second, op)?.optimize())
    }

    pub fn join_unoptimized(
        first: &VoxelShape,
        second: &VoxelShape,
        op: BooleanOp,
    ) -> Result<VoxelShape, ShapeError> {
        if op.apply(false, false) {
            return Err(ShapeError::AmbiguousBooleanOp);
        }
        Ok(Self::join_valid(first, second, op))
    }

    fn join_valid(first: &VoxelShape, second: &VoxelShape, op: BooleanOp) -> VoxelShape {
        let (tf, ft, tt) = (
            op.apply(true, false),
            op.apply(false, true),
            op.apply(true, true),
        );
        let select =
            |take: bool, shape: &VoxelShape| if take { shape.clone() } else { Self::empty() };
        if first.same_instance(second) {
            return select(tt, first);
        }
        if first.is_empty() {
            return select(ft, second);
        }
        if second.is_empty() {
            return select(tf, first);
        }

        if !tt && !(tf && ft) && !Self::may_intersect(first, second) {
            return if tf {
                first.clone()
            } else {
                select(ft, second)
            };
        }
        let Some(axes) = Self::merge_axes(first, second, tf, ft) else {
            return Self::empty();
        };
        let grid = BitSetDiscreteVoxelShape::join(
            first.discrete(),
            second.discrete(),
            axes.each_ref().map(|m| m as &dyn IndexMerger),
            op,
        );
        if grid.is_empty() {
            Self::empty()
        } else {
            VoxelShape::from_lists(Arc::new(grid), axes.map(|axis| axis.as_list()))
        }
    }

    pub fn join_is_not_empty(
        first: &VoxelShape,
        second: &VoxelShape,
        op: BooleanOp,
    ) -> Result<bool, ShapeError> {
        if op.apply(false, false) {
            return Err(ShapeError::AmbiguousBooleanOp);
        }
        Ok(Self::join_is_not_empty_valid(first, second, op))
    }

    pub(super) fn join_is_not_empty_valid(
        first: &VoxelShape,
        second: &VoxelShape,
        op: BooleanOp,
    ) -> bool {
        if first.is_empty() || second.is_empty() {
            return op.apply(!first.is_empty(), !second.is_empty());
        }
        let (tf, ft, tt) = (
            op.apply(true, false),
            op.apply(false, true),
            op.apply(true, true),
        );
        if first.same_instance(second) {
            return tt;
        }
        if !Self::may_intersect(first, second) {
            return tf || ft;
        }
        if tt && (first.single_box().is_some() || second.single_box().is_some()) {
            return true;
        }

        let Some(axes) = Self::merge_axes(first, second, tf, ft) else {
            return false;
        };
        !visit_join(axes.each_ref().map(|m| m as &dyn IndexMerger), |a, b, _| {
            !op.apply(
                first.discrete().is_full_wide(a),
                second.discrete().is_full_wide(b),
            )
        })
    }

    fn merge_axes(
        first: &VoxelShape,
        second: &VoxelShape,
        tf: bool,
        ft: bool,
    ) -> Option<[MergedCoordinates; 3]> {
        let merge = |axis| {
            MergedCoordinates::merge(first.coordinates(axis), second.coordinates(axis), tf, ft)
        };
        Some([merge(Axis::X)?, merge(Axis::Y)?, merge(Axis::Z)?])
    }

    fn may_intersect(first: &VoxelShape, second: &VoxelShape) -> bool {
        if let Some(bounds) = first.single_box() {
            return second.intersects_box(bounds);
        }
        if let Some(bounds) = second.single_box() {
            return first.intersects_box(bounds);
        }
        first
            .bounds()
            .zip(second.bounds())
            .is_some_and(|(a, b)| Axis::ALL.into_iter().all(|axis| a.overlaps_axis(b, axis)))
    }

    pub fn collide<'a>(
        axis: Axis,
        moving: Aabb,
        shapes: impl IntoIterator<Item = &'a VoxelShape>,
        mut distance: f64,
    ) -> f64 {
        for shape in shapes {
            if distance.abs() < EPSILON {
                return 0.0;
            }
            distance = shape.collide(axis, moving, distance);
        }
        distance
    }

    pub(super) fn bounds_cover_block(bounds: Aabb) -> bool {
        bounds.min.into_iter().all(|v| v <= EPSILON)
            && bounds.max.into_iter().all(|v| v >= 1.0 - EPSILON)
    }

    pub fn get_face_shape(shape: &VoxelShape, direction: Direction) -> VoxelShape {
        shape.get_face_shape(direction)
    }

    pub fn block_occludes(first: &VoxelShape, second: &VoxelShape, direction: Direction) -> bool {
        if first.same_instance(&BLOCK) && second.same_instance(&BLOCK) {
            return true;
        }
        if first.is_empty() || second.is_empty() {
            return false;
        }
        let first = first.get_face_shape_clamped(direction);
        if first.is_empty() {
            return false;
        }
        let second = second.get_face_shape_clamped(direction.opposite());
        !second.is_empty() && !Self::join_is_not_empty_valid(&first, &second, BooleanOp::ONLY_FIRST)
    }

    pub fn merged_face_occludes(
        first: &VoxelShape,
        second: &VoxelShape,
        direction: Direction,
    ) -> bool {
        if first.occludes_if_cached() || second.occludes_if_cached() {
            return true;
        }
        if first.is_empty() && second.is_empty() {
            return false;
        }
        Self::face_shape_occludes(
            &first.get_face_shape_clamped(direction),
            &second.get_face_shape_clamped(direction.opposite()),
        )
    }

    pub fn face_shape_occludes(first: &VoxelShape, second: &VoxelShape) -> bool {
        if first.occludes_if_cached() || second.occludes_if_cached() {
            return true;
        }
        if first.is_empty() {
            return second.occludes_full_block();
        }
        if second.is_empty() || first.same_instance(second) {
            return first.occludes_full_block();
        }
        first
            .bounds()
            .zip(second.bounds())
            .is_some_and(|(a, b)| Self::bounds_cover_block(a.minmax(b)))
            && first.or_unoptimized(second).occludes_full_block()
    }

    pub fn equal(first: &VoxelShape, second: &VoxelShape) -> bool {
        !Self::join_is_not_empty_valid(first, second, BooleanOp::NOT_SAME)
    }

    pub fn rotate(shape: &VoxelShape, rotation: OctahedralRotation) -> VoxelShape {
        Self::rotate_around(shape, rotation, BLOCK_CENTER)
    }

    pub fn rotate_around(
        shape: &VoxelShape,
        rotation: OctahedralRotation,
        center: Vec3,
    ) -> VoxelShape {
        if rotation == OctahedralRotation::IDENTITY {
            return shape.clone();
        }
        let grid = shape.discrete().rotate(rotation);
        if shape.is_cube() && center == BLOCK_CENTER {
            return CubeVoxelShape::new(grid).map_or_else(Self::empty, Into::into);
        }
        let coordinates = Axis::ALL.map(|axis| {
            let source = rotation.source_axes()[axis.index()];
            Self::flip_axis_if_needed(
                shape.coordinates(source),
                rotation.inverts(axis),
                center.get(source),
                center.get(axis),
            )
        });
        VoxelShape::from_lists(Arc::new(grid), coordinates)
    }

    pub fn flip_axis_if_needed(
        coordinates: &OffsetDoubleList,
        flip: bool,
        new_relative: f64,
        old_relative: f64,
    ) -> OffsetDoubleList {
        if !flip && new_relative == old_relative {
            return coordinates.clone();
        }
        let mut result = coordinates.coordinates();
        if flip {
            result.reverse();
        }
        for value in &mut result {
            let relative = *value - new_relative;
            *value = (if flip { -relative } else { relative }) + old_relative;
        }
        OffsetDoubleList::unshifted(result)
    }

    pub fn rotate_horizontal_axis(north: &VoxelShape, center: Vec3) -> [(Axis, VoxelShape); 2] {
        [
            (
                Axis::X,
                Self::rotate_around(north, OctahedralRotation::Y_90, center),
            ),
            (Axis::Z, north.clone()),
        ]
    }

    pub fn rotate_all_axis(north: &VoxelShape, center: Vec3) -> [VoxelShape; 3] {
        [
            Self::rotate_around(north, OctahedralRotation::Y_90, center),
            Self::rotate_around(north, OctahedralRotation::X_90, center),
            north.clone(),
        ]
    }

    pub fn rotate_horizontal(
        north: &VoxelShape,
        initial: OctahedralRotation,
        center: Vec3,
    ) -> [(Direction, VoxelShape); 4] {
        [
            (Direction::North, Self::rotate(north, initial)),
            (
                Direction::South,
                Self::rotate_around(north, OctahedralRotation::Y_180.compose(initial), center),
            ),
            (
                Direction::West,
                Self::rotate_around(north, OctahedralRotation::Y_270.compose(initial), center),
            ),
            (
                Direction::East,
                Self::rotate_around(north, OctahedralRotation::Y_90.compose(initial), center),
            ),
        ]
    }

    pub fn rotate_all(
        north: &VoxelShape,
        initial: OctahedralRotation,
        center: Vec3,
    ) -> [VoxelShape; 6] {
        let [(_, north_shape), (_, south), (_, west), (_, east)] =
            Self::rotate_horizontal(north, initial, center);
        [
            Self::rotate_around(north, OctahedralRotation::X_90.compose(initial), center),
            Self::rotate_around(north, OctahedralRotation::X_270.compose(initial), center),
            north_shape,
            south,
            west,
            east,
        ]
    }

    pub fn rotate_attach_face(
        north: &VoxelShape,
        initial: OctahedralRotation,
    ) -> [(AttachFace, [(Direction, VoxelShape); 4]); 3] {
        [
            (
                AttachFace::Wall,
                Self::rotate_horizontal(north, initial, BLOCK_CENTER),
            ),
            (
                AttachFace::Floor,
                Self::rotate_horizontal(
                    north,
                    OctahedralRotation::X_270.compose(initial),
                    BLOCK_CENTER,
                ),
            ),
            (
                AttachFace::Ceiling,
                Self::rotate_horizontal(
                    north,
                    OctahedralRotation::Y_180
                        .compose(OctahedralRotation::X_90)
                        .compose(initial),
                    BLOCK_CENTER,
                ),
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachFace {
    Floor,
    Wall,
    Ceiling,
}

/// Signed axis permutation. Each output axis chooses one source axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OctahedralRotation {
    source: [Axis; 3],
    inverted: [bool; 3],
}

impl OctahedralRotation {
    pub const IDENTITY: Self = Self {
        source: Axis::ALL,
        inverted: [false; 3],
    };
    pub const X_90: Self = Self {
        source: [Axis::X, Axis::Z, Axis::Y],
        inverted: [false, false, true],
    };
    pub const X_270: Self = Self {
        source: [Axis::X, Axis::Z, Axis::Y],
        inverted: [false, true, false],
    };
    pub const Y_90: Self = Self {
        source: [Axis::Z, Axis::Y, Axis::X],
        inverted: [true, false, false],
    };
    pub const Y_180: Self = Self {
        source: Axis::ALL,
        inverted: [true, false, true],
    };
    pub const Y_270: Self = Self {
        source: [Axis::Z, Axis::Y, Axis::X],
        inverted: [false, false, true],
    };

    pub fn new(source: [Axis; 3], inverted: [bool; 3]) -> Option<Self> {
        (source[0] != source[1] && source[0] != source[2] && source[1] != source[2])
            .then_some(Self { source, inverted })
    }

    pub const fn source_axes(self) -> [Axis; 3] {
        self.source
    }
    pub const fn inverts(self, axis: Axis) -> bool {
        self.inverted[axis.index()]
    }
    pub fn compose(self, initial: Self) -> Self {
        Self {
            source: self.source.map(|axis| initial.source[axis.index()]),
            inverted: std::array::from_fn(|i| self.inverted[i] ^ initial.inverts(self.source[i])),
        }
    }
}
