//! Moonrise ChunkEntitySlices uses two different lists. Live lookups walk
//! vertical sections in insertion order, shifting the suffix on removal.
//! Saving instead walks the chunk-wide EntityList, which swaps the last
//! entity into a removed slot. Loading that array rebuilds the live order.
use super::*;

pub(super) fn section_y(pos: [f64; 3]) -> i32 {
    // EntityLookup.moveEntity clamps to the Overworld's section bounds.
    ((pos[1].floor() as i32) >> 4).clamp(-4, 19)
}

pub(super) fn moved(from: [f64; 3], to: [f64; 3]) -> bool {
    let cell = |n: f64| (n.floor() as i32) >> 4;
    cell(from[0]) != cell(to[0]) || cell(from[2]) != cell(to[2]) || section_y(from) != section_y(to)
}

#[derive(Default)]
pub(super) struct Slices {
    // Live ranks are monotone so removing one entry leaves every other
    // relative position intact. No rank is written into Minecraft NBT.
    next: u64,
    slots: HashMap<i32, (ChunkPos, usize)>,
    arrays: HashMap<ChunkPos, Arc<Vec<i32>>>,
}

impl Slices {
    pub(super) fn enter(&mut self, id: i32, pos: ChunkPos) -> u64 {
        self.remove(id);
        let list = Arc::make_mut(self.arrays.entry(pos).or_default());
        self.slots.insert(id, (pos, list.len()));
        list.push(id);
        self.next += 1;
        self.next
    }

    pub(super) fn remove(&mut self, id: i32) {
        let Some((pos, index)) = self.slots.remove(&id) else {
            return;
        };
        let list = Arc::make_mut(self.arrays.get_mut(&pos).unwrap());
        let removed = list.swap_remove(index);
        debug_assert_eq!(removed, id);
        if let Some(replacement) = list.get(index) {
            self.slots.get_mut(replacement).unwrap().1 = index;
        }
        if list.is_empty() {
            self.arrays.remove(&pos);
        }
    }
}

impl State {
    fn plugin_item(&self, key: ChunkPos, id: i32) -> Option<&GroundItem> {
        self.items
            .get(&key)?
            .iter()
            .find(|item| item.id() == id && !item.is_removed())
    }

    pub(super) fn add_item(&mut self, mut item: GroundItem) {
        let pos = item.chunk();
        item.pickup_order = self.slices.enter(item.id(), pos);
        Arc::make_mut(self.items.entry(pos).or_default()).push(item);
    }

    pub(super) fn add_orb(&mut self, orb: Orb) {
        let pos = orb.chunk();
        self.slices.enter(orb.id(), pos);
        Arc::make_mut(self.orbs.entry(pos).or_default()).push(orb);
    }
}

