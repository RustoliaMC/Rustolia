//! Owner-local WitherBoss.canDestroy and Level.destroyBlock. Each accepted
//! removal is visible to the next listener, including a split double chest.
use super::blast::containers;
use super::*;
use crate::mobs::Mob;
use crate::play::{
    BlockDestroyEvent, BlockDestroyReply, EntityChangeBlockEvent, EntityChangeSource, HitMob,
};
use crate::random::RandomSource;

pub(in crate::play::world) struct WitherBlocks {
    immune: HashSet<String>,
    soil: HashSet<String>,
}

impl WitherBlocks {
    pub(in crate::play::world) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        const BLOCK: &str = "minecraft:block";
        const IMMUNE: &str = "minecraft:wither_immune";
        const SOIL: &str = "minecraft:supports_wither_rose";
        let tags =
            registry.selected_tag_ids(|r, tag| r == BLOCK && matches!(tag, IMMUNE | SOIL))?;
        let names = |tag| {
            tags.get(&(BLOCK, tag))
                .ok_or_else(|| invalid("missing Wither block tag"))?
                .iter()
                .map(|&id| {
                    registry
                        .name(BLOCK, id)
                        .map(str::to_owned)
                        .ok_or_else(|| invalid("unknown Wither block"))
                })
                .collect::<io::Result<_>>()
        };
        Ok(Self {
            immune: names(IMMUNE)?,
            soil: names(SOIL)?,
        })
    }

    pub(in crate::play::world) fn immune(&self, name: &str) -> bool {
        self.immune.contains(name)
    }
}

fn actor(mob: &Mob) -> HitMob {
    HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

pub(in crate::play::world) enum Victim<'a> {
    Mob(&'a Mob),
    Player([u8; 16], [f64; 3]),
}

pub(in crate::play::world) fn rose(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    victim: Victim<'_>,
) -> io::Result<bool> {
    let Some(placement) = stage_rose(sim, chunks, ground, victim)? else {
        return Ok(false);
    };
    placement.publish(sim, chunks, ground, flow, None)?;
    Ok(true)
}

fn stage_rose(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    ground: &ground::Ground,
    victim: Victim<'_>,
) -> io::Result<Option<Batch>> {
    let (point, player, wither_rose) = match victim {
        Victim::Mob(v) => (v.pose.pos, None, Some((v.id, actor(v)))),
        Victim::Player(uuid, point) => (point, Some(uuid), None),
    };
    let pos = point.map(|v| v.floor() as i32);
    let key = cell(pos);
    let mut patch = Patch::new(sim, chunks, ground);
    let Some(old) = patch.block(pos) else {
        return Ok(None);
    };
    if !sim.registry.is_air(&old)
        || patch.writing.contains(&key)
        || !patch.terrain[&key].bed_space(pos)
        || !patch
            .block(offset(pos, 0))
            .is_some_and(|s| sim.wither_blocks.soil.contains(&s.name().to_string_lossy()))
    {
        return Ok(None);
    }
    let mut new = BlockState::new("minecraft:wither_rose");
    if let Some(event) = &sim.form_events {
        let Some(owner) = sim.owner.upgrade() else {
            return Ok(None);
        };
        let Some(edited) = event(FormEvent {
            pos,
            old,
            new,
            player,
            snow_golem: None,
            wither_rose,
            chunk: patch.terrain[&key].clone(),
            owner,
        }) else {
            return Ok(None);
        };
        if sim
            .registry
            .chunk_metadata(&edited)
            .is_none_or(|m| m.has_block_entity)
        {
            return Ok(None);
        }
        new = edited;
    }
    if !patch.set(pos, new)? {
        return Ok(None);
    }
    patch.batch.notify_neighbors.push(0);
    patch.finish(chunks).map(Some)
}

impl World {
    /// ServerPlayer.die calls createWitherRose after PlayerDeathEvent. This
    /// item is distinct from player death inventory and ignores keepInventory.
    pub(in crate::play) fn player_wither_rose(
        &self,
        view: &View,
        slot: &roster::Slot,
        point: [f64; 3],
        controls: Option<&PlayerControls>,
    ) -> io::Result<()> {
        let pos = point.map(|v| v.floor() as i32);
        let key = cell(pos);
        if (self.copied() && !self.in_place_java()) || !visible(view.center, key) {
            return Ok(());
        }
        let simulation = self.mobs.clone();
        let flow = self.liquid.clone();
        let controls = controls.cloned();
        let (id, uuid) = (slot.id, slot.profile_id);
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(());
            };
            let Some(loaded) = chunks.get(&key).filter(|c| c.editable && !c.copied) else {
                return claim.respond(());
            };
            if !sim.owner.upgrade().is_some_and(|live| live.owns(key)) {
                return claim.respond(());
            }
            let before = loaded.chunk.read().unwrap().clone();
            if sim.clock.rules().mob_griefing
                && let Some(mut placement) =
                    stage_rose(sim, chunks, ground, Victim::Player(uuid, point))?
                && let Some(after) = placement.updated.remove(&key)
                && chunks[&key].writing.strong_count() == 0
                && Arc::ptr_eq(&chunks[&key].chunk.read().unwrap(), &before)
            {
                // Commit while the player is still attached. Neighbor and
                // fluid callbacks run after releasing the delivery lock.
                claim.commit(|| {
                    let loaded = chunks.get_mut(&key).unwrap();
                    loaded.replace(after);
                    sim.dirty.mark(key, loaded);
                    Ok(())
                })?;
                return placement.publish(sim, chunks, ground, flow.get(), None);
            }
            let mut drops = ground.prepare(
                chunks,
                ground::Source::Mob(point),
                vec![Item::new("minecraft:wither_rose", 1)?],
            )?;
            let item = &mut drops[0];
            item.set_pickup_delay(0);
            if let Some(handler) = controls {
                let reply = handler(id, PlayerControl::EntityDropItem(ground.item_event_view(item)));
                sim.players.plugin_messages(id, reply.messages);
                if reply.cancelled
                    || reply
                        .ground_item
                        .is_some_and(|new| item.replace_stack(Some(new), &sim.registry).is_err())
                {
                    return claim.respond(());
                }
                item.apply_pickup_edits(reply.ground_pickup);
            }
            claim.commit(|| {
                ground.publish(drops);
                Ok(())
            })
        })
    }
}

