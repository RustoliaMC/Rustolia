//! SaplingBlock and TreeGrower selection before the configured feature runs.
use super::*;

fn ordinary(name: &str, flowers: bool, random: &mut impl RandomSource) -> Option<&'static str> {
    // WeightedList skips empty lists but draws even for a single entry.
    if matches!(name, DARK_OAK | PALE_OAK) {
        return None;
    }
    if name == POPLAR {
        let colors = [
            "minecraft:red_poplar",
            "minecraft:orange_poplar",
            "minecraft:yellow_poplar",
        ];
        return Some(colors[random.next_bounded(3) as usize]);
    }
    let fancy = random.next_bounded(if name == OAK { 10 } else { 1 }) == 9;
    Some(match (name, fancy, flowers) {
        (OAK, false, false) => "minecraft:oak",
        (OAK, false, true) => "minecraft:oak_bees_005",
        (OAK, true, false) => "minecraft:fancy_oak",
        (OAK, true, true) => "minecraft:fancy_oak_bees_005",
        (BIRCH, _, false) => "minecraft:birch",
        (BIRCH, _, true) => "minecraft:birch_bees_005",
        (CHERRY, _, false) => "minecraft:cherry",
        (CHERRY, _, true) => "minecraft:cherry_bees_005",
        (SPRUCE, _, _) => "minecraft:spruce",
        (JUNGLE, _, _) => "minecraft:jungle_tree_no_vine",
        (ACACIA, _, _) => "minecraft:acacia",
        _ => return None,
    })
}

fn mega(name: &str, random: &mut impl RandomSource) -> Option<&'static str> {
    match name {
        DARK_OAK | PALE_OAK => {
            random.next_bounded(1);
            // Even natural pale sapling growth uses the undecorated feature.
            Some(if name == DARK_OAK {
                "minecraft:dark_oak"
            } else {
                "minecraft:pale_oak_bonemeal"
            })
        }
        SPRUCE => Some(if random.next_bounded(2) == 0 {
            "minecraft:mega_spruce"
        } else {
            "minecraft:mega_pine"
        }),
        JUNGLE => {
            random.next_bounded(1);
            Some("minecraft:mega_jungle_tree")
        }
        _ => None,
    }
}

enum Site {
    Single,
    Mega(Pos),
    Unavailable,
}

fn site(patch: &Patch<'_>, [x, y, z]: Pos, name: &str) -> Site {
    // TreeGrower checks dx before dz. An earlier possible square takes
    // priority even when an unavailable corner prevents us confirming it.
    for x0 in [x, x - 1] {
        'candidate: for z0 in [z, z - 1] {
            let mut site = Site::Mega([x0, y, z0]);
            for [x, z] in [[x0, z0], [x0 + 1, z0], [x0, z0 + 1], [x0 + 1, z0 + 1]] {
                match patch.block([x, y, z]) {
                    Some(s) if *s.name() != name => continue 'candidate,
                    None => site = Site::Unavailable,
                    Some(_) => {} // The four saplings may have different stages.
                }
            }
            return site;
        }
    }
    Site::Single
}

pub(in crate::play::world::farming) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if *state.name() == mangrove::ID {
        mangrove::advance(patch, pos, state, random, false)?;
        return Ok(());
    }
    // Spigot's default sapling modifier is 100. Light gates the random draw.
    if is_sapling(&state.name().to_string_lossy())
        && patch.local_brightness(offset(pos, 1))? >= 9
        && random.next_float() < 1.0 / 7.0
    {
        advance(patch, pos, state, random)?;
    }
    Ok(())
}

