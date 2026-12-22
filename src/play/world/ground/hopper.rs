//! HopperBlockEntity.suckInItems runs on the block owner. A pickup is
//! ordinary entity removal, without a player collection animation.
use super::*;
use crate::chunk::Hopper;
use crate::registry::CollisionBox;

fn capture(
    chunks: &Chunks,
    owner: &Weak<TickWorld>,
    pos @ [x, _, z]: [i32; 3],
    hopper: &Hopper,
    item: &GroundItem,
    cart: Option<&Boat>,
) -> Option<InventoryPickupEvent> {
    let owner = owner.upgrade()?;
    let mut snapshots = HashMap::with_capacity(2);
    for key in [ChunkPos::new(x >> 4, z >> 4), item.chunk()] {
        if !owner.owns(key) {
            return None;
        }
        let loaded = chunks.get(&key)?;
        if loaded.copied || !loaded.editable || loaded.writing.strong_count() != 0 {
            return None;
        }
        snapshots
            .entry(key)
            .or_insert_with(|| loaded.chunk.read().unwrap().clone());
    }
    Some(InventoryPickupEvent {
        inventory: MoveInventory {
            vehicle: cart.map(BoatInventory::from),
            pos,
            partner: None,
            slots: hopper.slots.to_vec(),
        },
        item: item.clone(),
        chunks: snapshots,
        owner,
    })
}

pub(in crate::play::world) enum Pickup<'a> {
    /// The flag means a supported source was explicitly discarded by
    /// HopperInventorySearchEvent. Only the block's collision matters then.
    Block([i32; 3], bool, i32),
    /// HopperBlock.entityInside considers only this one item entity.
    Contact([i32; 3], i32, i32),
    Cart(&'a Boat, bool),
}

impl Ground {
    pub(in crate::play::world) fn hoppers_paused(&self) -> bool {
        self.pause_hoppers.load(Ordering::Acquire) != 0
    }

