use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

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
            entries: VecDeque::with_capacity(8),
        }
    }

    /// Monotonic nanoseconds on the same clock as the no-argument updates.
    pub fn current_time() -> i64 {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_nanos() as i64
    }

    pub fn update_current_time(&mut self) {
        self.update(Self::current_time());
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
            // Paper's ring leaves one slot empty to distinguish full from empty.
            let capacity = self.entries.capacity();
            if self.entries.len() + 1 == capacity {
                self.entries.reserve_exact(capacity + 1);
            }
            self.entries.push_back((time, count));
            self.sum = self.sum.wrapping_add(count);
        }
    }

    pub fn add_time(&mut self, time: i64) {
        self.add(time, 1);
    }

    pub fn update_and_add_now(&mut self, count: i64) {
        self.update_and_add(Self::current_time(), count);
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
pub struct StringPool(HashMap<Arc<str>, Arc<str>>);

impl StringPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_map(pool: HashMap<Arc<str>, Arc<str>>) -> Self {
        Self(pool)
    }

    pub fn string(&mut self, value: impl Into<Arc<str>>) -> Arc<str> {
        let value = value.into();
        Arc::clone(self.0.entry(Arc::clone(&value)).or_insert(value))
    }

    pub fn intern(&mut self, value: &str) -> Arc<str> {
        if let Some(value) = self.0.get(value) {
            return Arc::clone(value);
        }
        self.string(value)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervalled_counter_preserves_cutoff_order_and_wrapping_ring_growth() {
        let mut counter = IntervalledCounter::new(10);
        counter.add_time(-1);
        for time in 0..7 {
            counter.add_time(time);
        }
        assert_eq!(counter.data_points(), 7);
        assert_eq!(counter.entries.capacity(), 8);

        counter.update(14);
        counter.add(3, 100);
        counter.add(4, -2);
        for time in 7..=10 {
            counter.add(time, 2);
        }
        assert_eq!(counter.data_points(), 8);
        assert_eq!(counter.entries.capacity(), 16);
        assert_eq!(counter.sum(), 9);
        counter.update(15);
        assert_eq!(counter.sum(), 8);
        assert_eq!(counter.data_points(), 7);
        // The late time of 4 stays queued behind the earlier insertion at 6.
        counter.update(17);
        assert_eq!(counter.sum(), 8);
        assert_eq!(counter.data_points(), 4);

        let mut wrap = IntervalledCounter::new(2);
        wrap.update_and_add(i64::MAX, i64::MAX);
        wrap.update_and_add(i64::MIN, 1);
        assert_eq!(wrap.sum(), i64::MIN);
        wrap.update(i64::MIN + 2);
        assert_eq!(wrap.sum(), 1);
        assert_eq!(wrap.rate(), 1.0 / (2.0 * 1e-9));

        let mut zero = IntervalledCounter::new(0);
        assert!(zero.rate().is_nan());
        zero.update_and_add_now(1);
        assert_eq!(zero.rate(), f64::INFINITY);
        zero.update_current_time();
    }

    #[test]
    fn string_pool_returns_the_first_instance_and_respects_seeded_values() {
        let first: Arc<str> = Arc::from("paper");
        let duplicate: Arc<str> = Arc::from(String::from("paper"));
        let mut pool = StringPool::new();
        assert!(pool.is_empty());
        assert!(Arc::ptr_eq(&first, &pool.string(Arc::clone(&first))));
        assert!(Arc::ptr_eq(&first, &pool.string(Arc::clone(&duplicate))));
        assert!(Arc::ptr_eq(&first, &pool.intern("paper")));
        assert_eq!(pool.len(), 1);
        assert_eq!(&*pool.string("Paper"), "Paper");
        assert_eq!(pool.len(), 2);
        pool.clear();
        assert!(pool.is_empty());
        assert!(Arc::ptr_eq(
            &duplicate,
            &pool.string(Arc::clone(&duplicate))
        ));

        let canonical: Arc<str> = Arc::from("preloaded value");
        let mut seeded = StringPool::with_map(HashMap::from([(first, Arc::clone(&canonical))]));
        assert!(Arc::ptr_eq(&canonical, &seeded.string("paper")));
    }
}
