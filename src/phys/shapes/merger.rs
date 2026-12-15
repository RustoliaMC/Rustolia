use std::sync::Arc;

use crate::phys::EPSILON;

pub type IndexConsumer<'a> = dyn FnMut(isize, isize, usize) -> bool + 'a;

pub trait IndexMerger {
    fn coordinates(&self) -> Vec<f64>;
    fn size(&self) -> usize;
    fn for_merged_indexes(&self, consume: &mut IndexConsumer<'_>) -> bool;
}

#[derive(Clone, Copy, Debug)]
pub struct CubePointRange {
    parts: usize,
}

impl CubePointRange {
    pub fn new(parts: usize) -> Option<Self> {
        (parts > 0).then_some(Self { parts })
    }
    pub fn parts(self) -> usize {
        self.parts
    }
    pub fn size(self) -> usize {
        self.parts + 1
    }
    pub fn get(self, index: usize) -> f64 {
        index as f64 / self.parts as f64
    }

    pub fn coordinates(self) -> Vec<f64> {
        (0..self.size()).map(|i| self.get(i)).collect()
    }
}

/// Shared coordinate storage with a translation applied on lookup.
#[derive(Clone, Debug)]
pub struct OffsetDoubleList {
    root: Arc<[f64]>,
    offset: Option<f64>,
}

impl OffsetDoubleList {
    pub fn new(values: impl Into<Arc<[f64]>>, offset: f64) -> Self {
        Self {
            root: values.into(),
            offset: Some(offset),
        }
    }

    pub fn unshifted(values: impl Into<Arc<[f64]>>) -> Self {
        Self {
            root: values.into(),
            offset: None,
        }
    }
    pub fn root(&self) -> &[f64] {
        &self.root
    }
    pub fn offset(&self) -> f64 {
        self.offset.unwrap_or(0.0)
    }
    pub fn size(&self) -> usize {
        self.root.len()
    }
    pub fn get(&self, index: usize) -> Option<f64> {
        self.root.get(index).map(|&value| self.apply_offset(value))
    }

    pub fn coordinates(&self) -> Vec<f64> {
        self.root.iter().map(|&v| self.apply_offset(v)).collect()
    }

    fn apply_offset(&self, value: f64) -> f64 {
        self.offset.map_or(value, |offset| value + offset)
    }

    pub(super) fn listed_at(&self, index: usize) -> f64 {
        self.apply_offset(self.root[index])
    }

    pub(super) fn at(&self, index: usize) -> f64 {
        self.root[index] + self.offset()
    }

    pub(super) fn translated(&self, by: f64) -> Self {
        let offset = self.offset() + by;
        if offset == 0.0 {
            Self::unshifted(self.root.clone())
        } else {
            Self::new(self.root.clone(), offset)
        }
    }

    pub(super) fn shares_storage(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.root, &other.root) && self.offset() == other.offset()
    }

    pub(super) fn floor(&self, value: f64, mut start: usize) -> isize {
        let mut end = self.root.len();
        while start < end {
            let middle = start + (end - start - 1) / 2;
            if value < self.at(middle) {
                end = middle;
            } else {
                start = middle + 1;
            }
        }
        start as isize - 1
    }
}

#[derive(Clone, Debug)]
pub struct IdenticalMerger(OffsetDoubleList);

impl IdenticalMerger {
    pub fn new(coordinates: OffsetDoubleList) -> Self {
        Self(coordinates)
    }
}

