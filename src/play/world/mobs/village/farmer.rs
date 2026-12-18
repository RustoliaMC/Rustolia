//! HarvestFarmland and the farmer's SecondaryPoiSensor. Search on the
//! terrain snapshot, then inspect the actual block again on the region
//! owner. A successful harvest can only be replanted on a subsequent tick.
use super::*;
use crate::play::{EntityChangeBlockEvent, EntityChangeSource};

pub(super) const FARMER: &str = "minecraft:farmer";

fn ripe(state: &crate::registry::BlockState) -> bool {
    let last = match state.name.as_str() {
        "minecraft:wheat" | "minecraft:potatoes" | "minecraft:carrots" => "7",
        "minecraft:beetroots" => "3",
        // TorchflowerCropBlock.getMaxAge returns 2. Its age property
        // stops at 1 and the final growth step replaces it with a flower.
        _ => return false,
    };
    state.pairs().any(|(k, v)| k == "age" && v == last)
}

fn growth(state: &crate::registry::BlockState) -> Option<(u8, u8)> {
    let max = match state.name.as_str() {
        "minecraft:wheat" | "minecraft:potatoes" | "minecraft:carrots" => 7,
        "minecraft:beetroots" => 3,
        "minecraft:torchflower_crop" => 2,
        _ => return None,
    };
    let age = state
        .pairs()
        .find(|(key, _)| *key == "age")?
        .1
        .parse::<u8>()
        .ok()?;
    (age < max).then_some((age, max))
}

fn fertilized(state: &crate::registry::BlockState, increase: u8) -> Option<BlockState> {
    let (age, max) = growth(state)?;
    let age = age.saturating_add(increase).min(max);
    if state.name == "minecraft:torchflower_crop" && age == max {
        return Some(BlockState::new("minecraft:torchflower"));
    }
    Some(BlockState::new(state.name.as_str()).with_property("age", age.to_string()))
}

fn bone_meal(slot: &Option<crate::player_data::Item>) -> bool {
    slot.as_ref()
        .is_some_and(|item| item.id == "minecraft:bone_meal" && item.count > 0)
}

fn consume_meal(slot: &mut Option<crate::player_data::Item>) {
    if let Some(stack) = slot {
        stack.count -= 1;
        if stack.count == 0 {
            *slot = None;
        }
    }
}

fn choose(positions: &[Pos]) -> io::Result<Option<Pos>> {
    if positions.is_empty() {
        return Ok(None);
    }
    farming::precipitation::with_level_random(|rng| {
        Ok(Some(
            positions[rng.next_bounded(positions.len() as i32) as usize],
        ))
    })
}

pub(super) fn goal(
    now: i64,
    sim: &Simulation,
    block: &Read<'_>,
    mob: &mut Mob,
    job: Pos,
) -> io::Result<Option<Pos>> {
    if mob.villager.profession != FARMER || !sim.clock.rules().mob_griefing {
        return Ok(None);
    }
    let has_meal = mob.villager.inventory.iter().any(bone_meal);
    let plan = mob.villager.ai.plan();
    let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
    let state = |[x, y, z]: Pos| sim.registry.block_state(block(x, y, z)?);
    let valid = |pos @ [a, b, c]: Pos| {
        state(pos).is_some_and(|s| {
            ripe(s)
                || has_meal
                    && growth(s).is_some()
                    && state([a, b - 1, c]).is_some_and(|s| s.name == "minecraft:farmland")
                || matches!(
                    s.name.as_str(),
                    "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
                ) && state([a, b - 1, c]).is_some_and(|s| s.name == "minecraft:farmland")
        })
    };
    if let Some(plot) = plan.plot {
        if now > plan.farm_until {
            plan.plot = None;
            plan.farm_next = now + 40;
        } else if valid(plot)
            || (distance(mob.pose.pos, plot) >= 1.
                && state([plot[0], plot[1] - 1, plot[2]])
                    .is_some_and(|s| s.name == "minecraft:farmland"))
        {
            return Ok(Some(plot));
        } else {
            // An immature crop leaves the candidate list. Give the
            // villager time to walk to the next target before working it.
            plan.plot = None;
            plan.farm_next = now + 20;
        }
    }
    if now <= plan.farm_next {
        return Ok(None);
    }
    let mut nearby = Vec::new();
    for a in x - 1..=x + 1 {
        for b in y - 1..=y + 1 {
            for c in z - 1..=z + 1 {
                if valid([a, b, c]) {
                    nearby.push([a, b, c]);
                }
            }
        }
    }
    let mut target = choose(&nearby)?;
    if target.is_none() && now > plan.stroll_next && distance(mob.pose.pos, job) < 36. {
        // StrollToPoiList: secondary job sites are farmland within four
        // columns and two blocks vertically. Navigate to the cell above.
        plan.stroll_next = now + 100;
        for a in x - 4..=x + 4 {
            for b in y - 2..=y + 2 {
                for c in z - 4..=z + 4 {
                    if state([a, b, c]).is_some_and(|s| s.name == "minecraft:farmland") {
                        nearby.push([a, b + 1, c]);
                    }
                }
            }
        }
        target = choose(&nearby)?;
    }
    plan.plot = target;
    plan.farm_until = now + 60;
    if target.is_none() {
        plan.farm_next = now + 39;
    }
    Ok(target)
}

