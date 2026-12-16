use super::{chunk_coords, chunk_key};
use std::{
    collections::{HashMap, hash_map::Entry},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaChange {
    Add,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidArea;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkArea {
    x: i64,
    z: i64,
    radius: i64,
}

impl ChunkArea {
    pub fn new(x: i32, z: i32, radius: i32) -> Result<Self, InvalidArea> {
        if radius < 0
            || x.checked_sub(radius).is_none()
            || x.checked_add(radius).is_none()
            || z.checked_sub(radius).is_none()
            || z.checked_add(radius).is_none()
        {
            return Err(InvalidArea);
        }
        Ok(Self {
            x: x.into(),
            z: z.into(),
            radius: radius.into(),
        })
    }

    pub fn center(self) -> [i32; 2] {
        [self.x as i32, self.z as i32]
    }

    pub fn radius(self) -> i32 {
        self.radius as i32
    }

    fn contains_during_update(self, x: i64, z: i64) -> bool {
        java_distance(x - self.x, z - self.z) <= self.radius as i32
    }

    fn visit(self, mut visit: impl FnMut(i64, i64)) {
        rectangle(
            self.x - self.radius,
            self.x + self.radius + 1,
            self.z - self.radius,
            self.z + self.radius + 1,
            1,
            1,
            &mut visit,
        );
    }
}

fn java_distance(dx: i64, dz: i64) -> i32 {
    (dx as i32).wrapping_abs().max((dz as i32).wrapping_abs())
}

fn rectangle(
    x0: i64,
    x1: i64,
    z0: i64,
    z1: i64,
    dx: i64,
    dz: i64,
    visit: &mut impl FnMut(i64, i64),
) {
    // Java's strip endpoints are exclusive and the signed int loop counters wrap.
    let width = ((x1 - x0) * dx) as u32;
    let height = ((z1 - z0) * dz) as u32;
    if height == 0 {
        return;
    }
    for xi in 0..width {
        for zi in 0..height {
            visit(x0 + i64::from(xi) * dx, z0 + i64::from(zi) * dz);
        }
    }
}

fn changes(
    old: Option<ChunkArea>,
    new: Option<ChunkArea>,
    mut emit: impl FnMut(AreaChange, i32, i32),
) {
    use AreaChange::{Add, Remove};
    let mut visit = |kind, x, z| emit(kind, x as i32, z as i32);
    let (Some(old), Some(new)) = (old, new) else {
        if let Some(old) = old {
            old.visit(|x, z| visit(Remove, x, z));
        }
        if let Some(new) = new {
            new.visit(|x, z| visit(Add, x, z));
        }
        return;
    };
    let dx = new.x - old.x;
    let dz = new.z - old.z;
    let radius = old.radius;
    if java_distance(dx, dz) > (radius.max(new.radius) as i32).wrapping_mul(2) {
        old.visit(|x, z| visit(Remove, x, z));
        new.visit(|x, z| visit(Add, x, z));
        return;
    }
    if new.radius != radius {
        old.visit(|x, z| {
            if !new.contains_during_update(x, z) {
                visit(Remove, x, z);
            }
        });
        new.visit(|x, z| {
            if !old.contains_during_update(x, z) {
                visit(Add, x, z);
            }
        });
        return;
    }

    let right = if (dx as i32) < 0 { -1 } else { 1 };
    let up = if (dz as i32) < 0 { -1 } else { 1 };
    let width = radius * right;
    let height = radius * up;
    if dx != 0 {
        rectangle(
            old.x + width + right,
            new.x + width + right,
            new.z - height,
            old.z + height + up,
            right,
            up,
            &mut |x, z| visit(Add, x, z),
        );
    }
    if dz != 0 {
        rectangle(
            new.x - width,
            new.x + width + right,
            old.z + height + up,
            new.z + height + up,
            right,
            up,
            &mut |x, z| visit(Add, x, z),
        );
    }
    if dx != 0 {
        rectangle(
            old.x - width,
            new.x - width,
            new.z - height,
            old.z + height + up,
            right,
            up,
            &mut |x, z| visit(Remove, x, z),
        );
    }
    if dz != 0 {
        rectangle(
            old.x - width,
            old.x + width + right,
            old.z - height,
            new.z - height,
            right,
            up,
            &mut |x, z| visit(Remove, x, z),
        );
    }
}

pub struct SingleUserAreaMap<T> {
    parameter: T,
    area: Option<ChunkArea>,
}

impl<T> SingleUserAreaMap<T> {
    pub const NOT_SET: i32 = i32::MIN;

    pub fn new(parameter: T) -> Self {
        Self {
            parameter,
            area: None,
        }
    }

    pub fn area(&self) -> Option<ChunkArea> {
        self.area
    }

    pub fn parameter(&self) -> &T {
        &self.parameter
    }

    pub fn get_last_chunk_x(&self) -> i32 {
        self.area.map_or(Self::NOT_SET, |area| area.x as i32)
    }

    pub fn get_last_chunk_z(&self) -> i32 {
        self.area.map_or(Self::NOT_SET, |area| area.z as i32)
    }

    pub fn get_last_distance(&self) -> i32 {
        self.area.map_or(Self::NOT_SET, ChunkArea::radius)
    }

    pub fn get_last_view_distance(&self) -> i32 {
        self.get_last_distance()
    }

    pub fn add(&mut self, area: ChunkArea, emit: impl FnMut(&T, AreaChange, i32, i32)) -> bool {
        if self.get_last_chunk_x() != Self::NOT_SET {
            return false;
        }
        self.area = None;
        self.replace(Some(area), emit);
        true
    }

    pub fn update(&mut self, area: ChunkArea, emit: impl FnMut(&T, AreaChange, i32, i32)) -> bool {
        if self.get_last_chunk_x() == Self::NOT_SET {
            return false;
        }
        if self.area != Some(area) {
            self.replace(Some(area), emit);
        }
        true
    }

    pub fn remove(&mut self, emit: impl FnMut(&T, AreaChange, i32, i32)) -> bool {
        if self.get_last_chunk_x() == Self::NOT_SET {
            return false;
        }
        self.replace(None, emit);
        true
    }

    fn replace(&mut self, new: Option<ChunkArea>, mut emit: impl FnMut(&T, AreaChange, i32, i32)) {
        let old = std::mem::replace(&mut self.area, new);
        changes(old, new, |kind, x, z| emit(&self.parameter, kind, x, z));
    }
}

pub struct PositionCountingAreaMap<T> {
    objects: HashMap<*const T, SingleUserAreaMap<Rc<T>>>,
    counts: PositionCounts,
}

#[derive(Default)]
struct PositionCounts {
    positions: HashMap<i64, i32>,
    on_change: Option<Box<dyn FnMut(AreaChange, i64)>>,
}

impl PositionCounts {
    fn apply(&mut self, change: AreaChange, x: i32, z: i32) {
        let key = chunk_key(x, z);
        let count = self.positions.entry(key).or_default();
        let previous = *count;
        let notify = match change {
            AreaChange::Add => {
                *count = previous.wrapping_add(1);
                previous == 0
            }
            AreaChange::Remove => {
                *count = previous.wrapping_sub(1);
                if previous == 1 {
                    self.positions.remove(&key);
                }
                previous == 1
            }
        };
        if notify && let Some(callback) = &mut self.on_change {
            callback(change, key);
        }
    }
}

impl<T> Default for PositionCountingAreaMap<T> {
    fn default() -> Self {
        Self {
            objects: HashMap::new(),
            counts: PositionCounts::default(),
        }
    }
}

impl<T> PositionCountingAreaMap<T> {
    /// Invokes the callbacks when a packed position first gains or loses coverage.
    pub fn with_callbacks(
        mut add: impl FnMut(i64) + 'static,
        mut remove: impl FnMut(i64) + 'static,
    ) -> Self {
        Self {
            objects: HashMap::new(),
            counts: PositionCounts {
                positions: HashMap::new(),
                on_change: Some(Box::new(move |change, key| match change {
                    AreaChange::Add => add(key),
                    AreaChange::Remove => remove(key),
                })),
            },
        }
    }

    pub fn count(&self, key: i64) -> usize {
        usize::try_from(self.count_at_key(key)).unwrap_or(0)
    }

    fn count_at_key(&self, key: i64) -> i32 {
        self.counts.positions.get(&key).copied().unwrap_or(0)
    }

    pub fn get_objects_near(&self, x: i32, z: i32) -> i32 {
        self.count_at_key(chunk_key(x, z))
    }

    pub fn has_objects_near(&self, key: i64) -> bool {
        self.counts.positions.contains_key(&key)
    }

    pub fn has_objects_near_at(&self, x: i32, z: i32) -> bool {
        self.has_objects_near(chunk_key(x, z))
    }

    pub fn total_positions(&self) -> usize {
        self.counts.positions.len()
    }

    pub fn positions(&self) -> impl ExactSizeIterator<Item = i64> + '_ {
        self.counts.positions.keys().copied()
    }

    pub fn get_positions(&self) -> impl ExactSizeIterator<Item = i64> + '_ {
        self.positions()
    }

    pub fn objects(&self) -> impl ExactSizeIterator<Item = &Rc<T>> {
        self.objects.values().map(SingleUserAreaMap::parameter)
    }

    pub fn get_objects_in_range(&self, key: i64) -> impl Iterator<Item = &Rc<T>> {
        let [x, z] = chunk_coords(key).map(i64::from);
        self.objects
            .values()
            .filter(move |counter| {
                counter
                    .area()
                    .is_some_and(|area| (x - area.x).abs().max((z - area.z).abs()) <= area.radius)
            })
            .map(SingleUserAreaMap::parameter)
    }

    pub fn add(&mut self, object: Rc<T>, area: ChunkArea) -> bool {
        if self.objects.contains_key(&Rc::as_ptr(&object)) {
            return false;
        }
        self.add_or_update(object, area);
        true
    }
    pub fn update(&mut self, object: &Rc<T>, area: ChunkArea) -> bool {
        let counts = &mut self.counts;
        self.objects
            .get_mut(&Rc::as_ptr(object))
            .is_some_and(|counter| {
                counter.update(area, |_, change, x, z| counts.apply(change, x, z))
            })
    }

    pub fn add_or_update(&mut self, object: Rc<T>, area: ChunkArea) {
        let counts = &mut self.counts;
        let emit = |_: &Rc<T>, change, x, z| counts.apply(change, x, z);
        match self.objects.entry(Rc::as_ptr(&object)) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().update(area, emit);
            }
            Entry::Vacant(entry) => {
                entry.insert(SingleUserAreaMap::new(object)).add(area, emit);
            }
        }
    }

    pub fn remove(&mut self, object: &Rc<T>) -> bool {
        let Some(mut counter) = self.objects.remove(&Rc::as_ptr(object)) else {
            return false;
        };
        counter.remove(|_, change, x, z| self.counts.apply(change, x, z));
        true
    }

    pub fn clear(&mut self) {
        self.objects.clear();
        if let Some(callback) = &mut self.counts.on_change {
            for (key, count) in self.counts.positions.drain() {
                if count > 0 {
                    callback(AreaChange::Remove, key);
                }
            }
        } else {
            self.counts.positions.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AreaChange::{Add, Remove};
    use std::cell::RefCell;

    #[test]
    fn single_user_area_map_matches_java_strip_resize_and_teleport_order() {
        let mut map = SingleUserAreaMap::new("player");
        let mut events = Vec::new();
        let area = ChunkArea::new(0, 0, 1).unwrap();
        assert_eq!(map.get_last_chunk_x(), i32::MIN);
        assert_eq!(map.get_last_chunk_z(), i32::MIN);
        assert_eq!(map.get_last_view_distance(), i32::MIN);
        assert!(!map.remove(|_, _, _, _| unreachable!()));
        assert!(!map.update(area, |_, _, _, _| unreachable!()));
        assert!(ChunkArea::new(0, 0, -1).is_err());
        assert!(ChunkArea::new(i32::MAX, 0, 1).is_err());
        assert!(map.add(area, |name, kind, x, z| {
            assert_eq!(*name, "player");
            events.push((kind, x, z));
        }));
        let expected: Vec<_> = (-1..=1)
            .flat_map(|x| (-1..=1).map(move |z| (Add, x, z)))
            .collect();
        assert_eq!(events, expected);
        assert!(!map.add(area, |_, _, _, _| unreachable!()));
        assert!(map.update(area, |_, _, _, _| unreachable!()));

        events.clear();
        assert!(
            map.update(ChunkArea::new(-1, 1, 1).unwrap(), |_, kind, x, z| {
                events.push((kind, x, z));
            })
        );
        assert_eq!(
            events,
            [
                (Add, -2, 0),
                (Add, -2, 1),
                (Add, 0, 2),
                (Add, -1, 2),
                (Add, -2, 2),
                (Remove, 1, 0),
                (Remove, 1, 1),
                (Remove, 1, -1),
                (Remove, 0, -1),
                (Remove, -1, -1),
            ]
        );
        assert_eq!(map.get_last_chunk_x(), -1);
        assert_eq!(map.get_last_chunk_z(), 1);
        assert_eq!(map.get_last_distance(), 1);

        events.clear();
        assert!(
            map.update(ChunkArea::new(1, 1, 0).unwrap(), |_, kind, x, z| {
                events.push((kind, x, z));
            })
        );
        let mut expected: Vec<_> = (-2..=0)
            .flat_map(|x| (0..=2).map(move |z| (Remove, x, z)))
            .collect();
        expected.push((Add, 1, 1));
        assert_eq!(events, expected);

        events.clear();
        let boundary = ChunkArea::new(i32::MAX, -1, 0).unwrap();
        assert!(map.update(boundary, |_, kind, x, z| events.push((kind, x, z))));
        assert_eq!(events, [(Remove, 1, 1), (Add, i32::MAX, -1)]);
        assert!(map.remove(|_, kind, x, z| {
            assert_eq!((kind, x, z), (Remove, i32::MAX, -1));
        }));
        assert_eq!(map.get_last_chunk_x(), i32::MIN);

        let sentinel = ChunkArea::new(i32::MIN, 7, 0).unwrap();
        assert!(map.add(sentinel, |_, kind, x, z| {
            assert_eq!((kind, x, z), (Add, i32::MIN, 7));
        }));
        assert_eq!(map.get_last_chunk_z(), 7);
        assert!(!map.remove(|_, _, _, _| unreachable!()));
        assert!(!map.update(area, |_, _, _, _| unreachable!()));
    }

    #[test]
    fn single_user_area_map_preserves_java_signed_distance_overflow_on_resize() {
        let mut map = SingleUserAreaMap::new(());
        assert!(map.add(ChunkArea::new(0, 0, 1).unwrap(), |_, _, _, _| {}));
        let mut events = Vec::new();
        assert!(map.update(
            ChunkArea::new(i32::MIN, 0, 0).unwrap(),
            |_, change, x, z| {
                events.push((change, x, z));
            }
        ));
        // Math.abs(Integer.MIN_VALUE) is negative. The two centers therefore
        // compare as in range of one another when the Z difference is zero.
        let expected: Vec<_> = (-1..=1)
            .flat_map(|x| (-1..=1).map(move |z| (Remove, x, z)))
            .filter(|&(_, x, z)| (x, z) != (0, 0))
            .collect();
        assert_eq!(events, expected);
    }

    #[test]
    fn position_counting_area_map_tracks_identity_and_emits_coverage_transitions() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut map = PositionCountingAreaMap::with_callbacks(
            {
                let events = Rc::clone(&events);
                move |key| events.borrow_mut().push((Add, key))
            },
            {
                let events = Rc::clone(&events);
                move |key| events.borrow_mut().push((Remove, key))
            },
        );
        let a = Rc::new("player");
        let b = Rc::new("player");
        let start = ChunkArea::new(-1, -2, 0).unwrap();
        let end = ChunkArea::new(0, -2, 0).unwrap();
        let start_key = chunk_key(-1, -2);
        let end_key = chunk_key(0, -2);

        assert!(!map.update(&a, start));
        assert!(map.add(Rc::clone(&a), start));
        assert!(!map.add(Rc::clone(&a), end));
        map.add_or_update(Rc::clone(&b), start);
        assert_eq!(map.count(start_key), 2);
        assert_eq!(map.total_positions(), 1);
        assert_eq!(map.get_positions().collect::<Vec<_>>(), [start_key]);
        assert!(map.has_objects_near_at(-1, -2));
        assert_eq!(map.get_objects_in_range(start_key).count(), 2);
        assert_eq!(map.objects().len(), 2);
        assert_eq!(*events.borrow(), [(Add, start_key)]);

        assert!(map.update(&a, end));
        assert_eq!(map.get_objects_near(-1, -2), 1);
        assert!(Rc::ptr_eq(
            map.get_objects_in_range(end_key).next().unwrap(),
            &a
        ));
        assert!(map.remove(&b));
        assert!(!map.remove(&b));
        assert!(!map.has_objects_near(start_key));
        map.add_or_update(b, end);
        assert_eq!(map.get_objects_near(0, -2), 2);
        map.clear();
        map.clear();
        assert_eq!(map.total_positions(), 0);
        assert_eq!(map.objects().len(), 0);
        assert_eq!(map.get_objects_in_range(end_key).count(), 0);
        assert_eq!(
            *events.borrow(),
            [
                (Add, start_key),
                (Add, end_key),
                (Remove, start_key),
                (Remove, end_key)
            ]
        );
    }
}
