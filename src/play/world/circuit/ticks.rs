//! Preserve unrelated SavedTick entries, their order and any extra fields.
//! Once unpacked, delays follow the region clock even outside ticking range.
use super::super::level_ticks::Next;
use super::*;
use crate::nbt::{Compound, Tag};
use std::cmp::Reverse;

pub(super) const MAX_TICKS: usize = 65_536;

pub(super) struct Tick {
    pub pos: Pos,
    pub name: String,
    pub delay: i32,
    pub priority: i32,
    // Keep this request in block_ticks until its no-op can be proved
    // at dispatch. This sub-tick order survives intervening queue edits.
    pub(super) held_grain: Option<i64>,
}

impl Tick {
    // Compare the stored coordinates before decoding names or copying NBT.
    fn matches(entry: &Tag, [x, y, z]: Pos, name: &str) -> bool {
        let Tag::Compound(fields) = entry else {
            return false;
        };
        fields.get("y") == Some(&Tag::Int(y))
            && fields.get("x") == Some(&Tag::Int(x))
            && fields.get("z") == Some(&Tag::Int(z))
            && matches!(fields.get("i"), Some(Tag::String(id)) if *id == name)
            && matches!(fields.get("t"), Some(Tag::Int(_)))
            && matches!(fields.get("p"), Some(Tag::Int(_)))
    }

    pub(super) fn read(key: ChunkPos, entry: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = entry else {
            return None;
        };
        let Tag::String(name) = fields.get("i")? else {
            return None;
        };
        let name = name.to_string_lossy();
        if !name.starts_with("minecraft:")
            || !(name == "minecraft:fire"
                || name == "minecraft:sculk_shrieker"
                || name == "minecraft:sculk_catalyst"
                || name == crate::redstone::rail::DETECTOR
                || farming::scheduled_plant(&name)
                || matches!(
                    kind(&name),
                    Kind::Button(_)
                        | Kind::Plate(_)
                        | Kind::Tripwire
                        | Kind::Hook
                        | Kind::Lectern
                        | Kind::Dispenser
                        | Kind::Crafter
                        | Kind::Sensor
                        | Kind::Target
                        | Kind::LightningRod
                        | Kind::Lamp
                        | Kind::Torch
                        | Kind::Repeater
                        | Kind::Comparator
                        | Kind::Observer
                ))
        {
            return None;
        }
        let int = |k: &str| {
            if let Some(Tag::Int(v)) = fields.get(k) {
                Some(*v)
            } else {
                None
            }
        };
        let pos = [int("x")?, int("y")?, int("z")?];
        if chunk(pos) != key || !(-64..320).contains(&pos[1]) {
            return None;
        }
        Some(Self {
            pos,
            name: name.to_string(),
            delay: int("t")?,
            priority: int("p")?.clamp(-3, 3),
            held_grain: None,
        })
    }

    fn supported_grain(&self, registry: &RegistrySnapshot, data: &ChunkData, entry: &Tag) -> bool {
        // Restrict acknowledgements to plain, normal-priority Overworld
        // records. Preserve unknown payloads and indeterminate support.
        let [x, y, z] = self.pos;
        if data.min_section_y() != -4
            || y <= -64
            || !matches!(self.name.as_str(), "minecraft:gravel" | "minecraft:sand")
            || !matches!(entry, Tag::Compound(fields) if fields.len() == 6
                && fields.get("p") == Some(&Tag::Int(0)))
            || !Self::matches(entry, self.pos, &self.name)
        {
            return false;
        }
        let (Some(block), Some(floor)) = (data.block(x, y, z), data.block(x, y - 1, z)) else {
            return false;
        };
        *block.name() == self.name.as_str()
            && registry
                .chunk_metadata(block)
                .is_some_and(|m| !m.has_block_entity && !m.has_fluid)
            && registry
                .chunk_metadata(floor)
                .is_some_and(|m| m.blocks_motion && !m.has_fluid && !m.has_block_entity)
            && !farming::gravity::free(registry, floor)
            && data.bed_space(self.pos)
            && data.bed_space([x, y - 1, z])
    }
}

impl Queue {
    // LevelChunkTicks.unpack assigns negative orders in list order. New
    // requests share the world's increasing counter, even across regions.
    fn ensure_orders(&mut self, count: usize) {
        if self.orders.len() != count {
            self.orders = (-(count as i64)..0).collect();
        }
    }

