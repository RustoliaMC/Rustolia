//! Density volumes use Y-fastest, then X, then Z storage.
use crate::phys::BlockPos;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DensityVolume {
    size: [usize; 3],
    origin: BlockPos,
    step: BlockPos,
    count: usize,
}

impl DensityVolume {
    pub fn new(size: [usize; 3], origin: BlockPos, step: BlockPos) -> Option<Self> {
        if size.contains(&0) || step.iter().any(|&step| step <= 0) {
            return None;
        }
        let count = size.into_iter().try_fold(1usize, usize::checked_mul)?;
        if count > i32::MAX as usize
            || !(0..3).all(|i| {
                i64::from(origin[i]) + (size[i] - 1) as i64 * i64::from(step[i])
                    <= i64::from(i32::MAX)
            })
        {
            return None;
        }
        Some(Self {
            size,
            origin,
            step,
            count,
        })
    }

    pub fn dimensions(self) -> [usize; 3] {
        self.size
    }
    pub fn origin(self) -> BlockPos {
        self.origin
    }
    pub fn step(self) -> BlockPos {
        self.step
    }
    pub fn size(self) -> usize {
        self.count
    }

    pub fn index_unchecked(self, [x, y, z]: [usize; 3]) -> usize {
        y + (x + z * self.size[0]) * self.size[1]
    }

    pub fn block(self, index: [usize; 3]) -> BlockPos {
        std::array::from_fn(|i| {
            self.origin[i].wrapping_add((index[i] as i32).wrapping_mul(self.step[i]))
        })
    }

    pub fn max_block(self) -> BlockPos {
        self.block(self.size).map(|value| value.wrapping_sub(1))
    }

    pub fn intersects(self, min: BlockPos, max: BlockPos) -> bool {
        let end = self.max_block();
        (0..3).all(|i| self.origin[i] <= max[i] && end[i] >= min[i])
    }

    pub fn index_of_block(self, block: BlockPos) -> Option<usize> {
        let mut index = [0; 3];
        for axis in 0..3 {
            let relative = i64::from(block[axis]) - i64::from(self.origin[axis]);
            let step = i64::from(self.step[axis]);
            if relative < 0 || relative % step != 0 || (relative / step) as usize >= self.size[axis]
            {
                return None;
            }
            index[axis] = (relative / step) as usize;
        }
        Some(self.index_unchecked(index))
    }

    pub fn blocks(self) -> impl Iterator<Item = BlockPos> {
        let [sx, sy, sz] = self.size;
        (0..sz).flat_map(move |z| {
            (0..sx).flat_map(move |x| (0..sy).map(move |y| self.block([x, y, z])))
        })
    }

    pub(crate) fn noise_volume(self) -> crate::noise::DensityVolume {
        crate::noise::DensityVolume::new(self.size, self.origin, self.step)
            .expect("representable noise volume")
    }
}

#[derive(Debug)]
pub struct DensityBuffer {
    values: Vec<f32>,
    size: usize,
}

impl DensityBuffer {
    pub fn create_unpooled(size: usize) -> Self {
        Self {
            values: vec![0.; size],
            size,
        }
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn capacity(&self) -> usize {
        self.values.len()
    }
    pub fn values(&self) -> &[f32] {
        &self.values[..self.size]
    }
    pub fn values_mut(&mut self) -> &mut [f32] {
        &mut self.values[..self.size]
    }
    pub fn fill(&mut self, value: f32) {
        self.values_mut().fill(value);
    }
    pub fn get(&self, index: usize) -> f32 {
        self.values()[index]
    }
    pub fn set(&mut self, index: usize, value: f32) {
        self.values_mut()[index] = value;
    }
    pub fn add_to(&mut self, index: usize, value: f32) {
        self.values_mut()[index] += value;
    }
    pub fn set_range(&mut self, start: usize, size: usize, value: f32) {
        self.values_mut()[start..start + size].fill(value);
    }
    pub fn copy_from(&mut self, other: &Self) {
        self.values_mut().copy_from_slice(other.values());
    }
}

pub trait DensityBufferArena: Send + Sync {
    fn acquire(&self, size: usize) -> ScopedDensityBuffer;
}

#[derive(Default)]
pub struct GlobalDensityBufferArena;

impl DensityBufferArena for GlobalDensityBufferArena {
    fn acquire(&self, size: usize) -> ScopedDensityBuffer {
        ScopedDensityBuffer {
            buffer: Some(DensityBuffer::create_unpooled(size)),
            pool: None,
        }
    }
}

type Reusable = Arc<Mutex<Vec<(DensityBuffer, usize)>>>;

pub struct ScopedDensityBuffer {
    buffer: Option<DensityBuffer>,
    pool: Option<Reusable>,
}

impl std::ops::Deref for ScopedDensityBuffer {
    type Target = DensityBuffer;
    fn deref(&self) -> &Self::Target {
        self.buffer.as_ref().unwrap()
    }
}

impl std::ops::DerefMut for ScopedDensityBuffer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.buffer.as_mut().unwrap()
    }
}

impl Drop for ScopedDensityBuffer {
    fn drop(&mut self) {
        if let Some(pool) = &self.pool {
            if let Some(buffer) = self.buffer.take() {
                pool.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((buffer, 0));
            }
        }
    }
}

#[derive(Clone)]
pub struct DensityBufferPool {
    max_age: usize,
    buffers: Reusable,
}

impl DensityBufferPool {
    pub fn new(max_age: usize) -> Self {
        Self {
            max_age,
            buffers: Arc::default(),
        }
    }
    pub fn garbage_collect(&self) {
        self.buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain_mut(|(_, age)| {
                *age = age.saturating_add(1);
                *age <= self.max_age
            });
    }
    pub fn clear(&self) {
        self.buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
    pub fn len(&self) -> usize {
        self.buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl DensityBufferArena for DensityBufferPool {
    fn acquire(&self, size: usize) -> ScopedDensityBuffer {
        let min = size.next_multiple_of(16);
        let mut available = self
            .buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let best = available
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, (buffer, _))| (min..=min.saturating_mul(2)).contains(&buffer.capacity()))
            .min_by_key(|(_, (buffer, _))| buffer.capacity())
            .map(|(index, _)| index);
        let mut buffer = best.map_or_else(
            || DensityBuffer::create_unpooled(min),
            |index| available.remove(index).0,
        );
        buffer.size = size;
        ScopedDensityBuffer {
            buffer: Some(buffer),
            pool: Some(Arc::clone(&self.buffers)),
        }
    }
}
