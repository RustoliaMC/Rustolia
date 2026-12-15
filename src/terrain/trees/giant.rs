//! GiantTrunkPlacer shared by 2x2 spruce and jungle, plus MegaPineFoliagePlacer.
use super::{Pos, TreeWorld};
use crate::random::RandomSource;

pub(crate) fn grow(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    pine: bool,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    // TreeFeature samples both heights before checking clearance. Radius,
    // offset and both state providers are constant in these two features.
    let height = 13 + random.next_bounded(3) + random.next_bounded(15);
    let crown = if pine {
        random.next_int_inclusive(3, 7)
    } else {
        random.next_int_inclusive(13, 17)
    };
    let trunks = trunk(world, [x, y, z], height)?;
    let top = y + height;
    // The jagged edge depends on absolute Y and the previous smooth radius.
    let mut leaves = Vec::new();
    let mut previous = 0;
    for yy in top - crown..=top {
        let depth = top - yy;
        let smooth = (depth as f32 / crown as f32 * 3.5).floor() as i32;
        let radius = smooth + i32::from(depth > 0 && smooth == previous && yy & 1 == 0);
        previous = smooth;
        row(world, &mut leaves, [x, yy, z], radius, true);
    }
    if trunks.is_empty() && leaves.is_empty() {
        return None;
    }
    Some((trunks, leaves))
}

pub(super) fn trunk(world: &mut impl TreeWorld, [x, y, z]: Pos, height: i32) -> Option<Vec<Pos>> {
    let top = y + height;
    let max_y = world.max_y();
    if y <= world.min_y() || top + 1 > max_y {
        return None;
    }
    // TwoLayersFeatureSize(1, 1, 2) is centered on the northwest sapling.
    // A final clearance row above the build limit reads as void air.
    for yy in y..=(top + 1).min(max_y - 1) {
        let r = if yy == y { 1 } else { 2 };
        for dx in -r..=r {
            for dz in -r..=r {
                if !world.clear([x + dx, yy, z + dz]) {
                    return None;
                }
            }
        }
    }

    // Ground and log placements use different orders. The last trunk row
    // has only its northwest log.
    let mut trunks = Vec::new();
    for [dx, dz] in [[0, 0], [1, 0], [0, 1], [1, 1]] {
        let pos = [x + dx, y - 1, z + dz];
        if world.soil(pos) {
            trunks.push(pos);
        }
    }
    for yy in y..top {
        for [dx, dz] in [[0, 0], [1, 0], [1, 1], [0, 1]] {
            let pos = [x + dx, yy, z + dz];
            if world.clear(pos) && world.replaceable(pos) {
                world.log(pos, 1);
                trunks.push(pos);
            }
            if yy == top - 1 {
                break;
            }
        }
    }

    Some(trunks)
}

// Both giant foliage placers use the same cutoffs. Double trunks measure
// distance from the nearer of the two columns along each axis.
pub(super) fn row(
    world: &mut impl TreeWorld,
    leaves: &mut Vec<Pos>,
    [x, y, z]: Pos,
    radius: i32,
    double: bool,
) {
    let offset = i32::from(double);
    let distance = |v: i32| v.abs().min((v - offset).abs());
    for dx in -radius..=radius + offset {
        let a = distance(dx);
        for dz in -radius..=radius + offset {
            let b = distance(dz);
            if a + b >= 7 || a * a + b * b > radius * radius {
                continue;
            }
            let pos = [x + dx, y, z + dz];
            if world.leaf(pos) {
                leaves.push(pos);
            }
        }
    }
}

/// AlterGroundDecorator visits the first provider match in each column.
/// `logs` includes any changed soil and must be in tree decorator order.
/// The visitor can stop a column early for an obstruction below its root.
pub(crate) fn alter_ground(
    logs: &[Pos],
    random: &mut impl RandomSource,
    mut stop: impl FnMut(Pos, i32) -> bool,
) {
    let mut circle = |[x, y, z]: Pos| {
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                if dx.abs() == 2 && dz.abs() == 2 {
                    continue;
                }
                for dy in (-3..=2).rev() {
                    let pos = [x + dx, y + dy, z + dz];
                    if stop(pos, dy) {
                        break;
                    }
                }
            }
        }
    };
    let Some(&[_, lowest, _]) = logs.first() else {
        return;
    };
    for [x, y, z] in logs.iter().copied().take_while(|p| p[1] == lowest) {
        for [dx, dz] in [[-1, -1], [2, -1], [-1, 2], [2, 2]] {
            circle([x + dx, y, z + dz]);
        }
        // Interior draws still consume one of the five attempts.
        for _ in 0..5 {
            let placement = random.next_bounded(64);
            let (dx, dz) = (placement % 8, placement / 8);
            if matches!(dx, 0 | 7) || matches!(dz, 0 | 7) {
                circle([x - 3 + dx, y, z - 3 + dz]);
            }
        }
    }
}