    // LevelChunkTicks.pack puts pending records first, ahead of all live
    // requests. Their negative orders become live only upon unpacking.
    fn pending_count(&self) -> usize {
        if self.unpacked {
            0
        } else {
            self.orders.partition_point(|&order| order < 0)
        }
    }

    fn finish_grains(
        &mut self,
        registry: &RegistrySnapshot,
        image: &mut Arc<ChunkData>,
        due: &HashMap<i64, &Tick>,
    ) -> io::Result<bool> {
        let entries = image.block_ticks().map_err(io::Error::other)?;
        if entries.len() != self.orders.len() {
            return Ok(false);
        }
        let mut saved = Vec::with_capacity(entries.len());
        for (index, row) in entries.iter().enumerate() {
            let order = self.orders[index];
            if let Some(tick) = due.get(&order)
                && matches!(row, Tag::Compound(fields) if matches!(fields.get("t"),
                    Some(Tag::Int(delay)) if delay.saturating_sub(1) == tick.delay))
                && tick.supported_grain(registry, image, row)
            {
                continue;
            }
            self.orders[saved.len()] = order;
            saved.push(row.clone());
        }
        if saved.len() == entries.len() {
            return Ok(false);
        }
        self.orders.truncate(saved.len());
        if saved.is_empty() {
            self.active = Some(false);
            self.registration = None;
        }
        Arc::make_mut(image).set_block_ticks(saved);
        Ok(true)
    }
}

struct Ready {
    index: usize,
    order: i64,
    tick: Tick,
}

#[derive(Clone, Copy)]
enum Update {
    Preserve,
    Delay(i32),
    Remove,
}

struct Container {
    key: ChunkPos,
    updates: Vec<Update>,
    ready: Vec<Ready>,
    future: bool,
    awaiting_dispatcher: bool,
}

impl Container {
    // LevelTicks compares only the heads of eligible containers. The
    // deadline is already accounted for by each chunk's own drain order.
    fn head(&self) -> (i32, i64) {
        let r = self.ready.last().unwrap();
        (r.tick.priority, r.order)
    }

    fn publish(self, loaded: &mut Loaded, dirty: &Dirty) -> io::Result<()> {
        if self
            .updates
            .iter()
            .all(|update| matches!(update, Update::Preserve))
        {
            return Ok(());
        }
        let mut snapshot = loaded.chunk.write().unwrap();
        let entries = snapshot.block_ticks().map_err(io::Error::other)?;
        let mut saved = Vec::with_capacity(entries.len());
        let mut active = self.awaiting_dispatcher;
        let orders = &mut loaded.circuit.orders;
        for (index, (entry, update)) in entries.iter().zip(self.updates).enumerate() {
            if matches!(update, Update::Remove) {
                continue;
            }
            let mut entry = entry.clone();
            if let Update::Delay(delay) = update {
                let Tag::Compound(fields) = &mut entry else {
                    unreachable!()
                };
                fields.insert("t", Tag::Int(delay));
                active = true;
            }
            orders[saved.len()] = orders[index];
            saved.push(entry);
        }
        orders.truncate(saved.len());
        loaded.circuit.active = Some(active);
        if !active {
            loaded.circuit.registration = None;
        }
        Arc::make_mut(&mut snapshot).set_block_ticks(saved);
        drop(snapshot);
        dirty.mark(self.key, loaded);
        Ok(())
    }
}

impl Simulation {
    // This run is all no-ops, so each owner needs just one compaction pass.
    // No block edit, falling actor, or plugin callback is produced here.
    pub(super) fn finish_grains(&self, chunks: &mut Chunks, ticks: &[Tick]) -> io::Result<()> {
        let mut groups = HashMap::<ChunkPos, HashMap<i64, &Tick>>::new();
        for tick in ticks {
            if let Some(order) = tick.held_grain {
                groups
                    .entry(chunk(tick.pos))
                    .or_default()
                    .insert(order, tick);
            }
        }
        for (key, due) in groups {
            let Some(loaded) = chunks.get_mut(&key) else {
                continue;
            };
            if !self.in_place_java
                || !loaded.copied
                || !loaded.editable
                || loaded.writing.strong_count() != 0
            {
                continue;
            }
            let mut image = loaded.chunk.write().unwrap();
            if loaded
                .circuit
                .finish_grains(&self.registry, &mut image, &due)?
            {
                drop(image);
                self.dirty.mark(key, loaded);
            }
        }
        Ok(())
    }

