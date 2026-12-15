use std::fmt;
use std::ops::{Deref, Range};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::discrete::{permute, points};
use super::{
    BitSetDiscreteVoxelShape, BooleanOp, CubePointRange, DiscreteVoxelShape, OffsetDoubleList,
    Shapes, SubShape,
};
use crate::phys::{Aabb, Axis, BlockHitResult, BlockPos, Direction, EPSILON, Vec3};

/// Immutable geometry with shared occupancy and root coordinates.
#[derive(Clone, Debug)]
pub struct VoxelShape(Arc<VoxelData>);

#[derive(Debug)]
struct VoxelData {
    grid: Arc<BitSetDiscreteVoxelShape>,
    coordinates: [OffsetDoubleList; 3],
    empty: bool,
    cube: bool,
    faces: [OnceLock<CachedFace>; 6],
    clamped_faces: [OnceLock<CachedFace>; 6],
    occludes: OnceLock<bool>,
    boxes: OnceLock<Arc<[Aabb]>>,
    box_seed: OnceLock<BoxSeed>,
    unions: Mutex<[Option<CachedUnion>; 16]>,
}

#[derive(Debug)]
enum CachedFace {
    Same,
    Shape(VoxelShape),
}

#[derive(Debug)]
struct CachedUnion {
    other: Weak<VoxelData>,
    union: VoxelShape,
}

#[derive(Clone, Debug)]
struct BoxSeed {
    boxes: Arc<[Aabb]>,
    offset: Option<Vec3>,
}

impl VoxelShape {
    pub(super) fn from_lists(
        grid: Arc<BitSetDiscreteVoxelShape>,
        coordinates: [OffsetDoubleList; 3],
    ) -> Self {
        let empty = grid.is_empty();
        Self::from_parts(grid, coordinates, empty, false)
    }

    fn from_parts(
        grid: Arc<BitSetDiscreteVoxelShape>,
        coordinates: [OffsetDoubleList; 3],
        empty: bool,
        cube: bool,
    ) -> Self {
        Self(Arc::new(VoxelData {
            grid,
            coordinates,
            empty,
            cube,
            faces: Default::default(),
            clamped_faces: Default::default(),
            occludes: OnceLock::new(),
            boxes: OnceLock::new(),
            box_seed: OnceLock::new(),
            unions: Mutex::new(Default::default()),
        }))
    }

    pub fn discrete(&self) -> &BitSetDiscreteVoxelShape {
        &self.0.grid
    }
    pub(super) fn shared_grid(&self) -> Arc<BitSetDiscreteVoxelShape> {
        self.0.grid.clone()
    }
    pub fn coordinates(&self, axis: Axis) -> &OffsetDoubleList {
        &self.0.coordinates[axis.index()]
    }
    pub fn is_empty(&self) -> bool {
        self.0.empty
    }
    pub(super) fn is_cube(&self) -> bool {
        self.0.cube
    }
    pub(super) fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn min(&self, axis: Axis) -> f64 {
        let index = self.discrete().first_full(axis);
        if index < 0 || index as usize >= self.discrete().axis_size(axis) {
            f64::INFINITY
        } else {
            self.coordinates(axis).at(index as usize)
        }
    }

    pub fn max(&self, axis: Axis) -> f64 {
        let index = self.discrete().last_full(axis);
        if index <= 0 {
            f64::NEG_INFINITY
        } else {
            self.coordinates(axis).at(index as usize)
        }
    }

    pub fn bounds(&self) -> Option<Aabb> {
        (!self.is_empty()).then(|| {
            Aabb::new(
                Axis::ALL.map(|a| self.min(a)),
                Axis::ALL.map(|a| self.max(a)),
            )
        })
    }

    pub fn single_encompassing(&self) -> Self {
        self.bounds().map_or_else(Shapes::empty, Shapes::from_aabb)
    }

    pub fn translated(&self, delta: impl Into<Vec3>) -> Self {
        if self.is_empty() {
            return Shapes::empty();
        }
        let delta = delta.into();
        let result = Self::from_parts(
            self.0.grid.clone(),
            Axis::ALL.map(|axis| self.coordinates(axis).translated(delta.get(axis))),
            self.is_empty(),
            false,
        );
        if let Some(mut seed) = self.box_cache() {
            if delta.to_array().into_iter().any(|value| value != 0.0) {
                seed.offset = Some(seed.offset.unwrap_or(Vec3::ZERO) + delta);
            }
            let _ = result.0.box_seed.set(seed);
        }
        result
    }

