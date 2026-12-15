//! AbstractArrow.playerTouch. A recovery request shares the normal player
//! inventory claim. Only the winning owner may commit the take animation.
use super::*;
use crate::drops;
use crate::menu::Inventory;
use crate::physics::PickupArea;
use crate::play::ArrowPickupEvent;

fn candidate(flight: &thrown::Flight, area: PickupArea, creative: bool, uuid: [u8; 16]) -> bool {
    let shot = &flight.shot;
    let Projectile::Arrow(arrow) = shot.kind else {
        return false;
    };
    (arrow.embedded || arrow.returning)
        && (!arrow.trident || flight.shooter == uuid)
        && arrow.shake == 0
        && (arrow.pickup == 1 || arrow.pickup == 2 && creative)
        && flight.can_push(|_| true)
        && area.touches(&shot.body())
}

impl World {
    pub(in crate::play) fn pickup_arrows(
        &self,
        view: &View,
        slot: &roster::Slot,
        area: PickupArea,
        inventory: &Inventory,
        selected: usize,
        creative: bool,
    ) -> io::Result<Option<Inventory>> {
        let Some(sim) = self.mobs.get() else {
            return Ok(None);
        };
        let center = view.center;
        let uuid = slot.profile_id;
        let ready = |group: &Arc<Vec<thrown::Flight>>| {
            group.iter().any(|f| candidate(f, area, creative, uuid))
        };
        {
            let groups = sim.shots.lock().unwrap();
            if groups.is_empty() || !grid(center).any(|key| groups.get(&key).is_some_and(ready)) {
                return Ok(None);
            }
        }
        let live = self.live.clone();
        let residents = self.mobs.clone();
        let actor = slot.id;
        let mut inventory = inventory.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = residents.get() else {
                return claim.respond(None);
            };
            let mut groups = {
                let shots = sim.shots.lock().unwrap();
                grid(center)
                    .filter_map(|key| {
                        let group = shots.get(&key)?;
                        let cell = chunks.get(&key)?;
                        (live.owns(key)
                            && cell.editable
                            && !cell.copied
                            && group.iter().any(|f| candidate(f, area, creative, uuid)))
                        .then(|| (key, group.clone(), group.clone()))
                    })
                    .collect::<Vec<_>>()
            };
            let mut candidates = Vec::new();
            for (cell, (key, _, group)) in groups.iter().enumerate() {
                for (index, flight) in group.iter().enumerate() {
                    if candidate(flight, area, creative, uuid) {
                        let section = (flight.shot.pose.pos[1].floor() as i32) >> 4;
                        candidates
                            .push(((key.z >> 5, key.x >> 5, key.z, key.x, section, index), cell));
                    }
                }
            }
            candidates.sort_unstable();
            for ((_, _, _, _, _, index), cell) in candidates {
                let (key, _, after) = &mut groups[cell];
                let flight = &after[index];
                let shot = &flight.shot;
                let Projectile::Arrow(arrow) = shot.kind else {
                    unreachable!()
                };
                if arrow.pickup == 1 {
                    let mut reward = shot.item.clone();
                    if let Some(hook) = &sim.arrow_pickup_events
                        && drops::pickup_capacity(&reward, &inventory, &sim.registry)? > 0
                    {
                        let mut dropped = ground
                            .prepare(
                                chunks,
                                ground::Source::Mob(shot.pose.pos),
                                vec![reward.clone()],
                            )?
                            .pop()
                            .ok_or_else(|| invalid("missing arrow pickup item"))?;
                        dropped.set_pickup_delay(0);
                        let mut source = ArrowSource::player(shot, flight.shooter);
                        source.owner = sim
                            .players
                            .shot_owners()
                            .get(&flight.shooter)
                            .copied()
                            .unwrap_or(0);
                        let chunk = chunks[&*key].chunk.read().unwrap().clone();
                        let Some(stack) = hook(ArrowPickupEvent {
                            arrow: source,
                            actor,
                            chunk,
                            owner: live.clone(),
                            dropped: Box::new(dropped),
                        }) else {
                            continue;
                        };
                        if !crate::menu::supported_with_registry(&stack, &sim.registry)
                            || stack.count == 0
                            || drops::stack_limit(&stack, &sim.registry).is_err()
                        {
                            continue;
                        }
                        reward = stack;
                    }
                    // A plugin replacement may be larger than a single arrow.
                    // Commit only an exchange that accounts for the whole stack.
                    if drops::pickup_capacity(&reward, &inventory, &sim.registry)? < reward.count {
                        if !creative || reward.count != 1 {
                            continue;
                        }
                    } else if drops::give(&reward, &mut inventory, selected, &sim.registry)? != 0 {
                        return Err(invalid("arrow inventory capacity changed"));
                    }
                }
                // A terminal sample is visible to each existing tracker once.
                // Like a hit, it is excluded from the durable projectile list.
                Arc::make_mut(after)[index].shot.hit = Some(Hit::Entity(actor));
            }
            groups.retain(|(_, before, after)| !Arc::ptr_eq(before, after));
            if groups.is_empty() {
                return claim.respond(None);
            }
            claim.commit(|| {
                let _publication = sim.rewards.read().unwrap();
                let mut shots = sim.shots.lock().unwrap();
                if !groups.iter().all(|(key, before, _)| {
                    shots
                        .get(key)
                        .is_some_and(|current| Arc::ptr_eq(current, before))
                }) {
                    return Ok(None);
                }
                for (key, _, after) in groups {
                    shots.insert(key, after);
                }
                Ok(Some(inventory))
            })
        })
    }
}
