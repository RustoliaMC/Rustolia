//! Owner-local fire support, shape updates and scheduled spread. A missing
//! neighboring chunk must never qualify as air, rain shelter or lost fuel.
use super::*;
use crate::random::RandomSource;

mod climate;
#[cfg(test)]
mod comparison;
mod crystals;
mod events;
use events::{allow_burn, allow_ignite, fade, shape_fade, spread_to};
pub(super) use events::{grow_proposal, spread_proposal};
mod lava;
#[cfg(test)]
mod lava_comparison;
pub(super) mod light;
mod player;
pub(super) mod portal;
pub(in crate::play) use player::Ignition;
mod rules;
pub(super) mod schedule;
mod spread;

pub(in crate::play::world) fn lava_barriers(registry: &RegistrySnapshot) -> io::Result<Vec<bool>> {
    let ids = registry
        .tag_ids("minecraft:block", "minecraft:blocks_lava_fire_spread")?
        .ok_or_else(|| invalid("missing lava spread barrier tag"))?;
    let blocks = ids
        .into_iter()
        .map(|id| {
            registry
                .name("minecraft:block", id)
                .ok_or_else(|| invalid("unknown lava spread barrier"))
        })
        .collect::<io::Result<HashSet<_>>>()?;
    Ok(registry
        .block_states()
        .iter()
        .map(|s| blocks.contains(s.name.as_str()))
        .collect())
}

pub(super) fn lava_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    lava::tick::<true>(patch, pos, random)
}

fn available(patch: &Patch<'_>, [x, _, z]: Pos, radius: i32) -> bool {
    for cx in (x - radius) >> 4..=(x + radius) >> 4 {
        for cz in (z - radius) >> 4..=(z + radius) >> 4 {
            let key = ChunkPos::new(cx, cz);
            if patch.writing.contains(&key) || !patch.terrain.contains_key(&key) {
                return false;
            }
        }
    }
    true
}

fn age(state: &BlockState) -> u32 {
    match state.property("age").map(|s| s.as_utf16()) {
        Some(&[n @ 48..=57]) => u32::from(n - 48),
        Some(&[49, n @ 48..=53]) => u32::from(n - 48) + 10,
        _ => 0,
    }
}

fn fuel(patch: &Patch<'_>, pos @ [x, y, z]: Pos) -> bool {
    patch
        .terrain
        .get(&cell(pos))
        .and_then(|c| c.block(x, y, z))
        .is_some_and(|state| rules::ignite(state) != 0)
}

fn valid(patch: &Patch<'_>, pos: Pos) -> bool {
    (0..6).any(|face| fuel(patch, offset(pos, face)))
}

fn can_survive(patch: &Patch<'_>, pos: Pos) -> bool {
    patch
        .block(offset(pos, 0))
        .is_some_and(|b| rules::sturdy(patch.registry, &b))
        || valid(patch, pos)
}

// The support sweep also visits the neighbors of published edits. Preserve
// a plugin veto for that one replay only, using the post-update faces.
pub(super) type Neighborhood = [u32; 7];

fn neighborhood(patch: &Patch<'_>, pos: Pos) -> Option<Neighborhood> {
    let mut ids = [u32::MAX; 7]; // Void outside the build height.
    let positions = std::iter::once(pos).chain((0..6).map(|face| offset(pos, face)));
    for (id, at @ [x, y, z]) in ids.iter_mut().zip(positions) {
        if patch.sim.dimension.build_range().contains(&y) {
            let key = cell(at);
            if patch.writing.contains(&key) {
                return None;
            }
            *id = patch
                .registry
                .block_id(patch.terrain.get(&key)?.block(x, y, z)?)?;
        }
    }
    Some(ids)
}

fn vetoed(patch: &mut Patch<'_>, pos: Pos) {
    if let Some(states) = neighborhood(patch, pos) {
        patch.batch.fire_vetoes.insert(pos, states);
    }
}

