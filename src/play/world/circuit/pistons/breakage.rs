//! PistonBaseBlock.moveBlocks runs Block.dropResources for each block
//! in reverse destruction order. The loot event precedes the block
//! entity's preRemoveSideEffects, which ejects a pot's contents separately.
use super::*;
use crate::chunk::Pot;
use crate::drops::GroundItem;
use crate::experience::OrbOrigin;

// PistonBaseBlock lists only directly pushed and popped blocks. A bed or
// double plant's remaining half fails updateShape when the moving state is
// installed. Pin that half now, including a possible cross-chunk bed, but
// keep it out of the piston event and BlockBreakBlockEvent.
pub(super) fn partners(
    power: &Simulation,
    chunks: &Chunks,
    plan: &Plan,
) -> Result<Vec<(Pos, BlockState)>, Obstacle> {
    let mut result = Vec::new();
    for &pos in &plan.broken {
        let state = power.state(power.read(chunks, pos).ok_or(Obstacle::Unavailable)?);
        let column = |p| {
            chunks
                .get(&chunk(p))
                .map(|c| c.chunk.read().unwrap().clone())
                .ok_or(Obstacle::Unavailable)
        };
        let (other, replacement) = if let Some(bed) = crate::chunk::Bed::from_half(pos, &state) {
            let at @ [x, y, z] = bed.partner(pos).ok_or(Obstacle::Blocked)?;
            let neighbor = column(at)?;
            if !neighbor.block(x, y, z).is_some_and(|s| bed.matches(at, s)) {
                continue;
            }
            if !neighbor.bed_space(at) {
                return Err(Obstacle::Blocked);
            }
            (at, BlockState::new("minecraft:air"))
        } else if let Some(pair) = farming::plant_partner(column(pos)?.as_ref(), pos, &state) {
            pair
        } else {
            continue;
        };
        if !plan.broken.contains(&other) {
            result.push((other, replacement));
        }
    }
    Ok(result)
}

#[derive(Default)]
pub(super) struct Broken {
    drops: Vec<GroundItem>,
    experience: Vec<([f64; 3], i32, OrbOrigin)>,
    pots: Vec<(Pos, Pot)>,
    popped: Vec<Pos>,
}

impl Broken {
    pub(super) fn stage(
        &mut self,
        ctx: &Context<'_>,
        chunks: &Chunks,
        staged: &mut HashMap<ChunkPos, Arc<ChunkData>>,
        piston: Pos,
        pos: Pos,
        state: &BlockState,
    ) -> io::Result<bool> {
        let registry = &ctx.sim.registry;
        let callback = ctx.sim.piston_break_events.as_ref();
        let originals = callback.map(|_| staged.clone());
        let Some(column) = staged.get_mut(&chunk(pos)) else {
            return Ok(false);
        };
        let mut special = None;
        if let Some((other, _)) = farming::plant_partner(column, pos, state)
            && !self.popped.contains(&other)
        {
            special = farming::seed_drops(state, None, &mut reward_random()?)?;
        }
        if registry
            .chunk_metadata(state)
            .is_none_or(|m| m.has_block_entity)
        {
            let data = Arc::make_mut(column);
            if crate::chunk::skull(state) {
                special = Some(vec![data.remove_skull(pos)?]);
            } else if *state.name() == crate::chunk::DAYLIGHT {
                data.remove_music(pos)?;
            } else if *state.name() == "minecraft:comparator" {
                data.remove_comparator(pos)?;
            } else if *state.name() == "minecraft:bell" {
                data.remove_bell(pos)?;
            } else if crate::chunk::brush::is_brushable(state) {
                data.remove_brushable(pos)?;
            } else if *state.name() == crate::chunk::pot::ID {
                let pot = data.remove_pot(pos, registry)?;
                special =
                    Some(pot.harvest(state.property("cracked").is_some_and(|v| *v == "true"))?);
                self.pots.push((pos, pot));
            } else if Item::shulker_box_id(&state.name().to_string_lossy()) {
                let harvest = crate::play::events::Action::Harvest(None);
                let Some((item, _)) = shulker::remove(
                    data,
                    pos,
                    state,
                    Some(&harvest),
                    registry,
                    &ctx.sim.treasure,
                    false,
                )?
                else {
                    return Ok(false);
                };
                special = Some(vec![item]);
            } else {
                return Ok(false);
            }
        }
        if !column.bed_space(pos) {
            return Ok(false);
        }
        // Block.getDrops supplies ItemStack.EMPTY without a mining tool
        // suitability test. A popped block can still yield its item.
        let (mut items, mut xp) = if let Some(items) = special {
            (items, 0)
        } else if let Some(table) = &ctx.sim.loot {
            table
                .destroyed(
                    registry,
                    state,
                    &mut reward_random()?,
                    &mut reward_random()?,
                )
                .unwrap_or_default()
        } else {
            (Vec::new(), 0)
        };
        if let (Some(callback), Some(mut originals)) = (callback, originals) {
            let Some(owner) = ctx.sim.owner.upgrade() else {
                return Ok(false);
            };
            // Prior removals are already air to the next listener, while
            // the final edit list still needs the original palette states.
            for &at in &self.popped {
                let [x, y, z] = at;
                let prior = originals.get_mut(&chunk(at)).unwrap();
                Arc::make_mut(prior)
                    .set_block(x, y, z, BlockState::new("minecraft:air"))
                    .map_err(io::Error::other)?;
            }
            let Some((changed, amount)) = callback(crate::play::PistonBreakEvent {
                owner,
                pos,
                piston,
                chunks: originals,
                drops: items,
                experience: xp,
            }) else {
                return Ok(false);
            };
            if changed.iter().any(|i| {
                i.map_post_processing().is_some() || crate::drops::stack_limit(i, registry).is_err()
            }) {
                return Ok(false);
            }
            items = changed;
            xp = amount;
        }
        if ctx.sim.clock.rules().block_drops {
            self.drops.extend(
                ctx.ground
                    .prepare(chunks, ground::Source::Block(pos), items)?,
            );
            if xp > 0 {
                self.experience.push((
                    pos.map(|n| f64::from(n) + 0.5),
                    xp,
                    OrbOrigin::BlockBreak(None),
                ));
            }
        }
        self.popped.push(pos);
        Ok(true)
    }