    pub fn optimize(&self) -> Self {
        if self.is_empty() {
            return Shapes::empty();
        }
        if self.single_box().is_some() {
            return if self.is_full_block() {
                Shapes::block()
            } else {
                self.clone()
            };
        }

        let boxes = self.to_aabbs();
        if boxes.is_empty() {
            return Shapes::empty();
        }
        let result = Shapes::union_pairs(boxes.iter().copied().map(Shapes::from_aabb).collect());
        if result.0.boxes.get().is_none() {
            let _ = result.0.box_seed.set(BoxSeed {
                boxes,
                offset: None,
            });
        }
        result
    }

    fn coords_point(&self, point: [usize; 3]) -> [f64; 3] {
        Axis::ALL.map(|axis| self.coordinates(axis).at(point[axis.index()]))
    }

    pub fn for_all_boxes(&self, mut consume: impl FnMut([f64; 3], [f64; 3])) {
        let list_point = |point: [usize; 3]| {
            Axis::ALL.map(|axis| self.coordinates(axis).listed_at(point[axis.index()]))
        };
        self.discrete().for_all_boxes(true, |start, end| {
            consume(list_point(start), list_point(end))
        });
    }

    pub fn for_all_edges(&self, mut consume: impl FnMut([f64; 3], [f64; 3])) {
        self.discrete().for_all_edges(true, |start, end| {
            consume(self.coords_point(start), self.coords_point(end))
        });
    }

    pub fn to_aabbs(&self) -> Arc<[Aabb]> {
        self.0
            .boxes
            .get_or_init(|| {
                if let Some(seed) = self.0.box_seed.get() {
                    return if let Some(offset) = seed.offset {
                        seed.boxes
                            .iter()
                            .map(|bounds| bounds.translated(offset))
                            .collect()
                    } else {
                        seed.boxes.clone()
                    };
                }
                if let Some(bounds) = self.single_box() {
                    return Arc::from([bounds]);
                }
                let mut result = Vec::new();
                self.discrete().for_all_boxes(true, |start, end| {
                    result.push(Aabb::new(self.coords_point(start), self.coords_point(end)));
                });
                result.into()
            })
            .clone()
    }

    fn box_cache(&self) -> Option<BoxSeed> {
        self.0
            .boxes
            .get()
            .map(|boxes| BoxSeed {
                boxes: boxes.clone(),
                offset: None,
            })
            .or_else(|| self.0.box_seed.get().cloned())
    }

    pub(super) fn single_box(&self) -> Option<Aabb> {
        (self.discrete().size() == [1; 3] && !self.is_empty() && self.discrete().is_full([0; 3]))
            .then(|| Aabb::new(self.coords_point([0; 3]), self.coords_point([1; 3])))
    }

    pub fn find_index(&self, axis: Axis, coordinate: f64) -> isize {
        if self.is_cube() {
            let size = self.discrete().axis_size(axis) as f64;
            (coordinate * size).clamp(-1.0, size).floor() as isize
        } else {
            self.coordinates(axis).floor(coordinate, 0)
        }
    }

    pub fn min_on_line(&self, axis: Axis, b: f64, c: f64) -> f64 {
        let index = self.discrete().first_full_on_line(
            axis,
            self.find_index(axis.next(), b),
            self.find_index(axis.previous(), c),
        );
        if index >= self.discrete().axis_size(axis) {
            f64::INFINITY
        } else {
            self.coordinates(axis).at(index)
        }
    }

    pub fn max_on_line(&self, axis: Axis, b: f64, c: f64) -> f64 {
        let index = self.discrete().last_full_on_line(
            axis,
            self.find_index(axis.next(), b),
            self.find_index(axis.previous(), c),
        );
        if index == 0 {
            f64::NEG_INFINITY
        } else {
            self.coordinates(axis).at(index)
        }
    }

    pub fn contains(&self, point: Vec3) -> bool {
        if self.is_empty() {
            return false;
        }
        if let Some(bounds) = self.single_box() {
            return bounds.contains(point);
        }
        self.discrete()
            .is_full_wide(Axis::ALL.map(|axis| self.coordinates(axis).floor(point.get(axis), 0)))
    }

    pub fn clip(&self, from: Vec3, to: Vec3, pos: BlockPos) -> Option<BlockHitResult> {
        if self.is_empty() {
            return None;
        }
        let delta = to - from;
        if delta.length_squared() < EPSILON {
            return None;
        }
        let probe = from + delta.scale(0.001);
        if self.contains(probe - Vec3::from(pos)) {
            return Some(BlockHitResult::new(
                probe,
                Direction::approximate_nearest(delta).opposite(),
                pos,
                true,
            ));
        }
        if let Some(bounds) = self.single_box() {
            Aabb::clip_boxes([bounds], from, to, pos)
        } else {
            Aabb::clip_boxes(self.to_aabbs().iter(), from, to, pos)
        }
    }

