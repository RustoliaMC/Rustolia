//! MegaJungleTrunkPlacer and MegaJungleFoliagePlacer.
use super::{Pos, TreeWorld, giant};
use crate::random::RandomSource;
use crate::terrain::trig;

/// The straight one-log jungle bush has a zero-width clearance column.
/// BushFoliagePlacer visits the narrowest layer first and rolls a corner
/// test even when the top layer consists of a single position.
pub(crate) fn bush(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    random.next_bounded(1);
    random.next_bounded(1);
    if y <= world.min_y()
        || y + 2 > world.max_y()
        || (y..=(y + 2).min(world.max_y() - 1)).any(|yy| !world.clear([x, yy, z]))
    {
        return None;
    }
    let mut trunks = Vec::new();
    if world.soil([x, y - 1, z]) {
        trunks.push([x, y - 1, z]);
    }
    if world.replaceable([x, y, z]) {
        world.log([x, y, z], 1);
        trunks.push([x, y, z]);
    }
    let mut leaves = Vec::new();
    for radius in 0..=2i32 {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx.abs() == radius && dz.abs() == radius && random.next_bounded(2) == 0 {
                    continue;
                }
                let pos = [x + dx, y + 2 - radius, z + dz];
                if pos[1] < world.max_y() && world.leaf(pos) {
                    leaves.push(pos);
                }
            }
        }
    }
    (!trunks.is_empty() || !leaves.is_empty()).then_some((trunks, leaves))
}

pub(crate) fn grow(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    let height = 10 + random.next_bounded(3) + random.next_bounded(20);
    let mut trunks = giant::trunk(world, [x, y, z], height)?;

    // All branch angles and spacings precede any foliage rolls. Branch logs
    // keep their vertical axis, and even a blocked tip gets a leaf attachment.
    let mut tips = Vec::new();
    let mut h = height - 2 - random.next_bounded(4);
    while h > height / 2 {
        let angle = random.next_float() * std::f32::consts::TAU;
        let (dx, dz) = (trig::cos(angle), trig::sin(angle));
        let mut tip = [x, y + h, z];
        for step in 0..5 {
            // Java casts the relative f32 offsets toward zero before adding
            // the origin. Negative branches depend on this distinction.
            tip[0] = x + (1.5 + dx * step as f32) as i32;
            tip[2] = z + (1.5 + dz * step as f32) as i32;
            let pos = [tip[0], tip[1] - 3 + step / 2, tip[2]];
            if world.replaceable(pos) {
                world.log(pos, 1);
                trunks.push(pos);
            }
        }
        tips.push(tip);
        h -= 2 + random.next_bounded(4);
    }

    // The main crown starts at radius 2 + 1. Branches have a radius
    // offset of -2 and sample their height separately, in placement order.
    let mut leaves = Vec::new();
    for depth in 0..=2 {
        giant::row(
            world,
            &mut leaves,
            [x, y + height - depth, z],
            3 + depth,
            true,
        );
    }
    for [tx, ty, tz] in tips {
        let layers = 1 + random.next_bounded(2);
        for depth in 0..=layers {
            giant::row(world, &mut leaves, [tx, ty - depth, tz], 1 + depth, false);
        }
    }
    if trunks.is_empty() && leaves.is_empty() {
        return None;
    }
    Some((trunks, leaves))
}
