use std::sync::{Arc, OnceLock};

use super::{BooleanOp, IndexMerger, OctahedralRotation};
use crate::phys::{Axis, Direction};

/// Moonrise's flat occupancy snapshot. Bounds are cell indices with exclusive maxima.
#[derive(Debug)]
pub struct CachedShapeData {
    pub size: [usize; 3],
    pub voxel_set: Arc<[u64]>,
    pub min_full: [isize; 3],
    pub max_full: [isize; 3],
    pub is_empty: bool,
    pub has_single_aabb: bool,
}

impl CachedShapeData {
    fn new(shape: &(impl DiscreteVoxelShape + ?Sized), voxel_set: Arc<[u64]>) -> Self {
        let size = shape.size();
        let is_empty = shape.is_empty();
        Self {
            size,
            has_single_aabb: size == [1; 3] && !is_empty && voxel_set[0] & 1 != 0,
            voxel_set,
            min_full: Axis::ALL.map(|axis| shape.first_full(axis)),
            max_full: Axis::ALL.map(|axis| shape.last_full(axis)),
            is_empty,
        }
    }

    pub(super) fn is_full(&self, point: [usize; 3]) -> bool {
        bit_is_set(&self.voxel_set, flat_index(self.size, point))
    }

    pub(super) fn is_z_strip_full(&self, x: usize, y: usize, start: usize, end: usize) -> bool {
        let first = flat_index(self.size, [x, y, start]);
        let last = flat_index(self.size, [x, y, end - 1]);
        let words = &self.voxel_set[first / 64..=last / 64];
        let first_mask = u64::MAX << (first % 64);
        let last_mask = u64::MAX >> (63 - last % 64);
        if words.len() == 1 {
            let mask = first_mask & last_mask;
            words[0] & mask == mask
        } else {
            words[0] & first_mask == first_mask
                && words[words.len() - 1] & last_mask == last_mask
                && words[1..words.len() - 1]
                    .iter()
                    .all(|&word| word == u64::MAX)
        }
    }

    pub(super) fn for_all_boxes(
        &self,
        merge: bool,
        mut consume: impl FnMut([usize; 3], [usize; 3]),
    ) {
        let [nx, ny, nz] = self.size;
        let mut remaining = merge.then(|| self.voxel_set.to_vec());
        for y in 0..ny {
            for x in 0..nx {
                let mut z = 0;
                while z < nz {
                    let point = [x, y, z];
                    let Some(bits) = remaining.as_mut() else {
                        if self.is_full(point) {
                            consume(point, [x + 1, y + 1, z + 1]);
                        }
                        z += 1;
                        continue;
                    };
                    let full = |point| bit_is_set(bits, flat_index(self.size, point));
                    if !full(point) {
                        z += 1;
                        continue;
                    }
                    let end_z = (z + 1..nz).find(|&k| !full([x, y, k])).unwrap_or(nz);
                    let strip = |i, j| (z..end_z).all(|k| full([i, j, k]));
                    let end_x = (x + 1..nx).find(|&i| !strip(i, y)).unwrap_or(nx);
                    let end_y = (y + 1..ny)
                        .find(|&j| !(x..end_x).all(|i| strip(i, j)))
                        .unwrap_or(ny);
                    let end = [end_x, end_y, end_z];
                    for cell in points(point, end) {
                        let index = flat_index(self.size, cell);
                        bits[index / 64] &= !(1 << (index % 64));
                    }
                    consume(point, end);
                    z = end_z;
                }
            }
        }
    }
}

fn bit_is_set(words: &[u64], index: usize) -> bool {
    words[index / 64] & (1 << (index % 64)) != 0
}

fn flat_index([_, size_y, size_z]: [usize; 3], [x, y, z]: [usize; 3]) -> usize {
    x * (size_y * size_z) + y * size_z + z
}

fn snapshot(shape: &(impl DiscreteVoxelShape + ?Sized)) -> Arc<CachedShapeData> {
    let [nx, ny, nz] = shape.size();
    let mut words = vec![0; (nx * ny * nz).div_ceil(64)];
    if !shape.is_empty() {
        for point in points([0; 3], [nx, ny, nz]) {
            if shape.is_full(point) {
                let cell = flat_index([nx, ny, nz], point);
                words[cell / 64] |= 1 << (cell % 64);
            }
        }
    }
    Arc::new(CachedShapeData::new(shape, words.into()))
}