    pub fn closest_point_to(&self, point: Vec3) -> Option<Vec3> {
        if self.is_empty() {
            return None;
        }
        let mut closest = None;
        let mut best = f64::MAX;
        for bounds in self.to_aabbs().iter() {
            let candidate = Vec3::from(Axis::ALL.map(|axis| {
                let value = point.get(axis);
                if value < bounds.min(axis) {
                    bounds.min(axis)
                } else {
                    super::super::min(value, bounds.max(axis))
                }
            }));
            let distance = point.distance_squared(candidate);
            if distance < best {
                (closest, best) = (Some(candidate), distance);
            }
        }
        closest
    }

    fn fuzzy_unit_axis(&self, axis: Axis) -> bool {
        let coords = self.coordinates(axis);
        coords.size() == 2 && coords.at(0).abs() <= EPSILON && (coords.at(1) - 1.0).abs() <= EPSILON
    }

    fn exact_unit_axis(&self, axis: Axis) -> bool {
        let coords = self.coordinates(axis);
        coords.size() == 2 && coords.at(0) == 0.0 && coords.at(1) == 1.0
    }

    pub fn is_cube_like(&self) -> bool {
        Axis::ALL.into_iter().all(|axis| {
            let coords = self.coordinates(axis);
            coords.size() == 2
                && coords.listed_at(0).abs() <= EPSILON
                && (coords.listed_at(1) - 1.0).abs() <= EPSILON
        })
    }

    pub fn get_face_shape(&self, direction: Direction) -> Self {
        self.cached_face(direction, false)
    }

    pub fn get_face_shape_clamped(&self, direction: Direction) -> Self {
        self.cached_face(direction, true)
    }

    fn cached_face(&self, direction: Direction, clamped: bool) -> Self {
        if self.is_empty() || self.same_instance(&Shapes::block()) {
            return self.clone();
        }
        let axis = direction.axis();
        let cache = if clamped {
            &self.0.clamped_faces
        } else {
            &self.0.faces
        };
        match cache[direction as usize].get_or_init(|| {
            let positive = direction.is_positive();
            let face = if clamped {
                if positive && (self.max(axis) - 1.0).abs() <= EPSILON {
                    self.slice(axis, self.discrete().axis_size(axis) as isize - 1)
                } else if !positive && self.min(axis).abs() <= EPSILON {
                    self.slice(axis, 0)
                } else {
                    Shapes::empty()
                }
            } else if self.fuzzy_unit_axis(axis) {
                return CachedFace::Same;
            } else {
                self.slice(
                    axis,
                    self.coordinates(axis)
                        .floor(if positive { 1.0 - EPSILON } else { EPSILON }, 0),
                )
            };
            if self.same_instance(&face) {
                CachedFace::Same
            } else {
                CachedFace::Shape(face)
            }
        }) {
            CachedFace::Same => self.clone(),
            CachedFace::Shape(shape) => shape.clone(),
        }
    }

    pub fn slice(&self, axis: Axis, index: isize) -> Self {
        let mut size = self.discrete().size();
        let a = axis.index();
        if index < 0 || index as usize >= size[a] {
            return Shapes::empty();
        }
        if self.exact_unit_axis(axis) {
            return self.clone();
        }

        size[a] = 1;
        let mut grid = BitSetDiscreteVoxelShape::new(size);
        for p in points([0; 3], size) {
            let mut source = p;
            source[a] = index as usize;
            if self.discrete().is_full(source) {
                grid.fill(p);
            }
        }
        if grid.is_empty() {
            return Shapes::empty();
        }
        if self.exact_unit_axis(axis.next()) && self.exact_unit_axis(axis.previous()) {
            return Shapes::block();
        }

        let mut coordinates = self
            .0
            .coordinates
            .each_ref()
            .map(|coords| coords.translated(0.0));
        coordinates[a] = Shapes::unit_coordinates();
        Self::from_lists(Arc::new(grid), coordinates)
    }

