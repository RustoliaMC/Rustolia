//! CarvedPumpkinBlock.onPlace searches a 3×3×3 box in BlockPos order.
//! Placement has already been approved. A failed construction leaves the head.
use super::*;
use crate::redstone::DIRECTIONS;

mod chest;
pub(in crate::play::world) mod wither;

pub(in crate::play::world) fn head(state: &BlockState) -> bool {
    *state.name() == "minecraft:carved_pumpkin" || *state.name() == "minecraft:jack_o_lantern"
}

/// SnowGolem.aiStep samples the four foot corners, including repeated
/// positions after a veto. Natural precipitation height and light gates
/// do not apply. Read prior approved changes from the same owner patch.
pub(in crate::play::world) fn trail(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    live: &crate::scheduler::TickWorld,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    golems: Vec<(i32, crate::play::HitMob)>,
) -> io::Result<()> {
    let mut patch = Patch::new(sim, chunks, ground);
    let mut placed = Vec::new();
    for (actor, source) in golems {
        let [x, y, z] = source.pose.pos;
        if !live.owns(source.pose.chunk()) {
            continue;
        }
        for dz in [-0.25, 0.25] {
            for dx in [-0.25, 0.25] {
                let pos = [x + dx, y, z + dz].map(|v| v.floor() as i32);
                if !live.owns(cell(pos)) {
                    continue;
                }
                let Some(old) = patch.block(pos) else {
                    continue;
                };
                if !patch.registry.is_air(&old) || !snow::survives(&patch, pos) {
                    continue;
                }
                let before = patch.batch.edits.len();
                if frost::form_from(
                    &mut patch,
                    pos,
                    old,
                    snow::layer(1),
                    None,
                    Some((actor, source.clone())),
                )? && patch.batch.edits.len() > before
                {
                    patch.batch.notify_neighbors.push(before);
                    placed.push((pos, actor));
                }
            }
        }
    }
    if !placed.is_empty() {
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
        if let Some(circuit) = sim.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            for (pos, actor) in placed {
                power.game_event(
                    chunks,
                    pos.map(|v| v as f64 + 0.5),
                    "minecraft:block_place",
                    Some(actor),
                );
            }
        }
    }
    Ok(())
}

fn origins([x, y, z]: Pos) -> impl Iterator<Item = Pos> {
    (0..3).flat_map(move |dz| {
        (0..3).flat_map(move |dy| (0..3).map(move |dx| [x + dx, y + dy, z + dz]))
    })
}

fn at(origin: Pos, lateral: Pos, up: Pos, index: usize) -> Pos {
    let column = (index / 3) as i32;
    let row = (index % 3) as i32;
    std::array::from_fn(|i| origin[i] + lateral[i] * column - up[i] * row)
}

pub(super) fn find(patch: &Patch<'_>, pos: Pos) -> Option<Vec<Pos>> {
    // Snow has priority even when the head also completes an iron pattern.
    for origin in origins(pos) {
        if !patch.block(origin).as_ref().is_some_and(head) {
            continue;
        }
        // BlockPattern.find tries each forward direction first. With a
        // one-column pattern every nonparallel forward gives the same cells.
        for forward in DIRECTIONS {
            for up in DIRECTIONS {
                if up == forward || up.map(|n| -n) == forward {
                    continue;
                }
                let snow = [at(origin, [0; 3], up, 1), at(origin, [0; 3], up, 2)];
                if snow.iter().all(|&p| {
                    patch
                        .block(p)
                        .is_some_and(|b| *b.name() == "minecraft:snow_block")
                }) {
                    return Some(vec![origin, snow[0], snow[1]]);
                }
            }
        }
    }
    for origin in origins(pos) {
        if !patch
            .block(origin)
            .is_some_and(|b| patch.registry.is_air(&b))
        {
            continue;
        }
        for [x, y, z] in DIRECTIONS {
            for up @ [a, b, c] in DIRECTIONS {
                let right = [y * c - z * b, z * a - x * c, x * b - y * a];
                if right == [0; 3]
                    || !patch
                        .block(at(origin, right, up, 3))
                        .as_ref()
                        .is_some_and(head)
                {
                    continue;
                }
                let blocks: [Pos; 9] = std::array::from_fn(|i| at(origin, right, up, i));
                if (0..9).all(|i| {
                    patch.block(blocks[i]).is_some_and(|state| match i {
                        3 => head(&state),
                        1 | 4 | 5 | 7 => *state.name() == "minecraft:iron_block",
                        _ => patch.registry.is_air(&state),
                    })
                }) {
                    return Some(blocks.to_vec());
                }
            }
        }
    }
    chest::find(patch, pos)
}

pub(in crate::play::world) fn construct(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    pos: Pos,
) -> io::Result<()> {
    let mut patch = Patch::new(sim, chunks, ground);
    if !patch.block(pos).as_ref().is_some_and(head) {
        return Ok(());
    }
    let Some(blocks) = find(&patch, pos) else {
        return Ok(());
    };
    if stage(&mut patch, blocks)? {
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
    }
    Ok(())
}