pub(in crate::play::world) fn destroy(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    mob: &Mob,
) -> io::Result<()> {
    let Some(owner) = sim.owner.upgrade() else {
        return Ok(());
    };
    let mut patch = Patch::new(sim, chunks, ground);
    patch.terrain.retain(|&p, _| owner.owns(p));
    if !patch.terrain.contains_key(&mob.pose.chunk()) || patch.writing.contains(&mob.pose.chunk()) {
        return Ok(());
    }
    let origin @ [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
    let [width, height] = mob.dimensions();
    let r = (width as f32 / 2. + 1.).floor() as i32;
    let top = y + height.floor() as i32;
    let source = actor(mob);
    let mut random = reward_random()?;
    let mut xp_random = reward_random()?;
    let mut effects = Vec::new();
    let mut destroyed = Vec::new();
    let mut infested = Vec::new();
    // BlockPos.betweenClosed advances x first, then y, then z.
    for z in z - r..=z + r {
        for y in y..=top {
            for x in x - r..=x + r {
                let pos = [x, y, z];
                let key = cell(pos);
                if patch.writing.contains(&key) || !sim.dimension.build_range().contains(&y) {
                    continue;
                }
                let Some(old) = patch.block(pos) else {
                    continue;
                };
                let Some(id) = patch.registry.block_id(&old) else {
                    continue;
                };
                let Some(meta) = patch.registry.block_metadata(id) else {
                    continue;
                };
                if meta.is_air || sim.wither_blocks.immune(&old.name().to_string_lossy()) {
                    continue;
                }
                let new = if meta.has_fluid {
                    let Some(fluids) = sim.fluids.as_ref() else {
                        continue;
                    };
                    let Some(fluid) = fluids.state(id) else {
                        continue;
                    };
                    liquid::state(patch.registry, fluids.block(fluid)?)?
                } else {
                    BlockState::new("minecraft:air")
                };
                if let Some(permit) = &sim.entity_change_block_events
                    && !permit(EntityChangeBlockEvent {
                        source: EntityChangeSource::Mob(mob.id, source.clone()),
                        pos,
                        old: old.clone(),
                        new: new.clone(),
                        default_cancelled: false,
                        chunk: patch.terrain[&key].clone(),
                        owner: owner.clone(),
                    })
                {
                    continue;
                }
                let experience = sim
                    .loot
                    .as_ref()
                    .and_then(|t| t.destruction_experience(patch.registry, &old, &mut xp_random))
                    .unwrap_or(0);
                let reply = if let Some(hook) = &sim.block_destroy_events {
                    let Some(reply) = hook(BlockDestroyEvent {
                        pos,
                        old: old.clone(),
                        new: new.clone(),
                        experience,
                        drops: true,
                        chunk: patch.terrain[&key].clone(),
                        owner: owner.clone(),
                    }) else {
                        continue;
                    };
                    reply
                } else {
                    BlockDestroyReply {
                        drops: true,
                        experience,
                        effect: Some(id),
                    }
                };
                let particles = reply.effect.filter(|&id| {
                    patch.registry.block_state(id).is_some_and(|s| {
                        !matches!(s.name.as_str(), "minecraft:fire" | "minecraft:soul_fire")
                    })
                });
                if patch.registry.block_id(&new) == Some(id) {
                    // A source fluid replaces itself. Its particles still fire,
                    // but setBlock returns false and contributes no boss sound.
                    if let Some(effect) = particles {
                        patch.batch.events.push((pos, 2001, effect));
                    }
                    continue;
                }
                let drops = reply.drops && sim.clock.rules().block_drops;
                if meta.has_block_entity {
                    // With full yield, the container path supplies no explosion
                    // radius. Its pre-remove spills are independent of willDrop.
                    let roll = drops.then_some((&mut random, 1.));
                    match containers::destroy(&mut patch, chunks, pos, &old, new, roll) {
                        Ok(Some(result)) => {
                            if let Some(effect) = result.effect {
                                effects.push((pos, effect));
                            }
                            patch.drops.extend(
                                result
                                    .loot
                                    .into_iter()
                                    .map(|(item, _)| (ground::Source::Block(pos), item)),
                            );
                        }
                        Ok(None) => continue,
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                            ) =>
                        {
                            continue;
                        }
                        Err(e) => return Err(e),
                    }
                } else if !remove(&mut patch, pos, &old, new, drops, &mut random)? {
                    continue;
                }
                if drops {
                    if reply.experience > 0 {
                        patch.batch.experience.push((
                            pos.map(|v| f64::from(v) + 0.5),
                            reply.experience,
                            crate::experience::OrbOrigin::BlockBreak(None),
                        ));
                    }
                    if let Some(mob) = sim.stage_infestation(pos, &old)? {
                        infested.push(mob);
                    }
                }
                if let Some(effect) = particles {
                    patch.batch.events.push((pos, 2001, effect));
                }
                destroyed.push((pos, old));
            }
        }
    }
    if !destroyed.is_empty() {
        patch.batch.events.push((origin, 1022, 0));
    }
    if destroyed.is_empty() && patch.batch.events.is_empty() {
        return Ok(());
    }
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, flow, None)?;
    if let Some(circuit) = sim.circuit.upgrade()
        && let Some(power) = circuit.get()
    {
        for (pos, old) in destroyed {
            power.mob_destroy_event(chunks, sim, pos, &old, mob.id, source.clone());
        }
    }
    for (pos, effect) in effects {
        effect.publish(sim, chunks, &owner, pos, None)?;
    }
    for fish in infested {
        sim.release_silverfish(chunks, fish);
    }
    Ok(())
}

