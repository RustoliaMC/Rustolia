//! PoplarTrunkPlacer and PoplarFoliagePlacer in the dappled forest.
use super::{Pos, TreeWorld};
use crate::random::RandomSource;

pub(crate) trait World: TreeWorld {
    fn fresh_leaf(&self, pos: Pos) -> bool;
}

pub(crate) fn grow(
    world: &mut impl World,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    let height = 7 + random.next_bounded(5) + random.next_bounded(1);
    let layers = 5 + random.next_bounded(2);
    let radius: i32 = match random.next_bounded(12) {
        0..=4 => 4,
        5..=9 => 5,
        10 => 6,
        _ => 7,
    };
    if y <= world.min_y() || y + height + 1 > world.max_y() {
        return None;
    }
    for dy in 0..=height + 1 {
        let r = if dy == 0 { 0 } else { 2 };
        for dx in -r..=r {
            for dz in -r..=r {
                if y + dy < world.max_y() && !world.clear([x + dx, y + dy, z + dz]) {
                    return None;
                }
            }
        }
    }
    let mut logs = Vec::new();
    if world.soil([x, y - 1, z]) {
        logs.push([x, y - 1, z]);
    }
    let base = y + height - 4;
    let mut log = |pos, axis| {
        if world.replaceable(pos) {
            world.log(pos, axis);
            logs.push(pos);
        }
    };
    for yy in y..y + height {
        log([x, yy, z], 1);
        // The placer shuffles all six Directions before it decides if the
        // current trunk row can carry branches, then discards UP and DOWN.
        let mut directions = [[0, 0], [0, 0], [0, -1], [0, 1], [-1, 0], [1, 0]];
        for i in (1..directions.len()).rev() {
            directions.swap(i, random.next_bounded(i as i32 + 1) as usize);
        }
        if yy == base - 1 {
            let count = random.next_int_inclusive(1, 4);
            for [dx, dz] in directions
                .into_iter()
                .filter(|&dir| dir != [0, 0])
                .take(count as usize)
            {
                log([x + dx, yy, z + dz], if dx == 0 { 2 } else { 0 });
            }
        }
    }

    let flip = random.next_boolean();
    let mut leaves = Vec::new();
    for dy in (-1..layers).rev() {
        let partial = dy >= layers - 2;
        let r = if dy == layers - 1 {
            radius - 2
        } else if dy >= layers - 3 || dy == 0 {
            radius - 1
        } else if dy == -1 {
            2
        } else {
            radius
        };
        for dx in -r..=r {
            for dz in -r..=r {
                if partial && (dx.abs() == r || dz.abs() == r) {
                    continue;
                }
                let small = if flip { dx * dz > 0 } else { dx * dz < 0 };
                let cut = if small { r - 1 } else { r + i32::from(partial) };
                let hole = i32::from(random.next_float() <= 0.15);
                if dx.abs() + dz.abs() > 2 * r - cut - hole {
                    continue;
                }
                let pos = [x + dx, base + dy, z + dz];
                if pos[1] < world.max_y() && world.leaf(pos) {
                    leaves.push(pos);
                }
            }
        }
        if dy == 1 {
            // The horizontal branches use the foliage setter. Retain these
            // positions in the leaf set even after writing the logs.
            let yy = base + layers - 4;
            let span = radius - 4;
            for dx in -span..=span {
                for dz in -span..=span {
                    if dx != 0 && dz != 0 {
                        continue;
                    }
                    let pos = [x + dx, yy, z + dz];
                    if world.fresh_leaf(pos) {
                        world.log(pos, if dz == 0 { 0 } else { 2 });
                        if !leaves.contains(&pos) {
                            leaves.push(pos);
                        }
                    }
                }
            }
        }
    }
    (!logs.is_empty() || !leaves.is_empty()).then_some((logs, leaves))
}

/// ShelfMushroomDecorator retains the first successful side on each
/// standing trunk row. Fallen logs try both sides of their axis.
pub(crate) fn shelves<R: RandomSource>(
    logs: &[Pos],
    random: &mut R,
    chance: f32,
    mut place: impl FnMut(Pos, Pos, usize, bool, &mut R) -> bool,
) {
    if random.next_float() >= chance || logs.is_empty() {
        return;
    }
    let first = logs[0];
    let last = logs[logs.len() - 1];
    let fallen = first[1] == last[1];
    let faces = if fallen {
        if first[0] != last[0] { [0, 2] } else { [1, 3] }
    } else {
        let start = random.next_bounded(4) as usize;
        [start, (start + 1) % 4]
    };
    for &[x, y, z] in logs {
        if !fallen && !(1..=4).contains(&(y - first[1])) {
            continue;
        }
        for i in faces {
            if random.next_float() > 0.25 {
                continue;
            }
            let [dx, dz] = super::HORIZONTAL[i];
            let pos = [x + dx, y, z + dz];
            if place([x, y, z], pos, i, fallen, random) && !fallen {
                break;
            }
        }
    }
}
