//! EnderDragon.checkWalls runs once for each of the new head, neck and
//! body boxes. An accepted removal is visible to the next box immediately.
use super::blast::containers;
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wall {
    Transparent,
    Immune,
    Breakable,
}

pub(in crate::play::world) struct DragonWalls(Vec<Wall>);

impl DragonWalls {
    pub(in crate::play::world) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        const BLOCK: &str = "minecraft:block";
        const IMMUNE: &str = "minecraft:dragon_immune";
        const CLEAR: &str = "minecraft:dragon_transparent";
        let tags = registry
            .selected_tag_ids(|table, tag| table == BLOCK && matches!(tag, IMMUNE | CLEAR))?;
        let mut blocks = vec![
            Wall::Breakable;
            registry
                .entries(BLOCK)
                .ok_or_else(|| invalid("missing block registry"))?
                .len()
        ];
        for (tag, rule) in [(IMMUNE, Wall::Immune), (CLEAR, Wall::Transparent)] {
            for &n in tags
                .get(&(BLOCK, tag))
                .ok_or_else(|| invalid("missing dragon block tag"))?
            {
                blocks[n as usize] = rule;
            }
        }
        let mut states = Vec::with_capacity(registry.block_states().len());
        for (i, state) in registry.block_states().iter().enumerate() {
            let meta = registry
                .block_metadata(i as u32)
                .ok_or_else(|| invalid("missing dragon block metadata"))?;
            let id = registry
                .id(BLOCK, &state.name)
                .ok_or_else(|| invalid("unknown dragon block"))?;
            states.push(if meta.is_air {
                Wall::Transparent
            } else {
                blocks[id as usize]
            });
        }
        Ok(Self(states))
    }

    pub(in crate::play::world) fn check(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        dragon: &Dragon,
        mut sample: impl FnMut(Pos, Pos) -> Option<Pos>,
    ) -> io::Result<bool> {
        let Some(owner) = sim.owner.upgrade() else {
            return Ok(false);
        };
        if !owner.owns(dragon.pose.chunk())
            || !chunks.get(&dragon.pose.chunk()).is_some_and(|loaded| {
                loaded.editable && !loaded.copied && loaded.writing.strong_count() == 0
            })
        {
            return Ok(false);
        }
        let mut hit = false;
        for index in 0..3 {
            let area = dragon.part_box(index);
            let lo = area.min.map(|v| v.floor() as i32);
            let hi = area.max.map(|v| v.floor() as i32);
            let Some((blocked, blocks)) =
                self.scan(chunks, sim, &owner, ground.barrel_rows, lo, hi)
            else {
                continue;
            };
            hit |= blocked;
            if blocks.is_empty() {
                continue;
            }
            let mut patch = Patch::new(sim, chunks, ground);
            let Some((approved, fraction)) = approve(&patch, dragon, &owner, blocks) else {
                // A veto never causes the next flight step to slow down.
                continue;
            };
            let pending = remove(&mut patch, chunks, &owner, approved, fraction)?;
            if !patch.batch.edits.is_empty() {
                patch
                    .finish(chunks)?
                    .publish(sim, chunks, ground, flow, None)?;
                for (pos, effect) in pending {
                    effect.publish(sim, chunks, &owner, pos, None)?;
                }
            }
            // Canvas uses the initial block list, even if a listener
            // cleared it or a fluid's legacy block was already present.
            if let Some(pos) = sample(lo, hi) {
                effects::level(&sim.players, pos, 2008, 0);
            }
        }
        Ok(hit)
    }

    fn scan(
        &self,
        chunks: &Chunks,
        sim: &mobs::Simulation,
        owner: &TickWorld,
        barrel_rows: u8,
        lo: Pos,
        hi: Pos,
    ) -> Option<(bool, Vec<Pos>)> {
        let mut area = HashMap::new();
        for x in lo[0] >> 4..=hi[0] >> 4 {
            for z in lo[2] >> 4..=hi[2] >> 4 {
                let key = ChunkPos::new(x, z);
                let loaded = chunks.get(&key)?;
                if !owner.owns(key)
                    || loaded.copied
                    || !loaded.editable
                    || loaded.writing.strong_count() != 0
                {
                    return None;
                }
                area.insert(key, loaded.chunk.read().unwrap().clone());
            }
        }
        let mut hit = false;
        let mut blocks = Vec::new();
        let grief = sim.clock.rules().mob_griefing;
        let height = sim.dimension.build_range();
        for x in lo[0]..=hi[0] {
            for y in lo[1].max(height.start)..=hi[1].min(height.end - 1) {
                for z in lo[2]..=hi[2] {
                    let pos = [x, y, z];
                    let chunk = &area[&cell(pos)];
                    let state = chunk.block(x, y, z)?;
                    let id = sim.registry.block_id(state)?;
                    match self.0[id as usize] {
                        Wall::Transparent => (),
                        Wall::Breakable if grief => {
                            // A candidate still has to pass its typed record
                            // validation after the listener approves the list.
                            let eligible = if sim.registry.block_metadata(id)?.has_block_entity {
                                containers::supported(state, barrel_rows)
                            } else {
                                chunk.bed_space(pos)
                            };
                            if eligible {
                                blocks.push(pos);
                            }
                        }
                        _ => hit = true,
                    }
                }
            }
        }
        Some((hit, blocks))
    }
}