enum Saved<'a> {
    Item(&'a GroundItem),
    Orb(&'a Orb),
}

pub(super) struct Captured {
    arrays: HashMap<ChunkPos, Arc<Vec<i32>>>,
    items: HashMap<ChunkPos, Arc<Vec<GroundItem>>>,
    orbs: HashMap<ChunkPos, Arc<Vec<Orb>>>,
    count: usize,
}

impl Ground {
    pub(in crate::play::world) fn plugin_position(
        &self,
        id: i32,
        live: &TickWorld,
    ) -> Option<[f64; 3]> {
        let (key, items) = {
            let state = self.state.lock().unwrap();
            let &(key, _) = state.slices.slots.get(&id)?;
            (key, state.items.get(&key)?.clone())
        };
        if !live.owns(key) {
            return None;
        }
        items
            .iter()
            .find(|item| item.id() == id)
            .map(GroundItem::pos)
    }

    pub(in crate::play::world) fn plugin_view(&self, id: i32) -> Option<PluginEntityView> {
        let state = self.state.lock().unwrap();
        let &(key, _) = state.slices.slots.get(&id)?;
        if let Some(item) = state.plugin_item(key, id) {
            return Some(plugin_drop_view(item));
        }
        let orb = state
            .orbs
            .get(&key)?
            .iter()
            .find(|orb| orb.id() == id && !orb.is_removed())?;
        let pose = EntityPose {
            pos: orb.pos(),
            ..Default::default()
        };
        Some(PluginEntityView::new(
            id,
            orb.uuid(),
            "minecraft:experience_orb",
            pose,
            [0.5; 2],
        ))
    }

    pub(in crate::play::world) fn plugin_pickup_delay(&self, id: i32) -> Option<i16> {
        let state = self.state.lock().unwrap();
        let &(key, _) = state.slices.slots.get(&id)?;
        Some(state.plugin_item(key, id)?.pickup_delay())
    }

    pub(in crate::play::world) fn visit_plugin_column(
        &self,
        chunk: ChunkPos,
        mut visit: impl FnMut(i32, [u8; 16], &'static str, [f64; 3], [f64; 2]),
    ) {
        let (items, orbs) = {
            let state = self.state.lock().unwrap();
            (
                state.items.get(&chunk).cloned(),
                state.orbs.get(&chunk).cloned(),
            )
        };
        if let Some(items) = items {
            for item in items
                .iter()
                .filter(|item| item.chunk() == chunk && !item.is_removed())
            {
                visit(item.id(), item.uuid(), "minecraft:item", item.pos(), [0.25; 2]);
            }
        }
        if let Some(orbs) = orbs {
            // Preserve the tracking snapshot's order without cloning orb payloads.
            let mut orbs: Vec<_> = orbs.iter().filter(|orb| !orb.is_removed()).collect();
            orbs.sort_unstable_by_key(|orb| orb.id());
            for orb in orbs {
                visit(
                    orb.id(),
                    orb.uuid(),
                    "minecraft:experience_orb",
                    orb.pos(),
                    [0.5; 2],
                );
            }
        }
    }

    pub(super) fn capture(&self) -> Captured {
        let state = self.state.lock().unwrap();
        Self::capture_locked(&state)
    }

    pub(super) fn capture_locked(state: &State) -> Captured {
        let mut snapshot = Captured {
            arrays: state.slices.arrays.clone(),
            items: state.items.clone(),
            orbs: state.orbs.clone(),
            count: state.slices.slots.len(),
        };
        // The normal in-flight slice is invisible to pickups and merges.
        // Until owner acceptance, shutdown must still write its source.
        for item in state.portals.snapshot() {
            let key = item.chunk();
            Arc::make_mut(snapshot.arrays.entry(key).or_default()).push(item.id());
            match item {
                portal::Resident::Item(item) => {
                    Arc::make_mut(snapshot.items.entry(key).or_default()).push(item);
                }
                portal::Resident::Orb(orb) => {
                    Arc::make_mut(snapshot.orbs.entry(key).or_default()).push(orb);
                }
            }
            snapshot.count += 1;
        }
        snapshot
    }

    /// Capture the order and corresponding immutable entity lists together.
    /// Encode off-lock and only index one chunk at a time.
    pub(super) fn saved_entities(
        &self,
        max_active: Option<usize>,
        emit: impl FnMut(ChunkPos, [u8; 16], nbt::Compound) -> io::Result<()>,
    ) -> io::Result<()> {
        self.capture().encode(max_active, emit)
    }
}

impl Captured {
    pub(super) fn encode(
        self,
        max_active: Option<usize>,
        mut emit: impl FnMut(ChunkPos, [u8; 16], nbt::Compound) -> io::Result<()>,
    ) -> io::Result<()> {
        let Self {
            arrays,
            items,
            orbs,
            count,
        } = self;
        if max_active.is_some_and(|limit| count > limit) {
            return Err(invalid("active copied ground entity limit exceeded"));
        }
        let mut arrays = arrays.into_iter().collect::<Vec<_>>();
        arrays.sort_unstable_by_key(|(cell, _)| (cell.z, cell.x));
        let mut active = HashMap::new();
        let mut total = 0;
        for (pos, order) in arrays {
            if let Some(list) = items.get(&pos) {
                for item in list.iter() {
                    if max_active.is_some() && i16::try_from(item.age()).is_err() {
                        return Err(invalid("copied item age exceeds the saved short range"));
                    }
                    active.insert(item.id(), Saved::Item(item));
                }
            }
            if let Some(list) = orbs.get(&pos) {
                for orb in list.iter() {
                    active.insert(orb.id(), Saved::Orb(orb));
                }
            }
            for id in order.iter() {
                match active.remove(id) {
                    Some(Saved::Item(item)) => emit(pos, item.uuid(), item.to_nbt()?)?,
                    Some(Saved::Orb(orb)) => emit(pos, orb.uuid(), orb.to_nbt()?)?,
                    None => return Err(invalid("missing ground entity in save order")),
                }
                total += 1;
            }
            if !active.is_empty() {
                return Err(invalid("unindexed ground entity in chunk"));
            }
        }
        if total
            != items.values().map(|v| v.len()).sum::<usize>()
                + orbs.values().map(|v| v.len()).sum::<usize>()
        {
            return Err(invalid("inconsistent ground entity count"));
        }
        Ok(())
    }
}
