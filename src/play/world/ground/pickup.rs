//! Optional callbacks run once per eligible stack on the player's owner.
//! Keep the normal batch pickup path for sessions without a plugin host.
use super::*;

pub(in crate::play) struct Attempt {
    pub cell: ChunkPos,
    pub id: i32,
    pub area: PickupArea,
    pub inventory: Inventory,
    pub selected: usize,
    pub mode: GameMode,
}

// EntityLookup.getEntities walks 32x32 chunk regions in Z/X order, then
// chunks, then ChunkEntitySlices walks vertical sections and insertion order.
// Movement into another section appends to it, even within one chunk.
pub(in crate::play) fn order(item: &GroundItem) -> (i32, i32, i32, i32, i32, u64) {
    let ChunkPos { x, z } = item.chunk();
    (
        z >> 5,
        x >> 5,
        z,
        x,
        slices::section_y(item.pos()),
        item.pickup_order,
    )
}

// Inventory.add can move some items and still return false. Survival's
// final failed insertion leaves the remainder on the ground without a take
// animation. A creative player's infinite materials consume that overflow.
fn pickup(
    item: &mut GroundItem,
    uuid: [u8; 16],
    area: PickupArea,
    inventory: &mut Inventory,
    selected: usize,
    registry: &RegistrySnapshot,
    mode: GameMode,
) -> io::Result<bool> {
    if mode == GameMode::Spectator {
        return Ok(false);
    }
    let taken = item.pickup_in(uuid, area, inventory, selected, registry)?;
    if taken > 0 && !item.is_removed() && mode == GameMode::Creative {
        item.replace_stack(None, registry)?;
    }
    Ok(item.is_removed())
}

impl World {
    #[cfg(test)]
    pub(in crate::play) fn pick_up(
        &self,
        view: &View,
        slot: &roster::Slot,
        area: PickupArea,
        inventory: Inventory,
        selected: usize,
    ) -> io::Result<Inventory> {
        self.pick_up_mode(view, slot, area, inventory, selected, GameMode::Survival)
    }

    pub(in crate::play) fn pick_up_mode(
        &self,
        view: &View,
        slot: &roster::Slot,
        area: PickupArea,
        mut inventory: Inventory,
        selected: usize,
        mode: GameMode,
    ) -> io::Result<Inventory> {
        if selected >= 9 {
            return Err(invalid("invalid item collector"));
        }
        let (id, uuid) = (slot.id, slot.profile_id);
        let center = view.center;
        let mobs = self.mobs.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            // Calculate the complete exchange off-lock. Unrelated owners and
            // snapshot readers should not wait for inventory scans.
            let mut cells = {
                let state = ground.state.lock().unwrap();
                grid(center)
                    .filter(|p| chunks.contains_key(p))
                    .filter_map(|cell| {
                        let list = state.items.get(&cell)?;
                        Some((cell, list.clone(), list.clone()))
                    })
                    .collect::<Vec<_>>()
            };
            let mut candidates = Vec::new();
            for (cell, (_, list, _)) in cells.iter().enumerate() {
                for (index, item) in list.iter().enumerate() {
                    if item.pickup_delay() <= 0 && area.touches(&item.bounds()) {
                        candidates.push((order(item), cell, index));
                    }
                }
            }
            candidates.sort_unstable();
            let mut takes = Vec::new();
            let mut throwers = Vec::new();
            for (_, cell, index) in candidates {
                let item = &mut Arc::make_mut(&mut cells[cell].2)[index];
                let size = item.item().unwrap().count;
                if pickup(
                    item,
                    uuid,
                    area,
                    &mut inventory,
                    selected,
                    &ground.registry,
                    mode,
                )? {
                    takes.push((item.id(), size));
                    if let Some(source) = item.thrower() {
                        throwers.push(source);
                    }
                }
            }
            cells.retain(|(_, before, after)| !Arc::ptr_eq(before, after));
            for (_, _, list) in &mut cells {
                Arc::make_mut(list).retain(|item| !item.is_removed());
            }
            claim.commit(|| {
                let mut state = ground.state.lock().unwrap();
                if !cells.iter().all(|(cell, before, _)| {
                    state
                        .items
                        .get(cell)
                        .is_some_and(|v| Arc::ptr_eq(v, before))
                }) {
                    return Err(invalid("ground changed during pickup"));
                }
                for (cell, _, after) in cells {
                    if after.is_empty() {
                        state.items.remove(&cell);
                    } else {
                        state.items.insert(cell, after);
                    }
                }
                for (item, count) in takes {
                    state.slices.remove(item);
                    state.take(item, id, count);
                }
                Ok(inventory)
            })?;
            if !throwers.is_empty()
                && let Some(sim) = mobs.get()
            {
                sim.allay_pickups(chunks, uuid, &throwers);
            }
            Ok(())
        })
    }

    pub(in crate::play) fn pick_up_controlled(
        &self,
        view: &View,
        slot: &roster::Slot,
        attempt: Attempt,
        provider: &PlayerControls,
    ) -> io::Result<(Inventory, Vec<String>)> {
        let (id, uuid) = (slot.id, slot.profile_id);
        let controls = provider.clone();
        let center = view.center;
        let mobs = self.mobs.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            if !visible(center, attempt.cell) || !chunks.contains_key(&attempt.cell) {
                return claim.respond((attempt.inventory, Vec::new()));
            }
            let Some(sim) = mobs.get() else {
                return ground.collect_one(id, uuid, attempt, &controls, claim);
            };
            ground.collect_with_source(id, uuid, attempt, &controls, claim, |thrower| {
                sim.allay_pickups(chunks, uuid, &[thrower]);
            })
        })
    }
}