fn approve(
    patch: &Patch<'_>,
    dragon: &Dragon,
    owner: &Arc<TickWorld>,
    blocks: Vec<Pos>,
) -> Option<(Vec<Pos>, f32)> {
    let Some(hook) = &patch.sim.entity_explode_events else {
        return Some((blocks, 0.));
    };
    let mut allowed: HashSet<_> = blocks.iter().copied().collect();
    let mut chunks = HashMap::new();
    for key in blocks
        .iter()
        .copied()
        .map(cell)
        .chain([dragon.pose.chunk()])
    {
        if patch.writing.contains(&key) {
            return None;
        }
        let chunk = patch.terrain.get(&key)?;
        chunks.entry(key).or_insert_with(|| chunk.clone());
    }
    let (edited, fraction) = hook(crate::play::events::EntityExplodeEvent {
        fireball: None,
        tnt: None,
        creeper: None,
        dragon: Some((dragon.pose, dragon.health)),
        radius: 0.,
        entity: dragon.id,
        uuid: dragon.uuid,
        attacker: -1,
        center: dragon.pose.pos,
        showing_base: false,
        dimension: patch.sim.dimension,
        decay: false,
        blocks,
        chunks,
        owner: owner.clone(),
    })?;
    if !(0.0..=1.0).contains(&fraction) || edited.iter().any(|pos| !allowed.remove(pos)) {
        return None;
    }
    Some((edited, fraction))
}

fn remove(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    owner: &TickWorld,
    blocks: Vec<Pos>,
    fraction: f32,
) -> io::Result<Vec<(Pos, containers::Effect)>> {
    let mut pending = Vec::new();
    let mut loot = if fraction > 0. && patch.sim.clock.rules().block_drops {
        Some(reward_random()?)
    } else {
        None
    };
    for pos in blocks {
        let Some(state) = patch.block(pos) else {
            continue;
        };
        let Some(id) = patch.registry.block_id(&state) else {
            continue;
        };
        if patch.registry.is_air(&state) || (fraction > 0. && *state.name() == "minecraft:tnt") {
            continue;
        }
        let partner = if let Some(bed) = crate::chunk::Bed::from_half(pos, &state) {
            let Some(other) = bed.partner(pos) else {
                continue;
            };
            if !owner.owns(cell(other))
                || patch.writing.contains(&cell(other))
                || !patch
                    .block(other)
                    .is_some_and(|state| bed.matches(other, &state))
                || !patch.terrain[&cell(other)].bed_space(other)
            {
                continue;
            }
            Some(other)
        } else {
            None
        };
        // Level.removeBlock(false) restores a waterlogged block's fluid.
        let new = if patch
            .registry
            .block_metadata(id)
            .is_some_and(|meta| meta.has_fluid)
        {
            let Some(fluids) = patch.sim.fluids.as_ref() else {
                continue;
            };
            let Some(fluid) = fluids.state(id) else {
                continue;
            };
            liquid::state(patch.registry, fluids.block(fluid)?)?
        } else {
            BlockState::new("minecraft:air")
        };
        if patch.registry.block_id(&new) == Some(id) {
            continue;
        }
        if patch
            .registry
            .block_metadata(id)
            .is_some_and(|m| m.has_block_entity)
        {
            let roll = loot.as_mut().map(|rng| (rng, fraction));
            match containers::destroy(patch, chunks, pos, &state, new, roll) {
                Ok(Some(removal)) => {
                    if let Some(effect) = removal.effect {
                        pending.push((pos, effect));
                    }
                    // EnderDragon.checkWalls pops each stack in place.
                    // ServerExplosion's nearby stack aggregation does not apply.
                    patch.drops.extend(
                        removal
                            .loot
                            .into_iter()
                            .map(|(item, _)| (ground::Source::Block(pos), item)),
                    );
                }
                Ok(None) => (),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                    ) => {}
                Err(error) => return Err(error),
            }
            continue;
        }
        let drops = if let Some(rng) = &mut loot {
            let Some(items) = patch
                .sim
                .loot
                .as_ref()
                .and_then(|tables| tables.exploded(patch.registry, &state, rng, fraction))
            else {
                continue;
            };
            if items
                .iter()
                .any(|item| crate::drops::stack_limit(item, patch.registry).is_err())
            {
                continue;
            }
            items
        } else {
            Vec::new()
        };
        if patch.set(pos, new)? {
            if let Some(other) = partner {
                patch.set(other, BlockState::new("minecraft:air"))?;
            }
            patch.drops.extend(
                drops
                    .into_iter()
                    .map(|item| (ground::Source::Block(pos), item)),
            );
        }
    }
    Ok(pending)
}
