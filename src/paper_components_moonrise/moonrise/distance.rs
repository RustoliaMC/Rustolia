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

impl<const D3: bool> DelayedDistancePropagator<D3> {
    pub fn level(&self, coordinate: i64) -> i8 {
        self.levels.get(&coordinate).copied().unwrap_or(0)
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

    pub fn propagate_updates(&mut self, mut change: impl FnMut(i64, i8, i8)) -> bool {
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
            }
            change(coordinate, current, level);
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
