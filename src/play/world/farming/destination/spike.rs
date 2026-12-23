//! DragonRespawnStage.SUMMONING_PILLARS, tick 39. The owner publishes
//! removal before computing blast exposure, then constructs the new pillar.
use super::*;
use crate::nbt::Tag;
use blast::containers::{self, Effect};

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
            // Preflight the entire column before touching terrain. Chunk
            // ownership or a writer can defer this work; block entities can't.
            if !plan.iter().all(|&(at, _)| current(&clear, at).is_some())
                || !sim.rebuilding_spike(index)
            {
                return Ok(false);
            }
            let mut effects = Vec::new();
            if !clear_top(&mut clear, chunks, &flow.tables, pos, &mut effects)? {
                return Ok(false);
            }
            clear
                .finish(chunks)?
                .publish(sim, chunks, ground, Some(flow), None)?;
            for (at, effect) in effects.drain(..) {
                effect.publish(sim, chunks, &owner, at, None)?;
            }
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
                    replace(&mut build, chunks, at, state, &mut effects)?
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
            for (at, effect) in effects {
                effect.publish(sim, chunks, &owner, at, None)?;
            }
            Ok(true)
        })?
    }
}

fn current(patch: &Patch<'_>, pos: Pos) -> Option<u32> {
    patch.registry.block_id(&patch.block(pos)?)
}

fn replace(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    pos @ [x, y, z]: Pos,
    new: BlockState,
    effects: &mut Vec<(Pos, Effect)>,
) -> io::Result<bool> {
    let key = cell(pos);
    if patch.writing.contains(&key) {
        return Ok(false);
    }
    let old = patch
        .block(pos)
        .ok_or_else(|| invalid("missing pillar block"))?;
    let grid = crate::chunk::StorageGrid::for_block(&old, patch.ground.barrel_rows);
    let shulker = grid.is_some_and(crate::chunk::StorageGrid::is_shulker);
    if !shulker && containers::supported(&old, patch.ground.barrel_rows) {
        match containers::destroy(
            patch,
            chunks,
            pos,
            &old,
            new.clone(),
            None::<(&mut crate::random::XoroshiroRandomSource, f32)>,
        ) {
            Ok(Some(removed)) => {
                effects.extend(removed.effect.map(|effect| (pos, effect)));
                return Ok(true);
            }
            Ok(None) => {}
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                ) => {}
            Err(err) => return Err(err),
        }
    } else if !shulker
        && patch
            .registry
            .chunk_metadata(&old)
            .is_some_and(|meta| !meta.has_block_entity)
        && patch.terrain[&key].bed_space(pos)
    {
        return patch.set(pos, new);
    }

    // Remove opaque entities along with the palette edit. Shulkers have no
    // pre-removal drops. For containers without a typed reader, scatter the
    // recoverable item entries without harvesting the block itself.
    let data = Arc::make_mut(patch.terrain.get_mut(&key).unwrap());
    let mut items = Vec::new();
    let mut entries = data.block_entities().map_err(io::Error::other)?.to_vec();
    let count = entries.len();
    entries.retain(|entry| {
        let Tag::Compound(fields) = entry else {
            return true;
        };
        let (Some(Tag::Int(bx)), Some(Tag::Int(by)), Some(Tag::Int(bz))) =
            (fields.get("x"), fields.get("y"), fields.get("z"))
        else {
            return true;
        };
        if [bx & 15, *by, bz & 15] != [x & 15, y, z & 15] {
            return true;
        }
        if !shulker && let Some(Tag::List(slots)) = fields.get("Items") {
            items.extend(slots.iter().filter_map(|entry| {
                let Tag::Compound(stack) = entry else {
                    return None;
                };
                let item = Item::parse(stack).ok()?;
                patch.registry.id("minecraft:item", &item.id)?;
                Some(Some(item))
            }));
        }
        false
    });
    if entries.len() != count {
        data.set_command_entities(entries);
    }
    let old = data
        .set_block(x, y, z, new.clone())
        .map_err(io::Error::other)?;
    patch.batch.notify_neighbors.push(patch.batch.edits.len());
    patch.batch.edits.push(Edit {
        pos,
        old,
        new,
        revision: data.block_revision(),
        fire_delay: None,
        thawed: false,
    });
    if !items.is_empty() {
        let drops = precipitation::with_level_random(|random| {
            patch
                .ground
                .scatter_contents(chunks, pos.map(f64::from), &items, random)
        })?;
        patch.batch.items.extend(drops);
    }
    Ok(true)
}

fn clear_top(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    fluids: &crate::fluids::Fluids,
    [cx, y, cz]: Pos,
    effects: &mut Vec<(Pos, Effect)>,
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
                let old =
                    current(patch, at).ok_or_else(|| invalid("missing pillar clearing block"))?;
                // Level.removeBlock(false) leaves the existing fluid's
                // legacy state behind and does not mine the removed block.
                let id = match fluids.state(old) {
                    Some(fluid) => fluids.block(fluid)?,
                    None => air,
                };
                if old != id
                    && !replace(
                        patch,
                        chunks,
                        at,
                        liquid::state(patch.registry, id)?,
                        effects,
                    )?
                {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

#[test]
fn pillar_clears_waterlogged_containers_and_replaces_deeper_block_entities() -> io::Result<()> {
    crops::with_loaded_owner(PlaySettings::default(), |sim, chunks, ground| {
        let fluids = crate::fluids::Fluids::load(crate::fluids::VANILLA_FLUIDS, &sim.registry)?;
        let crystal = [40, 77, 40];
        let chest @ [x, y, z] = [40, 76, 40];
        let deeper = [40, 60, 40];
        let mut patch = Patch::new(sim, chunks, ground);
        let storage = BlockState::new("minecraft:chest")
            .with_property("facing", "north")
            .with_property("type", "single")
            .with_property("waterlogged", "true");
        let mut slots = vec![None; 27];
        slots[0] = Some(Item::new("minecraft:diamond", 4)?);
        let column = Arc::make_mut(patch.terrain.get_mut(&cell(chest)).unwrap());
        column
            .set_block(x, y, z, storage)
            .map_err(io::Error::other)?;
        column.set_chest(x, y, z, &slots, &sim.registry)?;
        let [x, y, z] = deeper;
        column
            .set_block(x, y, z, BlockState::new("minecraft:trial_spawner"))
            .map_err(io::Error::other)?;
        column.install_template_record(
            deeper,
            [("id", Tag::String("minecraft:trial_spawner".into()))]
                .into_iter()
                .collect(),
        )?;
        let mut effects = Vec::new();
        assert!(clear_top(
            &mut patch,
            chunks,
            &fluids,
            crystal,
            &mut effects
        )?);
        assert_eq!(
            patch.block(chest),
            Some(BlockState::new("minecraft:water").with_property("level", "0"))
        );
        assert_eq!(
            patch.terrain[&cell(chest)].block_entities().unwrap().len(),
            1
        );
        assert!(replace(
            &mut patch,
            chunks,
            deeper,
            BlockState::new("minecraft:obsidian"),
            &mut effects
        )?);
        assert_eq!(
            patch.block(deeper),
            Some(BlockState::new("minecraft:obsidian"))
        );
        assert!(
            patch.terrain[&cell(chest)]
                .block_entities()
                .unwrap()
                .is_empty()
        );
        let items: Vec<_> = patch
            .batch
            .items
            .iter()
            .filter_map(|drop| drop.item())
            .collect();
        assert_eq!(items, [slots[0].as_ref().unwrap()]);
        Ok(())
    })
}