    // Level.destroyBlock from the neighbour shape is an independent drop
    // with an empty tool. Only the head carries the bed item.
    pub(super) fn shape_drop(
        &mut self,
        ctx: &Context<'_>,
        chunks: &Chunks,
        pos: Pos,
        state: &BlockState,
    ) -> io::Result<()> {
        if ctx.sim.clock.rules().block_drops
            && let Some(table) = &ctx.sim.loot
            && let Some((items, _)) = table.destroyed(
                &ctx.sim.registry,
                state,
                &mut reward_random()?,
                &mut reward_random()?,
            )
        {
            self.drops.extend(
                ctx.ground
                    .prepare(chunks, ground::Source::Block(pos), items)?,
            );
        }
        Ok(())
    }

    // Resolve deferred loot only once the full destination set and all
    // moving block entities have been accepted. No menu can see a half move.
    pub(super) fn finish(
        mut self,
        ctx: &Context<'_>,
        chunks: &Chunks,
    ) -> io::Result<Option<Vec<GroundItem>>> {
        for (pos, mut pot) in self.pots {
            if pot.roll.is_some() {
                let Some(treasure) = &ctx.ground.treasure else {
                    return Ok(None);
                };
                let Some(loaded) = chunks.get(&chunk(pos)) else {
                    return Ok(None);
                };
                let snapshot = loaded.chunk.read().unwrap().clone();
                treasure.unpack_pot(&mut pot, &snapshot, pos, &ctx.sim.registry)?;
            }
            self.drops
                .extend(farming::precipitation::with_level_random(|random| {
                    ctx.ground
                        .scatter_contents(chunks, pos.map(f64::from), &[pot.item], random)
                })?);
        }
        if !self.experience.is_empty() {
            ctx.ground.award_many(chunks, &self.experience)?;
        }
        Ok(Some(self.drops))
    }
}

impl Simulation {
    // A broken moving head only releases its own matching extended base.
    // The motion pass has checked the owner's access to both halves.
    pub(super) fn break_extended_base(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos @ [x, y, z]: Pos,
    ) -> io::Result<()> {
        let Some(before) = self.read(chunks, pos) else {
            return Ok(());
        };
        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
        let air = BlockState::new("minecraft:air");
        let old = {
            let mut data = loaded.chunk.write().unwrap();
            if !data.bed_space(pos) {
                return Ok(());
            }
            Arc::make_mut(&mut data)
                .set_block(x, y, z, air.clone())
                .map_err(io::Error::other)?
        };
        loaded.publish(pos, &old, &air);
        loaded.effects.level_event_data(pos, 2001, before);
        self.dirty.mark(chunk(pos), loaded);
        self.notify(chunks, ground, pos, Some(before))?;
        if let Some(flow) = self.liquid.upgrade()
            && let Some(flow) = flow.get()
        {
            flow.notify(chunks, ground, pos)?;
        }
        Ok(())
    }
}