pub(super) fn work(ctx: &mut food::Context<'_>, mob: &Mob, pos @ [x, y, z]: Pos) -> io::Result<()> {
    let sim = ctx.sim;
    let cell = key(pos);
    if mob.villager.profession != FARMER
        || distance(mob.pose.pos, pos) >= 1.
        || !ctx.writable(cell)
        || !sim.clock.rules().mob_griefing
    {
        return Ok(());
    }
    let chunk = ctx.chunks[&cell].chunk.read().unwrap().clone();
    let Some(old) = chunk.block(x, y, z) else {
        return Ok(());
    };
    let Some(before) = sim.registry.block_id(old) else {
        return Ok(());
    };
    if !chunk.bed_space(pos) {
        return Ok(());
    }
    let approved = |new: &BlockState| {
        if sim.registry.block_id(new).is_none() {
            return false;
        }
        let Some(handler) = &sim.entity_change_block_events else {
            return true;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        handler(EntityChangeBlockEvent {
            default_cancelled: false,
            source: EntityChangeSource::Mob(mob.id, food::hit(mob)),
            pos,
            old: old.clone(),
            new: new.clone(),
            chunk: chunk.clone(),
            owner,
        })
    };
    let mut slots = mob.villager.inventory.clone();
    let mut drops = Vec::new();
    let harvest = sim.registry.block_state(before).is_some_and(ripe);
    let mut fertilize = false;
    let new = if harvest {
        let air = BlockState::new("minecraft:air");
        if !approved(&air) {
            return Ok(());
        }
        if sim.clock.rules().block_drops {
            let Some(tables) = &sim.loot else {
                return Ok(());
            };
            let Some(items) =
                tables.drops_with_random(&sim.registry, old, None, &mut reward_random()?)
            else {
                return Ok(());
            };
            drops = ctx
                .ground
                .prepare(ctx.chunks, ground::Source::Block(pos), items)?;
        }
        air
    } else if sim.registry.is_air(old)
        && chunk
            .block(x, y - 1, z)
            .is_some_and(|s| *s.name() == "minecraft:farmland")
    {
        let mut planting = None;
        for slot in &mut slots {
            let Some(seed) = slot else { continue };
            let Some(crop) = Villager::crop(seed) else {
                continue;
            };
            let Some(state) = sim
                .registry
                .default_block_state(crop)
                .and_then(|id| sim.registry.block_state(id))
            else {
                continue;
            };
            let plant = state
                .pairs()
                .fold(BlockState::new(crop), |s, (k, v)| s.with_property(k, v));
            if approved(&plant) {
                seed.count -= 1;
                if seed.count == 0 {
                    *slot = None;
                }
                planting = Some(plant);
                break;
            }
        }
        let Some(planting) = planting else {
            return Ok(());
        };
        planting
    } else if let Some(state) = sim
        .registry
        .block_state(before)
        .filter(|s| growth(s).is_some())
        && chunk
            .block(x, y - 1, z)
            .is_some_and(|s| *s.name() == "minecraft:farmland")
        && let Some(slot) = slots.iter_mut().find(|slot| bone_meal(slot))
    {
        let increase = match state.name.as_str() {
            "minecraft:torchflower_crop" | "minecraft:beetroots" => 1,
            _ => {
                farming::precipitation::with_level_random(|rng| Ok(2 + rng.next_bounded(4) as u8))?
            }
        };
        let new = fertilized(state, increase).unwrap();
        if !approved(&new) {
            return Ok(());
        }
        consume_meal(slot);
        fertilize = true;
        new
    } else {
        return Ok(());
    };
    let mut changed = chunk.clone();
    Arc::make_mut(&mut changed)
        .set_block(x, y, z, new.clone())
        .map_err(io::Error::other)?;
    let loaded = ctx.chunks.get_mut(&cell).unwrap();
    if !food::commit(sim, mob, slots, || {
        let mut current = loaded.chunk.write().unwrap();
        if loaded.writing.strong_count() != 0 || !Arc::ptr_eq(&current, &chunk) {
            return Ok(false);
        }
        *current = changed;
        if !drops.is_empty() {
            ctx.ground.publish(drops);
        }
        Ok(true)
    })? {
        return Ok(());
    }
    if fertilize
        && let Some(group) = sim
            .state
            .lock()
            .unwrap()
            .by_chunk
            .get_mut(&mob.pose.chunk())
        && let Some(current) = Arc::make_mut(group)
            .iter_mut()
            .find(|m| m.id == mob.id && m.uuid == mob.uuid)
    {
        let plan = current.villager.ai.plan();
        plan.plot = None;
        plan.farm_next = sim.clock.game_time().saturating_add(39);
    }
    sim.dirty.mark(cell, loaded);
    if harvest {
        loaded.effects.level_event_data(pos, 2001, before);
    } else if fertilize {
        loaded.effects.level_event_data(pos, 1505, 15);
    }
    loaded.broadcast(pos, old, &new, false);
    if let Some(circuit) = sim.circuit.upgrade()
        && let Some(power) = circuit.get()
    {
        power.notify(ctx.chunks, ctx.ground, pos, Some(before))?;
    }
    if let Some(flow) = ctx.flow {
        flow.notify(ctx.chunks, ctx.ground, pos)?;
    }
    if !harvest && !fertilize {
        sim.play_sound(
            "minecraft:item.crop.plant",
            crate::protocol::sound::BLOCKS,
            pos.map(f64::from),
            1.,
            1.,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bone_meal_spends_one_item_per_application() -> io::Result<()> {
        let mut slot = Some(crate::player_data::Item::new("minecraft:bone_meal", 2)?);
        assert!(bone_meal(&slot));
        consume_meal(&mut slot);
        assert_eq!(slot.as_ref().map(|item| item.count), Some(1));
        consume_meal(&mut slot);
        assert_eq!(slot, None);
        Ok(())
    }

    #[test]
    fn bone_meal_advances_only_immature_crops() {
        let crop = |name: &str, age: &str| crate::registry::BlockState {
            name: name.into(),
            properties: vec![("age".into(), age.into())],
        };
        assert_eq!(
            fertilized(&crop("minecraft:wheat", "6"), 4),
            Some(BlockState::new("minecraft:wheat").with_property("age", "7"))
        );
        assert_eq!(fertilized(&crop("minecraft:wheat", "7"), 4), None);
        assert_eq!(fertilized(&crop("minecraft:cactus", "0"), 4), None);
        assert_eq!(
            fertilized(&crop("minecraft:torchflower_crop", "1"), 1),
            Some(BlockState::new("minecraft:torchflower"))
        );
    }
}
