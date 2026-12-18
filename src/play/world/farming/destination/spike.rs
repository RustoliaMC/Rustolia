//! DragonRespawnStage.SUMMONING_PILLARS, tick 39. The owner publishes
//! removal before computing blast exposure, then constructs the new pillar.
use super::*;

impl World {
    pub(in crate::play::world) fn rebuild_spike(&self, pos: Pos) -> io::Result<bool> {
        if TickWorld::is_worker()
            || self.dimension() != BuiltinDimension::End
            || (self.copied() && !self.in_place_java())
        {
            return Ok(false);
        }
        let Some(sim) = self.mobs.get() else {
            return Ok(false);
        };
        let Some(index) = sim
            .respawn_spikes()
            .and_then(|layout| layout.iter().position(|&p| p == pos))
        else {
            return Ok(false);
        };
        let mut plan = Vec::new();
        crate::terrain::spike_blocks(&sim.registry, pos, |p, id| plan.push((p, id)))?;
        let center = cell(pos);
        let _window = self.window(center, None)?;
        let owner = self.live.clone();
        let residents = self.mobs.clone();
        let items = self.ground.clone();
        let flows = self.liquid.clone();
        self.call(center, move |chunks| {
            let (Some(sim), Some(ground), Some(flow)) = (residents.get(), items.get(), flows.get())
            else {
                return Ok(false);
            };
            // The blast samples the entire 3x3, including columns just
            // outside the 21-block clearing. Never borrow another owner.
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let key = ChunkPos::new(center.x + dx, center.z + dz);
                    if !owner.owns(key)
                        || !chunks.get(&key).is_some_and(|loaded| {
                            loaded.editable
                                && (!loaded.copied || ground.in_place_java)
                                && loaded.writing.strong_count() == 0
                        })
                    {
                        return Ok(false);
                    }
                }
            }
            let mut clear = Patch::new(sim, chunks, ground);
            if !clear_top(&mut clear, &flow.tables, pos)? {
                return Ok(false);
            }
            // Preflight the full column down to Y=0 before removing even
            // one block. Opaque containers must not lose their contents.
            if !plan.iter().all(|&(at, _)| current(&clear, at).is_some())
                || !sim.rebuilding_spike(index)
            {
                return Ok(false);
            }
            clear
                .finish(chunks)?
                .publish(sim, chunks, ground, Some(flow), None)?;
            if !sim.rebuilding_spike(index) {
                return Ok(false);
            }
            sim.respawn_blast(pos, chunks, ground, Some(flow))?;
            let mut build = Patch::new(sim, chunks, ground);
            for (at, id) in plan {
                let Some(old) = current(&build, at) else {
                    return Ok(false);
                };
                if old == id {
                    continue;
                }
                let state = liquid::state(build.registry, id)?;
                let placed = if at == pos && *state.name() == "minecraft:fire" {
                    fire::write::<true>(&mut build, at, state)?
                } else {
                    build.set(at, state)?
                };
                if !placed {
                    return Ok(false);
                }
            }
            let batch = build.finish(chunks)?;
            if !sim.rebuilding_spike(index) {
                return Ok(false);
            }
            sim.respawn_spike(index)?;
            batch.publish(sim, chunks, ground, Some(flow), None)?;
            Ok(true)
        })?
    }
}

fn current(patch: &Patch<'_>, pos @ [x, y, z]: Pos) -> Option<u32> {
    let chunk = patch.terrain.get(&cell(pos))?;
    let id = patch.registry.block_id(chunk.block(x, y, z)?)?;
    (!patch.registry.block_metadata(id)?.has_block_entity && chunk.bed_space(pos)).then_some(id)
}

fn clear_top(
    patch: &mut Patch<'_>,
    fluids: &crate::fluids::Fluids,
    [cx, y, cz]: Pos,
) -> io::Result<bool> {
    let height = y - 1;
    let air = patch
        .registry
        .default_block_state("minecraft:air")
        .ok_or_else(|| invalid("missing air"))?;
    for z in cz - 10..=cz + 10 {
        for y in height - 10..=height + 10 {
            for x in cx - 10..=cx + 10 {
                let at = [x, y, z];
                let Some(old) = current(patch, at) else {
                    return Ok(false);
                };
                // Level.removeBlock(false) leaves the existing fluid's
                // legacy state behind and does not mine the removed block.
                let id = match fluids.state(old) {
                    Some(fluid) => fluids.block(fluid)?,
                    None => air,
                };
                if old != id && !patch.set(at, liquid::state(patch.registry, id)?)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}