    // startTickingChunk unpacks in holder transition order. A promotion
    // followed by suspension still starts the saved requests' clocks.
    pub(super) fn activate_blocks(
        &self,
        chunks: &mut Chunks,
        mut activations: Vec<(u64, ChunkPos)>,
    ) -> io::Result<()> {
        activations.sort_unstable();
        for (_, key) in activations {
            let loaded = chunks.clock(key);
            let queue = &mut loaded.circuit;
            if queue.unpacked {
                continue;
            }
            queue.unpacked = true;
            if queue.registration.is_none() {
                let snapshot = loaded.chunk.read().unwrap();
                let saved = snapshot.block_ticks().map_err(io::Error::other)?;
                let active = saved.iter().any(|entry| Tick::read(key, entry).is_some());
                queue.active = Some(active);
                if active {
                    queue.registration = Some(self.next_tick_order.fetch_add(1, Ordering::Relaxed));
                }
            }
        }
        Ok(())
    }
}

impl TickIndex {
    #[cfg(test)]
    pub(super) fn collect(
        &mut self,
        chunks: &mut Chunks,
        dirty: &Dirty,
        keys: Vec<ChunkPos>,
        limit: usize,
    ) -> io::Result<Vec<Tick>> {
        self.collect_for_world(chunks, dirty, keys, limit, None)
    }

    pub(super) fn collect_for_world(
        &mut self,
        chunks: &mut Chunks,
        dirty: &Dirty,
        mut keys: Vec<ChunkPos>,
        limit: usize,
        mounted: Option<(&RegistrySnapshot, &HashSet<ChunkPos>)>,
    ) -> io::Result<Vec<Tick>> {
        self.sync(chunks, |loaded| loaded.circuit.registration);
        keys.sort_by_key(|key| (key.z, key.x));
        let mut containers = HashMap::new();
        let mut eligible = HashMap::new();
        for &key in &keys {
            let dispatcher = mounted
                .and_then(|(registry, blocked)| (!blocked.contains(&key)).then_some(registry));
            if let Some(container) = chunks
                .get_mut(&key)
                .unwrap()
                .advance(key, true, dispatcher)?
            {
                self.add(key);
                if !container.ready.is_empty() {
                    eligible.insert(key, container.head());
                }
                containers.insert(key, container);
            }
        }
        // LevelTicks.tickCheck gates dispatch, not time. An unpacked queue
        // remains registered when a loaded chunk leaves block-ticking range.
        // Avoid scanning the index when every registered queue was advanced.
        if self.len() > containers.len() {
            for key in self.keys() {
                if keys
                    .binary_search_by_key(&(key.z, key.x), |k| (k.z, k.x))
                    .is_ok()
                {
                    continue;
                }
                let loaded = chunks.clock(key);
                if loaded.editable
                    && !loaded.copied
                    && loaded.writing.strong_count() == 0
                    && let Some(container) = loaded.advance(key, false, None)?
                {
                    container.publish(loaded, dirty)?;
                }
            }
        }
        let due = self.drain(eligible, limit, |key| {
            let container = containers.get_mut(&key).unwrap();
            let entry = container.ready.pop().unwrap();
            if entry.tick.held_grain.is_some() {
                // Preserve the exact due entry in case its support changes
                // between collection and the callback's turn.
                container.updates[entry.index] = Update::Preserve;
                container.future = true;
                container.awaiting_dispatcher = true;
            } else {
                container.updates[entry.index] = Update::Remove;
            }
            let next = if !container.ready.is_empty() {
                Next::Due(container.head())
            } else if container.future {
                Next::Future
            } else {
                Next::Empty
            };
            (entry.tick, next)
        });
        for container in containers.into_values() {
            let loaded = chunks.get_mut(&container.key).unwrap();
            container.publish(loaded, dirty)?;
        }
        Ok(due)
    }
}

fn saved_tick([x, y, z]: Pos, name: &str, delay: i32, priority: i32) -> Tag {
    let mut fields = Compound::new();
    fields.insert("i", Tag::String(name.into()));
    for (k, n) in [("x", x), ("y", y), ("z", z), ("t", delay), ("p", priority)] {
        fields.insert(k, Tag::Int(n));
    }
    Tag::Compound(fields)
}