pub(super) fn replayed_veto(
    patch: &Patch<'_>,
    pos: Pos,
    vetoes: &mut HashMap<Pos, Neighborhood>,
) -> bool {
    !vetoes.is_empty()
        && vetoes
            .remove(&pos)
            .is_some_and(|states| neighborhood(patch, pos) == Some(states))
}

pub(super) fn explode(patch: &mut Patch<'_>, source: Pos, pos: Pos) -> io::Result<()> {
    if matches!(
        events::dispatch(patch, source, pos, FireAction::Explosion),
        FireReply::Allow
    ) {
        let state = placement(patch, pos, 0);
        write::<true>(patch, pos, state)?;
    }
    Ok(())
}

pub(super) fn strike(
    patch: &mut Patch<'_>,
    source: Pos,
    bolt: (i32, [u8; 16], crate::auxiliary::EntityPose),
    first: bool,
    rng: &mut impl RandomSource,
) -> io::Result<()> {
    if !climate::can_spread(patch, source) {
        return Ok(());
    }
    let attempts = if first { 5 } else { 1 };
    for i in 0..attempts {
        let pos = if i == 0 {
            source
        } else {
            source.map(|n| n + rng.next_bounded(3) - 1)
        };
        if !available(patch, pos, 1)
            || !patch.block(pos).is_some_and(|s| patch.registry.is_air(&s))
            || !patch.terrain[&cell(pos)].bed_space(pos)
        {
            continue;
        }
        let state = placement(patch, pos, 0);
        if (*state.name() == "minecraft:soul_fire" || can_survive(patch, pos))
            && matches!(
                events::dispatch(patch, source, pos, FireAction::Lightning(bolt)),
                FireReply::Allow
            )
        {
            write::<true>(patch, pos, state)?;
        }
    }
    Ok(())
}

fn placement(patch: &Patch<'_>, pos: Pos, age: u32) -> BlockState {
    let below = patch.block(offset(pos, 0));
    if below
        .as_ref()
        .is_some_and(|b| rules::soul(patch.registry, b))
    {
        return BlockState::new("minecraft:soul_fire");
    }
    let upright = below
        .as_ref()
        .is_some_and(|b| rules::ignite(b) != 0 || rules::sturdy(patch.registry, b));
    normal_fire(age, |face| !upright && fuel(patch, offset(pos, face)))
}

fn normal_fire(age: u32, attached: impl Fn(usize) -> bool) -> BlockState {
    let mut result = BlockState::new("minecraft:fire").with_property("age", age.to_string());
    for (face, key) in [
        (1, "up"),
        (2, "north"),
        (3, "south"),
        (4, "west"),
        (5, "east"),
    ] {
        let attached = attached(face);
        result = result.with_property(key, if attached { "true" } else { "false" });
    }
    result
}

// A live LevelChunk calls onPlace before notifying adjacent blocks. The
// isolated Java probes capture setBlock itself without these callbacks.
pub(super) fn write<const LIVE: bool>(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: BlockState,
) -> io::Result<bool> {
    let index = patch.batch.edits.len();
    let changed = patch.set(pos, state)?;
    if LIVE && changed {
        after_write(patch, pos, index)?;
    }
    Ok(changed)
}

fn after_write(patch: &mut Patch<'_>, pos: Pos, index: usize) -> io::Result<()> {
    on_place(patch, index)?;
    // BlockBehaviour.UPDATE_SHAPE_ORDER. The loss of a fuel block may
    // remove a neighboring flame before the next burnout attempt.
    for face in [4, 5, 2, 3, 0, 1] {
        let at = offset(pos, face);
        if let Some(state) = patch.block(at)
            && (*state.name() == "minecraft:fire" || *state.name() == "minecraft:soul_fire")
        {
            apply_shape(patch, at, &state, true)?;
        }
    }
    Ok(())
}