pub trait DiscreteVoxelShape {
    fn size(&self) -> [usize; 3];
    fn is_full(&self, point: [usize; 3]) -> bool;
    fn fill(&mut self, point: [usize; 3]);
    fn first_full(&self, axis: Axis) -> isize;
    fn last_full(&self, axis: Axis) -> isize;

    fn get_or_create_cached_shape_data(&self) -> Arc<CachedShapeData> {
        snapshot(self)
    }

    fn axis_size(&self, axis: Axis) -> usize {
        self.size()[axis.index()]
    }

    fn is_empty(&self) -> bool {
        Axis::ALL
            .into_iter()
            .any(|axis| self.first_full(axis) >= self.last_full(axis))
    }

    fn is_full_wide(&self, point: [isize; 3]) -> bool {
        point
            .into_iter()
            .zip(self.size())
            .all(|(index, size)| index >= 0 && (index as usize) < size)
            && self.is_full(point.map(|index| index as usize))
    }

    fn first_full_on_line(&self, axis: Axis, b: isize, c: isize) -> usize {
        let size = self.axis_size(axis);
        let axes = [axis, axis.next(), axis.previous()];
        (0..size)
            .find(|&a| self.is_full_wide(permute(axes, [a as isize, b, c])))
            .unwrap_or(size)
    }

    fn last_full_on_line(&self, axis: Axis, b: isize, c: isize) -> usize {
        let axes = [axis, axis.next(), axis.previous()];
        (0..self.axis_size(axis))
            .rev()
            .find(|&a| self.is_full_wide(permute(axes, [a as isize, b, c])))
            .map_or(0, |a| a + 1)
    }

    fn rotate(&self, rotation: OctahedralRotation) -> BitSetDiscreteVoxelShape {
        let size = self.size();
        let mut result =
            BitSetDiscreteVoxelShape::new(rotation.source_axes().map(|axis| size[axis.index()]));
        for [x, y, z] in points([0; 3], size) {
            if self.is_full([x, y, z]) {
                let old = [x, y, z];
                let new = Axis::ALL.map(|axis| {
                    let source = rotation.source_axes()[axis.index()].index();
                    if rotation.inverts(axis) {
                        size[source] - 1 - old[source]
                    } else {
                        old[source]
                    }
                });
                result.fill(new);
            }
        }
        result
    }

    fn for_all_boxes(&self, merge: bool, consume: impl FnMut([usize; 3], [usize; 3]))
    where
        Self: Sized,
    {
        self.get_or_create_cached_shape_data()
            .for_all_boxes(merge, consume);
    }

    fn for_all_faces(&self, mut consume: impl FnMut(Direction, [usize; 3]))
    where
        Self: Sized,
    {
        // Sweep Z, Y, X, using the transverse axes of each inverse cycle.
        for axes @ [a, b, c] in SWEEPS {
            let negative = Direction::from_axis(c, false);
            let positive = Direction::from_axis(c, true);
            let size_c = self.axis_size(c);
            for i in 0..self.axis_size(a) {
                for j in 0..self.axis_size(b) {
                    let mut previous = false;
                    for k in 0..=size_c {
                        let point = permute(axes, [i, j, k]);
                        let full = k < size_c && self.is_full(point);
                        match (previous, full) {
                            (false, true) => consume(negative, point),
                            (true, false) => consume(positive, permute(axes, [i, j, k - 1])),
                            _ => {}
                        }
                        previous = full;
                    }
                }
            }
        }
    }