impl ChunkData {
    // A copied column has no active LevelTicks container. Carry the delayed
    // onPlace request on disk, preserving all existing ticks and their order.
    pub(in crate::play::world) fn schedule_copied_fire(
        &mut self,
        pos: Pos,
        delay: u8,
    ) -> io::Result<()> {
        let name = "minecraft:fire";
        if !self
            .block_ticks()
            .map_err(io::Error::other)?
            .iter()
            .any(|entry| Tick::matches(entry, pos, name))
        {
            self.push_block_tick(saved_tick(pos, name, i32::from(delay), 0));
        }
        Ok(())
    }
}

impl Loaded {
    pub(in crate::play::world) fn has_scheduled_tick(
        &self,
        pos: Pos,
        name: &str,
    ) -> io::Result<bool> {
        let snapshot = self.chunk.read().unwrap();
        let entries = snapshot.block_ticks().map_err(io::Error::other)?;
        Ok(entries.iter().any(|entry| Tick::matches(entry, pos, name)))
    }

    pub(in crate::play::world) fn schedule(
        &mut self,
        [x, y, z]: Pos,
        name: &str,
        delay: u8,
        priority: i32,
        simulation: &Simulation,
    ) -> io::Result<()> {
        self.schedule_block([x, y, z], name, i32::from(delay), priority, simulation)
    }

    /// Copy supported pending ticks in source order. The delay in the
    /// palette snapshot is relative to this owner's current redstone time.
    pub(in crate::play::world) fn copy_block_ticks(
        &self,
        mut accept: impl FnMut(Pos, String, i32, i32, i64),
    ) -> io::Result<()> {
        let snapshot = self.chunk.read().unwrap();
        let entries = snapshot.block_ticks().map_err(io::Error::other)?;
        for (index, entry) in entries.iter().enumerate() {
            if let Some(tick) = Tick::read(snapshot.pos(), entry) {
                let order = self
                    .circuit
                    .orders
                    .get(index)
                    .copied()
                    .unwrap_or(index as i64 - entries.len() as i64);
                accept(tick.pos, tick.name, tick.delay, tick.priority, order);
            }
        }
        Ok(())
    }

    pub(in crate::play::world) fn schedule_block(
        &mut self,
        [x, y, z]: Pos,
        name: &str,
        delay: i32,
        priority: i32,
        simulation: &Simulation,
    ) -> io::Result<()> {
        let key = chunk([x, y, z]);
        if let Some(ty) = pending(name)
            && self.circuit.due.contains(&([x, y, z], ty))
        {
            return Ok(());
        }
        let mut snapshot = self.chunk.write().unwrap();
        let saved = snapshot.block_ticks().map_err(io::Error::other)?;
        if saved
            .iter()
            .any(|entry| Tick::matches(entry, [x, y, z], name))
        {
            return Ok(());
        }
        self.circuit.ensure_orders(saved.len());
        let order = simulation.next_tick_order.fetch_add(1, Ordering::Relaxed);
        self.circuit.registration.get_or_insert(order);
        self.circuit.orders.push(order);
        Arc::make_mut(&mut snapshot).push_block_tick(saved_tick([x, y, z], name, delay, priority));
        drop(snapshot);
        self.circuit.active = Some(true);
        simulation.dirty.mark(key, self);
        Ok(())
    }