fn on_place(patch: &mut Patch<'_>, index: usize) -> io::Result<()> {
    let edit = &patch.batch.edits[index];
    let pos = edit.pos;
    let fire = *edit.new.name() == "minecraft:fire";
    // The placement check uses the actual destination. In LavaFluid's
    // horizontal pass this is one block higher than the state lookup.
    if edit.old.name() != edit.new.name() {
        let unsupported = if fire {
            !can_survive(patch, pos)
        } else {
            *edit.new.name() == "minecraft:soul_fire"
                && patch
                    .block(offset(pos, 0))
                    .is_some_and(|b| !rules::soul(patch.registry, &b))
        };
        if unsupported {
            fade(patch, pos)?;
            if patch.block(pos).is_some_and(|s| !patch.registry.is_air(&s)) {
                vetoed(patch, pos);
            }
        }
    }
    if fire {
        // FireBlock schedules even if the initial survival check removed
        // the flame. Reserve now so the next spread draw sees the same RNG.
        patch.batch.edits[index].fire_delay = Some(schedule::reserve()?);
    }
    Ok(())
}

pub(super) fn update_shape(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    apply_shape(patch, pos, state, false)
}

fn apply_shape(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    immediate: bool,
) -> io::Result<()> {
    if *state.name() == "minecraft:soul_fire" {
        if patch
            .block(offset(pos, 0))
            .is_some_and(|b| !rules::soul(patch.registry, &b))
        {
            patch.set(pos, BlockState::new("minecraft:air"))?;
        }
        return Ok(());
    }
    if !available(patch, pos, 1) {
        return Ok(());
    }
    let unsupported = !can_survive(patch, pos);
    let proposal = unsupported.then(|| shape_fade(patch, pos)).flatten();
    let cancelled = unsupported && proposal.is_none();
    // A cancelled shape fade still recomputes the attached faces.
    let new = proposal.unwrap_or_else(|| placement(patch, pos, age(state)));
    // A default state can also be stored as a bare palette string.
    let index = patch.batch.edits.len();
    if new != *state
        && patch.registry.block_id(&new) != patch.registry.block_id(state)
        && patch.set(pos, new)?
    {
        on_place(patch, index)?;
    }
    if cancelled && (immediate || patch.batch.edits.len() != index) {
        vetoed(patch, pos);
    }
    Ok(())
}

pub(super) fn tick(
    patch: &mut Patch<'_>,
    chunks: &mut Chunks,
    pos: Pos,
    state: &BlockState,
) -> io::Result<()> {
    schedule::reschedule(chunks, pos)?;
    // A spread may inspect the neighbors of a target one block away.
    if !climate::can_spread(patch, pos) || !available(patch, pos, 2) {
        return Ok(());
    }
    let difficulty = climate::difficulty(patch);
    let burnout = climate::increased_burnout(patch, pos);
    let wet = patch.sim.is_raining();
    precipitation::with_level_random(|random| {
        spread::tick::<true>(patch, pos, state, random, difficulty, burnout, |p, at| {
            wet && p.raining_at(at)
        })
    })
}

impl mobs::Simulation {
    pub(in crate::play::world) fn ignite_fireball(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        source: Pos,
        pos: Pos,
        projectile: crate::play::FireballHit,
    ) -> io::Result<()> {
        let mut patch = Patch::new(self, chunks, ground);
        if available(&patch, pos, 1)
            && patch.block(pos).is_some_and(|s| patch.registry.is_air(&s))
            && patch.terrain[&cell(pos)].bed_space(pos)
            && matches!(
                events::dispatch(&patch, source, pos, FireAction::SmallFireball(projectile)),
                FireReply::Allow
            )
        {
            let state = placement(&patch, pos, 0);
            write::<true>(&mut patch, pos, state)?;
            patch
                .finish(chunks)?
                .publish(self, chunks, ground, flow, None)?;
        }
        Ok(())
    }
}
