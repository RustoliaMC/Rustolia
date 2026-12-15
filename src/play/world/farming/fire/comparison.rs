use super::super::comparisons::{block, canvas, take};
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::random::LegacyRandomSource;
use std::collections::BTreeMap;
use std::str::SplitAsciiWhitespace;

// The 3x3 spread volume crosses both horizontal chunk boundaries.
const SOURCE: Pos = [47, 70, 47];

fn neighbors(patch: &mut Patch<'_>, fields: &mut SplitAsciiWhitespace<'_>) -> io::Result<()> {
    for face in 0..6 {
        patch.set(offset(SOURCE, face), block(patch.registry, fields))?;
    }
    Ok(())
}

fn compare_placement(
    patch: &mut Patch<'_>,
    fields: &mut SplitAsciiWhitespace<'_>,
    line: &str,
) -> io::Result<()> {
    patch.set(SOURCE, BlockState::new("minecraft:air"))?;
    neighbors(patch, fields)?;
    let registry = patch.registry;
    let placed = placement(patch, SOURCE, 0);
    assert_eq!(placed, block(registry, fields), "placement {line}");
    let placed_survives = if *placed.name() == "minecraft:soul_fire" {
        rules::soul(registry, &patch.block(offset(SOURCE, 0)).unwrap())
    } else {
        can_survive(patch, SOURCE)
    };
    assert_eq!(placed_survives, take::<bool>(fields), "survival {line}");
    // FireBlock.updateShape starts from ordinary age-seven fire even when
    // the support now calls for soul fire.
    let mut fire = BlockState::new("minecraft:fire").with_property("age", "7");
    for side in ["up", "north", "south", "west", "east"] {
        fire = fire.with_property(side, "false");
    }
    patch.set(SOURCE, fire.clone())?;
    update_shape(patch, SOURCE, &fire)?;
    assert_eq!(
        patch.block(SOURCE),
        Some(block(registry, fields)),
        "shape {line}"
    );
    assert_eq!(valid(patch, SOURCE), take::<bool>(fields), "fuel {line}");
    Ok(())
}

fn compare_tick(
    patch: &mut Patch<'_>,
    fields: &mut SplitAsciiWhitespace<'_>,
    line: &str,
    changes: &mut [usize; 4],
) -> io::Result<()> {
    let registry = patch.registry;
    let mut random = LegacyRandomSource::new(take(fields));
    let state = block(registry, fields);
    patch.set(SOURCE, state.clone())?;
    neighbors(patch, fields)?;
    patch.batch = Default::default();
    let rain = take::<bool>(fields);
    let enabled = take::<bool>(fields);
    patch.fire_players = Default::default();
    patch
        .fire_players
        .set((if enabled { -1 } else { 0 }, vec![]))
        .unwrap();

    // Java schedules another tick even when canSpreadFireAround is false.
    assert_eq!(
        schedule::delay(&mut random),
        take::<u8>(fields),
        "delay {line}"
    );
    let active = climate::can_spread(patch, SOURCE);
    assert_eq!(active, enabled, "spread gate {line}");
    if active {
        spread::tick::<false>(patch, SOURCE, &state, &mut random, 2, false, |_, _| rain)?;
    }
    assert_eq!(
        random.next_int(),
        take::<i32>(fields),
        "random stream {line}"
    );

    // A source can age and then disappear during the same tick. Compare
    // final state IDs at every changed coordinate, including distant ignitions.
    let mut edits = BTreeMap::new();
    for edit in &patch.batch.edits {
        edits.entry(edit.pos).or_insert(&edit.old);
    }
    edits.retain(|&at, old| patch.block(at).as_ref() != Some(*old));
    while fields.clone().next().is_some() {
        let at = SOURCE.map(|base| base + take::<i32>(fields));
        let expected = block(registry, fields);
        let category = match (at == SOURCE, registry.is_air(&expected)) {
            (true, false) => 0,  // source aged
            (true, true) => 1,   // source extinguished
            (false, true) => 2,  // neighbor burned away
            (false, false) => 3, // new fire
        };
        changes[category] += 1;
        assert!(edits.remove(&at).is_some(), "missing {at:?} {line}");
        assert_eq!(patch.block(at), Some(expected), "{at:?} {line}");
    }
    assert!(edits.is_empty(), "unexpected edits {edits:?} {line}");
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn fire_rules_placement_and_spread_match_canvas() -> io::Result<()> {
    let trace = canvas("parity/farming/fire.gradle", ":canvas-server:rustoliaFire")?;
    crops::with_owner(Default::default(), move |patch| {
        let registry = patch.registry;
        let flat = patch.terrain.clone();
        let mut counts = [0; 3];
        let mut changes = [0; 4];
        for line in trace.lines() {
            let mut fields = line.split_ascii_whitespace();
            match fields.next().unwrap() {
                "odds" => {
                    let state = block(registry, &mut fields);
                    assert_eq!(registry.block_id(&state), Some(counts[0] as u32), "{line}");
                    counts[0] += 1;
                    let actual = (
                        rules::ignite(&state),
                        rules::burn(&state),
                        rules::infinite(registry, &state),
                        rules::soul(registry, &state),
                        rules::sturdy(registry, &state),
                    );
                    let expected = (
                        take::<u32>(&mut fields),
                        take::<u32>(&mut fields),
                        take::<bool>(&mut fields),
                        take::<bool>(&mut fields),
                        take::<bool>(&mut fields),
                    );
                    assert_eq!(actual, expected, "{state:?} {line}");
                }
                "place" => {
                    counts[1] += 1;
                    compare_placement(patch, &mut fields, line)?;
                }
                "tick" => {
                    counts[2] += 1;
                    patch.terrain.clone_from(&flat);
                    compare_tick(patch, &mut fields, line, &mut changes)?;
                }
                _ => panic!("unexpected row {line}"),
            }
            assert_eq!(fields.next(), None, "{line}");
        }
        assert_eq!(counts, [registry.block_states().len(), 512, 256]);
        assert_eq!(changes, [15, 32, 22, 28]);
        Ok(())
    })
}
