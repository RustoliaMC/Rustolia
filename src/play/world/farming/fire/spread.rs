//! FireBlock.tick after rescheduling and the canSpreadFireAround gate.
use super::*;

pub(super) fn tick<const LIVE: bool>(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    difficulty: u32,
    increased_burnout: bool,
    rain: impl Fn(&Patch<'_>, Pos) -> bool,
) -> io::Result<()> {
    // The first fade does not return. Even an unsupported fire can still
    // age before the second location check, including after a veto.
    if !can_survive(patch, pos) {
        fade(patch, pos)?;
    }
    let below = offset(pos, 0);
    let infinite = read(patch, below).is_some_and(|b| rules::infinite(patch.registry, b));
    let age = age(state);
    if !infinite && near_rain(patch, pos, &rain) && random.next_float() < 0.2 + age as f32 * 0.03 {
        return fade(patch, pos);
    }

    // Only the state write uses the new age. Both spread passes use the
    // age at tick entry, including the max-age burnout test.
    let next = (age + random.next_bounded(3) as u32 / 2).min(15);
    if next != age {
        let mut aged = state.clone();
        if state.properties().is_none() {
            for key in ["west", "east", "north", "south", "up"] {
                aged = aged.with_property(key, "false");
            }
        }
        write::<LIVE>(patch, pos, aged.with_property("age", next.to_string()))?;
    }
    if !infinite {
        if !valid(patch, pos) {
            if !read(patch, below).is_some_and(|b| rules::sturdy(patch.registry, b)) || age > 3 {
                fade(patch, pos)?;
            }
            return Ok(());
        }
        if age == 15
            && random.next_bounded(4) == 0
            && read(patch, below).is_none_or(|b| rules::ignite(b) == 0)
        {
            return fade(patch, pos);
        }
    }

    // East, west, down, up, north, south. Each attempt sees prior edits.
    let extra = if increased_burnout { -50 } else { 0 };
    for face in [5, 4, 0, 1, 2, 3] {
        let chance = if face < 2 { 250 } else { 300 };
        burn_out::<LIVE>(
            patch,
            pos,
            offset(pos, face),
            chance + extra,
            age,
            random,
            &rain,
        )?;
    }

    let [x, y, z] = pos;
    for dx in -1..=1 {
        for dz in -1..=1 {
            for dy in -1..=4 {
                let target = [x + dx, y + dy, z + dz];
                if target == pos {
                    continue;
                }
                let ignite = ignite_odds(patch, target);
                if ignite == 0 {
                    continue;
                }
                let mut odds = (ignite + 40 + difficulty * 7) / (age + 30);
                if increased_burnout {
                    odds /= 2;
                }
                if odds > 0
                    && random.next_bounded(100 * dy.max(1)) as u32 <= odds
                    && !near_rain(patch, target, &rain)
                {
                    let spread_age = (age + random.next_bounded(5) as u32 / 4).min(15);
                    if patch.sim.dimension.build_range().contains(&target[1])
                        && allow_ignite(patch, pos, target)
                    {
                        let new = placement(patch, target, spread_age);
                        spread_to::<LIVE>(patch, pos, target, new)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn burn_out<const LIVE: bool>(
    patch: &mut Patch<'_>,
    source: Pos,
    pos: Pos,
    chance: i32,
    age: u32,
    random: &mut impl RandomSource,
    rain: &impl Fn(&Patch<'_>, Pos) -> bool,
) -> io::Result<()> {
    // checkBurnOut draws even for a non-flammable neighbor or void air.
    let roll = random.next_bounded(chance) as u32;
    let Some(old) = read(patch, pos) else {
        return Ok(());
    };
    let tnt = *old.name() == mobs::tnt::ID;
    let Some(meta) = patch.registry.chunk_metadata(old) else {
        return Ok(());
    };
    let has_entity = meta.has_block_entity;
    if roll >= rules::burn(old)
        || (tnt
            && (!LIVE
                || patch.writing.contains(&cell(pos))
                || !patch.terrain[&cell(pos)].bed_space(pos)))
        || !allow_burn(patch, source, pos)
        || (tnt
            && patch
                .sim
                .tnt_event(
                    &patch.terrain[&cell(pos)],
                    pos,
                    crate::play::TntAction::Fire(source),
                )
                .is_none())
    {
        return Ok(());
    }
    let replacement = if random.next_bounded(age as i32 + 10) < 5 && !rain(patch, pos) {
        let new_age = (age + random.next_bounded(5) as u32 / 4).min(15);
        let new = placement(patch, pos, new_age);
        let Some(proposal) = spread_proposal(patch, source, pos, new) else {
            return Ok(());
        };
        Some(proposal)
    } else {
        (!tnt).then(|| BlockState::new("minecraft:air"))
    };
    if let Some(new) = replacement {
        if has_entity {
            let old = old.clone();
            let index = patch.batch.edits.len();
            if blast::containers::burn(patch, pos, &old, new, random)? && LIVE {
                after_write(patch, pos, index)?;
            }
        } else {
            write::<LIVE>(patch, pos, new)?;
        }
    }
    if tnt {
        if super::super::super::with_legacy_fire_prime(|| {
            patch.sim.tnt_event(
                &patch.terrain[&cell(pos)],
                pos,
                crate::play::TntAction::Fire(source),
            )
        })
        .is_none()
        {
            return Ok(());
        }
        // FireBlock removes even a newly spread flame here. The game rule
        // controls whether the removed block also produces a primed entity.
        let index = patch.batch.edits.len();
        if write::<LIVE>(patch, pos, BlockState::new("minecraft:air"))? {
            patch.batch.notify_neighbors.push(index);
        }
        if patch.sim.clock.rules().tnt_explodes {
            patch.batch.tnt.push(patch.sim.new_tnt(pos, None, false)?);
            patch.batch.primed.push(pos);
        }
    }
    Ok(())
}

fn near_rain(patch: &Patch<'_>, pos: Pos, rain: &impl Fn(&Patch<'_>, Pos) -> bool) -> bool {
    rain(patch, pos)
        || [4, 5, 2, 3]
            .into_iter()
            .any(|face| rain(patch, offset(pos, face)))
}

fn ignite_odds(patch: &Patch<'_>, pos: Pos) -> u32 {
    // Level.getBlockState supplies void air beyond the build height. Keep
    // its draws when the adjacent in-bounds block is flammable.
    if patch.sim.dimension.build_range().contains(&pos[1])
        && !read(patch, pos).is_some_and(|b| patch.registry.is_air(b))
    {
        return 0;
    }
    (0..6)
        .filter_map(|face| read(patch, offset(pos, face)))
        .map(rules::ignite)
        .max()
        .unwrap_or(0)
}

// Borrow the staged palette entries for the 53 possible spread locations.
fn read<'a>(patch: &'a Patch<'_>, pos @ [x, y, z]: Pos) -> Option<&'a BlockState> {
    patch.terrain.get(&cell(pos))?.block(x, y, z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{FireAction, FireReply, PlaySettings, TntAction};
    use crate::random::LegacyRandomSource;
    use std::sync::Mutex;

    #[test]
    fn legacy_fire_prime_can_veto_after_bukkit_allows() -> io::Result<()> {
        const FIRE: Pos = [40, 70, 40];
        const TNT: Pos = [41, 70, 40];
        for veto in [Some(false), Some(true), None] {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let seen = calls.clone();
            let settings = PlaySettings {
                tnt_events: Some(Arc::new(move |event| {
                    let legacy = event.legacy_fire_prime();
                    assert!(matches!(event.action, TntAction::Fire(FIRE)));
                    assert_eq!(event.pos, TNT);
                    seen.lock().unwrap().push(legacy);
                    (veto != Some(legacy)).then_some((0., false))
                })),
                ..Default::default()
            };
            crops::with_owner(settings, move |patch| {
                patch.set(
                    TNT,
                    BlockState::new("minecraft:tnt").with_property("unstable", "false"),
                )?;
                let mut random = LegacyRandomSource::new(0);
                burn_out::<true>(patch, FIRE, TNT, 1, 0, &mut random, &|_, _| true)?;
                let phases: &[bool] = if veto == Some(false) {
                    &[false]
                } else {
                    &[false, true]
                };
                assert_eq!(*calls.lock().unwrap(), phases);
                let primed = veto.is_none();
                assert_eq!(patch.batch.tnt.len(), usize::from(primed));
                let block = patch.block(TNT).unwrap();
                assert_eq!(
                    *block.name(),
                    if primed {
                        "minecraft:air"
                    } else {
                        "minecraft:tnt"
                    }
                );
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn legacy_fire_prime_observes_the_completed_spread_event() -> io::Result<()> {
        const FIRE: Pos = [40, 70, 40];
        const TNT: Pos = [41, 70, 40];
        let calls = Arc::new(Mutex::new(Vec::new()));
        let fire = calls.clone();
        let prime = calls.clone();
        let settings = PlaySettings {
            fire_events: Some(Arc::new(move |event| match event.action {
                FireAction::Burn => FireReply::Allow,
                FireAction::Spread(_) => {
                    fire.lock().unwrap().push("spread");
                    FireReply::Replace(BlockState::new("minecraft:stone"))
                }
                _ => panic!("unexpected fire event"),
            })),
            tnt_events: Some(Arc::new(move |event| {
                if event.legacy_fire_prime() {
                    assert_eq!(
                        *event.chunk.block(TNT[0], TNT[1], TNT[2]).unwrap().name(),
                        "minecraft:stone"
                    );
                    prime.lock().unwrap().push("paper");
                    None
                } else {
                    prime.lock().unwrap().push("bukkit");
                    Some((0., false))
                }
            })),
            ..Default::default()
        };
        crops::with_owner(settings, move |patch| {
            patch.set(
                TNT,
                BlockState::new("minecraft:tnt").with_property("unstable", "false"),
            )?;
            // Choose a seed that takes the spread branch after the guaranteed burn.
            let seed = (0..100)
                .find(|seed| {
                    let mut random = LegacyRandomSource::new(*seed);
                    random.next_bounded(1);
                    random.next_bounded(10) < 5
                })
                .unwrap();
            burn_out::<true>(
                patch,
                FIRE,
                TNT,
                1,
                0,
                &mut LegacyRandomSource::new(seed),
                &|_, _| false,
            )?;
            assert_eq!(*calls.lock().unwrap(), ["bukkit", "spread", "paper"]);
            assert!(patch.batch.tnt.is_empty());
            assert_eq!(patch.block(TNT), Some(BlockState::new("minecraft:stone")));
            Ok(())
        })
    }
    #[test]
    fn block_entity_burnout_preserves_vetoes_and_stages_removal_side_effects() -> io::Result<()> {
        const SOURCE: Pos = [40, 70, 40];
        const TARGET: Pos = [41, 70, 40];
        for (cancel_burn, cancel_spread, raining) in [
            (true, false, true),
            (false, true, false),
            (false, false, false),
            (false, false, true),
        ] {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let trace = calls.clone();
            let settings = PlaySettings {
                fire_events: Some(Arc::new(move |event| {
                    assert_eq!((event.source, event.pos), (SOURCE, TARGET));
                    match event.action {
                        FireAction::Burn => {
                            trace.lock().unwrap().push("burn");
                            if cancel_burn {
                                FireReply::Cancel
                            } else {
                                FireReply::Allow
                            }
                        }
                        FireAction::Spread(_) => {
                            trace.lock().unwrap().push("spread");
                            if cancel_spread {
                                FireReply::Cancel
                            } else {
                                FireReply::Replace(BlockState::new("minecraft:stone"))
                            }
                        }
                        _ => panic!("unexpected fire event"),
                    }
                })),
                ..Default::default()
            };
            crops::with_owner(settings, move |patch| {
                let [x, y, z] = TARGET;
                let old = BlockState::new("minecraft:lectern")
                    .with_property("facing", "east")
                    .with_property("powered", "true")
                    .with_property("has_book", "true");
                let book = Item::new("minecraft:writable_book", 1)?;
                let chunk = Arc::make_mut(patch.terrain.get_mut(&cell(TARGET)).unwrap());
                chunk
                    .set_block(x, y, z, old.clone())
                    .map_err(io::Error::other)?;
                let mut lectern = crate::chunk::Lectern::default();
                lectern.book = Some(book.clone());
                chunk.set_lectern(x, y, z, &lectern, patch.registry)?;
                let seed = (0..100)
                    .find(|seed| {
                        let mut rng = LegacyRandomSource::new(*seed);
                        rng.next_bounded(1);
                        rng.next_bounded(10) < 5
                    })
                    .unwrap();
                burn_out::<true>(
                    patch,
                    SOURCE,
                    TARGET,
                    1,
                    0,
                    &mut LegacyRandomSource::new(seed),
                    &|_, _| raining,
                )?;
                let cancelled = cancel_burn || cancel_spread;
                let expected = if cancelled {
                    old
                } else {
                    BlockState::new(if raining {
                        "minecraft:air"
                    } else {
                        "minecraft:stone"
                    })
                };
                assert_eq!(patch.block(TARGET), Some(expected));
                let chunk = &patch.terrain[&cell(TARGET)];
                assert_eq!(chunk.lectern(x, y, z, patch.registry).is_ok(), cancelled);
                assert_eq!(
                    *calls.lock().unwrap(),
                    if !cancel_burn && !raining {
                        vec!["burn", "spread"]
                    } else {
                        vec!["burn"]
                    }
                );
                if cancelled {
                    assert!(patch.burnt_books.is_empty());
                    assert!(patch.batch.notify_neighbors.is_empty());
                } else {
                    assert_eq!(patch.burnt_books, [([41.75, 71., 40.5], book)]);
                    assert_eq!(patch.batch.notify_neighbors, [0]);
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn occupied_hive_burnout_publishes_an_emergency_release() -> io::Result<()> {
        const SOURCE: Pos = [40, 70, 40];
        const TARGET: Pos = [41, 70, 40];
        crops::with_loaded_owner(PlaySettings::default(), |sim, chunks, ground| {
            let mut patch = Patch::new(sim, chunks, ground);
            let [x, y, z] = TARGET;
            let old = BlockState::new("minecraft:bee_nest");
            let hive = crate::chunk::Hive {
                bees: vec![crate::chunk::Occupant {
                    entity: crate::nbt::snbt::compound(r#"{id:"minecraft:bee"}"#)
                        .map_err(io::Error::other)?,
                    ticks: 0,
                    minimum: 600,
                }],
                flower: None,
            };
            let chunk = Arc::make_mut(patch.terrain.get_mut(&cell(TARGET)).unwrap());
            chunk
                .set_block(x, y, z, old.clone())
                .map_err(io::Error::other)?;
            chunk.set_hive(TARGET, &hive)?;
            burn_out::<true>(
                &mut patch,
                SOURCE,
                TARGET,
                1,
                0,
                &mut LegacyRandomSource::new(42),
                &|_, _| true,
            )?;
            assert_eq!(patch.block(TARGET), Some(BlockState::new("minecraft:air")));
            assert!(patch.terrain[&cell(TARGET)].hive(x, y, z).is_err());
            assert_eq!(patch.batch.burnt_hives, [(TARGET, old, hive)]);
            patch
                .finish(chunks)?
                .publish(sim, chunks, ground, None, None)?;
            let [x, y, z] = TARGET;
            let current = chunks[&cell(TARGET)].chunk.read().unwrap();
            assert_eq!(
                current.block(x, y, z),
                Some(&BlockState::new("minecraft:air"))
            );
            assert!(current.hive(x, y, z).is_err());
            let mut nearby = Vec::new();
            sim.plugin_views_in_box([39., 68., 38.], [44., 73., 43.], &mut nearby);
            assert_eq!(
                nearby
                    .iter()
                    .filter(|entity| entity.kind == "minecraft:bee")
                    .count(),
                1
            );
            Ok(())
        })
    }
}
