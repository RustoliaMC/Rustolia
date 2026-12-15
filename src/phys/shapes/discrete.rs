use super::{BooleanOp, IndexMerger, OctahedralRotation};
use crate::phys::{Axis, Direction};

pub trait DiscreteVoxelShape {
    fn size(&self) -> [usize; 3];
    fn is_full(&self, point: [usize; 3]) -> bool;
    fn fill(&mut self, point: [usize; 3]);
    fn first_full(&self, axis: Axis) -> isize;
    fn last_full(&self, axis: Axis) -> isize;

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

    fn for_all_boxes(&self, merge: bool, mut consume: impl FnMut([usize; 3], [usize; 3]))
    where
        Self: Sized,
    {
        let remaining = merge.then(|| BitSetDiscreteVoxelShape::copy_of(self));
        BitSetDiscreteVoxelShape::sweep_boxes(self, remaining, &mut consume);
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
    storage: Vec<u64>,
    min: [isize; 3],
    max: [isize; 3],
    empty: bool,
}

impl BitSetDiscreteVoxelShape {
    pub fn new(size: [usize; 3]) -> Self {
        let count = size[0] * size[1] * size[2];
        Self {
            size,
            storage: vec![0; count.div_ceil(64)],
            min: size.map(|length| length as isize),
            max: [0; 3],
            empty: true,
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
        (x * self.size[1] + y) * self.size[2] + z
    }

    fn clear(&mut self, point: [usize; 3]) {
        let index = self.index(point);
        self.storage[index / 64] &= !(1 << (index % 64));
    }

    fn sweep_boxes(
        shape: &impl DiscreteVoxelShape,
        mut remaining: Option<Self>,
        consume: &mut impl FnMut([usize; 3], [usize; 3]),
    ) {
        let [nx, ny, nz] = shape.size();
        for y in 0..ny {
            for x in 0..nx {
                let mut z = 0;
                while z < nz {
                    let point = [x, y, z];
                    let Some(bits) = remaining.as_mut() else {
                        if shape.is_full(point) {
                            consume(point, [x + 1, y + 1, z + 1]);
                        }
                        z += 1;
                        continue;
                    };
                    if !bits.is_full(point) {
                        z += 1;
                        continue;
                    }
                    let end_z = (z + 1..nz)
                        .find(|&k| !bits.is_full([x, y, k]))
                        .unwrap_or(nz);
                    let strip = |i, j| (z..end_z).all(|k| bits.is_full([i, j, k]));
                    let end_x = (x + 1..nx).find(|&i| !strip(i, y)).unwrap_or(nx);
                    let end_y = (y + 1..ny)
                        .find(|&j| !(x..end_x).all(|i| strip(i, j)))
                        .unwrap_or(ny);
                    let end = [end_x, end_y, end_z];
                    for cell in points(point, end) {
                        bits.clear(cell);
                    }
                    consume(point, end);
                    z = end_z;
                }
            }
        }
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
        let index = self.index(point);
        self.storage[index / 64] & (1 << (index % 64)) != 0
    }

    fn fill(&mut self, point: [usize; 3]) {
        if point.into_iter().zip(self.size).any(|(i, size)| i >= size) {
            return;
        }
        let index = self.index(point);
        self.storage[index / 64] |= 1 << (index % 64);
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

    fn for_all_boxes(&self, merge: bool, mut consume: impl FnMut([usize; 3], [usize; 3])) {
        Self::sweep_boxes(self, merge.then(|| self.clone()), &mut consume);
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
}

impl<'a, S: DiscreteVoxelShape + ?Sized> SubShape<'a, S> {
    pub fn new(parent: &'a mut S, start: [usize; 3], end: [usize; 3]) -> Option<Self> {
        let size = parent.size();
        (0..3)
            .all(|i| start[i] <= end[i] && end[i] <= size[i])
            .then_some(Self { parent, start, end })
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
}
