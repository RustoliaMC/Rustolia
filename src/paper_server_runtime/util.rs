use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub fn checked_offset(self, [x, y, z]: [i32; 3]) -> Option<Self> {
        Some(Self::new(
            self.x.checked_add(x)?,
            self.y.checked_add(y)?,
            self.z.checked_add(z)?,
        ))
    }

    pub fn from_point(point: [f64; 3]) -> Option<Self> {
        let [x, y, z] = point.map(f64::floor);
        if [x, y, z]
            .iter()
            .all(|&value| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value))
        {
            Some(Self::new(x as i32, y as i32, z as i32))
        } else {
            None
        }
    }

    pub const fn chunk(self) -> ChunkPos {
        ChunkPos {
            x: self.x >> 4,
            z: self.z >> 4,
        }
    }

    pub const fn is_edge_of_chunk(self) -> bool {
        matches!(self.x & 15, 0 | 15) || matches!(self.z & 15, 0 | 15)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpiralError {
    CoordinateOverflow,
    Capacity,
}

/// Paper visits opposite points of each ring consecutively.
pub fn spiral_chunks(origin: BlockPos, radius: i32) -> Result<Vec<ChunkPos>, SpiralError> {
    let radius = radius.max(0);
    for axis in [origin.x, origin.z] {
        let extent = 16 * i64::from(radius);
        if i64::from(axis) - extent < i64::from(i32::MIN)
            || i64::from(axis) + extent > i64::from(i32::MAX)
        {
            return Err(SpiralError::CoordinateOverflow);
        }
    }
    let width = 2 * u64::from(radius as u32) + 1;
    let count = usize::try_from(width * width).map_err(|_| SpiralError::Capacity)?;
    let mut chunks = Vec::new();
    chunks
        .try_reserve_exact(count)
        .map_err(|_| SpiralError::Capacity)?;
    let center = origin.chunk();
    chunks.push(center);
    for ring in 1..=radius {
        let (mut x, mut z) = (-ring, ring);
        while z > -ring {
            chunks.push(ChunkPos {
                x: center.x + x,
                z: center.z + z,
            });
            chunks.push(ChunkPos {
                x: center.x - x,
                z: center.z - z,
            });
            if x < ring {
                x += 1;
            } else {
                z -= 1;
            }
        }
    }
    Ok(chunks)
}

pub fn distance_squared(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| a[i] - b[i]);
    x * x + y * y + z * z
}

pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    distance_squared(a, b).sqrt()
}

pub fn transform_unmodifiable<'a, M: 'a, A>(
    values: impl IntoIterator<Item = &'a M>,
    convert: impl FnMut(&'a M) -> A,
) -> impl Iterator<Item = A> {
    values.into_iter().map(convert)
}

pub fn add_and_convert<A, M>(
    target: &mut impl Extend<M>,
    values: impl IntoIterator<Item = A>,
    convert: impl FnMut(A) -> M,
) {
    target.extend(values.into_iter().map(convert));
}

pub struct IntervalledCounter {
    interval: i64,
    min_time: i64,
    sum: i64,
    entries: VecDeque<(i64, i64)>,
}

impl IntervalledCounter {
    pub fn new(interval: i64) -> Self {
        Self {
            interval,
            min_time: 0,
            sum: 0,
            entries: VecDeque::new(),
        }
    }

    pub fn update(&mut self, now: i64) {
        self.min_time = now.wrapping_sub(self.interval);
        while let Some(&(time, count)) = self.entries.front() {
            if time.wrapping_sub(self.min_time) >= 0 {
                break;
            }
            self.sum = self.sum.wrapping_sub(count);
            self.entries.pop_front();
        }
    }

    pub fn add(&mut self, time: i64, count: i64) {
        if time.wrapping_sub(self.min_time) >= 0 {
            self.entries.push_back((time, count));
            self.sum = self.sum.wrapping_add(count);
        }
    }

    pub fn update_and_add(&mut self, time: i64, count: i64) {
        self.update(time);
        self.add(time, count);
    }

    pub fn sum(&self) -> i64 {
        self.sum
    }
    pub fn interval(&self) -> i64 {
        self.interval
    }
    pub fn rate(&self) -> f64 {
        self.sum as f64 / (self.interval as f64 * 1e-9)
    }
    pub fn data_points(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Default)]
pub struct StringPool(HashSet<Arc<str>>);

impl StringPool {
    pub fn intern(&mut self, value: &str) -> Arc<str> {
        if let Some(value) = self.0.get(value) {
            return Arc::clone(value);
        }
        let value: Arc<str> = value.into();
        self.0.insert(Arc::clone(&value));
        value
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredictedItem {
    WaterPotion,
    Compass,
    Bucket,
    OtherBucket,
    GlassBottle,
    Bowl,
    WaterBucket,
    Other,
}

pub fn predicts_block_interaction(
    item: PredictedItem,
    count: u32,
    infinite_materials: bool,
    filled_flower_pot: bool,
    convertible_to_mud: bool,
    lodestone: bool,
) -> bool {
    filled_flower_pot
        || ((count > 1 || infinite_materials)
            && match item {
                PredictedItem::WaterPotion => convertible_to_mud,
                PredictedItem::Compass => lodestone,
                PredictedItem::Bucket
                | PredictedItem::OtherBucket
                | PredictedItem::WaterBucket
                | PredictedItem::GlassBottle => true,
                PredictedItem::Bowl | PredictedItem::Other => false,
            })
}

pub fn predicts_entity_interaction(
    item: PredictedItem,
    count: u32,
    infinite_materials: bool,
    cow: bool,
    mooshroom: bool,
    bucketable: bool,
) -> bool {
    (count > 1 || infinite_materials)
        && match item {
            PredictedItem::Bucket => cow,
            PredictedItem::Bowl => mooshroom,
            PredictedItem::WaterBucket => bucketable,
            _ => false,
        }
}