    pub fn is_full_block(&self) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        bounds.min.into_iter().all(|v| v.abs() <= EPSILON)
            && bounds.max.into_iter().all(|v| (1.0 - v).abs() <= EPSILON)
            && points(
                Axis::ALL.map(|a| self.discrete().first_full(a) as usize),
                Axis::ALL.map(|a| self.discrete().last_full(a) as usize),
            )
            .all(|p| self.discrete().is_full(p))
    }

    pub(super) fn occludes_if_cached(&self) -> bool {
        self.0.occludes.get().copied().unwrap_or(false)
    }

    pub fn occludes_full_block(&self) -> bool {
        *self.0.occludes.get_or_init(|| {
            if self.is_empty() {
                return false;
            }
            if self.is_full_block() {
                return true;
            }
            if let Some(bounds) = self.single_box() {
                return Shapes::bounds_cover_block(bounds);
            }
            !Shapes::join_is_not_empty_valid(&Shapes::block(), self, BooleanOp::ONLY_FIRST)
        })
    }

    pub(super) fn or_unoptimized(&self, other: &Self) -> Self {
        if self.same_instance(other) || self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }

        let line = |shape: &Self| {
            let addr = Arc::as_ptr(&shape.0) as usize;
            ((addr >> 4) ^ (addr >> 9)) & 15
        };
        let lookup = |owner: &Self, key: &Self| {
            let cache = owner.0.unions.lock().unwrap_or_else(|e| e.into_inner());
            let entry = cache[line(key)].as_ref();
            let hit = entry
                .filter(|entry| entry.other.as_ptr() == Arc::as_ptr(&key.0))
                .map(|entry| entry.union.clone());
            (hit, entry.is_some())
        };
        let (own_hit, own_occupied) = lookup(self, other);
        if let Some(hit) = own_hit {
            return hit;
        }
        let (other_hit, other_occupied) = lookup(other, self);
        if let Some(hit) = other_hit {
            return hit;
        }

        let union = Shapes::or_pair_unoptimized(self, other);
        let (owner, key) = if own_occupied && !other_occupied {
            (other, self)
        } else {
            (self, other)
        };
        owner.0.unions.lock().unwrap_or_else(|e| e.into_inner())[line(key)] = Some(CachedUnion {
            other: Arc::downgrade(&key.0),
            union: union.clone(),
        });
        union
    }

    fn overlap_range(&self, moving: Aabb, axis: Axis) -> Range<usize> {
        let coords = self.coordinates(axis);
        let low = coords.floor(moving.min(axis) + EPSILON, 0).max(0) as usize;
        let high = (coords.floor(moving.max(axis) - EPSILON, low) + 1) as usize;
        low..high.min(self.discrete().axis_size(axis))
    }

    pub(super) fn intersects_box(&self, bounds: Aabb) -> bool {
        if let Some(single) = self.single_box() {
            return Axis::ALL
                .into_iter()
                .all(|axis| bounds.overlaps_axis(single, axis));
        }
        let ranges = Axis::ALL.map(|axis| self.overlap_range(bounds, axis));
        points(ranges.each_ref().map(|r| r.start), ranges.map(|r| r.end))
            .any(|p| self.discrete().is_full(p))
    }

    fn occupied_slice(&self, axis: Axis, index: usize, b: &Range<usize>, c: &Range<usize>) -> bool {
        let axes = [axis, axis.next(), axis.previous()];
        b.clone().any(|b| {
            c.clone()
                .any(|c| self.discrete().is_full(permute(axes, [index, b, c])))
        })
    }

    pub fn collide(&self, axis: Axis, moving: Aabb, distance: f64) -> f64 {
        if self.is_empty() {
            return distance;
        }
        if distance.abs() < EPSILON {
            return 0.0;
        }
        if let Some(obstacle) = self.single_box() {
            return obstacle.collide(axis, moving, distance);
        }

        let [b, c] = [axis.next(), axis.previous()].map(|a| self.overlap_range(moving, a));
        if b.is_empty() || c.is_empty() {
            return distance;
        }
        let coords = self.coordinates(axis);
        if distance > 0.0 {
            let face = moving.max(axis);
            let start = (coords.floor(face - EPSILON, 0) + 1) as usize;
            for index in start..self.discrete().axis_size(axis) {
                let gap = coords.at(index) - face;
                if gap >= distance {
                    break;
                }
                if self.occupied_slice(axis, index, &b, &c) {
                    return gap;
                }
            }
        } else {
            let face = moving.min(axis);
            let start = coords.floor(face + EPSILON, 0).max(0) as usize;
            for index in (0..start).rev() {
                let gap = coords.at(index + 1) - face;
                if gap <= distance {
                    break;
                }
                if self.occupied_slice(axis, index, &b, &c) {
                    return gap;
                }
            }
        }
        distance
    }

    /// The original `VoxelShape.collideX(AxisCycle, ...)` grid scan. `axis`
    /// is the world axis selected by the inverse cycle for local X.
    pub fn collide_discrete(&self, axis: Axis, moving: Aabb, distance: f64) -> f64 {
        if self.is_empty() {
            return distance;
        }
        if distance.abs() < EPSILON {
            return 0.0;
        }

        let [b, c] = [axis.next(), axis.previous()].map(|a| {
            let start = self.find_index(a, moving.min(a) + EPSILON).max(0) as usize;
            let end = (self.find_index(a, moving.max(a) - EPSILON) + 1) as usize;
            start..end.min(self.discrete().axis_size(a))
        });
        if b.is_empty() || c.is_empty() {
            return distance;
        }

        let coords = self.coordinates(axis);
        let occupied = |index: &usize| self.occupied_slice(axis, *index, &b, &c);
        if distance > 0.0 {
            let face = moving.max(axis);
            let start = (self.find_index(axis, face - EPSILON) + 1) as usize;
            if let Some(index) = (start..self.discrete().axis_size(axis)).find(occupied) {
                let gap = coords.at(index) - face;
                if gap >= -EPSILON {
                    return super::super::min(distance, gap);
                }
            }
        } else if distance < 0.0 {
            let face = moving.min(axis);
            let start = self.find_index(axis, face + EPSILON).max(0) as usize;
            if let Some(index) = (0..start).rev().find(occupied) {
                let gap = coords.at(index + 1) - face;
                if gap <= EPSILON {
                    return super::super::max(distance, gap);
                }
            }
        }
        distance
    }
}

