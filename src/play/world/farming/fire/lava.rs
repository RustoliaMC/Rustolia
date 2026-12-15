//! LavaFluid.randomTick. Lava uses its own material flag and barrier tag,
//! independent of FireBlock's ignition odds.
use super::*;

pub(super) fn tick<const LIVE: bool>(
    patch: &mut Patch<'_>,
    pos: Pos,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if !climate::can_spread(patch, pos)
        || !patch.sim.dimension.build_range().contains(&pos[1])
        || !available(patch, pos, 0)
    {
        return Ok(());
    }
    let passes = random.next_bounded(3);
    if passes == 0 {
        // Three independent samples at lava height. Java chooses the fire
        // state at the fuel block itself but writes to the air above it.
        for _ in 0..3 {
            let test = sample(pos, 0, random);
            if !available(patch, test, 0) {
                return Ok(());
            }
            let above = offset(test, 1);
            if state_id(patch, above)
                .and_then(|id| patch.registry.block_metadata(id))
                .is_some_and(|m| m.is_air)
                && flammable(patch, test)
            {
                ignite::<LIVE>(patch, pos, above, test)?;
            }
        }
    } else {
        // The upward walk is cumulative. A cancelled ignition continues
        // from that position, an accepted one ends the walk.
        let mut test = pos;
        for _ in 0..passes {
            test = sample(test, 1, random);
            let Some(id) = state_id(patch, test) else {
                return Ok(());
            };
            if patch.registry.block_metadata(id).is_some_and(|m| m.is_air) {
                if (0..6).any(|face| flammable(patch, offset(test, face)))
                    && ignite::<LIVE>(patch, pos, test, test)?
                {
                    break;
                }
            } else if patch
                .sim
                .lava_barriers
                .get(id as usize)
                .copied()
                .unwrap_or(true)
            {
                break;
            }
        }
    }
    Ok(())
}

fn sample([x, y, z]: Pos, rise: i32, random: &mut impl RandomSource) -> Pos {
    [
        x + random.next_bounded(3) - 1,
        y + rise,
        z + random.next_bounded(3) - 1,
    ]
}

fn state_id(patch: &Patch<'_>, pos @ [x, y, z]: Pos) -> Option<u32> {
    let key = cell(pos);
    if !patch.sim.dimension.build_range().contains(&y) || patch.writing.contains(&key) {
        return None;
    }
    patch
        .registry
        .block_id(patch.terrain.get(&key)?.block(x, y, z)?)
}

fn flammable(patch: &Patch<'_>, pos: Pos) -> bool {
    state_id(patch, pos)
        .and_then(|id| patch.registry.block_metadata(id))
        .is_some_and(|m| m.ignited_by_lava)
}

fn ignite<const LIVE: bool>(
    patch: &mut Patch<'_>,
    source: Pos,
    target: Pos,
    state_at: Pos,
) -> io::Result<bool> {
    // Shape calculation also reads the cells beside the proposed fire.
    if !available(patch, target, 1)
        || !matches!(
            events::dispatch(patch, source, target, FireAction::Lava),
            FireReply::Allow
        )
    {
        return Ok(false);
    }
    write::<LIVE>(patch, target, placement(patch, state_at, 0))
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn lava_resumes_the_upward_walk_after_a_cancelled_ignition() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SOURCE: Pos = [47, 70, 40];
    const FIRST: Pos = [48, 71, 40];
    const SECOND: Pos = [48, 72, 40];
    let calls = AtomicUsize::new(0);
    let settings = crate::play::PlaySettings {
        fire_events: Some(Arc::new(move |event| {
            assert!(matches!(event.action, FireAction::Lava));
            assert_eq!(event.source, SOURCE);
            assert_eq!(event.chunks.len(), 2);
            let step = calls.fetch_add(1, Ordering::Relaxed);
            assert_eq!(event.pos, [FIRST, SECOND][step]);
            if step == 0 {
                FireReply::Cancel
            } else {
                FireReply::Allow
            }
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        patch.set(SOURCE, BlockState::new("minecraft:lava"))?;
        for pos in [FIRST, SECOND] {
            patch.set(offset(pos, 5), BlockState::new("minecraft:oak_planks"))?;
        }
        // Seed 363 climbs east and then straight up.
        let mut random = LegacyRandomSource::new(363);
        let before = random.state();
        lava_tick(patch, SOURCE, &mut random)?;
        assert_eq!(random.state(), before);
        patch.fire_players = std::cell::OnceCell::from((-1, vec![]));
        patch.writing.insert(cell(FIRST));
        lava_tick(patch, SOURCE, &mut random.clone())?;
        patch.writing.remove(&cell(FIRST));
        lava_tick(patch, SOURCE, &mut random)?;
        assert_eq!(patch.block(FIRST), Some(BlockState::new("minecraft:air")));
        assert_eq!(patch.block(SECOND), Some(placement(patch, SECOND, 0)));
        Ok(())
    })
}
