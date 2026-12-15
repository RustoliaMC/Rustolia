//! CherryTrunkPlacer and CherryFoliagePlacer for the two cherry features.
use super::{Attachment, HORIZONTAL, Pos, RandomSource, TreeWorld};

pub(super) fn trunk(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    height: i32,
    trunks: &mut Vec<Pos>,
) -> Vec<Attachment> {
    let first = (height - 1 + random.next_int_inclusive(-4, -3)).max(0);
    // The second UniformInt still consumes a draw with a singleton range,
    // including when the weighted branch count subsequently rolls one.
    let mut second = (height - 1 + random.next_int_inclusive(-4, -4)).max(0);
    if second >= first {
        second += 1;
    }
    let count = 1 + random.next_bounded(3);
    let trunk_height = match count {
        3 => height,
        2 => first.max(second) + 1,
        _ => first + 1,
    };
    let mut log = |pos, axis| {
        if world.replaceable(pos) {
            world.log(pos, axis);
            trunks.push(pos);
        }
    };
    for dy in 0..trunk_height {
        log([x, y + dy, z], 1);
    }

    let mut centers = Vec::with_capacity(count as usize);
    if count == 3 {
        centers.push(([x, y + trunk_height, z], 0));
    }
    let [dx, dz] = HORIZONTAL[random.next_bounded(4) as usize];
    let axis = if dx == 0 { 2 } else { 0 };
    let mut branch = |dx: i32, dz: i32, start: i32| {
        let end = height - 1 + random.next_int_inclusive(-1, 0);
        let extend = i32::from(start < trunk_height - 1 || end < start);
        let length = random.next_int_inclusive(2, 4) + extend;
        let mut dy = start;
        let mut step = 0;
        while step < length || dy != end {
            // The opening one or two logs are horizontal. Every later step
            // rolls a direction, even with just one possible axis left.
            let vertical = (end - dy).abs();
            let distance = vertical + length - step;
            let up_or_down =
                step > extend && random.next_float() < vertical as f32 / distance as f32;
            if up_or_down {
                dy += (end - dy).signum();
            } else {
                step += 1;
            }
            log(
                [x + dx * step, y + dy, z + dz * step],
                if up_or_down { 1 } else { axis },
            );
        }
        centers.push(([x + dx * length, y + end + 1, z + dz * length], 0));
    };
    branch(dx, dz, first);
    if count >= 2 {
        branch(-dx, -dz, second);
    }
    centers
}

pub(super) fn skip(x: i32, z: i32, y: i32, r: i32, random: &mut impl RandomSource) -> bool {
    // Both shipped feature JSONs use 0.25 for corner_hole_chance, as
    // serialized by the codec's wideBottomLayerHoleChance getter.
    if y == -1 && (x == r || z == r) && random.next_float() < 0.25 {
        return true;
    }
    let corner = x == r && z == r;
    if r > 2 {
        corner || (x + z > 2 * r - 2 && random.next_float() < 0.25)
    } else {
        corner && random.next_float() < 0.25
    }
}

/// Visit the perimeter right after each lower row. FoliageSetter.isSet
/// includes leaves placed by earlier branches and hanging extensions.
pub(super) fn hang(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    dy: i32,
    r: i32,
    leaves: &mut Vec<Pos>,
) {
    for [dx, dz] in HORIZONTAL {
        for step in -r..r {
            let mut p = [x - dz * r + dx * step, y + dy, z + dx * r + dz * step];
            if !leaves.contains(&p) {
                continue;
            }
            for chance in [0.16666667, 0.33333334] {
                p[1] -= 1;
                let distance = (p[0] - x).abs() + (p[1] - (y - 1)).abs() + (p[2] - z).abs();
                if distance >= 7 || random.next_float() > chance || !world.leaf(p) {
                    break;
                }
                leaves.push(p);
            }
        }
    }
}
