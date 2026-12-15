//! MultifaceBlock and VineBlock share support geometry but vines can also
//! hang from a matching side of the vine above. Only lichen takes bone meal.
use super::*;

pub(super) const LICHEN: &str = "minecraft:glow_lichen";
pub(super) const VINE: &str = "minecraft:vine";
const CLOCKWISE: [usize; 4] = [2, 5, 3, 4];

pub(super) fn matches(id: &str) -> bool {
    matches!(
        id,
        VINE | LICHEN | "minecraft:sculk_vein" | "minecraft:resin_clump"
    )
}

fn has(s: &BlockState, d: usize) -> bool {
    s.property(FACES[d]).is_some_and(|v| *v == "true")
}

pub(super) fn vacant(s: &BlockState) -> bool {
    (usize::from(*s.name() == VINE)..6).any(|d| !has(s, d))
}

fn base(id: &str, wet: bool) -> BlockState {
    let mut s = BlockState::new(id);
    if id != VINE {
        s = s.with_property("waterlogged", wet.to_string());
    }
    for &face in &FACES[usize::from(id == VINE)..] {
        s = s.with_property(face, "false");
    }
    s
}

pub(super) fn attach(patch: &Patch<'_>, at: Pos, d: usize) -> Option<bool> {
    if !patch.sim.dimension.build_range().contains(&at[1]) {
        return Some(false);
    }
    let block = patch.block(at)?;
    let meta = patch.registry.chunk_metadata(&block)?;
    let face = d ^ 1;
    Some(meta.sturdy_faces & (1 << face) != 0 || meta.full_collision_face(face))
}

fn support(patch: &Patch<'_>, pos: Pos, d: usize, vine: bool, update: bool) -> Option<bool> {
    // VineBlock.getUpdatedState checks DOWN at the cell above. Placement
    // and growth check UP there, i.e. the opposite face of that block.
    let direction = if vine && update && d == 1 { 0 } else { d };
    if attach(patch, offset(pos, d), direction)? {
        return Some(true);
    }
    if vine && d >= 2 {
        let above = offset(pos, 1);
        if patch.sim.dimension.build_range().contains(&above[1]) {
            let top = patch.block(above)?;
            return Some(*top.name() == VINE && has(&top, d));
        }
    }
    Some(false)
}

pub(super) fn repair(
    patch: &mut Patch<'_>,
    pos: Pos,
    current: &BlockState,
    unknown: bool,
) -> io::Result<bool> {
    let vine = *current.name() == VINE;
    let mut next = current.clone();
    let mut keep = false;
    for (d, face) in FACES.iter().enumerate().skip(usize::from(vine)) {
        if has(current, d) {
            if support(patch, pos, d, vine, true).unwrap_or(unknown) {
                keep = true;
            } else {
                next = next.with_property(*face, "false");
            }
        }
    }
    if keep && &next != current {
        patch.set(pos, next)?;
    }
    Ok(keep)
}

fn added(patch: &Patch<'_>, old: &BlockState, id: &str, d: usize) -> BlockState {
    let state = if *old.name() == id {
        old.clone()
    } else {
        let water = patch
            .registry
            .chunk_metadata(old)
            .and_then(|m| patch.registry.fluid_state(m.fluid_state))
            .is_some_and(|f| f.name == "minecraft:water");
        base(id, water)
    };
    state.with_property(FACES[d], "true")
}

pub(super) fn place(
    patch: &mut Patch<'_>,
    pos: Pos,
    id: &str,
    old: &BlockState,
    order: [usize; 6],
) -> io::Result<Option<Pos>> {
    let vine = id == VINE;
    for d in order {
        if vine && d == 0 || *old.name() == id && has(old, d) {
            continue;
        }
        if support(patch, pos, d, vine, false) == Some(true) {
            return Ok(patch.set(pos, added(patch, old, id, d))?.then_some(pos));
        }
    }
    Ok(None)
}

fn shuffled(random: &mut impl RandomSource) -> [usize; 6] {
    let mut dirs = [0, 1, 2, 3, 4, 5];
    for i in (1..6).rev() {
        dirs.swap(i, random.next_bounded(i as i32 + 1) as usize);
    }
    dirs
}