fn remove(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: &BlockState,
    new: BlockState,
    drops: bool,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let data = &patch.terrain[&cell(pos)];
    if !data.bed_space(pos) {
        return Ok(false);
    }
    let partner = if let Some(bed) = crate::chunk::Bed::from_half(pos, old) {
        let Some(other) = bed.partner(pos) else {
            return Ok(false);
        };
        if !patch.block(other).is_some_and(|s| bed.matches(other, &s))
            || patch.writing.contains(&cell(other))
            || !patch.terrain[&cell(other)].bed_space(other)
        {
            return Ok(false);
        }
        Some((other, BlockState::new("minecraft:air")))
    } else {
        garden::partner(data, pos, old)
    };
    let items = if !drops {
        Vec::new()
    } else if let Some(seeds) = garden::seed_drops(old, None, random)? {
        seeds
    } else {
        let Some(items) = patch
            .sim
            .loot
            .as_ref()
            .and_then(|t| t.command_drops(patch.registry, old, None, random, true))
        else {
            return Ok(false);
        };
        items
    };
    if items
        .iter()
        .any(|i| crate::drops::stack_limit(i, patch.registry).is_err())
        || !patch.set(pos, new)?
    {
        return Ok(false);
    }
    patch
        .batch
        .notify_neighbors
        .push(patch.batch.edits.len() - 1);
    if let Some((at, state)) = partner
        && patch.set(at, state)?
    {
        patch
            .batch
            .notify_neighbors
            .push(patch.batch.edits.len() - 1);
    }
    patch.drops.extend(
        items
            .into_iter()
            .map(|item| (ground::Source::Block(pos), item)),
    );
    Ok(true)
}
