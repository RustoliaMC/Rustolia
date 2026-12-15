//! DarkOakTrunkPlacer and DarkOakFoliagePlacer, rooted at the northwest sapling.
use super::{HORIZONTAL, Pos, TreeWorld};
use crate::random::RandomSource;

pub(crate) trait World: TreeWorld {
    fn air_or_leaves(&self, pos: Pos) -> bool;
}

const SQUARE: [[i32; 2]; 4] = [[0, 0], [1, 0], [0, 1], [1, 1]];

pub(crate) fn grow(
    world: &mut impl World,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    let height = 6 + random.next_bounded(3) + random.next_bounded(2);
    let top = y + height - 1;
    if y <= world.min_y() || top + 2 > world.max_y() {
        return None;
    }
    // ThreeLayersFeatureSize(1, 1, 0, 1, 2). The last clearance row
    // can lie just beyond the ceiling, where Java reads void air.
    for yy in y..=(top + 2).min(world.max_y() - 1) {
        let r = if yy == y {
            0
        } else if yy < top {
            1
        } else {
            2
        };
        for dx in -r..=r {
            for dz in -r..=r {
                if !world.clear([x + dx, yy, z + dz]) {
                    return None;
                }
            }
        }
    }

    let mut trunks = Vec::new();
    for [dx, dz] in SQUARE {
        let pos = [x + dx, y - 1, z + dz];
        if world.soil(pos) {
            trunks.push(pos);
        }
    }
    let [dx, dz] = HORIZONTAL[random.next_bounded(4) as usize];
    let lean = height - random.next_bounded(4);
    let steps = 2 - random.next_bounded(3);
    let (mut tx, mut tz) = (x, z);
    for dy in 0..height {
        if (lean..lean + steps).contains(&dy) {
            tx += dx;
            tz += dz;
        }
        // A replaceable vine at the northwest corner passes clearance
        // but suppresses all four logs on this row.
        if world.air_or_leaves([tx, y + dy, tz]) {
            for [ox, oz] in SQUARE {
                place_log(world, &mut trunks, [tx + ox, y + dy, tz + oz]);
            }
        }
    }

    // Hanging branches use the original columns, even when the top leans.
    // All branch lengths are drawn before the optional crown cap.
    let mut branches = Vec::new();
    for ox in -1..=2 {
        for oz in -1..=2 {
            if (0..=1).contains(&ox) && (0..=1).contains(&oz) {
                continue;
            }
            if random.next_bounded(3) == 0 {
                let length = 2 + random.next_bounded(3);
                for depth in 1..=length {
                    place_log(world, &mut trunks, [x + ox, top - depth, z + oz]);
                }
                branches.push([x + ox, top, z + oz]);
            }
        }
    }

    let mut leaves = Vec::new();
    let main = [tx, top, tz];
    row(world, &mut leaves, main, 2, -1, true);
    row(world, &mut leaves, main, 3, 0, true);
    row(world, &mut leaves, main, 2, 1, true);
    if random.next_boolean() && top + 2 < world.max_y() {
        row(world, &mut leaves, main, 0, 2, true);
    }
    for branch in branches {
        row(world, &mut leaves, branch, 2, -1, false);
        row(world, &mut leaves, branch, 1, 0, false);
    }
    if trunks.is_empty() && leaves.is_empty() {
        return None;
    }
    Some((trunks, leaves))
}

fn place_log(world: &mut impl TreeWorld, trunks: &mut Vec<Pos>, pos: Pos) {
    if world.replaceable(pos) {
        world.log(pos, 1);
        trunks.push(pos);
    }
}

fn row(
    world: &mut impl TreeWorld,
    leaves: &mut Vec<Pos>,
    [x, y, z]: Pos,
    radius: i32,
    dy: i32,
    double: bool,
) {
    let offset = i32::from(double);
    let distance = |v: i32| v.abs().min((v - offset).abs());
    // The middle row tests signed offsets before folding around the two
    // trunk columns, so its corner cutouts are intentionally asymmetric.
    let edge = |v| v == -radius || v >= radius;
    for dx in -radius..=radius + offset {
        for dz in -radius..=radius + offset {
            if (dy == 0 && double && edge(dx) && edge(dz))
                || (dy == -1 && !double && dx.abs() == radius && dz.abs() == radius)
                || (dy == 1 && distance(dx) + distance(dz) > radius * 2 - 2)
            {
                continue;
            }
            let pos = [x + dx, y + dy, z + dz];
            if world.leaf(pos) {
                leaves.push(pos);
            }
        }
    }
}
