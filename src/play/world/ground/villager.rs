use super::*;

impl Ground {
    /// Share snapshots between the wanted-item sensor and all villagers in
    /// this owner tick. No region-wide search for each individual carrier.
    pub(in crate::play::world) fn village_items(
        &self,
        chunks: &Chunks,
    ) -> HashMap<ChunkPos, Arc<Vec<GroundItem>>> {
        let state = self.state.lock().unwrap();
        if state.items.is_empty() {
            return HashMap::new();
        }
        chunks
            .entity_ticking_keys()
            .iter()
            .filter_map(|&cell| {
                let group = state.items.get(&cell)?;
                let loaded = chunks.get(&cell)?;
                if !loaded.editable || loaded.copied {
                    return None;
                }
                Some((cell, group.clone()))
            })
            .collect()
    }

    pub(in crate::play::world) fn still_present(&self, item: &GroundItem) -> bool {
        self.state
            .lock()
            .unwrap()
            .items
            .get(&item.chunk())
            .is_some_and(|group| group.iter().any(|i| i.id() == item.id() && i == item))
    }

    /// The owner holds the rewards checkpoint guard and the villager slice.
    /// Verify the full item again after a callback or competing pickup.
    pub(in crate::play::world) fn villager_take(
        &self,
        expected: &GroundItem,
        carrier: i32,
        remainder: Option<Item>,
    ) -> io::Result<bool> {
        if !expected.can_mob_pickup() {
            return Ok(false);
        }
        let Some(mut count) = expected.item().map(|i| i.count) else {
            return Ok(false);
        };
        if let Some(left) = &remainder {
            if left.count >= count {
                return Ok(false);
            }
            count -= left.count;
        }
        let mut state = self.state.lock().unwrap();
        let key = expected.chunk();
        let Some(group) = state.items.get_mut(&key) else {
            return Ok(false);
        };
        let Some(index) = group
            .iter()
            .position(|item| item.id() == expected.id() && item == expected)
        else {
            return Ok(false);
        };
        let items = Arc::make_mut(group);
        if remainder.is_some() {
            items[index].replace_stack(remainder, &self.registry)?;
        } else {
            items.remove(index);
            if items.is_empty() {
                state.items.remove(&key);
            }
            state.slices.remove(expected.id());
        }
        state.take(expected.id(), carrier, count);
        Ok(true)
    }
}
