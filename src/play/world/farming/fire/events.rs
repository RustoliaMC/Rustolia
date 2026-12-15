//! FireBlock.updateShape honors the edited fade proposal. Scheduled
//! extinguishing uses BaseFireBlock.fireExtinguished, which only asks for
//! cancellation. Ignition is separate from the subsequent spread event.
use super::*;

pub(super) fn dispatch(patch: &Patch<'_>, source: Pos, pos: Pos, action: FireAction) -> FireReply {
    let Some(handler) = &patch.sim.fire_events else {
        return FireReply::Allow;
    };
    let Some(owner) = patch.sim.owner.upgrade() else {
        return FireReply::Cancel;
    };
    let mut chunks = HashMap::with_capacity(2);
    for key in [cell(source), cell(pos)] {
        if let std::collections::hash_map::Entry::Vacant(entry) = chunks.entry(key) {
            if !owner.owns(key) || patch.writing.contains(&key) {
                return FireReply::Cancel;
            }
            let Some(chunk) = patch.spread_view(key) else {
                return FireReply::Cancel;
            };
            entry.insert(chunk);
        }
    }
    handler(FireEvent {
        source,
        pos,
        action,
        chunks,
        owner,
    })
}

pub(super) fn allow_burn(patch: &Patch<'_>, source: Pos, pos: Pos) -> bool {
    matches!(
        dispatch(patch, source, pos, FireAction::Burn),
        FireReply::Allow
    )
}

pub(super) fn allow_ignite(patch: &Patch<'_>, source: Pos, pos: Pos) -> bool {
    matches!(
        dispatch(patch, source, pos, FireAction::Ignite),
        FireReply::Allow
    )
}

fn proposal(
    patch: &Patch<'_>,
    source: Pos,
    pos: Pos,
    new: BlockState,
    action: fn(BlockState) -> FireAction,
) -> Option<BlockState> {
    if patch.sim.fire_events.is_none() {
        return Some(new);
    }
    match dispatch(patch, source, pos, action(new.clone())) {
        FireReply::Allow => Some(new),
        FireReply::Cancel => None,
        FireReply::Replace(state) => patch
            .registry
            .chunk_metadata(&state)
            .filter(|m| !m.has_block_entity)
            .map(|_| state),
    }
}

// Bamboo captures the approved BlockSpreadEvent proposal for fertilization
// before applying neighbor updates. Fire places its proposal immediately.
pub(in crate::play::world::farming) fn spread_proposal(
    patch: &Patch<'_>,
    source: Pos,
    pos: Pos,
    new: BlockState,
) -> Option<BlockState> {
    proposal(patch, source, pos, new, FireAction::Spread)
}

pub(in crate::play::world::farming) fn grow_proposal(
    patch: &Patch<'_>,
    pos: Pos,
    new: BlockState,
) -> Option<BlockState> {
    proposal(patch, pos, pos, new, FireAction::Grow)
}

pub(super) fn spread_to<const LIVE: bool>(
    patch: &mut Patch<'_>,
    source: Pos,
    pos: Pos,
    new: BlockState,
) -> io::Result<()> {
    if let Some(state) = spread_proposal(patch, source, pos, new) {
        write::<LIVE>(patch, pos, state)?;
    }
    Ok(())
}

pub(super) fn shape_fade(patch: &Patch<'_>, pos: Pos) -> Option<BlockState> {
    proposal(
        patch,
        pos,
        pos,
        BlockState::new("minecraft:air"),
        FireAction::Fade,
    )
}

