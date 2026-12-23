//! BlockBehaviour.onExplosionHit collects the block loot with an empty
//! tool. BlockEntity.preRemoveSideEffects ejects contents separately, even
//! when explosion yield is zero. Never drop a shulker's slots a second time.
use super::*;
use crate::chunk::{self, ChestPair};
use crate::experience::OrbOrigin;

pub(in crate::play::world::farming) struct Removal {
    pub loot: Vec<(Item, u8)>,
    pub effect: Option<Effect>,
}

// Emit these only after publishing the palette and block entity together.
pub(in crate::play::world::farming) enum Effect {
    StopSong,
    Beacon(Arc<ChunkData>),
    Shrieker(i32),
    Protector([u8; 16]),
    Hive(chunk::Hive, BlockState),
}

impl Effect {
    pub(in crate::play::world::farming) fn publish(
        self,
        sim: &mobs::Simulation,
        chunks: &mut Chunks,
        owner: &Arc<TickWorld>,
        pos: Pos,
        source: Option<BlastSource>,
    ) -> io::Result<()> {
        match self {
            Self::StopSong => {
                let circuit = sim.circuit.upgrade();
                jukebox::stop(
                    sim,
                    chunks,
                    owner,
                    circuit.as_ref().and_then(|c| c.get()),
                    pos,
                );
            }
            Self::Beacon(snapshot) => sim.beacon_removed(pos, snapshot),
            Self::Protector(id) => sim.remove_protector(owner, pos, id, source.is_some()),
            Self::Shrieker(level) => sim.shrieker_response(chunks, owner, pos, level)?,
            Self::Hive(hive, state) => {
                // BeehiveBlock.getDrops considers the direct entity, not
                // the player who primed TNT or triggered a creeper.
                if matches!(
                    source,
                    Some(BlastSource::Tnt { .. } | BlastSource::Creeper { .. })
                ) {
                    sim.broken_hive(chunks, pos, &state, hive, None, false)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Contents {
    inventory: Vec<Option<Item>>,
    separate: Option<([f64; 3], Item)>,
    loot: Option<Vec<Item>>,
    name: Option<String>,
    xp: Vec<i32>,
    effect: Option<Effect>,
}

fn take(
    patch: &Patch<'_>,
    data: &mut ChunkData,
    pos @ [x, y, z]: Pos,
    state: &BlockState,
) -> io::Result<Option<Contents>> {
    let registry = patch.registry;
    let id = state.name().to_string_lossy();
    let mut out = Contents::default();
    let mut roll = None;
    if let Some(grid) = StorageGrid::for_block(state, patch.ground.barrel_rows) {
        if grid.is_shulker() {
            // VanillaBlockLoot lists all shulker boxes as explosion-proof.
            // They always return a single packed stack before BLOCK_DROPS.
            let harvest = crate::play::events::Action::Harvest(None);
            let Some((stack, _)) = shulker::remove(
                data,
                pos,
                state,
                Some(&harvest),
                registry,
                &patch.sim.treasure,
                false,
            )?
            else {
                return Ok(None);
            };
            out.loot = Some(vec![stack]);
        } else if let Some(deferred) = grid.remove_loot(data, pos)? {
            roll = Some(deferred);
        } else {
            let (slots, name) = grid.remove_named(data, pos, registry)?;
            out.name = name;
            out.inventory = slots;
        }
    } else {
        if ChunkData::nameable_machine(&id) {
            out.name = data.take_machine_name(pos)?;
        }
        match id.as_str() {
            chunk::HOPPER => out
                .inventory
                .extend(data.remove_hopper(x, y, z, registry)?.slots),
            crate::brewing::STAND => out.inventory.extend(
                data.remove_brewing_stand(x, y, z, registry)?
                    .slots()
                    .iter()
                    .cloned(),
            ),
            chunk::CRAFTER => {
                // This table drops the item without copying CustomName.
                out.name = None;
                out.inventory
                    .extend(data.remove_crafter(pos, registry)?.slots);
            }
            chunk::Campfire::ID | chunk::Campfire::SOUL => out
                .inventory
                .extend(data.remove_campfire(pos, registry)?.slots),
            chunk::SHELF => out
                .inventory
                .extend(data.remove_shelf(x, y, z, registry)?.slots),
            name if chunk::WoodenShelf::named(name) => out
                .inventory
                .extend(data.remove_wooden_shelf(pos, registry)?.slots),
            "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
                let Some(world) = patch.sim.gateway_world.get().and_then(Weak::upgrade) else {
                    return Ok(None);
                };
                let Some(tables) = world.furnaces() else {
                    return Ok(None);
                };
                let mut furnace = data.remove_furnace(x, y, z, registry)?;
                out.inventory.extend_from_slice(furnace.slots());
                out.xp = furnace.take_experience_awards(tables, &mut reward_random()?);
            }
            chunk::JUKEBOX => {
                let jukebox = data.remove_jukebox(pos, registry)?;
                if let Some(record) = jukebox.record {
                    out.separate = Some((jukebox::drop_origin(pos)?, record));
                    out.effect = jukebox.ticks.is_some().then_some(Effect::StopSong);
                }
            }
            chunk::LECTERN => {
                if let Some(book) = data.remove_lectern(x, y, z, registry)?.book {
                    let (dx, dz) = match state
                        .property("facing")
                        .map(|v| v.to_string_lossy())
                        .as_deref()
                    {
                        Some("south") => (0., 0.25),
                        Some("west") => (-0.25, 0.),
                        Some("east") => (0.25, 0.),
                        _ => (0., -0.25),
                    };
                    out.separate = Some((
                        [
                            f64::from(x) + 0.5 + dx,
                            f64::from(y) + 1.,
                            f64::from(z) + 0.5 + dz,
                        ],
                        book,
                    ));
                }
            }
            chunk::pot::ID => {
                let pot = data.remove_pot(pos, registry)?;
                out.loot =
                    Some(pot.harvest(state.property("cracked").is_some_and(|v| *v == "true"))?);
                roll = pot.roll;
                out.inventory.push(pot.item);
            }
            chunk::BEACON => {
                data.remove_beacon(pos)?;
                out.effect = Some(Effect::Beacon(patch.terrain[&cell(pos)].clone()));
            }
            chunk::CONDUIT => {
                data.remove_conduit(pos)?;
                out.loot = Some(vec![Item::new(chunk::CONDUIT, 1)?]);
            }
            "minecraft:spawner" => {
                data.remove_spawner(pos)?;
                out.loot = Some(Vec::new());
            }
            chunk::heart::ID => {
                out.effect = data.remove_heart(pos)?.map(Effect::Protector);
            }
            chunk::catalyst::ID => {
                data.remove_catalyst(pos)?;
                out.loot = Some(Vec::new());
            }
            SHRIEKER => {
                let level = data.warning(pos)?;
                data.remove_shrieker(pos)?;
                if level > 0
                    && ["shrieking", "can_summon"]
                        .iter()
                        .all(|key| state.property(key).is_some_and(|v| *v == "true"))
                {
                    out.effect = Some(Effect::Shrieker(level));
                }
                out.loot = Some(Vec::new());
            }
            _ if circuit::sensor(state) => {
                circuit::remove_sensor(data, pos, &id)?;
                out.loot = Some(Vec::new());
            }
            _ if chunk::Hive::is_hive(&id) => {
                let hive = data.remove_hive(pos)?;
                if !hive.bees.is_empty() {
                    out.effect = Some(Effect::Hive(hive, state.clone()));
                }
                // BlockLootSubProvider.createBeeHiveDrop has no explosion
                // decay, while createBeeNestDrop always requires Silk Touch.
                out.loot = Some(if id == "minecraft:beehive" {
                    vec![Item::new("minecraft:beehive", 1)?]
                } else {
                    Vec::new()
                });
            }
            chunk::DAYLIGHT => data.remove_music(pos)?,
            crate::redstone::sulfur::ID => data.remove_potent_sulfur(pos)?,
            "minecraft:bell" => data.remove_bell(pos)?,
            "minecraft:comparator" => data.remove_comparator(pos)?,
            _ if chunk::skull(state) => out.loot = Some(vec![data.remove_skull(pos)?]),
            _ if chunk::brush::is_brushable(state) => data.remove_brushable(pos)?,
            _ if chunk::Sign::entity_id(&id).is_some() => {
                data.remove_sign(x, y, z)?;
            }
            _ if chunk::Banner::dye_name(&id).is_some() => {
                out.loot = Some(vec![data.remove_banner(pos, registry)?]);
            }
            "minecraft:enchanting_table" => data.remove_enchanting_table(x, y, z)?,
            "minecraft:ender_chest" => data.remove_ender_chest(x, y, z)?,
            _ => return Ok(None),
        }
    }
    // A record under a different absolute coordinate can nevertheless
    // alias the same local position. Check before resolving lazy loot.
    if !data.bed_space(pos) {
        return Ok(None);
    }
    if let Some(roll) = roll {
        let Some(treasure) = &patch.ground.treasure else {
            return Ok(None);
        };
        let capacity = if id == chunk::pot::ID {
            1
        } else {
            StorageGrid::for_block(state, patch.ground.barrel_rows)
                .map_or(chunk::CHEST_SLOTS, StorageGrid::capacity)
        };
        out.inventory = treasure.roll_removal(&patch.terrain[&cell(pos)], pos, roll, capacity, registry, None)?;
    }
    Ok(Some(out))
}

fn edit(data: &mut ChunkData, pos @ [x, y, z]: Pos, new: BlockState) -> io::Result<Edit> {
    let old = data
        .set_block(x, y, z, new.clone())
        .map_err(io::Error::other)?;
    Ok(Edit {
        pos,
        old,
        new,
        revision: data.block_revision(),
        fire_delay: None,
        thawed: false,
    })
}

/// Check the surviving half before sampling either inventory. Neither a
/// cross-region chest nor a half under a pending writer can be detached.
fn partner(
    patch: &Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> io::Result<Option<(Pos, BlockState)>> {
    let Some(pair) = ChestPair::from_half(pos, state) else {
        if StorageGrid::for_block(state, patch.ground.barrel_rows).is_some_and(StorageGrid::is_half)
        {
            return Err(invalid("invalid double chest"));
        }
        return Ok(None);
    };
    let other = pair
        .partner(pos)
        .ok_or_else(|| invalid("missing chest partner"))?;
    if patch.writing.contains(&cell(other)) {
        return Err(invalid("chest partner is pinned"));
    }
    let old = patch
        .block(other)
        .ok_or_else(|| invalid("unloaded chest partner"))?;
    let single = pair
        .update_partner(other, &old, false)
        .ok_or_else(|| invalid("mismatched chest partner"))?;
    let data = &patch.terrain[&cell(other)];
    let grid = StorageGrid::for_block(&old, patch.ground.barrel_rows)
        .ok_or_else(|| invalid("unsupported chest partner"))?;
    if grid.chest_roll(data, other)?.is_none() {
        grid.read(data, other, patch.registry)?;
    }
    if patch.registry.block_id(&single).is_none() {
        return Err(invalid("unknown single chest"));
    }
    Ok(Some((other, single)))
}

pub(in crate::play::world::farming) fn supported(state: &BlockState, barrel_rows: u8) -> bool {
    let id = state.name().to_string_lossy();
    StorageGrid::for_block(state, barrel_rows).is_some()
        || ChunkData::nameable_machine(&id)
        || chunk::Campfire::named(&id)
        || chunk::WoodenShelf::named(&id)
        || chunk::skull(state)
        || chunk::Hive::is_hive(&id)
        || circuit::sensor(state)
        || chunk::brush::is_brushable(state)
        || chunk::Sign::entity_id(&id).is_some()
        || chunk::Banner::dye_name(&id).is_some()
        || matches!(
            id.as_str(),
            chunk::SHELF
                | chunk::JUKEBOX
                | chunk::LECTERN
                | chunk::pot::ID
                | chunk::DAYLIGHT
                | crate::redstone::sulfur::ID
                | chunk::CONDUIT
                | chunk::heart::ID
                | chunk::catalyst::ID
                | SHRIEKER
                | "minecraft:spawner"
                | "minecraft:bell"
                | "minecraft:comparator"
                | "minecraft:ender_chest"
        )
}

pub(in crate::play::world::farming) fn burn(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    replacement: BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let key = cell(pos);
    if patch.writing.contains(&key) || state.name() == replacement.name() {
        return Ok(false);
    }
    let mut staged = patch.terrain[&key].clone();
    let data = Arc::make_mut(&mut staged);
    let contents = if data.bed_space(pos) {
        Contents::default()
    } else {
        let Some(contents) = take(patch, data, pos, state)? else {
            return Ok(false);
        };
        contents
    };
    let drops = patch
        .ground
        .scatter_owned_contents(pos, &contents.inventory, random)?;
    let change = edit(data, pos, replacement)?;
    patch.terrain.insert(key, staged);
    patch.batch.notify_neighbors.push(patch.batch.edits.len());
    patch.batch.edits.push(change);
    if let Some((origin, book)) = contents.separate {
        patch.burnt_books.push((origin, book));
    }
    patch.batch.items.extend(drops);
    if let Some(Effect::Hive(hive, old)) = contents.effect {
        patch.batch.burnt_hives.push((pos, old, hive));
    }
    Ok(true)
}

pub(in crate::play::world::farming) fn destroy(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    pos: Pos,
    state: &BlockState,
    replacement: BlockState,
    roll: Option<(&mut impl RandomSource, f32)>,
) -> io::Result<Option<Removal>> {
    if !supported(state, patch.ground.barrel_rows) {
        return Ok(None);
    }
    let partner = partner(patch, pos, state)?;
    let key = cell(pos);
    let mut staged = patch.terrain[&key].clone();
    let Some(contents) = take(patch, Arc::make_mut(&mut staged), pos, state)? else {
        return Ok(None);
    };
    let mut items = if let Some((random, fraction)) = roll {
        let id = state.name().to_string_lossy();
        if let Some(mut loot) = contents.loot {
            // Of the dynamic drops above only banner stacks are subject to
            // BlockLootSubProvider.applyExplosionCondition.
            if chunk::Banner::dye_name(&id).is_some()
                && fraction < 1.
                && random.next_float() >= 1. / (1. / fraction)
            {
                loot.clear();
            }
            loot
        } else if let Some(loot) = patch
            .sim
            .loot
            .as_ref()
            .and_then(|t| t.exploded(patch.registry, state, random, fraction))
        {
            loot
        } else {
            return Ok(None);
        }
    } else {
        // EnderDragon.checkWalls omits getDrops entirely at zero yield.
        // removeBlock still invokes BlockEntity.preRemoveSideEffects.
        Vec::new()
    };
    if let Some(name) = contents.name
        && let Some(storage) = items.iter_mut().find(|i| *state.name() == i.id.as_str())
    {
        storage.set_custom_name(Some(&name))?;
    }
    let mut loot = Vec::with_capacity(items.len());
    for item in items {
        let limit = crate::drops::stack_limit(&item, patch.registry)?;
        loot.push((item, limit));
    }
    let mut drops = if contents.inventory.is_empty() {
        Vec::new()
    } else {
        precipitation::with_level_random(|random| {
            patch
                .ground
                .scatter_contents(chunks, pos.map(f64::from), &contents.inventory, random)
        })?
    };
    if let Some((origin, item)) = contents.separate {
        drops.extend(
            patch
                .ground
                .prepare(chunks, ground::Source::Mob(origin), vec![item])?,
        );
    }

    // Make all palette and inventory edits on private snapshots. This also
    // preserves the in-order revision for each half in a single column.
    let removed = edit(Arc::make_mut(&mut staged), pos, replacement)?;
    let mut split = None;
    if let Some((at, single)) = partner {
        let other = cell(at);
        split = Some(if key == other {
            edit(Arc::make_mut(&mut staged), at, single)?
        } else {
            let mut neighbor = patch.terrain[&other].clone();
            let change = edit(Arc::make_mut(&mut neighbor), at, single)?;
            patch.terrain.insert(other, neighbor);
            change
        });
    }
    patch.terrain.insert(key, staged);
    for change in std::iter::once(removed).chain(split) {
        patch.batch.notify_neighbors.push(patch.batch.edits.len());
        patch.batch.edits.push(change);
    }
    patch.batch.items.extend(drops);
    let center = pos.map(|v| f64::from(v) + 0.5);
    patch.batch.experience.extend(
        contents
            .xp
            .into_iter()
            .map(|xp| (center, xp, OrbOrigin::Furnace(None))),
    );
    Ok(Some(Removal {
        loot,
        effect: contents.effect,
    }))
}
