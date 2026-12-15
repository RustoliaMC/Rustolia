//! WorkAtComposter runs after making bread, even when no bread was made.
//! Each attempt sees the last committed item count and composter level.
use super::*;
use crate::hopper::compost::{level, state};
use crate::play::world::composter::{self, Actor};

pub(super) fn work(ctx: &mut Context<'_>, mob: &mut Mob, job @ [x, y, z]: Pos) -> io::Result<()> {
    let cell = key(job);
    let Some(mut current) = ctx.chunks[&cell]
        .chunk
        .read()
        .unwrap()
        .block(x, y, z)
        .and_then(level)
    else {
        return Ok(());
    };
    if current == 8 {
        let Some(next) = transfer(ctx, mob, job, current, None)? else {
            return Ok(());
        };
        current = next;
    }
    let initial = current;
    let mut budget = 20;
    let mut seen = [0; 2];
    'slots: for slot in (0..mob.villager.inventory.len()).rev() {
        if current >= 7 || budget == 0 {
            break;
        }
        let Some(stack) = &mob.villager.inventory[slot] else {
            continue;
        };
        let crop = match stack.id.as_str() {
            "minecraft:wheat_seeds" => 0,
            "minecraft:beetroot_seeds" => 1,
            _ => continue,
        };
        let count = i32::from(stack.count);
        seen[crop] += count;
        let attempts = (seen[crop] - 10).clamp(0, count).min(budget);
        budget -= attempts;
        for _ in 0..attempts {
            let Some(next) = transfer(ctx, mob, job, current, Some(slot))? else {
                return Ok(());
            };
            current = next;
            if current == 7 {
                break 'slots;
            }
        }
    }
    ctx.chunks[&cell]
        .effects
        .level_event_data(job, 1500, u32::from(initial != current));
    Ok(())
}

fn transfer(
    ctx: &mut Context<'_>,
    mob: &mut Mob,
    pos @ [x, y, z]: Pos,
    old: u8,
    slot: Option<usize>,
) -> io::Result<Option<u8>> {
    let cell = key(pos);
    if !ctx.writable(cell) {
        return Ok(None);
    }
    let sim = ctx.sim;
    let snapshot = ctx.chunks[&cell].chunk.read().unwrap().clone();
    if snapshot.block(x, y, z).and_then(level) != Some(old) {
        return Ok(None);
    }
    let actor = Actor::Villager(mob.id, hit(mob));
    let mut inventory = mob.villager.inventory.clone();
    let (next, drops) = if let Some(slot) = slot {
        let Some(stack) = inventory[slot].as_mut() else {
            return Ok(None);
        };
        let Some(n) = composter::layer(Some(sim), &snapshot, pos, old, stack, Some(&actor))? else {
            return Ok(Some(old));
        };
        stack.count -= 1;
        if stack.count == 0 {
            inventory[slot] = None;
        }
        (n, Vec::new())
    } else {
        if !actor.approves(sim, &snapshot, pos, old, 0) {
            return Ok(Some(old));
        }
        (0, composter::extract(ctx.ground, ctx.chunks, pos)?)
    };
    let mut data = snapshot.clone();
    if old != next {
        Arc::make_mut(&mut data)
            .set_block(x, y, z, state(next))
            .map_err(io::Error::other)?;
    }
    let loaded = ctx.chunks.get_mut(&cell).unwrap();
    if !commit(sim, mob, inventory.clone(), || {
        let mut current = loaded.chunk.write().unwrap();
        if loaded.writing.strong_count() != 0 || !Arc::ptr_eq(&current, &snapshot) {
            return Ok(false);
        }
        *current = data;
        if !drops.is_empty() {
            ctx.ground.publish(drops);
        }
        Ok(true)
    })? {
        return Ok(None);
    }
    mob.villager.inventory = inventory;
    if next != old {
        sim.dirty.mark(cell, loaded);
        let before = state(old);
        loaded.broadcast(pos, &before, &state(next), false);
        if old == 8 {
            composter::sound(
                loaded,
                &sim.registry,
                pos,
                "minecraft:block.composter.empty",
            );
        }
        if let Some(circuit) = sim.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.notify(ctx.chunks, ctx.ground, pos, sim.registry.block_id(&before))?;
            power.villager_compost(ctx.chunks, sim, pos, mob.id, hit(mob));
        }
    }
    Ok(Some(next))
}