impl fmt::Display for VoxelShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.bounds() {
            Some(bounds) => write!(f, "VoxelShape[{bounds}]"),
            None => f.write_str("EMPTY"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ArrayVoxelShape(VoxelShape);

impl ArrayVoxelShape {
    pub fn new(grid: BitSetDiscreteVoxelShape, coordinates: [OffsetDoubleList; 3]) -> Option<Self> {
        coordinates
            .iter()
            .zip(grid.size())
            .all(|(coords, size)| coords.size() == size + 1)
            .then(|| Self(VoxelShape::from_lists(Arc::new(grid), coordinates)))
    }

    /// The array overload truncates or zero-pads each axis to match the grid.
    pub fn from_arrays(grid: BitSetDiscreteVoxelShape, mut coordinates: [Vec<f64>; 3]) -> Self {
        for (coords, size) in coordinates.iter_mut().zip(grid.size()) {
            coords.resize(size + 1, 0.0);
        }
        Self(VoxelShape::from_lists(
            Arc::new(grid),
            coordinates.map(OffsetDoubleList::unshifted),
        ))
    }
}

#[derive(Clone, Debug)]
pub struct CubeVoxelShape(VoxelShape);

impl CubeVoxelShape {
    pub fn new(grid: BitSetDiscreteVoxelShape) -> Option<Self> {
        let [x, y, z] = grid.size();
        let coordinates = [
            CubePointRange::new(x)?,
            CubePointRange::new(y)?,
            CubePointRange::new(z)?,
        ]
        .map(|range| OffsetDoubleList::unshifted(range.coordinates()));
        let empty = grid.is_empty();
        Some(Self(VoxelShape::from_parts(
            Arc::new(grid),
            coordinates,
            empty,
            true,
        )))
    }
}

#[derive(Clone, Debug)]
pub struct SliceShape(VoxelShape);

impl SliceShape {
    /// Construct the direct SubShape view used by the Java SliceShape class.
    /// Ordinary face extraction uses the optimized VoxelShape::slice path.
    pub fn new(delegate: &VoxelShape, axis: Axis, index: usize) -> Option<Self> {
        let mut parent = delegate.discrete().clone();
        let mut start = [0; 3];
        let mut end = parent.size();
        start[axis.index()] = index;
        end[axis.index()] = index.checked_add(1)?;
        let slice = SubShape::new(&mut parent, start, end)?;
        let empty = slice.is_empty();
        let grid = BitSetDiscreteVoxelShape::copy_of(&slice);
        let mut coordinates = delegate.0.coordinates.clone();
        coordinates[axis.index()] = OffsetDoubleList::unshifted([0.0, 1.0]);
        Some(Self(VoxelShape::from_parts(
            Arc::new(grid),
            coordinates,
            empty,
            false,
        )))
    }
}

macro_rules! impl_shape_wrapper {
    ($($name:ident),+ $(,)?) => {
        $(
            impl Deref for $name {
                type Target = VoxelShape;
                fn deref(&self) -> &Self::Target { &self.0 }
            }
            impl From<$name> for VoxelShape {
                fn from(shape: $name) -> Self { shape.0 }
            }
        )+
    };
}
impl_shape_wrapper!(ArrayVoxelShape, CubeVoxelShape, SliceShape);
