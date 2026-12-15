//! ChorusFlowerBlock and ChorusPlantBlock. Changes in shape are immediate,
//! but the joint and its attached flowers recheck support one tick later.
use super::*;
use crate::random::RandomSource;

pub(super) const FLOWER: &str = "minecraft:chorus_flower";
pub(super) const PLANT: &str = "minecraft:chorus_plant";
const SIDES: [usize; 4] = [2, 5, 3, 4]; // Plane.HORIZONTAL

pub(super) fn is_chorus(state: &BlockState) -> bool {
    *state.name() == PLANT || *state.name() == FLOWER
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Air,
    EndStone,
    Joint,
    Flower,
    Other,
}

fn get(patch: &Patch<'_>, pos: Pos) -> Option<Cell> {
    if !patch.sim.dimension.build_range().contains(&pos[1]) {
        return Some(Cell::Air);
    }
    let block = patch.block(pos)?;
    Some(match block.name().to_string_lossy().as_str() {
        PLANT => Cell::Joint,
        FLOWER => Cell::Flower,
        "minecraft:end_stone" => Cell::EndStone,
        _ if patch.registry.chunk_metadata(&block)?.is_air => Cell::Air,
        _ => Cell::Other,
    })
}

fn survives(patch: &Patch<'_>, pos: Pos, stem: bool) -> Option<bool> {
    let below = get(patch, offset(pos, 0))?;
    let rooted = matches!(below, Cell::Joint | Cell::EndStone);
    if !stem {
        if below != Cell::Air {
            return Some(rooted);
        }
        let mut branch = false;
        for face in SIDES {
            match get(patch, offset(pos, face))? {
                Cell::Joint if !branch => branch = true,
                Cell::Air => {}
                _ => return Some(false),
            }
        }
        return Some(branch);
    }
    let enclosed = below != Cell::Air && get(patch, offset(pos, 1))? != Cell::Air;
    for face in SIDES {
        let other = offset(pos, face);
        if get(patch, other)? == Cell::Joint {
            if enclosed {
                return Some(false);
            }
            if matches!(get(patch, offset(other, 0))?, Cell::Joint | Cell::EndStone) {
                return Some(true);
            }
        }
    }
    Some(rooted)
}

fn connections(patch: &Patch<'_>, pos: Pos) -> Option<BlockState> {
    let mut state = BlockState::new(PLANT);
    for (face, key) in ["down", "up", "north", "south", "west", "east"]
        .into_iter()
        .enumerate()
    {
        let other = get(patch, offset(pos, face))?;
        let attached =
            matches!(other, Cell::Joint | Cell::Flower) || (face == 0 && other == Cell::EndStone);
        state = state.with_property(key, if attached { "true" } else { "false" });
    }
    Some(state)
}

fn flower(age: i32) -> BlockState {
    BlockState::new(FLOWER).with_property("age", age.to_string())
}

pub(super) fn placement(patch: &Patch<'_>, pos: Pos, stem: bool) -> Option<BlockState> {
    survives(patch, pos, stem)?.then_some(())?;
    if stem {
        connections(patch, pos)
    } else {
        Some(flower(0))
    }
}

pub(super) fn update(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<bool> {
    let stem = *state.name() == PLANT;
    match survives(patch, pos, stem) {
        Some(false) => return Ok(true),
        Some(true) if stem => {
            if let Some(next) = connections(patch, pos) {
                patch.set(pos, next)?;
            }
        }
        _ => {}
    }
    Ok(false)
}

pub(super) fn tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    let stem = *state.name() == PLANT;
    if survives(patch, pos, stem) == Some(false)
        && patch.set(pos, BlockState::new("minecraft:air"))?
    {
        if let Some(id) = patch.registry.block_id(state) {
            patch.batch.events.push((pos, 2001, id));
        }
        // Only a joint drops fruit. A flower requires THIS_ENTITY, which
        // is absent on support loss, unlike harvest and projectile hits.
        if stem && precipitation::with_level_random(|r| Ok(r.next_bounded(2) == 1))? {
            patch.drops.push((
                ground::Source::Block(pos),
                Item::new("minecraft:chorus_fruit", 1)?,
            ));
        }
    }
    Ok(())
}

fn spread(patch: &mut Patch<'_>, from: Pos, to: Pos, age: i32) -> io::Result<bool> {
    if let Some(next) = fire::spread_proposal(patch, from, to, flower(age)) {
        patch.set(to, next)?;
        patch.batch.events.push((to, 1033, 0));
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let age = state
        .property("age")
        .and_then(|s| s.to_string_lossy().parse::<i32>().ok())
        .unwrap_or(0);
    let above = offset(pos, 1);
    if age >= 5
        || !patch.sim.dimension.build_range().contains(&above[1])
        || get(patch, above) != Some(Cell::Air)
    {
        return Ok(());
    }
    // A failed branching attempt permanently kills a flower. Defer the
    // decision when its two-block footprint would cross an unavailable seam.
    for dx in [-2, 2] {
        for dz in [-2, 2] {
            let key = cell([x + dx, y, z + dz]);
            if !patch.terrain.contains_key(&key) || patch.writing.contains(&key) {
                return Ok(());
            }
        }
    }
    let mut rooted = false;
    let upwards = match get(patch, offset(pos, 0)) {
        Some(Cell::Air | Cell::EndStone) => true,
        Some(Cell::Joint) => {
            let mut height = 1;
            for _ in 0..4 {
                let below = get(patch, [x, y - height - 1, z]);
                if below != Some(Cell::Joint) {
                    rooted = below == Some(Cell::EndStone);
                    break;
                }
                height += 1;
            }
            height < 2 || height <= random.next_bounded(if rooted { 5 } else { 4 })
        }
        _ => false,
    };
    let empty = |patch: &Patch<'_>, at| get(patch, at) == Some(Cell::Air);
    let clear = |patch: &Patch<'_>, at, ignore| {
        SIDES
            .into_iter()
            .all(|f| Some(f) == ignore || empty(patch, offset(at, f)))
    };
    let mut extended = false;
    if upwards && clear(patch, above, None) && empty(patch, offset(above, 1)) {
        if !spread(patch, pos, above, age)? {
            return Ok(());
        }
        extended = true;
    } else if age < 4 {
        for _ in 0..random.next_bounded(4) + i32::from(rooted) {
            let face = SIDES[random.next_bounded(4) as usize];
            let at = offset(pos, face);
            if empty(patch, at) && empty(patch, offset(at, 0)) && clear(patch, at, Some(face ^ 1)) {
                extended |= spread(patch, pos, at, age + 1)?;
            }
        }
    }
    if extended {
        if let Some(stem) = connections(patch, pos) {
            patch.set(pos, stem)?;
        }
    } else if let Some(dead) = fire::grow_proposal(patch, pos, flower(5)) {
        patch.set(pos, dead)?;
        patch.batch.events.push((pos, 1034, 0));
    }
    Ok(())
}