fn target(
    patch: &Patch<'_>,
    pos: Pos,
    s: &BlockState,
    from: usize,
    toward: usize,
) -> Option<(Pos, BlockState)> {
    if from / 2 == toward / 2 || has(s, toward) {
        return None;
    }
    let beside = offset(pos, toward);
    for (p, d) in [
        (pos, toward),
        (beside, from),
        (offset(beside, from), toward ^ 1),
    ] {
        let old = patch.block(p)?;
        let replace = if *old.name() == LICHEN {
            !has(&old, d)
        } else {
            patch.registry.is_air(&old)
                || (*old.name() == "minecraft:water" && aquatic::full_water(patch.registry, &old))
        };
        if replace && attach(patch, offset(p, d), d)? {
            return Some((p, added(patch, &old, LICHEN, d)));
        }
    }
    None
}

pub(super) fn fertilize(
    patch: &mut Patch<'_>,
    pos: Pos,
    s: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    if !(0..6).any(|d| has(s, d) && (0..6).any(|e| target(patch, pos, s, d, e).is_some())) {
        return Ok(false);
    }
    for from in shuffled(random) {
        if !has(s, from) {
            continue;
        }
        for toward in shuffled(random) {
            if let Some((p, next)) = target(patch, pos, s, from, toward)
                && let Some(next) = fire::spread_proposal(patch, pos, p, next)
                && patch.set(p, next)?
            {
                return Ok(true);
            }
        }
    }
    Ok(true)
}