impl Ground {
    fn collect_one(
        &self,
        player: i32,
        uuid: [u8; 16],
        attempt: Attempt,
        controls: &PlayerControls,
        claim: &Claim<(Inventory, Vec<String>)>,
    ) -> io::Result<()> {
        self.collect_with_source(player, uuid, attempt, controls, claim, |_| {})
    }

    fn collect_with_source(
        &self,
        player: i32,
        uuid: [u8; 16],
        attempt: Attempt,
        controls: &PlayerControls,
        claim: &Claim<(Inventory, Vec<String>)>,
        on_pickup: impl FnOnce([u8; 16]),
    ) -> io::Result<()> {
        let Attempt {
            cell,
            id,
            area,
            inventory: previous,
            selected,
            mode,
        } = attempt;
        let mut inventory = previous.clone();
        if selected >= 9 {
            return Err(invalid("invalid item collector"));
        }
        let candidate = {
            let state = self.state.lock().unwrap();
            state.items.get(&cell).and_then(|list| {
                list.iter()
                    .find(|item| {
                        item.id() == id && item.pickup_delay() <= 0 && area.touches(&item.bounds())
                    })
                    .cloned()
            })
        };
        let Some(candidate) = candidate else {
            return claim.respond((inventory, Vec::new()));
        };
        let stack = candidate.item().unwrap();
        let original = stack.count;
        let capacity = crate::drops::pickup_capacity(stack, &inventory, &self.registry)?;
        let reply = controls(
            player,
            PlayerControl::PickupItem {
                item: self.item_event_view(&candidate),
                remaining: original - capacity,
            },
        );
        // Stage edits without touching the published item. A failed listener
        // replacement or inventory operation must leave both sides untouched.
        let mut item = candidate.clone();
        item.apply_pickup_edits(reply.ground_pickup);
        let mut taken = false;
        if !reply.cancelled {
            if capacity == 0 {
                if reply.ground_pickup.delay.is_none() {
                    item.set_pickup_delay(-1);
                }
            } else {
                if let Some(stack) = reply.ground_item
                    && item.replace_stack(Some(stack), &self.registry).is_err()
                {
                    return claim.respond((inventory, reply.messages));
                }
                if reply.ground_pickup.delay.is_none() {
                    item.set_pickup_delay(0);
                }
                taken = pickup(
                    &mut item,
                    uuid,
                    area,
                    &mut inventory,
                    selected,
                    &self.registry,
                    mode,
                )?;
            }
        }
        let mut thrower = None;
        let source = item.thrower();
        claim.commit(|| {
            let mut state = self.state.lock().unwrap();
            let Some((list, index)) = state.items.get_mut(&cell).and_then(|list| {
                let index = list.iter().position(|item| item == &candidate)?;
                Some((list, index))
            }) else {
                return Ok((previous, reply.messages));
            };
            if reply.cancelled {
                if item != candidate {
                    Arc::make_mut(list)[index] = item;
                }
                if reply.fly_at_player == Some(true) {
                    state.take(id, player, original);
                }
                return Ok((inventory, reply.messages));
            }
            if item.is_removed() {
                Arc::make_mut(list).remove(index);
                if list.is_empty() {
                    state.items.remove(&cell);
                }
                state.slices.remove(id);
            } else if item != candidate {
                Arc::make_mut(list)[index] = item;
            }
            if taken && reply.fly_at_player != Some(false) {
                state.take(id, player, original);
            }
            if taken {
                thrower = source;
            }
            Ok((inventory, reply.messages))
        })?;
        if let Some(source) = thrower {
            on_pickup(source);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{CollisionBox, VANILLA_SNAPSHOT};

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn pickup_capacity_veto_revalidation_and_partial_animation() {
        let ground = Arc::new(Ground::new(
            Path::new(""),
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()),
            Default::default(),
            Default::default(),
        ));
        let pos = [42.5, 64., 40.5];
        let id = FIRST_ID;
        let diamond = |count| Item::new("diamond", count).unwrap();
        let stack =
            GroundItem::new(id, [1; 16], diamond(8), pos, [0.; 3], &ground.registry).unwrap();
        let cell = stack.chunk();
        ground.publish(vec![stack]);
        let attempt = |inventory, controls: PlayerControls| {
            let claim = Claim::new(None);
            let status = ground.collect_one(
                7,
                [8; 16],
                Attempt {
                    cell,
                    id,
                    area: PickupArea::new(CollisionBox::standing(pos)),
                    inventory,
                    selected: 0,
                    mode: GameMode::Survival,
                },
                &controls,
                &claim,
            );
            claim.finish(status).unwrap().0
        };
        let callback = |expected, cancelled, fly| -> PlayerControls {
            let ground = ground.clone();
            Arc::new(move |_, action| {
                assert!(ground.state.try_lock().is_ok());
                let PlayerControl::PickupItem { item, remaining } = action else {
                    panic!()
                };
                assert_eq!(item.item().unwrap().count, 8);
                assert_eq!(remaining, expected);
                ControlReply {
                    cancelled,
                    fly_at_player: Some(fly),
                    ..Default::default()
                }
            })
        };
        let mut inventory: Inventory = std::array::from_fn(|i| (i < 36).then(|| diamond(64)));
        assert_eq!(
            attempt(inventory.clone(), callback(8, false, true)),
            inventory
        );
        let full = ground.snapshot(cell, 0);
        assert!(full.collected.is_empty());
        assert_eq!(full.items[&id].pickup_delay(), -1);
        inventory[0] = Some(diamond(62));
        inventory[40] = Some(diamond(63));
        assert_eq!(
            attempt(inventory.clone(), callback(5, true, true)),
            inventory
        );
        let veto = ground.snapshot(cell, 0);
        assert_eq!(veto.collected, [(id, 7, 8)]);
        assert_eq!(veto.items, full.items);
        let result = attempt(inventory, callback(5, false, false));
        assert_eq!(result[0], Some(diamond(64)));
        assert_eq!(result[40], Some(diamond(64)));
        let partial = ground.snapshot(cell, veto.sequence);
        assert!(partial.collected.is_empty());
        assert_eq!(partial.items[&id].item(), Some(&diamond(5)));
        assert_eq!(partial.items[&id].pickup_delay(), 0);

        let empty: Inventory = std::array::from_fn(|_| None);
        let stale = ground.clone();
        assert_eq!(
            attempt(
                empty.clone(),
                Arc::new(move |_, _| {
                    stale.state.lock().unwrap().items.remove(&cell);
                    ControlReply::default()
                })
            ),
            empty
        );
        ground.publish(vec![partial.items[&id].clone()]);
        let edited = attempt(
            empty,
            Arc::new(move |_, _| ControlReply {
                ground_item: Some(Item::new("emerald", 3).unwrap()),
                ..Default::default()
            }),
        );
        assert_eq!(edited[0], Some(Item::new("emerald", 3).unwrap()));
        let end = ground.snapshot(cell, veto.sequence);
        assert!(end.items.is_empty());
        assert_eq!(end.collected, [(id, 7, 5)]);
    }
}

#[test]
fn pickup_callback_mutates_native_policy_on_a_cancelled_attempt() -> io::Result<()> {
    let mut registry = crate::registry::terrain_registry(&[]);
    registry.test_items(&[("minecraft:diamond", 64, 0)]);
    let mut ground = Ground::new(
        Path::new(""),
        Arc::new(registry),
        Default::default(),
        Default::default(),
    );
    ground.dimension = crate::level::BuiltinDimension::Nether;
    let pos = [40.5, 64., 40.5];
    let id = FIRST_ID;
    let item = GroundItem::new(id, [1; 16], Item::new("diamond", 1)?, pos, [0.; 3], &ground.registry)?;
    let cell = item.chunk();
    ground.publish(vec![item]);
    let collect = |controls: PlayerControls| {
        let claim = Claim::new(None);
        let result = ground.collect_one(
            7,
            [8; 16],
            Attempt {
                cell, id, area: PickupArea::new(crate::registry::CollisionBox::standing(pos)),
                inventory: std::array::from_fn(|_| None), selected: 0, mode: GameMode::Survival,
            },
            &controls,
            &claim,
        );
        claim.finish(result)
    };
    let (inventory, _) = collect(Arc::new(|_, event| {
        let PlayerControl::PickupItem { item, .. } = event else { panic!("expected pickup") };
        assert_eq!(item.event_dimension(), Some(crate::level::BuiltinDimension::Nether));
        ControlReply {
            cancelled: true,
            ground_pickup: crate::drops::PickupEdits {
                delay: Some(i16::MAX),
                owner: Some(Some([8; 16])),
                thrower: Some(Some([9; 16])),
                mobs: Some(false),
            },
            ..Default::default()
        }
    }))?;
    assert!(inventory.iter().all(Option::is_none));
    let item = ground.state.lock().unwrap().items[&cell][0].clone();
    assert_eq!(item.pickup_delay(), i16::MAX);
    assert_eq!(item.target(), Some([8; 16]));
    assert_eq!(item.thrower(), Some([9; 16]));
    assert!(!item.can_mob_pickup());
    assert!(!ground.villager_take(&item, 30, None)?);
    let (inventory, _) = collect(Arc::new(|_, _| panic!("pickup disabled")))?;
    assert!(inventory.iter().all(Option::is_none));
    Ok(())
}
