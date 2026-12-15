use std::{collections::VecDeque, path::Path};

use super::super::Location;
use super::{NumberConversions, Vector};

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeSearchResult<B> {
    pub biome: B,
    pub location: Location,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructureSearchResult<S> {
    pub structure: S,
    pub location: Location,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CachedServerIcon {
    pub data: Option<String>,
}

impl CachedServerIcon {
    pub fn is_empty(&self) -> bool {
        self.data.is_none()
    }
}

pub trait Consumer<T> {
    fn accept(&mut self, value: T);
}

impl<T, F: FnMut(T)> Consumer<T> for F {
    fn accept(&mut self, value: T) {
        self(value);
    }
}

pub trait OldEnum: Ord {
    fn name(&self) -> &str;
    fn ordinal(&self) -> usize;
}

pub struct FileUtil;

impl FileUtil {
    pub fn copy(source: impl AsRef<Path>, destination: impl AsRef<Path>) -> std::io::Result<u64> {
        std::fs::copy(source, destination)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransformationState<B> {
    pub original: B,
    pub world: B,
}

pub trait BlockTransformer<R, B> {
    fn transform(
        &mut self,
        region: &R,
        position: [i32; 3],
        current: B,
        state: &TransformationState<B>,
    ) -> B;
}

impl<R, B, F> BlockTransformer<R, B> for F
where
    F: FnMut(&R, [i32; 3], B, &TransformationState<B>) -> B,
{
    fn transform(
        &mut self,
        region: &R,
        position: [i32; 3],
        current: B,
        state: &TransformationState<B>,
    ) -> B {
        self(region, position, current, state)
    }
}

pub trait EntityTransformer<R, E> {
    fn transform(
        &mut self,
        region: &R,
        position: [i32; 3],
        entity: &mut E,
        allowed_to_spawn: bool,
    ) -> bool;
}

impl<R, E, F> EntityTransformer<R, E> for F
where
    F: FnMut(&R, [i32; 3], &mut E, bool) -> bool,
{
    fn transform(
        &mut self,
        region: &R,
        position: [i32; 3],
        entity: &mut E,
        allowed_to_spawn: bool,
    ) -> bool {
        self(region, position, entity, allowed_to_spawn)
    }
}

/// Traverses blocks in the order of Bukkit's fixed-point grid scan.
#[derive(Clone, Debug)]
pub struct BlockIterator {
    current: [i32; 3],
    axes: [usize; 3],
    steps: [i32; 3],
    error: [i32; 2],
    increment: [i32; 2],
    queue: VecDeque<[i32; 3]>,
    planes_crossed: i64,
    plane_limit: Option<i32>,
}

impl BlockIterator {
    const GRID: i32 = 1 << 24;

    pub fn new(start: Vector, direction: Vector, y_offset: f64, max_distance: u32) -> Option<Self> {
        let start = start + Vector::new(0.0, y_offset, 0.0);
        if !start.is_finite() || !direction.is_finite() || direction.is_zero() {
            return None;
        }
        let components = direction.components();
        let lengths = components.map(f64::abs);
        let mut main = 0;
        for axis in 1..3 {
            if lengths[axis] > lengths[main] {
                main = axis;
            }
        }
        let axes = [main, (main + 1) % 3, (main + 2) % 3];
        let steps = components.map(|component| if component > 0.0 { 1 } else { -1 });
        let block = start.block_coordinates();
        let position = start.components();
        let offsets: [f64; 3] = std::array::from_fn(|axis| {
            let fractional = position[axis] - f64::from(block[axis]);
            if steps[axis] > 0 {
                fractional
            } else {
                1.0 - fractional
            }
        });
        let backward = offsets[main] / lengths[main];
        let mut current = block;
        current[main] = current[main].wrapping_sub(steps[main]);
        let mut error = [0; 2];
        let mut increment = [0; 2];
        for (index, &axis) in axes[1..].iter().enumerate() {
            let intercept = offsets[axis] - lengths[axis] * backward;
            let mut residual = NumberConversions::floor(intercept * f64::from(Self::GRID));
            let step =
                NumberConversions::round(lengths[axis] / lengths[main] * f64::from(Self::GRID));
            if residual + step <= 0 {
                residual = 1 - step;
            }
            if residual < 0 {
                residual += Self::GRID;
                current[axis] = current[axis].wrapping_sub(steps[axis]);
            }
            error[index] = residual - Self::GRID;
            increment[index] = step;
        }
        let mut iterator = Self {
            current,
            axes,
            steps,
            error,
            increment,
            queue: VecDeque::with_capacity(3),
            planes_crossed: 0,
            plane_limit: (max_distance != 0).then(|| {
                NumberConversions::round(
                    f64::from(max_distance) / (direction.length() / lengths[main]),
                )
            }),
        };
        iterator.scan_plane();
        let start_index = iterator
            .queue
            .iter()
            .position(|&position| position == block)?;
        iterator.queue.drain(..start_index);
        Some(iterator)
    }

    pub fn from_location(location: &Location, y_offset: f64, max_distance: u32) -> Option<Self> {
        Self::new(
            location.position,
            location.direction(),
            y_offset,
            max_distance,
        )
    }

    fn advance(&mut self, axis: usize) {
        self.current[axis] = self.current[axis].wrapping_add(self.steps[axis]);
        self.queue.push_back(self.current);
    }

    fn scan_plane(&mut self) {
        if self
            .plane_limit
            .is_some_and(|limit| self.planes_crossed > i64::from(limit))
        {
            return;
        }
        self.planes_crossed += 1;
        self.advance(self.axes[0]);

        self.error[0] += self.increment[0];
        self.error[1] += self.increment[1];
        let [second, third] = self.error;
        let [second_step, third_step] = self.increment;
        let mut order = [0, 1];
        if second > 0
            && third > 0
            && i64::from(second_step) * i64::from(third)
                >= i64::from(third_step) * i64::from(second)
        {
            order.swap(0, 1);
        }
        for index in order {
            if self.error[index] > 0 {
                self.advance(self.axes[index + 1]);
                self.error[index] -= Self::GRID;
            }
        }
    }
}

impl Iterator for BlockIterator {
    type Item = [i32; 3];

    fn next(&mut self) -> Option<Self::Item> {
        if self.queue.is_empty() {
            self.scan_plane();
        }
        self.queue.pop_front()
    }
}

impl std::iter::FusedIterator for BlockIterator {}