fn room(patch: &Patch<'_>, [x, y, z]: Pos) -> bool {
    let mut n = 0;
    for dy in -1..=1 {
        if !patch.sim.dimension.build_range().contains(&(y + dy)) {
            continue;
        }
        for dx in -4..=4 {
            for dz in -4..=4 {
                let Some(block) = patch
                    .terrain
                    .get(&cell([x + dx, y + dy, z + dz]))
                    .and_then(|data| data.block(x + dx, y + dy, z + dz))
                else {
                    return false;
                };
                if *block.name() == VINE {
                    n += 1;
                    if n > 4 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn horizontal(
    patch: &Patch<'_>,
    pos: Pos,
    s: &BlockState,
    d: usize,
    random: &mut impl RandomSource,
) -> Option<(Pos, BlockState)> {
    if !room(patch, pos) {
        return None;
    }
    let edge = offset(pos, d);
    let block = patch.block(edge)?;
    if !patch.registry.is_air(&block) {
        return attach(patch, edge, d)?.then(|| (pos, s.clone().with_property(FACES[d], "true")));
    }
    let index = CLOCKWISE.iter().position(|&side| side == d)?;
    let sides = [CLOCKWISE[(index + 1) % 4], CLOCKWISE[(index + 3) % 4]];
    let vine = |face: usize| base(VINE, false).with_property(FACES[face], "true");
    for side in sides {
        if has(s, side) && attach(patch, offset(edge, side), side)? {
            return Some((edge, vine(side)));
        }
    }
    for side in sides {
        let corner = offset(edge, side);
        if has(s, side) && air(patch, corner) && attach(patch, offset(pos, side), d ^ 1)? {
            return Some((corner, vine(d ^ 1)));
        }
    }
    (f64::from(random.next_float()) < 0.05 && attach(patch, offset(edge, 1), 1)?)
        .then(|| (edge, vine(1)))
}

fn proposal(
    patch: &Patch<'_>,
    pos: Pos,
    s: &BlockState,
    random: &mut impl RandomSource,
) -> Option<(Pos, BlockState)> {
    let d = random.next_bounded(6) as usize;
    if d >= 2 && !has(s, d) {
        return horizontal(patch, pos, s, d, random);
    }
    let above = offset(pos, 1);
    if d == 1 && patch.sim.dimension.build_range().contains(&above[1]) {
        if attach(patch, above, 1)? {
            return Some((pos, s.clone().with_property("up", "true")));
        }
        if air(patch, above) {
            if !room(patch, pos) {
                return None;
            }
            let mut next = s.clone();
            for side in CLOCKWISE {
                if random.next_boolean() || !attach(patch, offset(above, side), side)? {
                    next = next.with_property(FACES[side], "false");
                }
            }
            return CLOCKWISE
                .iter()
                .any(|&side| has(&next, side))
                .then_some((above, next));
        }
    }
    let below = offset(pos, 0);
    if !patch.sim.dimension.build_range().contains(&below[1]) {
        return None;
    }
    let prior = patch.block(below)?;
    let mut next = if patch.registry.is_air(&prior) {
        base(VINE, false)
    } else if *prior.name() == VINE {
        prior.clone()
    } else {
        return None;
    };
    let mut changed = false;
    for side in CLOCKWISE {
        if random.next_boolean() && has(s, side) && !has(&next, side) {
            next = next.with_property(FACES[side], "true");
            changed = true;
        }
    }
    changed.then_some((below, next))
}

pub(super) fn tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    s: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if patch.sim.clock.rules().spread_vines
        && random.next_float() < 0.25
        && let Some((at, next)) = proposal(patch, pos, s, random)
        && let Some(next) = if pos == at {
            fire::grow_proposal(patch, pos, next)
        } else {
            fire::spread_proposal(patch, pos, at, next)
        }
    {
        patch.set(at, next)?;
    }
    Ok(())
}

pub(in crate::play::world) fn pale_log(s: &BlockState) -> bool {
    matches!(
        s.name().to_string_lossy().as_str(),
        "minecraft:pale_oak_log"
            | "minecraft:stripped_pale_oak_log"
            | "minecraft:pale_oak_wood"
            | "minecraft:stripped_pale_oak_wood"
    )
}

// CreakingHeartBlockEntity.spreadResin restarts breadth-first traversal
// after every clump. Later passes can fill another side of the same cell.
fn clump(
    patch: &mut Patch<'_>,
    origin: Pos,
    rng: &mut impl RandomSource,
) -> io::Result<Option<Pos>> {
    const ID: &str = "minecraft:resin_clump";
    let mut pending = std::collections::VecDeque::from([(origin, 0)]);
    let mut visited = HashSet::new();
    while let Some((pos, depth)) = pending.pop_front() {
        if !visited.insert(pos) {
            continue;
        }
        if pos != origin {
            for d in shuffled(rng) {
                let target = offset(pos, d);
                let Some(old) = patch.block(target) else {
                    continue;
                };
                let water = *old.name() == "minecraft:water"
                    && old.property("level").is_none_or(|level| *level == "0");
                if !(patch.registry.is_air(&old) || water || *old.name() == ID && !has(&old, d ^ 1))
                {
                    continue;
                }
                let index = patch.batch.edits.len();
                if patch.set(target, added(patch, &old, ID, d ^ 1))? {
                    patch.batch.notify_neighbors.push(index);
                    return Ok(Some(target));
                }
            }
        }
        // At most 25 distinct cells lie within two steps of the heart,
        // below breadthFirstTraversal's 64-node cap.
        if depth < 2 {
            for d in shuffled(rng) {
                let next = offset(pos, d);
                if patch.block(next).is_some_and(|s| pale_log(&s)) {
                    pending.push_back((next, depth + 1));
                }
            }
        }
    }
    Ok(None)
}

pub(in crate::play::world) fn spread_resin(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    origin: Pos,
) -> io::Result<()> {
    let mut patch = Patch::new(sim, chunks, ground);
    let mut placed = Vec::new();
    precipitation::with_level_random(|rng| {
        for _ in 0..rng.next_int_inclusive(2, 3) {
            if let Some(pos) = clump(&mut patch, origin, rng)? {
                placed.push(pos);
            }
        }
        Ok(())
    })?;
    if placed.is_empty() {
        return Ok(());
    }
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, flow, None)?;
    let circuit = sim.circuit.upgrade();
    for pos in placed {
        let point = pos.map(|n| f64::from(n) + 0.5);
        sim.play_sound("minecraft:block.resin.place", 4, point, 1., 1.);
        if let Some(power) = circuit.as_ref().and_then(|s| s.get()) {
            power.game_event(chunks, point, "minecraft:block_place", None);
        }
    }
    Ok(())
}