    fn for_all_edges(&self, merge: bool, mut consume: impl FnMut([usize; 3], [usize; 3]))
    where
        Self: Sized,
    {
        for axes @ [a, b, c] in SWEEPS {
            for i in 0..=self.axis_size(a) {
                for j in 0..=self.axis_size(b) {
                    let mut start = None;
                    for k in 0..=self.axis_size(c) {
                        let mut full = 0;
                        let mut parity = 0;
                        for di in 0..=1 {
                            for dj in 0..=1 {
                                let sector = permute(
                                    axes,
                                    [i as isize + di - 1, j as isize + dj - 1, k as isize],
                                );
                                if self.is_full_wide(sector) {
                                    full += 1;
                                    parity ^= di ^ dj;
                                }
                            }
                        }
                        let edge = full == 1 || full == 3 || (full == 2 && parity == 0);
                        match (edge, merge) {
                            (true, false) => {
                                consume(permute(axes, [i, j, k]), permute(axes, [i, j, k + 1]))
                            }
                            (true, true) => {
                                start.get_or_insert(k);
                            }
                            (false, _) => {
                                if let Some(from) = start.take() {
                                    consume(permute(axes, [i, j, from]), permute(axes, [i, j, k]));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

const SWEEPS: [[Axis; 3]; 3] = [
    [Axis::X, Axis::Y, Axis::Z],
    [Axis::Z, Axis::X, Axis::Y],
    [Axis::Y, Axis::Z, Axis::X],
];

pub(super) fn permute<T: Copy>(axes: [Axis; 3], point: [T; 3]) -> [T; 3] {
    let mut result = point;
    for (axis, value) in axes.into_iter().zip(point) {
        result[axis.index()] = value;
    }
    result
}

pub(super) fn points(
    [x, y, z]: [usize; 3],
    [end_x, end_y, end_z]: [usize; 3],
) -> impl Iterator<Item = [usize; 3]> {
    (x..end_x).flat_map(move |x| (y..end_y).flat_map(move |y| (z..end_z).map(move |z| [x, y, z])))
}

/// Z is contiguous, followed by Y and X.
#[derive(Clone, Debug)]
pub struct BitSetDiscreteVoxelShape {
    size: [usize; 3],
    storage: Arc<[u64]>,
    min: [isize; 3],
    max: [isize; 3],
    empty: bool,
    cached_shape_data: OnceLock<Arc<CachedShapeData>>,
}

impl BitSetDiscreteVoxelShape {
    pub fn new(size: [usize; 3]) -> Self {
        let count = size[0] * size[1] * size[2];
        Self {
            size,
            storage: vec![0; count.div_ceil(64)].into(),
            min: size.map(|length| length as isize),
            max: [0; 3],
            empty: true,
            cached_shape_data: OnceLock::new(),
        }
    }

    pub fn with_filled_bounds(size: [usize; 3], min: [usize; 3], max: [usize; 3]) -> Self {
        let max = std::array::from_fn(|i| max[i].min(size[i]));
        let mut result = Self::new(size);
        for point in points(min, max) {
            result.fill(point);
        }
        result.min = min.map(|i| i as isize);
        result.max = max.map(|i| i as isize);
        result
    }

    pub fn copy_of(shape: &(impl DiscreteVoxelShape + ?Sized)) -> Self {
        let mut copy = Self::new(shape.size());
        for point in points([0; 3], shape.size()) {
            if shape.is_full(point) {
                copy.fill(point);
            }
        }
        copy.min = Axis::ALL.map(|axis| shape.first_full(axis));
        copy.max = Axis::ALL.map(|axis| shape.last_full(axis));
        copy
    }

    pub fn join(
        first: &dyn DiscreteVoxelShape,
        second: &dyn DiscreteVoxelShape,
        mergers: [&dyn IndexMerger; 3],
        op: BooleanOp,
    ) -> Self {
        let mut result = Self::new(mergers.map(|merger| merger.size().saturating_sub(1)));
        visit_join(mergers, |a, b, point| {
            if op.apply(first.is_full_wide(a), second.is_full_wide(b)) {
                result.fill(point);
            }
            true
        });
        if result.empty {
            result.min = [i32::MAX as isize; 3];
            result.max = [i32::MIN as isize + 1; 3];
        }
        result
    }

    pub fn is_interior(&self, point: [usize; 3]) -> bool {
        self.is_full(point)
            && Axis::ALL.into_iter().all(|axis| {
                let i = axis.index();
                if point[i] == 0 || point[i] + 1 >= self.size[i] {
                    return false;
                }
                let mut neighbor = point;
                neighbor[i] -= 1;
                let lower = self.is_full(neighbor);
                neighbor[i] += 2;
                lower && self.is_full(neighbor)
            })
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        flat_index(self.size, [x, y, z])
    }
}

impl DiscreteVoxelShape for BitSetDiscreteVoxelShape {
    fn size(&self) -> [usize; 3] {
        self.size
    }

    fn is_full(&self, point: [usize; 3]) -> bool {
        if point.into_iter().zip(self.size).any(|(i, size)| i >= size) {
            return false;
        }
        bit_is_set(&self.storage, self.index(point))
    }

    fn fill(&mut self, point: [usize; 3]) {
        if point.into_iter().zip(self.size).any(|(i, size)| i >= size) {
            return;
        }
        let index = self.index(point);
        if bit_is_set(&self.storage, index) {
            return;
        }
        let _ = self.cached_shape_data.take();
        Arc::make_mut(&mut self.storage)[index / 64] |= 1 << (index % 64);
        self.empty = false;
        for (i, value) in point.into_iter().enumerate() {
            let value = value as isize;
            self.min[i] = self.min[i].min(value);
            self.max[i] = self.max[i].max(value + 1);
        }
    }

    fn is_empty(&self) -> bool {
        self.empty
    }

    fn get_or_create_cached_shape_data(&self) -> Arc<CachedShapeData> {
        self.cached_shape_data
            .get_or_init(|| Arc::new(CachedShapeData::new(self, self.storage.clone())))
            .clone()
    }

    fn first_full(&self, axis: Axis) -> isize {
        self.min[axis.index()]
    }
    fn last_full(&self, axis: Axis) -> isize {
        self.max[axis.index()]
    }
}

pub(super) fn visit_join(
    [x, y, z]: [&dyn IndexMerger; 3],
    mut visit: impl FnMut([isize; 3], [isize; 3], [usize; 3]) -> bool,
) -> bool {
    x.for_merged_indexes(&mut |x1, x2, xr| {
        y.for_merged_indexes(&mut |y1, y2, yr| {
            z.for_merged_indexes(&mut |z1, z2, zr| visit([x1, y1, z1], [x2, y2, z2], [xr, yr, zr]))
        })
    })
}

pub struct SubShape<'a, S: ?Sized = dyn DiscreteVoxelShape + 'a> {
    parent: &'a mut S,
    start: [usize; 3],
    end: [usize; 3],
    cached_shape_data: OnceLock<Arc<CachedShapeData>>,
}

impl<'a, S: DiscreteVoxelShape + ?Sized> SubShape<'a, S> {
    pub fn new(parent: &'a mut S, start: [usize; 3], end: [usize; 3]) -> Option<Self> {
        let size = parent.size();
        (0..3)
            .all(|i| start[i] <= end[i] && end[i] <= size[i])
            .then_some(Self {
                parent,
                start,
                end,
                cached_shape_data: OnceLock::new(),
            })
    }

    fn clamp_to_shape(&self, axis: Axis, index: isize) -> isize {
        let i = axis.index();
        let start = self.start[i] as isize;
        index.clamp(start, self.end[i] as isize) - start
    }
}

impl<S: DiscreteVoxelShape + ?Sized> DiscreteVoxelShape for SubShape<'_, S> {
    fn size(&self) -> [usize; 3] {
        std::array::from_fn(|i| self.end[i] - self.start[i])
    }

    fn is_full(&self, point: [usize; 3]) -> bool {
        point
            .into_iter()
            .zip(self.size())
            .all(|(index, size)| index < size)
            && self
                .parent
                .is_full(std::array::from_fn(|i| self.start[i] + point[i]))
    }

    fn fill(&mut self, point: [usize; 3]) {
        if point
            .into_iter()
            .zip(self.size())
            .all(|(index, size)| index < size)
        {
            let _ = self.cached_shape_data.take();
            self.parent
                .fill(std::array::from_fn(|i| self.start[i] + point[i]));
        }
    }

    fn first_full(&self, axis: Axis) -> isize {
        self.clamp_to_shape(axis, self.parent.first_full(axis))
    }
    fn last_full(&self, axis: Axis) -> isize {
        self.clamp_to_shape(axis, self.parent.last_full(axis))
    }

    fn get_or_create_cached_shape_data(&self) -> Arc<CachedShapeData> {
        self.cached_shape_data
            .get_or_init(|| snapshot(self))
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_shape_data_uses_z_major_words_and_exclusive_bounds() {
        let mut shape = BitSetDiscreteVoxelShape::new([2, 3, 25]);
        for point in [[0, 2, 13], [0, 2, 14], [1, 1, 3]] {
            shape.fill(point);
        }
        let data = shape.get_or_create_cached_shape_data();
        assert_eq!(data.size, [2, 3, 25]);
        assert_eq!(&*data.voxel_set, &[1_u64 << 63, 1 | (1 << 39), 0]);
        assert_eq!(data.min_full, [0, 1, 3]);
        assert_eq!(data.max_full, [2, 3, 15]);
        assert!(!data.is_empty);
        assert!(!data.has_single_aabb);

        let strip =
            BitSetDiscreteVoxelShape::with_filled_bounds([1, 1, 130], [0, 0, 62], [1, 1, 129]);
        let strip = strip.get_or_create_cached_shape_data();
        assert!(strip.is_z_strip_full(0, 0, 62, 129));
        assert!(!strip.is_z_strip_full(0, 0, 61, 129));
        assert!(!strip.is_z_strip_full(0, 0, 62, 130));
    }

    #[test]
    fn collision_discrete_voxel_shape_memoizes_empty_full_and_subshape_snapshots() {
        let mut cube = BitSetDiscreteVoxelShape::new([1; 3]);
        let empty = cube.get_or_create_cached_shape_data();
        assert!(empty.is_empty);
        assert!(!empty.has_single_aabb);
        assert_eq!(&*empty.voxel_set, &[0]);
        assert_eq!(empty.min_full, [1; 3]);
        assert_eq!(empty.max_full, [0; 3]);
        assert!(Arc::ptr_eq(&empty, &cube.get_or_create_cached_shape_data()));
        cube.fill([0; 3]);
        let full = cube.get_or_create_cached_shape_data();
        assert!(!full.is_empty);
        assert!(full.has_single_aabb);
        assert_eq!(&*full.voxel_set, &[1]);
        assert_eq!(&*empty.voxel_set, &[0]);
        cube.fill([0; 3]);
        assert!(Arc::ptr_eq(&full, &cube.get_or_create_cached_shape_data()));

        let mut parent = BitSetDiscreteVoxelShape::new([3, 1, 1]);
        parent.fill([0, 0, 0]);
        parent.fill([2, 0, 0]);
        let mut gap = SubShape::new(&mut parent, [1, 0, 0], [2, 1, 1]).unwrap();
        let data = gap.get_or_create_cached_shape_data();
        // SubShape derives emptiness from clamped parent bounds.
        assert!(!data.is_empty);
        assert!(!data.has_single_aabb);
        assert_eq!(&*data.voxel_set, &[0]);
        assert_eq!(data.min_full, [0; 3]);
        assert_eq!(data.max_full, [1; 3]);
        assert!(Arc::ptr_eq(&data, &gap.get_or_create_cached_shape_data()));
        gap.fill([0; 3]);
        assert!(gap.get_or_create_cached_shape_data().has_single_aabb);
    }

    #[test]
    fn cached_shape_data_box_sweep_keeps_y_endpoints_in_range() {
        let shape = BitSetDiscreteVoxelShape::with_filled_bounds([2; 3], [0; 3], [2; 3]);
        let data = shape.get_or_create_cached_shape_data();
        let mut merged = Vec::new();
        data.for_all_boxes(true, |min, max| merged.push((min, max)));
        assert_eq!(merged, vec![([0; 3], [2; 3])]);

        let mut unmerged = Vec::new();
        data.for_all_boxes(false, |min, _| unmerged.push(min));
        assert_eq!(
            unmerged,
            vec![
                [0, 0, 0],
                [0, 0, 1],
                [1, 0, 0],
                [1, 0, 1],
                [0, 1, 0],
                [0, 1, 1],
                [1, 1, 0],
                [1, 1, 1],
            ],
        );
        assert_eq!(&*data.voxel_set, &[0xff]);
    }
}
