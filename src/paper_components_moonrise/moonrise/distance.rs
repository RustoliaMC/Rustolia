use super::{chunk_coords, chunk_key, section_coords, section_key};
use std::collections::{HashMap, HashSet, VecDeque};

/// Levels are published in descending priority and FIFO order within each priority.
struct WorkQueues {
    occupied: u64,
    queues: [VecDeque<(i64, i8)>; 64],
}

impl Default for WorkQueues {
    fn default() -> Self {
        Self {
            occupied: 0,
            queues: std::array::from_fn(|_| VecDeque::new()),
        }
    }
}

impl WorkQueues {
    fn push(&mut self, key: i64, level: i8) {
        let index = level.unsigned_abs();
        self.occupied |= 1 << index;
        self.queues[usize::from(index)].push_back((key, level));
    }

    fn pop(&mut self) -> Option<(i64, i8)> {
        if self.occupied == 0 {
            return None;
        }
        let index = 63 - self.occupied.leading_zeros();
        let queue = &mut self.queues[index as usize];
        let result = queue.pop_front();
        if queue.is_empty() {
            self.occupied &= !(1 << index);
        }
        result
    }
}

#[derive(Default)]
pub struct DelayedDistancePropagator<const THREE_DIMENSIONAL: bool> {
    levels: HashMap<i64, i8>,
    sources: HashMap<i64, i8>,
    updated: Vec<i64>,
    queued: HashSet<i64>,
    increases: WorkQueues,
    decreases: WorkQueues,
}

pub type Delayed8WayDistancePropagator2D = DelayedDistancePropagator<false>;
pub type Delayed26WayDistancePropagator3D = DelayedDistancePropagator<true>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidSourceLevel(pub i32);

impl DelayedDistancePropagator<false> {
    pub const fn get_coordinate_key(x: i32, z: i32) -> i64 {
        chunk_key(x, z)
    }

    pub fn get_level_at(&self, x: i32, z: i32) -> i8 {
        self.get_level(Self::get_coordinate_key(x, z))
    }

    pub fn set_source_at(&mut self, x: i32, z: i32, level: i32) -> Result<(), InvalidSourceLevel> {
        self.set_source(Self::get_coordinate_key(x, z), level)
    }

    pub fn remove_source_at(&mut self, x: i32, z: i32) {
        self.remove_source(Self::get_coordinate_key(x, z));
    }
}

impl DelayedDistancePropagator<true> {
    pub const fn get_coordinate_key(x: i32, y: i32, z: i32) -> i64 {
        section_key(x, y, z)
    }

    pub fn get_level_at(&self, x: i32, y: i32, z: i32) -> i8 {
        self.get_level(Self::get_coordinate_key(x, y, z))
    }

    pub fn set_source_at(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        level: i32,
    ) -> Result<(), InvalidSourceLevel> {
        self.set_source(Self::get_coordinate_key(x, y, z), level)
    }

    pub fn remove_source_at(&mut self, x: i32, y: i32, z: i32) {
        self.remove_source(Self::get_coordinate_key(x, y, z));
    }
}

impl<const D3: bool> DelayedDistancePropagator<D3> {
    pub fn level(&self, coordinate: i64) -> i8 {
        self.levels.get(&coordinate).copied().unwrap_or(0)
    }

    pub fn get_level(&self, coordinate: i64) -> i8 {
        self.level(coordinate)
    }

    pub fn has_updates(&self) -> bool {
        !self.updated.is_empty()
    }

    fn mark_updated(&mut self, coordinate: i64) {
        if self.queued.insert(coordinate) {
            self.updated.push(coordinate);
        }
    }

    pub fn set_source(&mut self, coordinate: i64, level: i32) -> Result<(), InvalidSourceLevel> {
        if !(1..=63).contains(&level) {
            return Err(InvalidSourceLevel(level));
        }
        let level = level as i8;
        if self.sources.insert(coordinate, level) != Some(level) {
            self.mark_updated(coordinate);
        }
        Ok(())
    }

    pub fn remove_source(&mut self, coordinate: i64) {
        if self.sources.remove(&coordinate).is_some() {
            self.mark_updated(coordinate);
        }
    }

    /// Reports intermediate level transitions in propagation order. The return value
    /// indicates whether any pending source differed from its previously propagated level.
    pub fn propagate_updates(&mut self, mut change: impl FnMut(i64, i8, i8)) -> bool {
        if !self.has_updates() {
            return false;
        }
        let mut changed = false;
        for coordinate in self.updated.drain(..) {
            let current = self.levels.get(&coordinate).copied().unwrap_or(0);
            let source = self.sources.get(&coordinate).copied().unwrap_or(0);
            if current == source {
                continue;
            }
            changed = true;
            if source > current {
                self.increases.push(coordinate, source);
            } else {
                self.decreases.push(coordinate, current);
            }
        }
        self.queued.clear();
        self.propagate_increases(&mut change);
        while let Some((coordinate, level)) = self.decreases.pop() {
            let current = self.level(coordinate);
            if current == 0 {
                continue;
            }
            if current > level {
                self.increases.push(coordinate, -current);
                continue;
            }
            self.levels.remove(&coordinate);
            change(coordinate, current, 0);
            if let Some(&source) = self.sources.get(&coordinate) {
                self.increases.push(coordinate, source);
            }
            if level != 0 {
                neighbours::<D3>(coordinate, |key| self.decreases.push(key, level - 1));
            }
        }
        self.propagate_increases(&mut change);
        changed
    }