pub(super) fn fade(patch: &mut Patch<'_>, pos: Pos) -> io::Result<()> {
    if let Some(old) = patch.block(pos) {
        let air = BlockState::new("minecraft:air");
        if patch.allow_decay(pos, &old, Some(air.clone())) {
            patch.set(pos, air)?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_callbacks_control_burn_ignite_spread_and_shape_across_chunks() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    use FireAction::{Burn, Fade, Ignite, Spread};
    use FireReply::{Allow, Cancel, Replace};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SOURCE: Pos = [47, 70, 40];
    const EAST: Pos = [48, 70, 40];
    let calls = AtomicUsize::new(0);
    let settings = crate::play::PlaySettings {
        fire_events: Some(Arc::new(move |event| {
            let n = calls.fetch_add(1, Ordering::Relaxed);
            let (target, old) = match n {
                0..=2 => (EAST, "minecraft:oak_planks"),
                3..=7 => (EAST, "minecraft:air"),
                _ => (SOURCE, "minecraft:fire"),
            };
            assert_eq!((event.source, event.pos), (SOURCE, target));
            assert_eq!(event.chunks.len(), if target == SOURCE { 1 } else { 2 });
            for (pos @ [x, y, z], name) in [(SOURCE, "minecraft:fire"), (target, old)] {
                assert!(event.owner.owns(cell(pos)));
                let state = event.chunks[&cell(pos)].block(x, y, z).unwrap();
                assert!(*state.name() == name);
            }
            match (n, event.action) {
                (0, Burn) | (3, Ignite) => Cancel,
                (1, Burn) | (4 | 6, Ignite) => Allow,
                (2 | 5 | 7, Spread(new)) if *new.name() == "minecraft:fire" => match n {
                    2 => Cancel,
                    5 => Replace(BlockState::new("minecraft:chest")),
                    _ => Replace(BlockState::new("minecraft:stone")),
                },
                (8 | 9, Fade(new)) if *new.name() == "minecraft:air" => {
                    if n == 8 {
                        Cancel
                    } else {
                        Replace(BlockState::new("minecraft:ice"))
                    }
                }
                _ => panic!("unexpected fire callback at step {n}"),
            }
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let below = offset(SOURCE, 0);
        patch.set(below, BlockState::new("minecraft:netherrack"))?;
        let fire = placement(patch, SOURCE, 0);
        patch.set(SOURCE, fire.clone())?;
        let tick = |patch: &mut Patch<'_>, seed| {
            let mut random = LegacyRandomSource::new(seed);
            spread::tick::<true>(patch, SOURCE, &fire, &mut random, 2, false, |_, _| false)
        };
        // Seed 49 burns east into fire. Veto the burn, then the spread.
        let fuel = BlockState::new("minecraft:oak_planks");
        patch.set(EAST, fuel.clone())?;
        for _ in 0..2 {
            tick(patch, 49)?;
            assert_eq!(patch.block(EAST).as_ref(), Some(&fuel));
        }
        // With fuel one block farther out, 142 ignites only the gap.
        let air = BlockState::new("minecraft:air");
        patch.set(EAST, air.clone())?;
        patch.set(offset(EAST, 5), fuel)?;
        for _ in 0..2 {
            tick(patch, 142)?;
            assert_eq!(patch.block(EAST).as_ref(), Some(&air));
        }
        tick(patch, 142)?;
        assert_eq!(patch.block(EAST), Some(BlockState::new("minecraft:stone")));

        patch.set(below, air)?;
        update_shape(patch, SOURCE, &fire)?;
        assert_eq!(patch.block(SOURCE).as_ref(), Some(&fire));
        update_shape(patch, SOURCE, &fire)?;
        assert_eq!(patch.block(SOURCE), Some(BlockState::new("minecraft:ice")));
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn burning_the_last_fuel_fades_the_new_fire_then_the_source() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    const SOURCE: Pos = [47, 70, 40];
    const FUEL: Pos = [48, 70, 40];
    let trace = Arc::new(Mutex::new(Vec::new()));
    let (on_place, shape) = (trace.clone(), trace.clone());
    let settings = PlaySettings {
        decay_events: Some(Arc::new(move |e| {
            assert_eq!(e.pos, FUEL);
            assert!(*e.old.name() == "minecraft:fire");
            on_place.lock().unwrap().push("onPlace");
            true
        })),
        fire_events: Some(Arc::new(move |e| {
            shape.lock().unwrap().push(match e.action {
                FireAction::Burn => "burn",
                FireAction::Spread(_) => "spread",
                FireAction::Fade(_) if e.pos == SOURCE => "shape",
                _ => unreachable!(),
            });
            FireReply::Allow
        })),
        ..Default::default()
    };
    crops::with_owner(settings, move |patch| {
        patch.set(FUEL, BlockState::new("minecraft:oak_planks"))?;
        let fire = placement(patch, SOURCE, 0);
        patch.set(SOURCE, fire.clone())?;
        patch.batch = Default::default();
        let mut random = LegacyRandomSource::new(49);
        spread::tick::<true>(patch, SOURCE, &fire, &mut random, 2, false, |_, _| false)?;
        assert_eq!(
            *trace.lock().unwrap(),
            ["burn", "spread", "onPlace", "shape"]
        );
        for pos in [SOURCE, FUEL] {
            assert_eq!(patch.block(pos), Some(BlockState::new("minecraft:air")));
        }
        // onPlace schedules even after removing an unsupported flame.
        assert!(matches!(
            patch.batch.edits[0].fire_delay,
            Some((_, 30..=39))
        ));
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_fade_veto_skips_only_one_unchanged_support_replay() -> io::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};

    let first = AtomicBool::new(true);
    let settings = PlaySettings {
        fire_events: Some(Arc::new(move |e| {
            assert!(matches!(e.action, FireAction::Fade(_)));
            if first.swap(false, Ordering::Relaxed) {
                FireReply::Cancel
            } else {
                FireReply::Allow
            }
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let pos = [47, 70, 40];
        let east = offset(pos, 5);
        patch.set(east, BlockState::new("minecraft:oak_planks"))?;
        patch.set(pos, placement(patch, pos, 0))?;
        write::<true>(patch, east, BlockState::new("minecraft:air"))?;
        // The cancelled shape update still removed the east attachment.
        assert!(*patch.block(pos).unwrap().property("east").unwrap() == "false");
        let mut pending = std::mem::take(&mut patch.batch.fire_vetoes);
        let mut changed = pending.clone();
        assert!(replayed_veto(patch, pos, &mut pending));
        assert!(!replayed_veto(patch, pos, &mut pending));
        patch.set(east, BlockState::new("minecraft:stone"))?;
        assert!(!replayed_veto(patch, pos, &mut changed));
        patch.check_support(pos)?;
        assert_eq!(patch.block(pos), Some(BlockState::new("minecraft:air")));
        Ok(())
    })
}
