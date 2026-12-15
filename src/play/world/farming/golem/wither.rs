//! WitherSkullBlock: the dispenser may place any of the three skulls,
//! whereas construction requires the full pattern after placement.
use super::*;
use crate::properties::Difficulty;

pub(in crate::play::world::farming) const SKULL: &str = "minecraft:wither_skeleton_skull";
const WALL: &str = "minecraft:wither_skeleton_wall_skull";

pub(in crate::play::world) fn head(state: &BlockState) -> bool {
    *state.name() == SKULL || *state.name() == WALL
}

fn base(state: &BlockState) -> bool {
    *state.name() == "minecraft:soul_sand" || *state.name() == "minecraft:soul_soil"
}

struct Pattern {
    blocks: [Pos; 9],
    yaw: f32,
}

// BlockPattern.find enumerates origins in BlockPos order, then forwards,
// then up. Patterns may be sideways or upside-down. The top row of the
// dispenser base pattern consists of wildcards, including occupied cells.
fn find(patch: &Patch<'_>, pos: Pos, full: bool) -> Option<Pattern> {
    for origin in origins(pos) {
        if full && !patch.block(origin).as_ref().is_some_and(head) {
            continue;
        }
        for [x, y, z] in DIRECTIONS {
            for up @ [a, b, c] in DIRECTIONS {
                let right = [y * c - z * b, z * a - x * c, x * b - y * a];
                if right == [0; 3]
                    || !patch
                        .block(at(origin, right, up, 1))
                        .as_ref()
                        .is_some_and(base)
                {
                    continue;
                }
                let blocks = std::array::from_fn(|i| at(origin, right, up, i));
                if (0..9).all(|i| {
                    patch.block(blocks[i]).is_some_and(|state| match i {
                        0 | 3 | 6 => !full || head(&state),
                        2 | 8 => patch.registry.is_air(&state),
                        _ => base(&state),
                    })
                }) {
                    return Some(Pattern {
                        blocks,
                        yaw: if x != 0 { 0. } else { 90. },
                    });
                }
            }
        }
    }
    None
}

pub(in crate::play::world::farming) fn dispense(
    patch: &mut Patch<'_>,
    pos: Pos,
    face: usize,
) -> io::Result<bool> {
    if patch.sim.difficulty() == Difficulty::Peaceful
        || !patch.sim.dimension.build_range().contains(&(pos[1] - 2))
        || !patch
            .block(pos)
            .is_some_and(|old| patch.registry.is_air(&old))
    {
        return Ok(false);
    }
    let Some(owner) = patch.sim.owner.upgrade() else {
        return Ok(false);
    };
    let Some(pattern) = find(patch, pos, false) else {
        return Ok(false);
    };
    if pattern.blocks.iter().any(|&p| !owner.owns(cell(p)))
        || !patch.terrain[&cell(pos)].bed_space(pos)
    {
        return Ok(false);
    }
    // SegmentedAnglePrecision.fromDirection maps vertical faces to zero.
    // DispenseItemBehavior uses a new default skull without stack components.
    let state = BlockState::new(SKULL)
        .with_property("powered", "false")
        .with_property("rotation", ["0", "0", "8", "0", "4", "12"][face]);
    if !patch.set_inner(pos, state, true)? {
        return Ok(false);
    }
    Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap()).place_music(pos, None)?;
    patch.batch.notify_neighbors.push(0);
    Ok(true)
}

pub(in crate::play::world) fn construct(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    pos: Pos,
) -> io::Result<()> {
    if sim.difficulty() == Difficulty::Peaceful {
        return Ok(());
    }
    let Some(owner) = sim.owner.upgrade() else {
        return Ok(());
    };
    let mut patch = Patch::new(sim, chunks, ground);
    if !patch.block(pos).as_ref().is_some_and(head)
        || patch.terrain[&cell(pos)].pick_skull(pos).is_err()
    {
        return Ok(());
    }
    let Some(Pattern { blocks, yaw }) = find(&patch, pos, true) else {
        return Ok(());
    };
    // Preserve the intact pattern for EntityConstructEvent and the
    // subsequent CreatureSpawnEvent. A veto leaves all three heads placed.
    let mut before = HashMap::new();
    for p in blocks {
        let key = cell(p);
        if !owner.owns(key) || patch.writing.contains(&key) {
            return Ok(());
        }
        before
            .entry(key)
            .or_insert_with(|| patch.terrain[&key].clone());
    }
    let air = BlockState::new("minecraft:air");
    for pos @ [x, y, z] in blocks {
        let column = Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap());
        let Some(old) = column.block(x, y, z).cloned() else {
            return Ok(());
        };
        let Some(id) = patch.registry.block_id(&old) else {
            return Ok(());
        };
        if head(&old) {
            if column.remove_skull(pos).is_err() {
                return Ok(());
            }
        } else if !column.bed_space(pos) {
            return Ok(());
        }
        if old != air {
            column
                .set_block(x, y, z, air.clone())
                .map_err(io::Error::other)?;
            patch.batch.notify_neighbors.push(patch.batch.edits.len());
            patch.batch.edits.push(Edit {
                pos,
                old,
                new: air.clone(),
                revision: column.block_revision(),
                fire_delay: None,
                thawed: false,
            });
        }
        patch.batch.events.push((pos, 2001, id));
    }
    if let Some(mob) = sim.new_construct(&blocks, before, owner, Some(yaw))? {
        patch.batch.block_spawns.push(mob);
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
    }
    Ok(())
}
