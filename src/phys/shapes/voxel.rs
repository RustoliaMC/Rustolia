use std::fmt;
use std::ops::{Deref, Range};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::discrete::{CachedShapeData, permute, points};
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
    shape_data: Arc<CachedShapeData>,
    coordinates: [OffsetDoubleList; 3],
    single_aabb: Option<Aabb>,
    cube: bool,
    faces: [OnceLock<CachedFace>; 6],
    clamped_faces: [OnceLock<CachedFace>; 6],
    full_block: OnceLock<bool>,
    occludes: OnceLock<bool>,
    boxes: Mutex<Option<CachedToAABBs>>,
    unions: OnceLock<Mutex<[Option<MergedORCache>; 16]>>,
}

#[derive(Debug)]
enum CachedFace {
    Same,
    Shape(VoxelShape),
}

#[derive(Debug)]
struct MergedORCache {
    key: Weak<VoxelData>,
    result: VoxelShape,
}

impl MergedORCache {
    fn index(shape: &VoxelShape) -> usize {
        let address = Arc::as_ptr(&shape.0) as usize;
        ((address >> 4) ^ (address >> 9)) & 15
    }
}

#[derive(Clone, Debug)]
struct CachedToAABBs {
    aabbs: Arc<[Aabb]>,
    // Some also represents a pending offset whose components cancelled to zero.
    offset: Option<Vec3>,
}

impl CachedToAABBs {
    fn new(aabbs: Arc<[Aabb]>) -> Self {
        Self {
            aabbs,
            offset: None,
        }
    }

    fn offset(&self, by: Vec3) -> Self {
        if by.to_array().into_iter().all(|value| value == 0.0) {
            return self.clone();
        }
        Self {
            aabbs: self.aabbs.clone(),
            offset: Some(self.offset.unwrap_or(Vec3::ZERO) + by),
        }
    }

    fn remove_offset_copy(&self) -> Self {
        let offset = self.offset.unwrap_or(Vec3::ZERO);
        Self::new(
            self.aabbs
                .iter()
                .map(|bounds| bounds.translated(offset))
                .collect(),
        )
    }
}

impl VoxelShape {
    pub(super) fn from_lists(
        grid: Arc<BitSetDiscreteVoxelShape>,
        coordinates: [OffsetDoubleList; 3],
    ) -> Self {
        Self::from_grid(grid, coordinates, false)
    }

    fn from_grid(
        grid: Arc<BitSetDiscreteVoxelShape>,
        coordinates: [OffsetDoubleList; 3],
        cube: bool,
    ) -> Self {
        let shape_data = grid.get_or_create_cached_shape_data();
        Self::from_parts(grid, coordinates, shape_data, cube)
    }