    fn propagate_increases(&mut self, change: &mut impl FnMut(i64, i8, i8)) {
        while let Some((coordinate, queued_level)) = self.increases.pop() {
            let current = self.level(coordinate);
            let level = queued_level.abs();
            if queued_level < 0 {
                if current != level {
                    continue;
                }
            } else {
                if current >= level {
                    continue;
                }
                self.levels.insert(coordinate, level);
                change(coordinate, current, level);
            }
            if level > 1 {
                neighbours::<D3>(coordinate, |key| self.increases.push(key, level - 1));
            }
        }
    }
}

fn neighbours<const D3: bool>(coordinate: i64, mut visit: impl FnMut(i64)) {
    if D3 {
        let [x, y, z] = section_coords(coordinate);
        for dy in -1..=1 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if (dx, dy, dz) != (0, 0, 0) {
                        visit(section_key(x + dx, y + dy, z + dz));
                    }
                }
            }
        }
    } else {
        let [x, z] = chunk_coords(coordinate);
        for dx in -1..=1 {
            for dz in -1..=1 {
                if (dx, dz) != (0, 0) {
                    visit(chunk_key(x.wrapping_add(dx), z.wrapping_add(dz)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_8_way_coalesces_sources_and_wraps_chunks_at_level_63() {
        let mut flood = Delayed8WayDistancePropagator2D::default();
        let source = Delayed8WayDistancePropagator2D::get_coordinate_key(i32::MAX, -2);
        assert_eq!(source, -6_442_450_945);
        for invalid in [i32::MIN, -1, 0, 64, 256] {
            assert_eq!(
                flood.set_source(source, invalid),
                Err(InvalidSourceLevel(invalid))
            );
        }
        flood.remove_source(source);
        assert!(!flood.has_updates());
        flood.set_source(source, 63).unwrap();
        flood.remove_source_at(i32::MAX, -2);
        assert!(flood.has_updates());
        assert!(!flood.propagate_updates(|_, _, _| unreachable!()));
        assert!(!flood.has_updates());

        flood.set_source_at(i32::MAX, -2, 63).unwrap();
        assert_eq!(flood.get_level(source), 0);
        assert!(flood.propagate_updates(|_, old, new| assert!(old < new)));
        assert_eq!(flood.get_level(source), 63);
        assert_eq!(flood.get_level_at(i32::MIN, -3), 62);
        assert_eq!(flood.get_level_at(i32::MAX, -64), 1);
        assert_eq!(flood.get_level_at(i32::MAX, -65), 0);
        flood.set_source(source, 63).unwrap();
        assert!(!flood.has_updates());

        let first = Delayed8WayDistancePropagator2D::get_coordinate_key(-200, 0);
        let second = Delayed8WayDistancePropagator2D::get_coordinate_key(200, 0);
        flood.set_source(first, 1).unwrap();
        flood.set_source(second, 1).unwrap();
        flood.remove_source(first);
        flood.set_source(first, 1).unwrap();
        let mut order = Vec::new();
        assert!(flood.propagate_updates(|key, _, _| order.push(key)));
        assert_eq!(order, [first, second]);
    }

    #[test]
    fn delayed_26_way_orders_neighbours_and_repairs_from_surviving_sources() {
        type Flood = Delayed26WayDistancePropagator3D;
        let mut flood = Flood::default();
        let [x, y, z] = [2_097_151, 524_287, 2_097_151];
        let source = Flood::get_coordinate_key(x, y, z);
        assert_eq!(source, i64::MAX - (1 << 41) - (1 << 19));
        assert_eq!(Flood::get_coordinate_key(-1, -1, -1), -1);
        assert_eq!(flood.set_source(source, 64), Err(InvalidSourceLevel(64)));
        flood.set_source_at(x, y, z, 2).unwrap();
        let mut events = Vec::new();
        assert!(flood.propagate_updates(|key, old, new| events.push((key, old, new))));
        let mut expected = vec![(source, 0, 2)];
        for dy in -1..=1 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if (dx, dy, dz) != (0, 0, 0) {
                        expected.push((Flood::get_coordinate_key(x + dx, y + dy, z + dz), 0, 1));
                    }
                }
            }
        }
        assert_eq!(events, expected);
        assert_eq!(flood.get_level_at(-2_097_152, -524_288, -2_097_152), 1);

        // This neighbor is stronger than the removal threshold. Its existing level
        // must seed repair without emitting an equal-level notification.
        let survivor = Flood::get_coordinate_key(x + 1, y, z);
        flood.set_source(survivor, 3).unwrap();
        flood.propagate_updates(|_, _, _| {});
        flood.remove_source_at(x, y, z);
        events.clear();
        assert!(flood.propagate_updates(|key, old, new| events.push((key, old, new))));
        assert_eq!(events.first(), Some(&(source, 2, 0)));
        assert_eq!(
            events
                .iter()
                .copied()
                .filter(|event| event.0 == source)
                .collect::<Vec<_>>(),
            [(source, 2, 0), (source, 0, 2)]
        );
        assert!(
            events
                .iter()
                .all(|&(key, old, new)| key != survivor && old != new)
        );
        assert_eq!(flood.get_level(survivor), 3);
        assert_eq!(flood.get_level(source), 2);
        assert!(!flood.has_updates());
    }
}