    fn advance(
        &mut self,
        key: ChunkPos,
        ticking: bool,
        mounted: Option<&RegistrySnapshot>,
    ) -> io::Result<Option<Container>> {
        self.circuit.unpacked |= ticking;
        self.circuit.advance_clock();
        if self.circuit.active == Some(false) {
            return Ok(None);
        }
        let snapshot = self.chunk.read().unwrap();
        let entries = snapshot.block_ticks().map_err(io::Error::other)?;
        let mut ready = Vec::new();
        let mut updates = Vec::new();
        let mut future = false;
        let mut awaiting_dispatcher = false;
        let pending = self.circuit.pending_count();
        for (index, entry) in entries.iter().enumerate().skip(pending) {
            if let Some(mut tick) = Tick::read(key, entry) {
                let mut grain = false;
                if self.copied {
                    // Mounted farm patches cannot dispatch leaf-distance
                    // checks yet. Leave the saved request untouched.
                    if farming::leaf_name(&tick.name) {
                        continue;
                    }
                    grain = matches!(tick.name.as_str(), "minecraft:sand" | "minecraft:gravel");
                    if grain
                        || matches!(
                            tick.name.as_str(),
                            "minecraft:water" | "minecraft:bubble_column"
                        )
                    {
                        let Some(registry) = mounted else {
                            awaiting_dispatcher = true;
                            continue;
                        };
                        if grain && !tick.supported_grain(registry, &snapshot, entry) {
                            continue;
                        }
                    }
                }
                if updates.is_empty() {
                    self.circuit.ensure_orders(entries.len());
                    updates.resize(entries.len(), Update::Preserve);
                }
                tick.delay = tick.delay.saturating_sub(1);
                updates[index] = Update::Delay(tick.delay);
                if ticking && tick.delay <= 0 {
                    if grain {
                        tick.held_grain = Some(self.circuit.orders[index]);
                    }
                    ready.push(Ready {
                        index,
                        order: self.circuit.orders[index],
                        tick,
                    });
                } else {
                    future = true;
                }
            }
        }
        if updates.is_empty() {
            if !awaiting_dispatcher {
                self.circuit.active = Some(false);
                self.circuit.registration = None;
            }
            return Ok(None);
        }
        // ScheduledTick.DRAIN_ORDER, reversed so pop() takes the earliest.
        ready.sort_unstable_by_key(|r| Reverse((r.tick.delay, r.tick.priority, r.order)));
        Ok(Some(Container {
            key,
            updates,
            ready,
            future: future || awaiting_dispatcher,
            awaiting_dispatcher,
        }))
    }
}

#[test]
#[ignore = "requires the 26.3 registry snapshot"]
fn mounted_grain_dispatch_requires_live_support_and_the_same_request() -> io::Result<()> {
    use crate::assets_path::resolve;
    use crate::registry::VANILLA_SNAPSHOT;

    let registry = RegistrySnapshot::load(resolve(VANILLA_SNAPSHOT))?;
    let key = ChunkPos::new(2, 2);
    let at = [39, 64, 40];
    let grain = saved_tick(at, "minecraft:gravel", 1, 0);
    let leaf = saved_tick([41, 64, 40], "minecraft:oak_leaves", 1, 0);
    let mut data = crate::storage::flat_chunk(key);
    data.set_block(39, 64, 40, BlockState::new("minecraft:gravel"))
        .map_err(io::Error::other)?;
    data.set_block(39, 63, 40, BlockState::new("minecraft:stone"))
        .map_err(io::Error::other)?;
    data.set_block_ticks(vec![grain.clone(), leaf.clone()]);
    let mut tick = Tick::read(key, &grain).unwrap();
    assert!(tick.supported_grain(&registry, &data, &grain));
    tick.delay -= 1;
    tick.held_grain = Some(-2);
    let due = HashMap::from([(-2, &tick)]);
    let mut queue = Queue::default();
    queue.ensure_orders(2);
    // Between admission and dispatch the floor may have changed. No
    // falling actor exists for mounts. Keep the exact request and order.
    for (y, name) in [
        (63, "minecraft:air"),
        (63, "minecraft:water"),
        (63, "minecraft:fire"),
        (63, "example:unknown"),
        (64, "minecraft:sand"),
    ] {
        let mut changed = data.clone();
        changed
            .set_block(39, y, 40, BlockState::new(name))
            .map_err(io::Error::other)?;
        let mut image = Arc::new(changed);
        let before = image.clone();
        assert!(!queue.finish_grains(&registry, &mut image, &due)?);
        assert!(Arc::ptr_eq(&before, &image), "{name}");
        assert_eq!(queue.orders, [-2, -1]);
    }
    let mut image = Arc::new(data.clone());
    Arc::make_mut(&mut image)
        .set_block_ticks(vec![saved_tick(at, "minecraft:gravel", 7, 0), leaf.clone()]);
    assert!(!queue.finish_grains(&registry, &mut image, &due)?);
    assert_eq!(queue.orders, [-2, -1]);

    let mut image = Arc::new(data);
    assert!(queue.finish_grains(&registry, &mut image, &due)?);
    assert_eq!(image.block_ticks().unwrap(), &[leaf]);
    assert_eq!(queue.orders, [-1]);
    assert!(!queue.finish_grains(&registry, &mut image, &due)?);
    Ok(())
}