    fn from_parts(
        grid: Arc<BitSetDiscreteVoxelShape>,
        coordinates: [OffsetDoubleList; 3],
        shape_data: Arc<CachedShapeData>,
        cube: bool,
    ) -> Self {
        let single_aabb = shape_data.has_single_aabb.then(|| {
            Aabb::new(
                coordinates.each_ref().map(|coords| coords.at(0)),
                coordinates.each_ref().map(|coords| coords.at(1)),
            )
        });
        Self(Arc::new(VoxelData {
            grid,
            shape_data,
            coordinates,
            single_aabb,
            cube,
            faces: Default::default(),
            clamped_faces: Default::default(),
            full_block: OnceLock::new(),
            occludes: OnceLock::new(),
            boxes: Mutex::new(None),
            unions: OnceLock::new(),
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
        self.cached_voxel_data().is_empty
    }
    pub fn cached_voxel_data(&self) -> &CachedShapeData {
        &self.0.shape_data
    }
    pub(super) fn is_cube(&self) -> bool {
        self.0.cube
    }
    pub(super) fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn min(&self, axis: Axis) -> f64 {
        let data = self.cached_voxel_data();
        let index = data.min_full[axis.index()];
        if index < 0 || index as usize >= data.size[axis.index()] {
            f64::INFINITY
        } else {
            self.coordinates(axis).at(index as usize)
        }
    }

    pub fn max(&self, axis: Axis) -> f64 {
        let index = self.cached_voxel_data().max_full[axis.index()];
        if index <= 0 {
            f64::NEG_INFINITY
        } else {
            self.coordinates(axis).at(index as usize)
        }
    }

    pub fn bounds(&self) -> Option<Aabb> {
        (!self.is_empty()).then(|| {
            self.single_box().unwrap_or_else(|| {
                Aabb::new(
                    Axis::ALL.map(|a| self.min(a)),
                    Axis::ALL.map(|a| self.max(a)),
                )
            })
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
            self.0.shape_data.clone(),
            false,
        );
        if let Some(cache) = self
            .0
            .boxes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            *result.0.boxes.lock().unwrap_or_else(|e| e.into_inner()) = Some(cache.offset(delta));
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
        result
            .0
            .boxes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(|| CachedToAABBs::new(boxes));
        result
    }

    fn coords_point(&self, point: [usize; 3]) -> [f64; 3] {
        Axis::ALL.map(|axis| self.coordinates(axis).at(point[axis.index()]))
    }

    pub fn for_all_boxes(&self, mut consume: impl FnMut([f64; 3], [f64; 3])) {
        let list_point = |point: [usize; 3]| {
            Axis::ALL.map(|axis| self.coordinates(axis).listed_at(point[axis.index()]))
        };
        self.cached_voxel_data().for_all_boxes(true, |start, end| {
            consume(list_point(start), list_point(end))
        });
    }

    pub fn for_all_edges(&self, mut consume: impl FnMut([f64; 3], [f64; 3])) {
        self.discrete().for_all_edges(true, |start, end| {
            consume(self.coords_point(start), self.coords_point(end))
        });
    }

    pub fn to_aabbs(&self) -> Arc<[Aabb]> {
        let mut cached = self.0.boxes.lock().unwrap_or_else(|e| e.into_inner());
        let cached = cached.get_or_insert_with(|| CachedToAABBs::new(self.to_aabbs_uncached()));
        if cached.offset.is_some() {
            *cached = cached.remove_offset_copy();
        }
        cached.aabbs.clone()
    }

    fn to_aabbs_uncached(&self) -> Arc<[Aabb]> {
        if let Some(bounds) = self.single_box() {
            return Arc::from([bounds]);
        }
        let mut result = Vec::new();
        self.cached_voxel_data().for_all_boxes(true, |start, end| {
            result.push(Aabb::new(self.coords_point(start), self.coords_point(end)));
        });
        result.into()
    }

    pub(super) fn single_box(&self) -> Option<Aabb> {
        self.single_aabb_representation()
    }

    pub fn single_aabb_representation(&self) -> Option<Aabb> {
        self.0.single_aabb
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
            if self.cached_voxel_data().is_full(source) {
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
        *self.0.full_block.get_or_init(|| self.compute_full_block())
    }

    fn compute_full_block(&self) -> bool {
        if self.is_empty() {
            return false;
        }
        if self.same_instance(&Shapes::block()) {
            return true;
        }
        if let Some(bounds) = self.single_box() {
            return bounds.min.into_iter().all(|v| v.abs() <= EPSILON)
                && bounds.max.into_iter().all(|v| (1.0 - v).abs() <= EPSILON);
        }

        let data = self.cached_voxel_data();
        let [min_x, min_y, min_z] = data.min_full.map(|index| index as usize);
        let [max_x, max_y, max_z] = data.max_full.map(|index| index as usize);
        Axis::ALL
            .into_iter()
            .all(|axis| self.min(axis).abs() <= EPSILON && (1.0 - self.max(axis)).abs() <= EPSILON)
            && (min_x..max_x)
                .all(|x| (min_y..max_y).all(|y| data.is_z_strip_full(x, y, min_z, max_z)))
    }

    pub(super) fn occludes_if_cached(&self) -> bool {
        self.occludes_full_block_if_cached()
    }

    pub fn occludes_full_block_if_cached(&self) -> bool {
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

    pub fn or_unoptimized(&self, other: &Self) -> Self {
        if self.same_instance(other) || self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }

        let lookup = |owner: &Self, key: &Self, index: usize| {
            let Some(cache) = owner.0.unions.get() else {
                return (None, false);
            };
            let cache = cache.lock().unwrap_or_else(|e| e.into_inner());
            let entry = cache[index].as_ref();
            let hit = entry
                .filter(|entry| std::ptr::eq(entry.key.as_ptr(), Arc::as_ptr(&key.0)))
                .map(|entry| entry.result.clone());
            (hit, entry.is_some())
        };
        let own_index = MergedORCache::index(other);
        let other_index = MergedORCache::index(self);
        let (own_hit, own_occupied) = lookup(self, other, own_index);
        if let Some(hit) = own_hit {
            return hit;
        }
        let (other_hit, other_occupied) = lookup(other, self, other_index);
        if let Some(hit) = other_hit {
            return hit;
        }

        let union = Shapes::or_pair_unoptimized(self, other);
        let (owner, key, index) = if own_occupied && !other_occupied {
            (other, self, other_index)
        } else {
            (self, other, own_index)
        };
        let mut cache = owner
            .0
            .unions
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache[index] = Some(MergedORCache {
            key: Arc::downgrade(&key.0),
            result: union.clone(),
        });
        union
    }

    fn overlap_range(&self, moving: Aabb, axis: Axis) -> Range<usize> {
        let coords = self.coordinates(axis);
        let size = self.cached_voxel_data().size[axis.index()];
        let low = coords.floor(moving.min(axis) + EPSILON, 0).max(0) as usize;
        if low >= size {
            return size..size;
        }
        let high = (coords.floor(moving.max(axis) - EPSILON, low) + 1) as usize;
        low..high.min(size)
    }

    pub(super) fn intersects_box(&self, bounds: Aabb) -> bool {
        self.intersects(bounds)
    }

    pub fn intersects(&self, bounds: Aabb) -> bool {
        if self.is_empty() {
            return false;
        }
        if let Some(single) = self.single_box() {
            return Axis::ALL
                .into_iter()
                .all(|axis| bounds.overlaps_axis(single, axis));
        }
        let ranges = Axis::ALL.map(|axis| self.overlap_range(bounds, axis));
        points(ranges.each_ref().map(|r| r.start), ranges.map(|r| r.end))
            .any(|p| self.cached_voxel_data().is_full(p))
    }

    fn occupied_slice(&self, axis: Axis, index: usize, b: &Range<usize>, c: &Range<usize>) -> bool {
        let axes = [axis, axis.next(), axis.previous()];
        b.clone().any(|b| {
            c.clone().any(|c| {
                self.cached_voxel_data()
                    .is_full(permute(axes, [index, b, c]))
            })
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
                    return if gap >= -EPSILON {
                        super::super::min(gap, distance)
                    } else {
                        gap
                    };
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
                    return if gap <= EPSILON {
                        super::super::max(gap, distance)
                    } else {
                        gap
                    };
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
        Some(Self(VoxelShape::from_grid(
            Arc::new(grid),
            coordinates,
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
        let shape_data = slice.get_or_create_cached_shape_data();
        let grid = BitSetDiscreteVoxelShape::copy_of(&slice);
        let mut coordinates = delegate.0.coordinates.clone();
        coordinates[axis.index()] = OffsetDoubleList::unshifted([0.0, 1.0]);
        Some(Self(VoxelShape::from_parts(
            Arc::new(grid),
            coordinates,
            shape_data,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_to_aabbs_reuses_root_and_materializes_cancelled_offsets_once() {
        let root = Shapes::block().translated([0.0; 3]);
        let root_boxes = root.to_aabbs();
        let shifted = root.translated([2.0, -4.0, 8.0]);
        let cancelled = shifted.translated([-2.0, 4.0, -8.0]);
        {
            let cache = cancelled.0.boxes.lock().unwrap();
            let cache = cache.as_ref().unwrap();
            assert!(Arc::ptr_eq(&cache.aabbs, &root_boxes));
            assert_eq!(cache.offset, Some(Vec3::ZERO));
        }
        let boxes = cancelled.to_aabbs();
        assert_eq!(boxes, root_boxes);
        assert!(!Arc::ptr_eq(&boxes, &root_boxes));
        assert!(Arc::ptr_eq(&boxes, &cancelled.to_aabbs()));
        assert_eq!(
            shifted.to_aabbs()[0],
            root_boxes[0].translated([2.0, -4.0, 8.0]),
        );
        let stationary = cancelled.translated([-0.0; 3]);
        assert!(Arc::ptr_eq(&boxes, &stationary.to_aabbs()));
        assert!(std::ptr::eq(
            root.cached_voxel_data(),
            shifted.cached_voxel_data()
        ));
    }

    #[test]
    fn collision_voxel_shape_distinguishes_containment_fullness_and_clamped_faces() {
        let oversized = Shapes::create([-0.25; 3], [1.25; 3]);
        assert_eq!(oversized.single_aabb_representation(), oversized.bounds());
        assert!(!oversized.is_full_block());
        assert!(!oversized.occludes_full_block_if_cached());
        assert!(oversized.occludes_full_block());
        assert!(oversized.occludes_full_block_if_cached());

        let grid = BitSetDiscreteVoxelShape::with_filled_bounds([3, 1, 1], [1, 0, 0], [2, 1, 1]);
        let shape = ArrayVoxelShape::from_arrays(
            grid,
            [vec![-1.0, 0.0, 1.0, 2.0], vec![0.0, 1.0], vec![0.0, 1.0]],
        );
        assert!(shape.single_aabb_representation().is_none());
        assert!(shape.is_full_block());
        assert!(!shape.occludes_full_block_if_cached());
        assert!(shape.occludes_full_block());
        assert!(shape.get_face_shape_clamped(Direction::West).is_empty());
        assert!(shape.get_face_shape_clamped(Direction::East).is_empty());
        assert!(
            shape
                .get_face_shape_clamped(Direction::Up)
                .same_instance(&shape)
        );
        assert!(
            shape
                .get_face_shape(Direction::East)
                .same_instance(&Shapes::block())
        );

        let mut grid = BitSetDiscreteVoxelShape::new([3, 1, 1]);
        grid.fill([0, 0, 0]);
        grid.fill([2, 0, 0]);
        let separated = ArrayVoxelShape::from_arrays(
            grid,
            [vec![-1.0, 0.0, 1.0, 2.0], vec![0.0, 1.0], vec![0.0, 1.0]],
        );
        let gap = SliceShape::new(&separated, Axis::X, 1).unwrap();
        assert!(!gap.is_empty());
        assert!(gap.single_aabb_representation().is_none());
        assert!(gap.to_aabbs().is_empty());
        assert!(!gap.is_full_block());
        assert!(!gap.occludes_full_block());
        assert!(gap.optimize().is_empty());
    }

    #[test]
    fn collision_voxel_shape_scans_translated_cells_in_both_directions() {
        for axis in Axis::ALL {
            let i = axis.index();
            let mut size = [1; 3];
            let mut cell = [0; 3];
            size[i] = 2;
            cell[i] = 1;
            let mut grid = BitSetDiscreteVoxelShape::new(size);
            grid.fill(cell);
            let mut coords = std::array::from_fn(|_| vec![0.0, 1.0]);
            coords[i] = vec![0.0, 0.5, 1.0];
            let shape = ArrayVoxelShape::from_arrays(grid, coords).translated([2.0; 3]);

            let source = |low, high| {
                let mut min = [2.25; 3];
                let mut max = [2.75; 3];
                min[i] = low;
                max[i] = high;
                Aabb::new(min, max)
            };
            let before = source(2.0, 2.25);
            let after = source(3.25, 3.5);
            assert!(!shape.intersects(before));
            assert!(!shape.intersects(source(2.0, 2.5)));
            assert!(shape.intersects(source(2.25, 2.75)));
            assert_eq!(shape.collide(axis, before, 1.0), 0.25);
            assert_eq!(shape.collide(axis, after, -1.0), -0.25);
            assert_eq!(shape.collide(axis, before, EPSILON / 2.0), 0.0);
            assert_eq!(
                shape.collide(axis, source(2.0, 2.5 + EPSILON / 2.0), 1.0),
                2.5 - (2.5 + EPSILON / 2.0),
            );
            assert!(shape.collide(axis, after, f64::NAN).is_nan());
            assert_eq!(
                Shapes::empty().collide(axis, before, EPSILON / 2.0),
                EPSILON / 2.0
            );
        }
    }

    #[test]
    fn merged_or_cache_uses_operand_identity_and_hits_from_either_side() {
        let first = Shapes::create([0.0; 3], [0.25, 1.0, 1.0]);
        let second = Shapes::create([0.75, 0.0, 0.0], [1.0; 3]);
        assert!(first.or_unoptimized(&first.clone()).same_instance(&first));
        assert!(first.or_unoptimized(&Shapes::empty()).same_instance(&first));
        assert!(first.0.unions.get().is_none());
        let merged = first.or_unoptimized(&second);
        assert!(first.or_unoptimized(&second.clone()).same_instance(&merged));
        assert!(second.or_unoptimized(&first).same_instance(&merged));
        assert_eq!(merged.to_aabbs().len(), 2);
        assert!(!merged.is_full_block());
        assert!(!merged.occludes_full_block());

        let equal_but_distinct = second.translated([0.0; 3]);
        let separate = first.or_unoptimized(&equal_but_distinct);
        assert!(!separate.same_instance(&merged));
        assert!(Shapes::equal(&merged, &separate));
        assert!(
            equal_but_distinct
                .or_unoptimized(&first)
                .same_instance(&separate)
        );
        assert!(first.or_unoptimized(&second).same_instance(&merged));
    }

    #[test]
    fn merged_or_cache_reuses_the_other_table_when_its_slot_is_free() {
        let first = Shapes::create([0.0; 3], [0.25, 1.0, 1.0]);
        let rhs = Shapes::create([0.75, 0.0, 0.0], [1.0; 3]);
        let mut seen: [Option<VoxelShape>; 16] = Default::default();
        let (second, third) = (0..17)
            .find_map(|_| {
                let shape = rhs.translated([0.0; 3]);
                seen[MergedORCache::index(&shape)]
                    .replace(shape.clone())
                    .map(|previous| (previous, shape))
            })
            .unwrap();

        let original = first.or_unoptimized(&second);
        let alternate = first.or_unoptimized(&third);
        assert!(!original.same_instance(&alternate));
        assert!(first.or_unoptimized(&second).same_instance(&original));
        assert!(third.or_unoptimized(&first).same_instance(&alternate));
        let cache = third.0.unions.get().unwrap().lock().unwrap();
        let slot = cache[MergedORCache::index(&first)].as_ref().unwrap();
        assert!(std::ptr::eq(slot.key.as_ptr(), Arc::as_ptr(&first.0)));
        assert!(slot.result.same_instance(&alternate));
    }
}
