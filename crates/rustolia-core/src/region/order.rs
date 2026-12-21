//! Long-key order for LevelTicks, FoliaRegionScheduler and EntityScheduler.
//! Fastutil's long-key maps visit occupied buckets in descending order, including
//! when rebuilding a child region on a split or combining two owners.

use super::ChunkPos;

pub trait Packed: Copy + Eq {
    fn key(self) -> i64;
}

impl Packed for ChunkPos {
    fn key(self) -> i64 {
        self.packed()
    }
}

impl Packed for i64 {
    fn key(self) -> i64 {
        self
    }
}

pub type ChunkOrder = KeyOrder<ChunkPos>;
pub type DeadlineOrder = KeyOrder<i64>;

pub struct KeyOrder<K> {
    slots: Vec<Option<K>>,
    size: usize,
}

impl<K> Default for KeyOrder<K> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            size: 0,
        }
    }
}

impl<K: Packed> KeyOrder<K> {
    pub fn len(&self) -> usize {
        self.size
    }

    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.slots.iter().rev().flatten().copied()
    }

    // Fastutil reserves the final slot for zero. All other
    // keys use HashCommon.mix(long) and forward linear probing.
    fn home(&self, key: K) -> usize {
        let value = key.key() as u64;
        if value == 0 {
            return self.slots.len() - 1;
        }
        let mix = value.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mix = mix ^ (mix >> 32);
        (mix ^ (mix >> 16)) as usize & (self.slots.len() - 2)
    }

    fn slot(&self, key: K) -> usize {
        let mut at = self.home(key);
        while self.slots[at].is_some_and(|other| other != key) {
            at = (at + 1) & (self.slots.len() - 2);
        }
        at
    }

    fn resize(&mut self, capacity: usize) {
        let old = std::mem::replace(&mut self.slots, vec![None; capacity + 1]);
        for key in old.into_iter().rev().flatten() {
            let at = self.slot(key);
            self.slots[at] = Some(key);
        }
    }

    pub fn add(&mut self, key: K) {
        if self.slots.is_empty() {
            self.resize(32);
        }
        let at = self.slot(key);
        if self.slots[at].replace(key).is_none() {
            self.size += 1;
            let capacity = self.slots.len() - 1;
            if self.size > capacity * 3 / 4 {
                self.resize(2 * capacity);
            }
        }
    }

    // Closing a hole may move an unvisited entry across the end of the
    // table. MapIterator returns those wrapped entries after bucket zero.
    fn remove(&mut self, mut hole: usize, wrapped: &mut Vec<K>) {
        self.slots[hole] = None;
        self.size -= 1;
        if hole == self.slots.len() - 1 {
            return;
        }
        let mask = self.slots.len() - 2;
        let mut at = (hole + 1) & mask;
        while let Some(key) = self.slots[at] {
            let home = self.home(key);
            if (at.wrapping_sub(home) & mask) >= (at.wrapping_sub(hole) & mask) {
                if at < hole {
                    wrapped.push(key);
                }
                self.slots[hole] = self.slots[at].take();
                hole = at;
            }
            at = (at + 1) & mask;
        }
    }

    // Fastutil removes a wrapped iterator entry by key, the same path as
    // unloading a chunk. Only this path can shrink the scheduling table.
    pub fn remove_key(&mut self, key: K) {
        if self.slots.is_empty() {
            return;
        }
        let slot = self.slot(key);
        if self.slots[slot].is_none() {
            return;
        }
        self.remove(slot, &mut Vec::new());
        let capacity = self.slots.len() - 1;
        if capacity > 32 && self.size < capacity * 3 / 16 {
            self.resize(capacity / 2);
        }
    }

    pub fn contains(&self, key: K) -> bool {
        !self.slots.is_empty() && self.slots[self.slot(key)].is_some()
    }

    pub fn retain(&mut self, mut keep: impl FnMut(K) -> bool) {
        let mut wrapped = Vec::new();
        for slot in (0..self.slots.len()).rev() {
            if let Some(key) = self.slots[slot]
                && !keep(key)
            {
                self.remove(slot, &mut wrapped);
            }
        }
        for key in wrapped {
            if !keep(key) {
                self.remove_key(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DeadlineOrder;

    #[test]
    fn missing_deadlines_leave_fastutil_iteration_and_size_intact() {
        let mut deadlines = DeadlineOrder::default();
        deadlines.remove_key(0);
        for key in [0, -1, 32, 5] {
            deadlines.add(key);
        }
        let order = deadlines.keys().collect::<Vec<_>>();
        deadlines.remove_key(70);
        assert_eq!(deadlines.len(), 4);
        assert_eq!(deadlines.keys().collect::<Vec<_>>(), order);
        deadlines.remove_key(-1);
        deadlines.remove_key(-1);
        assert_eq!(deadlines.len(), 3);
        assert_eq!(
            deadlines.keys().collect::<Vec<_>>(),
            order
                .into_iter()
                .filter(|&key| key != -1)
                .collect::<Vec<_>>()
        );
    }
}