impl IndexMerger for IdenticalMerger {
    fn coordinates(&self) -> Vec<f64> {
        self.0.coordinates()
    }
    fn size(&self) -> usize {
        self.0.size()
    }
    fn for_merged_indexes(&self, consume: &mut IndexConsumer<'_>) -> bool {
        (0..self.size().saturating_sub(1)).all(|i| consume(i as isize, i as isize, i))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DiscreteCubeMerger {
    result: CubePointRange,
    first_divisor: usize,
    second_divisor: usize,
}

impl DiscreteCubeMerger {
    pub fn new(first: usize, second: usize) -> Option<Self> {
        let gcd = gcd(first, second);
        if first == 0 || second == 0 {
            return None;
        }
        let parts = first.checked_mul(second / gcd)?;
        Some(Self {
            result: CubePointRange::new(parts)?,
            first_divisor: second / gcd,
            second_divisor: first / gcd,
        })
    }
}

impl IndexMerger for DiscreteCubeMerger {
    fn coordinates(&self) -> Vec<f64> {
        self.result.coordinates()
    }
    fn size(&self) -> usize {
        self.result.size()
    }
    fn for_merged_indexes(&self, consume: &mut IndexConsumer<'_>) -> bool {
        (0..self.result.parts()).all(|i| {
            consume(
                (i / self.first_divisor) as isize,
                (i / self.second_divisor) as isize,
                i,
            )
        })
    }
}

pub(super) fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[derive(Clone, Debug)]
pub struct NonOverlappingMerger {
    lower: OffsetDoubleList,
    upper: OffsetDoubleList,
    swap: bool,
}

impl NonOverlappingMerger {
    pub fn new(lower: OffsetDoubleList, upper: OffsetDoubleList, swap: bool) -> Self {
        Self { lower, upper, swap }
    }
}

impl IndexMerger for NonOverlappingMerger {
    fn coordinates(&self) -> Vec<f64> {
        let mut result = self.lower.coordinates();
        result.extend(self.upper.coordinates());
        result
    }

    fn size(&self) -> usize {
        self.lower.size() + self.upper.size()
    }

    fn for_merged_indexes(&self, consume: &mut IndexConsumer<'_>) -> bool {
        let lower = self.lower.size();
        let mut visit = |a, b, i| {
            if self.swap {
                consume(b, a, i)
            } else {
                consume(a, b, i)
            }
        };
        (0..lower).all(|i| visit(i as isize, -1, i))
            && (0..self.upper.size().saturating_sub(1))
                .all(|i| visit(lower as isize - 1, i as isize, lower + i))
    }
}

#[derive(Clone, Debug)]
pub struct IndirectMerger {
    coordinates: Vec<f64>,
    indices: Vec<[isize; 2]>,
}

impl IndirectMerger {
    pub fn new(first: &[f64], second: &[f64], first_only: bool, second_only: bool) -> Self {
        let mut coordinates = Vec::new();
        let mut indices = Vec::new();

        if !first_only
            && !second_only
            && matches!(first.len(), 2 | 4)
            && second.len() <= 3
            && first.first() == Some(&f64::NEG_INFINITY)
            && first.last() == Some(&f64::INFINITY)
        {
            coordinates.extend_from_slice(second);
            indices.extend(
                (0..second.len()).map(|index| [(first.len() / 2 - 1) as isize, index as isize]),
            );
        } else {
            walk_merge(
                first.len(),
                second.len(),
                |i| first[i],
                |i| second[i],
                first_only,
                second_only,
                false,
                |value, pair, replace| {
                    if replace {
                        if let Some(last) = indices.last_mut() {
                            *last = pair;
                        }
                    } else {
                        coordinates.push(value);
                        indices.push(pair);
                    }
                },
            );
        }
        if coordinates.len() <= 1 {
            coordinates = vec![0.0];
        }
        Self {
            coordinates,
            indices,
        }
    }
}

impl IndexMerger for IndirectMerger {
    fn coordinates(&self) -> Vec<f64> {
        self.coordinates.clone()
    }
    fn size(&self) -> usize {
        self.coordinates.len()
    }
    fn for_merged_indexes(&self, consume: &mut IndexConsumer<'_>) -> bool {
        self.indices
            .iter()
            .take(self.size() - 1)
            .enumerate()
            .all(|(i, &[a, b])| consume(a, b, i))
    }
}

/// The assembled server uses this merger for Shapes joins, even on cube grids.
#[derive(Clone, Debug)]
pub(super) enum MergedCoordinates {
    Shared(IdenticalMerger),
    Mapped {
        coordinates: OffsetDoubleList,
        indices: Vec<[isize; 2]>,
    },
}

impl MergedCoordinates {
    pub(super) fn merge(
        first: &OffsetDoubleList,
        second: &OffsetDoubleList,
        first_only: bool,
        second_only: bool,
    ) -> Option<Self> {
        if first.shares_storage(second) {
            return Some(Self::Shared(IdenticalMerger::new(first.clone())));
        }
        let mut coordinates = Vec::new();
        let mut indices = Vec::new();
        walk_merge(
            first.size(),
            second.size(),
            |i| first.at(i),
            |i| second.at(i),
            first_only,
            second_only,
            true,
            |value, pair, replace| {
                if replace {
                    if let Some(last) = indices.last_mut() {
                        *last = pair;
                    }
                } else {
                    coordinates.push(value);
                    indices.push(pair);
                }
            },
        );
        (coordinates.len() > 1).then(|| Self::Mapped {
            coordinates: OffsetDoubleList::unshifted(coordinates),
            indices,
        })
    }

    pub(super) fn as_list(&self) -> OffsetDoubleList {
        match self {
            Self::Shared(merger) => merger.0.translated(0.0),
            Self::Mapped { coordinates, .. } => coordinates.clone(),
        }
    }
}

impl IndexMerger for MergedCoordinates {
    fn coordinates(&self) -> Vec<f64> {
        self.as_list().coordinates()
    }
    fn size(&self) -> usize {
        match self {
            Self::Shared(merger) => merger.size(),
            Self::Mapped { coordinates, .. } => coordinates.size(),
        }
    }
    fn for_merged_indexes(&self, consume: &mut IndexConsumer<'_>) -> bool {
        match self {
            Self::Shared(merger) => merger.for_merged_indexes(consume),
            Self::Mapped {
                coordinates,
                indices,
            } => indices
                .iter()
                .take(coordinates.size() - 1)
                .enumerate()
                .all(|(i, &[a, b])| consume(a, b, i)),
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn walk_merge(
    first_size: usize,
    second_size: usize,
    first: impl Fn(usize) -> f64,
    second: impl Fn(usize) -> f64,
    first_only: bool,
    second_only: bool,
    normalize_indices: bool,
    mut emit: impl FnMut(f64, [isize; 2], bool),
) {
    let (mut a, mut b) = (0, 0);
    let mut last = f64::NAN;
    while a < first_size || b < second_size {
        let a_done = a == first_size;
        let b_done = b == second_size;
        let use_first = !a_done && (b_done || first(a) < second(b) + EPSILON);
        let coordinate = if use_first {
            a += 1;
            if !first_only && (b == 0 || b_done) {
                continue;
            }
            first(a - 1)
        } else {
            b += 1;
            if !second_only && (a == 0 || a_done) {
                continue;
            }
            second(b - 1)
        };
        let index = |i: usize, size| {
            if normalize_indices && i == size {
                -1
            } else {
                i as isize - 1
            }
        };
        let replace = last >= coordinate - EPSILON;
        emit(
            coordinate,
            [index(a, first_size), index(b, second_size)],
            replace,
        );
        if !replace {
            last = coordinate;
        }
    }
}