/// Carving and dispensing have an additional, uncommitted head placement.
/// A listener veto retains that edit, even though it prevents consumption
/// of the structure itself.
pub(super) fn stage(patch: &mut Patch<'_>, blocks: Vec<Pos>) -> io::Result<bool> {
    let Some(owner) = patch.sim.owner.upgrade() else {
        return Ok(false);
    };
    let mut before = HashMap::new();
    for key in blocks.iter().copied().map(cell) {
        if !owner.owns(key) || patch.writing.contains(&key) {
            return Ok(false);
        }
        before
            .entry(key)
            .or_insert_with(|| patch.terrain[&key].clone());
    }
    let chest = if let [pumpkin, base] = blocks.as_slice() {
        let Some(chest) = chest::Plan::prepare(patch, *pumpkin, *base, &owner) else {
            return Ok(false);
        };
        Some(chest)
    } else {
        None
    };
    let Some(mut mob) = patch.sim.new_construct(&blocks, before, owner, None)? else {
        return Ok(false);
    };
    let air = BlockState::new("minecraft:air");
    for block in blocks {
        let old = patch
            .block(block)
            .ok_or_else(|| invalid("missing golem pattern block"))?;
        let id = patch
            .registry
            .block_id(&old)
            .ok_or_else(|| invalid("unknown golem pattern state"))?;
        if old != air {
            if !patch.set(block, air.clone())? {
                return Err(invalid("unable to consume golem pattern"));
            }
            patch
                .batch
                .notify_neighbors
                .push(patch.batch.edits.len() - 1);
        }
        patch.batch.events.push((block, 2001, id));
    }
    if let Some(chest) = chest {
        chest.install(patch, &mut mob)?;
    }
    patch.batch.block_spawns.push(mob);
    Ok(true)
}

impl World {
    pub(in crate::play) fn carve_pumpkin(
        &self,
        view: &View,
        player: &roster::Slot,
        pos: Pos,
        face: usize,
        hand: u32,
        tool: Item,
    ) -> io::Result<bool> {
        use crate::random::RandomSource;
        use actions::Decision;
        let key = cell(pos);
        if self.mobs.get().is_none()
            || self.ground.get().is_none()
            || !visible(view.center, key)
            || !(2..=5).contains(&face)
            || hand > 1
            || tool.id != "minecraft:shears"
            || tool.count != 1
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, player.profile_id))
        {
            return Ok(false);
        }
        let owner = self.live.clone();
        let events = self.shear_block_events.clone();
        let uuid = player.profile_id;
        let entity = player.id;
        self.apply_player_patch(
            view.center,
            grid(key).collect(),
            false,
            move |patch, chunks| {
                if !owner.owns(key)
                    || patch.writing.contains(&key)
                    || patch
                        .block(pos)
                        .is_none_or(|state| *state.name() != "minecraft:pumpkin")
                    || crate::menu::metadata(patch.registry, &tool).is_err()
                    || !patch.sim.players.get(uuid).is_some_and(|p| {
                        p.id() as i32 == entity
                            && !p.is_retired()
                            && p.attached_chunk().is_some_and(|k| owner.owns(k))
                    })
                {
                    return Ok(Decision::Return(false));
                }
                // minecraft:harvest/carve_pumpkin always rolls one stack of four.
                let mut drops = vec![Item::new("pumpkin_seeds", 4)?];
                if let Some(callback) = events {
                    let Some(approved) = callback(events::ShearBlockEvent {
                        uuid,
                        pos,
                        hand,
                        tool,
                        drops,
                        chunk: patch.terrain[&key].clone(),
                        owner: owner.clone(),
                    }) else {
                        return Ok(Decision::Return(false));
                    };
                    drops = approved;
                }
                if drops.len() > 64
                    || drops.iter().any(|s| {
                        crate::menu::metadata(patch.registry, s).is_err()
                            || s.map_post_processing().is_some()
                    })
                {
                    return Ok(Decision::Return(false));
                }
                let [x, y, z] = pos.map(f64::from);
                let [dx, _, dz] = DIRECTIONS[face].map(f64::from);
                let at = [x + 0.5 + 0.65 * dx, y + 0.1, z + 0.5 + 0.65 * dz];
                let to = cell(at.map(|v| v.floor() as i32));
                if !drops.is_empty() && (!owner.owns(to) || !patch.terrain.contains_key(&to)) {
                    return Ok(Decision::Return(false));
                }
                let mut items = patch
                    .ground
                    .prepare(chunks, ground::Source::Mob(at), drops)?;
                precipitation::with_level_random(|random| {
                    for item in &mut items {
                        item.dispensed([
                            0.05 * dx + random.next_double() * 0.02,
                            0.05,
                            0.05 * dz + random.next_double() * 0.02,
                        ]);
                    }
                    Ok(())
                })?;
                let state = BlockState::new("minecraft:carved_pumpkin")
                    .with_property("facing", ["north", "south", "west", "east"][face - 2]);
                if !patch.set(pos, state)? {
                    return Ok(Decision::Return(false));
                }
                patch.batch.items.extend(items);
                patch.batch.shearing.push((pos, Some(entity)));
                patch.batch.notify_neighbors.push(0);
                if let Some(blocks) = find(patch, pos) {
                    stage(patch, blocks)?;
                }
                Ok(Decision::Publish(true))
            },
        )
    }
}
