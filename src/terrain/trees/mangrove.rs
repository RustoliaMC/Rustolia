//! MangroveRootPlacer, UpwardsBranchingTrunkPlacer and RandomSpreadFoliagePlacer.
//! Simulate all four branches before placing roots. A branch that fails its
//! length budget rejects the whole tree, including any earlier branches.
use super::{HORIZONTAL, HashSet, Pos, RandomSource};

pub(crate) trait Site {
    fn build_range(&self) -> std::ops::Range<i32>;
    fn trunk_clear(&self, p: Pos) -> bool;
    fn root_ok(&self, p: Pos) -> bool;
    fn place_log(&mut self, p: Pos) -> bool;
    fn root(&mut self, p: Pos, random: &mut impl RandomSource, roots: &mut HashSet<Pos>);
    fn leaf(&mut self, p: Pos) -> bool;
}

pub(crate) fn grow(
    world: &mut impl Site,
    tall: bool,
    random: &mut impl RandomSource,
    origin @ [x, y, z]: Pos,
    roots: &mut HashSet<Pos>,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    let (base, range, offset, limit, steps) = if tall {
        (4, 10, [3, 7], 3, 6)
    } else {
        (2, 5, [1, 3], 2, 4)
    };
    let height = base + random.next_bounded(2) + random.next_bounded(range);
    let bottom = y + random.next_int_inclusive(offset[0], offset[1]);
    let top = bottom + height;
    let bounds = world.build_range();
    let max = bounds.end;
    if y <= bounds.start || top + 1 > max {
        return None;
    }
    for yy in bottom..=(top + 1).min(max - 1) {
        let r = if yy - bottom < limit { 0 } else { 2 };
        for dx in -r..=r {
            for dz in -r..=r {
                let p = [x + dx, yy, z + dz];
                if !world.trunk_clear(p) {
                    return None;
                }
            }
        }
    }
    place_roots(world, random, origin, bottom, roots)?;
    let mut trunks = Vec::new();
    let mut attachments = Vec::new();
    let mut place_log = |p| {
        if !world.place_log(p) {
            return false;
        }
        trunks.push(p);
        true
    };
    for yy in bottom..top {
        if place_log([x, yy, z]) && yy + 1 < top && random.next_float() < 0.5 {
            let [dx, dz] = HORIZONTAL[random.next_bounded(4) as usize];
            let start = (random.next_bounded(2) - random.next_bounded(2) - 1).max(0);
            let count = random.next_int_inclusive(1, steps);
            let mut end = [x, yy + start, z];
            for i in start.max(1)..height.min(start + count) {
                end = [end[0] + dx, yy + i, end[2] + dz];
                let placed = place_log(end);
                attachments.push(end);
                end[1] += i32::from(placed);
            }
            if end[1] > yy + 1 {
                attachments.push(end);
                attachments.push([end[0], end[1] - 2, end[2]]);
            }
        }
    }
    attachments.push([x, top, z]);
    let foliage = super::spread_leaves(random, attachments, 70, |p, _| world.leaf(p));
    (!trunks.is_empty() || !foliage.is_empty()).then_some((trunks, foliage))
}

fn place_roots(
    world: &mut impl Site,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    bottom: i32,
    roots: &mut HashSet<Pos>,
) -> Option<()> {
    if (y..bottom).any(|yy| !world.root_ok([x, yy, z])) {
        return None;
    }
    let mut positions = vec![[x, bottom - 1, z]];
    for [dx, dz] in HORIZONTAL {
        let start = [x + dx, bottom, z + dz];
        let mut branch = Vec::new();
        // The whole side must fit within the root budget. Keep duplicates
        // in traversal order, since they affect both the cap and moss RNG.
        simulate(
            start,
            [dx, dz],
            [x, bottom, z],
            0,
            random,
            &|p| world.root_ok(p),
            &mut branch,
        )?;
        positions.extend(branch);
        positions.push(start);
    }
    for p in positions {
        world.root(p, random, roots);
    }
    Some(())
}
fn simulate(
    [x, y, z]: Pos,
    direction @ [dx, dz]: [i32; 2],
    origin: Pos,
    layer: u8,
    random: &mut impl RandomSource,
    valid: &impl Fn(Pos) -> bool,
    branch: &mut Vec<Pos>,
) -> Option<()> {
    if layer == 15 || branch.len() > 15 {
        return None;
    }
    let width = (x - origin[0]).abs() + (y - origin[1]).abs() + (z - origin[2]).abs();
    let mut candidates = [[x, y - 1, z], [x + dx, y - 1, z + dz]];
    let count = if (6..=8).contains(&width) {
        1 + usize::from(random.next_float() < 0.2)
    } else {
        if width <= 5 && random.next_float() >= 0.2 && random.next_boolean() {
            candidates[0] = [x + dx, y, z + dz];
        }
        1
    };
    for &candidate in &candidates[..count] {
        if valid(candidate) {
            branch.push(candidate);
            simulate(
                candidate,
                direction,
                origin,
                layer + 1,
                random,
                valid,
                branch,
            )?;
        }
    }
    Some(())
}

/// AttachedToLeavesDecorator with a single direction, two required
/// empty cells, and a one-block horizontal exclusion zone.
pub(crate) fn propagules<R: RandomSource>(
    leaves: &[Pos],
    random: &mut R,
    chance: f32,
    mut grow: impl FnMut(Pos, &mut R) -> bool,
) {
    let mut sites = leaves.to_vec();
    for i in (1..sites.len()).rev() {
        sites.swap(i, random.next_bounded(i as i32 + 1) as usize);
    }
    let mut excluded = HashSet::new();
    for [x, y, z] in sites {
        random.next_bounded(1);
        let pos = [x, y - 1, z];
        if excluded.contains(&pos) || random.next_float() >= chance || !grow(pos, random) {
            continue;
        }
        for dx in -1..=1 {
            for dz in -1..=1 {
                excluded.insert([x + dx, y - 1, z + dz]);
            }
        }
    }
}