    pub(in crate::play::world) fn hopper_contacts(
        &self,
        active: &[[i32; 3]],
        live: &TickWorld,
    ) -> Vec<(ChunkPos, i32, [i32; 3])> {
        if active.is_empty() || self.copied.is_some() || self.hoppers_paused() {
            return Vec::new();
        }
        let cells = {
            let state = self.state.lock().unwrap();
            if state.items.is_empty() {
                return Vec::new();
            }
            let mut cells = BTreeMap::new();
            for &[x, _, z] in active {
                for cx in (x.saturating_sub(1) >> 4)..=(x.saturating_add(1) >> 4) {
                    for cz in (z.saturating_sub(1) >> 4)..=(z.saturating_add(1) >> 4) {
                        let key = ChunkPos::new(cx, cz);
                        if let Some(list) = state.items.get(&key) {
                            cells.entry(key).or_insert_with(|| list.clone());
                        }
                    }
                }
            }
            cells
        };
        if cells.is_empty() {
            return Vec::new();
        }
        let positions = active.iter().copied().collect::<HashSet<_>>();
        let mut contacts = Vec::new();
        for (key, list) in cells {
            if !live.owns(key)
                || !live
                    .tick_readiness(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for item in list.iter().filter(|item| !item.is_removed()) {
                let body = item.bounds();
                let epsilon = f64::from(1.0e-5f32);
                let min = body.min.map(|n| (n + epsilon).floor() as i32);
                let max = body.max.map(|n| (n - epsilon).floor() as i32);
                for z in min[2]..=max[2] {
                    for y in min[1]..=max[1] {
                        for x in min[0]..=max[0] {
                            let pos = [x, y, z];
                            if positions.contains(&pos) {
                                contacts.push((item.id(), key, pos));
                            }
                        }
                    }
                }
            }
        }
        contacts.sort_by_key(|&(id, _, _)| id);
        contacts
            .into_iter()
            .map(|(id, key, pos)| (key, id, pos))
            .collect()
    }

    pub(in crate::play::world) fn inside_hopper(
        &self,
        chunks: &Chunks,
        key: ChunkPos,
        id: i32,
        pos @ [x, y, z]: [i32; 3],
        sim: Option<&mobs::Simulation>,
    ) -> bool {
        // A prior contact during this pass may have consumed a stack, or
        // changed the count exposed to the next plugin callback.
        let item = {
            let state = self.state.lock().unwrap();
            let Some(item) = state.items.get(&key).and_then(|list| {
                list.iter()
                    .find(|item| item.id() == id && !item.is_removed())
            }) else {
                return false;
            };
            item.clone()
        };
        let mouth = item.bounds().max[1] > f64::from(y) + 11. / 16.;
        if let Some(sim) = sim
            && let Some(callback) = &sim.plate_events
        {
            let Some(owner) = sim.owner.upgrade() else {
                return false;
            };
            let cell = ChunkPos::new(x >> 4, z >> 4);
            if !owner.owns(cell) || !owner.owns(key) {
                return false;
            }
            let chunk = chunks[&cell].chunk.read().unwrap().clone();
            if !chunk
                .block(x, y, z)
                .is_some_and(|s| *s.name() == crate::chunk::HOPPER)
                || !callback(crate::play::PlateEvent {
                    entity: crate::play::PlateEntity::Item(Box::new(item)),
                    inside: true,
                    owner,
                    pos,
                    chunk,
                })
            {
                return false;
            }
        }
        mouth
    }

    fn open_above(&self, loaded: &Loaded, [x, y, z]: [i32; 3], discarded: bool) -> bool {
        if y == 319 {
            return true;
        }
        let chunk = loaded.chunk.read().unwrap();
        let Some(block) = chunk.block(x, y + 1, z) else {
            return false;
        };
        // The pinned does_not_block_hoppers tag contains the two beehives.
        let name = block.name();
        if *name == "minecraft:bee_nest" || *name == "minecraft:beehive" {
            return true;
        }
        // A composter supplies a WorldlyContainer without a block entity.
        // Never bypass an unsupported source container by taking loose items.
        self.registry.chunk_metadata(block).is_some_and(|meta| {
            !meta.full_collision
                && (discarded || !meta.has_block_entity && *name != "minecraft:composter")
        })
    }

    #[cfg(test)]
    pub(in crate::play::world) fn pickup_hopper(
        &self,
        chunks: &mut Chunks,
        pos: [i32; 3],
        hopper: &mut Hopper,
        events: Option<(&InventoryPickupEvents, &Weak<TickWorld>)>,
        commit: impl FnOnce(&mut Chunks, &Hopper) -> io::Result<()>,
    ) -> io::Result<bool> {
        self.pickup_area(
            chunks,
            Pickup::Block(pos, false, crate::hopper::TRANSFER),
            hopper,
            events,
            commit,
        )
    }

    pub(in crate::play::world) fn pickup_area(
        &self,
        chunks: &mut Chunks,
        source: Pickup<'_>,
        hopper: &mut Hopper,
        events: Option<(&InventoryPickupEvents, &Weak<TickWorld>)>,
        commit: impl FnOnce(&mut Chunks, &Hopper) -> io::Result<()>,
    ) -> io::Result<bool> {
        self.pickup_with_debits(chunks, source, hopper, events, |chunks, after, _| {
            commit(chunks, after)
        })
    }

    pub(in crate::play::world) fn pickup_with_debits(
        &self,
        chunks: &mut Chunks,
        source: Pickup<'_>,
        hopper: &mut Hopper,
        events: Option<(&InventoryPickupEvents, &Weak<TickWorld>)>,
        commit: impl FnOnce(&mut Chunks, &Hopper, &[([u8; 16], u8)]) -> io::Result<()>,
    ) -> io::Result<bool> {
        let (pos, cart) = match source {
            Pickup::Block(pos, ..) | Pickup::Contact(pos, ..) => (pos, None),
            Pickup::Cart(cart, _) => (cart.pose.pos.map(|n| n.floor() as i32), Some(cart)),
        };
        let [x, _, z] = pos;
        let Some(loaded) = chunks.get(&ChunkPos::new(x >> 4, z >> 4)) else {
            return Ok(false);
        };
        if self.copied.is_some()
            || loaded.copied
            || !loaded.editable
            || loaded.writing.strong_count() != 0
        {
            return Ok(false);
        }
        let mut cells = Vec::new();
        {
            let state = self.state.lock().unwrap();
            if state.items.is_empty() || self.pause_hoppers.load(Ordering::Acquire) != 0 {
                return Ok(false);
            }
            // An item extends 1/8 block either side of its center. Include
            // seam overlaps only within this owner's visible chunk map.
            let range = |n: i32| (n.saturating_sub(1) >> 4)..=(n.saturating_add(1) >> 4);
            for cz in range(z) {
                for cx in range(x) {
                    let cell = ChunkPos::new(cx, cz);
                    if chunks.contains_key(&cell)
                        && let Some(list) = state.items.get(&cell)
                    {
                        cells.push((cell, list.clone(), list.clone()));
                    }
                }
            }
        }
        if cells.is_empty()
            || matches!(source, Pickup::Block(_, discarded, _) if !self.open_above(loaded, pos, discarded))
        {
            return Ok(false);
        }
        let throat = CollisionBox {
            min: [0., 11. / 16., 0.],
            max: [1., 2., 1.],
        };
        let (above, body) = match source {
            Pickup::Block(pos, ..) | Pickup::Contact(pos, ..) => {
                (Some(throat.translated(pos.map(f64::from))), None)
            }
            Pickup::Cart(cart, above) => {
                // MinecartHopper's second search expands horizontally only,
                // even under a solid block. getLevelY includes the half block.
                let [x, y, z] = cart.pose.pos;
                let mut area = cart.body();
                for d in [0, 2] {
                    area.min[d] -= 0.25;
                    area.max[d] += 0.25;
                }
                (
                    above.then(|| throat.translated([x - 0.5, y, z - 0.5])),
                    Some(area),
                )
            }
        };
        let mut candidates = Vec::new();
        for (cell, (_, list, _)) in cells.iter().enumerate() {
            for (index, item) in list.iter().enumerate() {
                // Player pickup delays and target UUIDs do not apply here.
                if item.is_removed()
                    || matches!(source, Pickup::Contact(_, id, _) if item.id() != id)
                {
                    continue;
                }
                for (phase, area) in [above, body].into_iter().enumerate() {
                    if area.is_some_and(|area| area.intersects_entity(&item.bounds())) {
                        candidates.push((phase, pickup::order(item), cell, index));
                    }
                }
            }
        }
        if candidates.is_empty() {
            return Ok(false);
        }
        candidates.sort_unstable();
        let mut staged = hopper.clone();
        let mut removed = None;
        let mut debits = Vec::new();
        for (_, _, cell, index) in candidates {
            let (_, _, after) = &mut cells[cell];
            // No ground or chunk lock spans plugin code. The identity
            // check below rejects stale slices before publishing any debit.
            if let Some((handler, owner)) = events
                && !capture(chunks, owner, pos, &staged, &after[index], cart)
                    .is_some_and(|event| handler(event))
            {
                continue;
            }
            let mut left = after[index].item().cloned();
            let taken = crate::hopper::pickup(&mut staged, &mut left, &self.registry)?;
            if left.as_ref() == after[index].item() {
                continue;
            }
            let entity = &mut Arc::make_mut(after)[index];
            let count = entity.item().unwrap().count - left.as_ref().map_or(0, |item| item.count);
            debits.push((entity.uuid(), count));
            entity.replace_stack(left, &self.registry)?;
            // Java keeps scanning after a partial insertion. It stops
            // and starts the transfer cooldown on the first complete one.
            if taken {
                if let Pickup::Block(_, _, delay) | Pickup::Contact(_, _, delay) = source {
                    staged.cooldown = delay;
                }
                removed = Some(entity.id());
                Arc::make_mut(after).remove(index);
                break;
            }
        }
        cells.retain(|(_, before, after)| !Arc::ptr_eq(before, after));
        if cells.is_empty() {
            return Ok(false);
        }
        let mut state = self.state.lock().unwrap();
        if self.pause_hoppers.load(Ordering::Acquire) != 0
            || cells.iter().any(|(cell, before, _)| {
                !state
                    .items
                    .get(cell)
                    .is_some_and(|current| Arc::ptr_eq(current, before))
            })
        {
            return Ok(false);
        }
        // The caller only publishes its prepared block changes and marks
        // them dirty. Keep ground snapshots out until both sides agree.
        let mut receipts = Vec::new();
        let mut updates = Vec::new();
        for (uuid, count) in debits {
            if let Some(mut parts) = state.durable_items.0.get(&uuid).cloned() {
                DurableItems::take(&mut parts, count, &mut receipts);
                updates.push((uuid, parts));
            }
        }
        commit(chunks, &staged, &receipts)?;
        for (uuid, parts) in updates {
            if parts.is_empty() {
                state.durable_items.0.remove(&uuid);
            } else {
                state.durable_items.0.insert(uuid, parts);
            }
        }
        *hopper = staged;
        for (cell, _, after) in cells {
            if after.is_empty() {
                state.items.remove(&cell);
            } else {
                state.items.insert(cell, after);
            }
        }
        if let Some(id) = removed {
            state.slices.remove(id);
        }
        Ok(true)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn hopper_pickup_on_owner_keeps_partial_stack_and_rolls_back_failed_publish() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let store = world.ground.clone();
    let owner = Arc::downgrade(&world.live);
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let ground = store.get().unwrap();
        let pos = [47, 64, 40];
        let mut hopper = Hopper {
            slots: std::array::from_fn(|_| Some(Item::new("stone", 64).unwrap())),
            cooldown: 0,
        };
        hopper.slots[0].as_mut().unwrap().count = 62;
        // Only the last entity intersects. The first three just touch
        // the lower, upper and eastern faces of the suction box.
        let mut last = 0;
        for (x, y) in [(47.5, 64.4375), (47.5, 66.), (48.125, 65.), (48.0625, 65.)] {
            last = ground.id()?;
            let mut item = GroundItem::new(
                last,
                i128::from(last).to_be_bytes(),
                Item::new("stone", 5)?,
                [x, y, 40.5],
                [0.; 3],
                &ground.registry,
            )?;
            item.set_pickup_delay(40);
            item.set_target(Some([7; 16]));
            ground.publish(vec![item]);
        }
        let initial = hopper.clone();
        let observed = store.clone();
        let called = Arc::new(AtomicBool::new(false));
        let dispatched = called.clone();
        let reject: InventoryPickupEvents = Arc::new(move |event| {
            assert!(!dispatched.swap(true, Ordering::Relaxed));
            assert!(observed.get().unwrap().state.try_lock().is_ok());
            assert_eq!(event.inventory.pos, pos);
            assert_eq!(event.inventory.slots[0].as_ref().unwrap().count, 62);
            assert_eq!(event.item.id(), last);
            assert_eq!(event.item.item().unwrap().count, 5);
            assert_eq!(event.chunks.len(), 2);
            assert!(event.chunks.keys().all(|&key| event.owner.owns(key)));
            false
        });
        assert!(!ground.pickup_hopper(
            chunks,
            pos,
            &mut hopper,
            Some((&reject, &owner)),
            |_, _| panic!("cancelled")
        )?);
        assert_eq!(hopper, initial);
        assert!(called.load(Ordering::Relaxed));
        ground.pause_hoppers.store(1, Ordering::Release);
        assert!(!ground.pickup_hopper(chunks, pos, &mut hopper, None, |_, _| panic!("paused"))?);
        ground.pause_hoppers.store(0, Ordering::Release);
        assert!(
            ground
                .pickup_hopper(chunks, pos, &mut hopper, None, |_, _| Err(invalid("abort")))
                .is_err()
        );
        assert_eq!(hopper, initial);
        assert_eq!(
            ground.snapshot(CENTER, 0).items[&last]
                .item()
                .unwrap()
                .count,
            5
        );
        assert!(ground.pickup_hopper(chunks, pos, &mut hopper, None, |_, _| Ok(()))?);
        assert_eq!(hopper.slots[0].as_ref().unwrap().count, 64);
        assert_eq!(hopper.cooldown, 0);
        let partial = ground.snapshot(CENTER, 0);
        let left = &partial.items[&last];
        assert_eq!(left.item().unwrap().count, 3);
        assert_eq!(left.pickup_delay(), 40);
        assert_eq!(left.target(), Some([7; 16]));
        hopper.slots[0] = None;
        assert!(ground.pickup_hopper(chunks, pos, &mut hopper, None, |_, _| Ok(()))?);
        assert_eq!(hopper.slots[0].as_ref().unwrap().count, 3);
        assert_eq!(hopper.cooldown, 8);
        let after = ground.snapshot(CENTER, 0);
        assert!(!after.items.contains_key(&last));
        assert_eq!(after.items.len(), 3);
        assert!(after.collected.is_empty());
        ground.saved_entities(None, |_, uuid, _| {
            assert_ne!(uuid, left.uuid());
            Ok(())
        })
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn merged_ground_pickups_debit_original_uuids_once() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let ground = Ground::new(
        root.path(),
        registry,
        Default::default(),
        Default::default(),
    );
    let spawn = |id, count| {
        GroundItem::new(
            id,
            [id as u8; 16],
            Item::new("stone", count)?,
            [40., 65., 40.],
            [0.; 3],
            &ground.registry,
        )
    };
    let mut items = [(spawn(1, 3)?, true), (spawn(2, 5)?, false)];
    let mut changes = Vec::new();
    ground.merge_items(
        &mut items,
        &ground.drop_rules(),
        |_| None,
        &mut Vec::new(),
        &mut changes,
    )?;
    assert_eq!(changes.len(), 1);
    assert_eq!(items[1].0.item().unwrap().count, 8);
    let mut saved = DurableItems::default();
    saved.record([1; 16], 3);
    saved.record([2; 16], 5);
    saved.merge(changes[0]);
    assert!(!saved.0.contains_key(&[1; 16]));
    let parts = saved.0.get_mut(&[2; 16]).unwrap();
    let mut receipts = Vec::new();
    DurableItems::take(parts, 4, &mut receipts);
    assert_eq!(receipts, [([1; 16], 3), ([2; 16], 1)]);
    receipts.clear();
    DurableItems::take(parts, 4, &mut receipts);
    assert_eq!(receipts, [([2; 16], 4)]);
    assert!(parts.is_empty());
    Ok(())
}
