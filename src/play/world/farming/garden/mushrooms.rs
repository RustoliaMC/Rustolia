//! MushroomBlock. A bonemeal failure after removing the mushroom
//! restores it, which is still a captured change for growth events.
use super::*;

pub(in crate::play::world::farming) fn ticks(s: &BlockState) -> bool {
    *s.name() == BROWN || *s.name() == RED
}

pub(super) fn survives(patch: &mut Patch<'_>, pos: Pos, unknown: bool) -> io::Result<bool> {
    let below = offset(pos, 0);
    if !patch.sim.dimension.build_range().contains(&below[1]) {
        return Ok(false);
    }
    let Some(ground) = patch.block(below) else {
        return Ok(unknown);
    };
    if matches!(
        ground.name().to_string_lossy().as_str(),
        "minecraft:mycelium"
            | "minecraft:podzol"
            | "minecraft:crimson_nylium"
            | "minecraft:warped_nylium"
    ) {
        return Ok(true);
    }
    if !patch
        .registry
        .chunk_metadata(&ground)
        .is_some_and(|m| m.solid_render)
    {
        return Ok(false);
    }
    let (sky, light) = patch.light.sample(&patch.terrain, patch.registry, pos)?;
    Ok(light < 13 && (!patch.sim.dimension.skylight() || sky < 13))
}

fn nearby([x, y, z]: Pos, r: &mut impl RandomSource) -> Pos {
    [
        x + r.next_bounded(3) - 1,
        y + r.next_bounded(2) - r.next_bounded(2),
        z + r.next_bounded(3) - 1,
    ]
}

pub(in crate::play::world::farming) fn random_tick(
    patch: &mut Patch<'_>,
    origin @ [x, y, z]: Pos,
    old: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if random.next_float() >= 1. / 25. {
        return Ok(());
    }
    let mut count = 0;
    for dy in -1..=1 {
        if !patch.sim.dimension.build_range().contains(&(y + dy)) {
            continue;
        }
        for dz in -4..=4 {
            for dx in -4..=4 {
                let Some(found) = patch.block([x + dx, y + dy, z + dz]) else {
                    return Ok(());
                };
                count += i32::from(found.name() == old.name());
                if count > 4 {
                    return Ok(());
                }
            }
        }
    }
    let mut pos = origin;
    let mut next = nearby(pos, random);
    for _ in 0..4 {
        if air(patch, next) && survives(patch, next, false)? {
            pos = next;
        }
        next = nearby(pos, random);
    }
    if air(patch, next)
        && survives(patch, next, false)?
        && let Some(new) = fire::spread_proposal(patch, origin, next, old.clone())
    {
        patch.set(next, new)?;
    }
    Ok(())
}

pub(super) fn grow(
    patch: &mut Patch<'_>,
    pos: Pos,
    current: &BlockState,
    red: bool,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let height_range = patch.sim.dimension.build_range();
    if !height_range.contains(&(pos[1] + if red { 6 } else { 7 })) {
        return Ok(false);
    }
    if f64::from(random.next_float()) >= 0.4 {
        return Ok(true);
    }
    let rules = &patch.sim.garden;
    let index = usize::from(red);
    let shape = &rules.shapes[index];
    let height = MushroomShape::height(random);
    let feature = if red {
        "minecraft:huge_red_mushroom"
    } else {
        "minecraft:huge_brown_mushroom"
    };
    let valid = pos[1] > height_range.start
        && height_range.contains(&(pos[1] + height + 1))
        && patch
            .block(offset(pos, 0))
            .is_some_and(|s| rules.soil[index].contains(&s.name().to_string_lossy()))
        && shape.fits(pos, height, |at| {
            at == pos
                || patch.block(at).is_some_and(|s| {
                    patch.registry.is_air(&s) || rules.clear.contains(&s.name().to_string_lossy())
                })
        });
    if !valid {
        return patch.grow_tree(pos, feature, vec![(pos, current.clone())], true);
    }
    // The cleared origin is the first entry even though the stem is
    // placed after the cap. Retain that order in the listener snapshot.
    let mut changes = vec![(pos, state(patch.registry, rules.stem)?)];
    for (at, id) in shape.blocks(pos, height, rules.stem) {
        if at == pos {
            continue;
        }
        let Some(old) = patch.block(at) else {
            return Ok(false);
        };
        if patch.writing.contains(&cell(at)) {
            return Ok(false);
        }
        if patch.registry.is_air(&old) || rules.replaceable.contains(&old.name().to_string_lossy())
        {
            changes.push((at, state(patch.registry, id)?));
        }
    }
    patch.grow_tree(pos, feature, changes, true)
}