pub(in crate::play::world::farming) fn bonemeal(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let name = state.name().to_string_lossy();
    if name == mangrove::ID {
        return mangrove::advance(patch, pos, state, random, true);
    }
    if !is_sapling(&name) {
        return Ok(false);
    }
    let Some(flowers) = has_flowers(patch, pos) else {
        return Ok(false);
    };
    // canGrow samples both lists before checking for a required square.
    let single = ordinary(&name, flowers, random);
    let square = mega(&name, random);
    if single.is_none() && square.is_some() && !matches!(site(patch, pos, &name), Site::Mega(_)) {
        return Ok(false);
    }
    let base_height = match name.as_str() {
        OAK | JUNGLE => 4,
        DARK_OAK | PALE_OAK => 0, // No shortestTreeType on these growers.
        CHERRY | POPLAR => 7,
        _ => 5,
    };
    if !patch
        .sim
        .dimension
        .build_range()
        .contains(&(pos[1] + base_height))
    {
        return Ok(false);
    }
    // Java promotes the float to double. A failed roll still consumes a use.
    if f64::from(random.next_float()) < 0.45 {
        advance(patch, pos, state, random)?;
    }
    Ok(true)
}

pub(in crate::play::world::farming) fn advance(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let name = state.name().to_string_lossy();
    if !is_sapling(&name) {
        return Ok(());
    }
    match state.property("stage").map(|s| s.as_utf16()) {
        None | Some(&[48]) => {
            patch.set(pos, state.clone().with_property("stage", "1"))?;
            return Ok(());
        }
        Some(&[49]) => {}
        _ => return Ok(()),
    }
    // growTree samples the mega list first, even for a lone sapling.
    if let Some(feature) = mega(&name, random) {
        match site(patch, pos, &name) {
            Site::Single => {}
            Site::Unavailable => return Ok(()),
            Site::Mega(northwest) => {
                // A failed mega placement restores the four saplings. There
                // is no second attempt with the single-sapling feature.
                place(patch, northwest, pos, feature, random)?;
                return Ok(());
            }
        }
    }
    if let Some(flowers) = has_flowers(patch, pos)
        && let Some(feature) = ordinary(&name, flowers, random)
    {
        place(patch, pos, pos, feature, random)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn sapling_stage_height_and_mega_selection() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    crops::with_owner(Default::default(), |patch| {
        // Legacy seeds pin the next word after canGrow and the 45% roll.
        for (name, y, seed, used, stage, next) in [
            (BIRCH, 64, 0, true, "0", 0x3d93_cb7au32),
            (OAK, 315, 1, true, "1", 0x68fb_0e6f),
            (OAK, 316, 1, false, "0", 0x19b8_9cd8),
            (SPRUCE, 64, 0, true, "1", 0x9b39_70be),
            (SPRUCE, 315, 0, false, "0", 0x3d93_cb7a),
            (JUNGLE, 315, 0, true, "1", 0x9b39_70be),
            (JUNGLE, 316, 0, false, "0", 0x3d93_cb7a),
            (ACACIA, 314, 1, true, "1", 0x68fb_0e6f),
            (ACACIA, 315, 1, false, "0", 0x19b8_9cd8),
            (DARK_OAK, 64, 1, false, "0", 0x19b8_9cd8),
            (PALE_OAK, 64, 1, false, "0", 0x19b8_9cd8),
            (CHERRY, 312, 1, true, "1", 0x68fb_0e6f),
            (CHERRY, 313, 1, false, "0", 0x19b8_9cd8),
        ] {
            let pos = [40, y, 40];
            let sapling = BlockState::new(name).with_property("stage", "0");
            patch.set(pos, sapling.clone())?;
            let mut random = LegacyRandomSource::new(seed);
            assert_eq!(bonemeal(patch, pos, &sapling, &mut random)?, used);
            assert_eq!(random.next_bits(32), next);
            assert_eq!(
                patch.block(pos),
                Some(sapling.with_property("stage", stage))
            );
        }
        // Both oaks need a same-species square even for stage zero, but
        // neither has a minimum height check. The other stages may differ.
        for name in [DARK_OAK, PALE_OAK] {
            let young = BlockState::new(name).with_property("stage", "0");
            let mature = young.clone().with_property("stage", "1");
            let at = [40, 319, 40];
            patch.set(at, young.clone())?;
            // Empty corners on the first pass and dark oak on the second.
            assert!(!bonemeal(
                patch,
                at,
                &young,
                &mut LegacyRandomSource::new(1)
            )?);
            for corner in [[41, 319, 40], [40, 319, 41], [41, 319, 41]] {
                patch.set(corner, mature.clone())?;
            }
            let mut random = LegacyRandomSource::new(1);
            assert!(bonemeal(patch, at, &young, &mut random)?);
            assert_eq!(patch.block(at), Some(mature));
            assert_eq!(random.next_bits(32), 0x68fb_0e6f);
        }

        let spruce = BlockState::new(SPRUCE);
        let mut random = LegacyRandomSource::new(4096);
        // The same winning roll must remain available after a dark tick.
        let dark = [40, 30, 40];
        patch.set(dark, spruce.clone())?;
        random_tick(patch, dark, &spruce, &mut random)?;
        assert_eq!(patch.block(dark).as_ref(), Some(&spruce));

        // A mixed-stage 2x2 across a chunk corner, triggered from the southeast.
        let square = [[47, 64, 47], [47, 64, 48], [48, 64, 47], [48, 64, 48]];
        for at in square {
            patch.set(at, spruce.clone())?;
        }
        let pos = [48, 64, 48];
        random_tick(patch, pos, &spruce, &mut random)?;
        let mature = spruce.with_property("stage", "1");
        assert_eq!(patch.block(pos).as_ref(), Some(&mature));

        // An unavailable northwest corner defers after only the mega draw.
        let key = cell(square[0]);
        let northwest = patch.terrain.remove(&key).unwrap();
        let before = patch.batch.edits.len();
        let mut unavailable = random.clone();
        advance(patch, pos, &mature, &mut unavailable)?;
        assert_eq!(patch.batch.edits.len(), before);
        assert_eq!(unavailable.next_bits(32), 0xc964_77c6);
        patch.terrain.insert(key, northwest);

        // Obstructed placement still draws height and crown size.
        let ready = patch.terrain.clone();
        patch.set([47, 66, 47], BlockState::new("minecraft:stone"))?;
        let before = patch.batch.edits.len();
        advance(patch, pos, &mature, &mut random)?;
        assert_eq!(patch.batch.edits.len(), before);
        assert_eq!(random.next_bits(32), 0xc292_8ab9);

        // The spruce has a deeper crown than the pine. Both need four logs
        // at the base and leave their lowest leaf row at the selected height.
        for (seed, bottom) in [(4096, 72), (0, 77)] {
            patch.terrain.clone_from(&ready);
            patch.batch = Default::default();
            advance(patch, pos, &mature, &mut LegacyRandomSource::new(seed))?;
            for at in square {
                assert!(*patch.block(at).unwrap().name() == "minecraft:spruce_log");
            }
            assert!(*patch.block([45, bottom, 47]).unwrap().name() == "minecraft:spruce_leaves");
            assert!(*patch.block([45, bottom - 1, 47]).unwrap().name() == "minecraft:air");
        }

        // When the east and south squares overlap, dx=0 wins before dx=-1.
        patch.terrain = ready;
        patch.batch = Default::default();
        for at in [[49, 64, 47], [49, 64, 48], [47, 64, 49], [48, 64, 49]] {
            patch.set(at, mature.clone())?;
        }
        assert!(matches!(site(patch, pos, SPRUCE), Site::Mega([48, 64, 47])));

        // A lone spruce draws the mega choice and then the singleton.
        patch.set([36, 64, 36], mature.clone())?;
        let mut isolated = LegacyRandomSource::new(0);
        advance(patch, [36, 64, 36], &mature, &mut isolated)?;
        assert!(*patch.block([36, 64, 36]).unwrap().name() == "minecraft:spruce_log");
        assert!(*patch.block([37, 64, 36]).unwrap().name() == "minecraft:air");
        assert_eq!(isolated.next_bits(32), 0x98f8_ba3e);
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn natural_sapling_growth_can_be_vetoed_or_edited_across_chunks() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const POS: Pos = [47, 64, 47];
    let calls = Arc::new(AtomicUsize::new(0));
    let attempts = calls.clone();
    let settings = PlaySettings {
        growth_events: Some(Arc::new(move |event| {
            assert_eq!(event.pos, POS);
            assert_eq!(event.player, None);
            assert_eq!(event.feature.as_deref(), Some("minecraft:birch"));
            let [x, y, z] = POS;
            assert_eq!(
                event.chunks[&cell(POS)].block(x, y, z),
                Some(&BlockState::new(BIRCH).with_property("stage", "1"))
            );
            assert!(
                event
                    .changes
                    .iter()
                    .any(|(pos, state)| *pos == POS && *state.name() == "minecraft:birch_log")
            );
            assert!(event.changes.iter().any(|(pos, state)| {
                cell(*pos) != cell(POS) && *state.name() == "minecraft:birch_leaves"
            }));
            // Veto the first tree. On retry keep only an edited trunk base.
            (attempts.fetch_add(1, Ordering::Relaxed) == 1)
                .then(|| vec![(POS, BlockState::new("minecraft:gold_block"))])
        })),
        ..Default::default()
    };
    crops::with_owner(settings, move |patch| {
        // The same winning growth roll on each attempt isolates the event.
        let roll = || LegacyRandomSource::new(4096);
        let young = BlockState::new(BIRCH).with_property("stage", "0");
        patch.set(offset(POS, 0), BlockState::new("minecraft:dirt"))?;
        patch.set(POS, young.clone())?;
        random_tick(patch, POS, &young, &mut roll())?;
        let mature = young.with_property("stage", "1");
        assert_eq!(patch.block(POS).as_ref(), Some(&mature));
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        let edits = patch.batch.edits.len();
        let before = patch.terrain.clone();
        random_tick(patch, POS, &mature, &mut roll())?;
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(patch.block(POS).as_ref(), Some(&mature));
        assert_eq!(patch.batch.edits.len(), edits);
        for (key, chunk) in before {
            assert_eq!(patch.terrain[&key].block_revision(), chunk.block_revision());
        }

        random_tick(patch, POS, &mature, &mut roll())?;
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(patch.batch.edits.len(), edits + 1);
        assert_eq!(
            patch.block(POS),
            Some(BlockState::new("minecraft:gold_block"))
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn blocked_giant_capture_keeps_the_trigger_and_four_original_stages() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    let corners = [[47, 64, 47], [48, 64, 47], [47, 64, 48], [48, 64, 48]];
    let states =
        ["0", "1", "0", "1"].map(|stage| BlockState::new(SPRUCE).with_property("stage", stage));
    let expected = corners.into_iter().zip(states.clone()).collect::<Vec<_>>();
    let settings = PlaySettings {
        growth_events: Some(Arc::new(move |event| {
            assert_eq!(event.pos, corners[3]);
            assert_eq!(event.player, None);
            assert_eq!(event.feature.as_deref(), Some("minecraft:mega_spruce"));
            assert_eq!(event.changes, expected);
            assert_eq!(event.chunks.len(), 4);
            Some(vec![(corners[0], BlockState::new("minecraft:stone"))])
        })),
        ..Default::default()
    };
    crops::with_owner(settings, move |patch| {
        for (at, state) in corners.into_iter().zip(&states) {
            patch.set(at, state.clone())?;
        }
        patch.set([47, 66, 47], BlockState::new("minecraft:stone"))?;
        patch.batch = Default::default();
        advance(
            patch,
            corners[3],
            &states[3],
            &mut LegacyRandomSource::new(4096),
        )?;
        assert_eq!(patch.batch.edits.len(), 1);
        assert_eq!(
            patch.block(corners[0]),
            Some(BlockState::new("minecraft:stone"))
        );
        for i in 1..4 {
            assert_eq!(patch.block(corners[i]).as_ref(), Some(&states[i]));
        }
        Ok(())
    })
}
