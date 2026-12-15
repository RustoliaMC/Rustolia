//! Replay the pinned bamboo methods on a flat owner. Keep the whole column
//! so downward age propagation and leaf edits survive the comparison.
use super::super::comparisons::{block, canvas, take};
use super::super::{BlockState, Chunks, Patch, Pos, cell, crops, index, plant};
use super::support;
use crate::chunk_wire::ChunkIds;
use crate::random::{LegacyRandomSource, RandomSource};
use std::io;
use std::str::SplitAsciiWhitespace;
use std::sync::Arc;

fn at(y: i32) -> Pos {
    [47, y, 47]
}

// Supply support states directly, including suspicious sand and gravel.
// A gameplay edit through Patch::set would reject their block entities.
fn put(patch: &mut Patch<'_>, y: i32, state: BlockState) -> io::Result<()> {
    let pos @ [x, _, z] = at(y);
    let data = patch.terrain.get_mut(&cell(pos)).unwrap();
    Arc::make_mut(data)
        .set_block(x, y, z, state)
        .map_err(io::Error::other)?;
    Ok(())
}

#[derive(Default)]
struct Growth {
    random: [usize; 2],
    meals: [usize; 2],
    consumed: usize,
    cells: usize,
}

fn grow(
    patch: &mut Patch<'_>,
    fields: &mut SplitAsciiWhitespace<'_>,
    line: &str,
    totals: &mut Growth,
) -> io::Result<()> {
    let natural = take::<bool>(fields);
    let base = take::<i32>(fields);
    let mut random = LegacyRandomSource::new(take(fields));
    let target = take::<i32>(fields);
    let ticking = take::<bool>(fields);
    let used = take::<bool>(fields);
    let next = take::<i64>(fields);
    let n = take::<i32>(fields);
    assert!((0..n).contains(&target) && base + n <= 320, "{line}");
    let registry = patch.registry;
    put(patch, base - 1, BlockState::new("minecraft:dirt"))?;
    let mut initial = Vec::new();
    for y in base..base + n {
        let state = block(registry, fields);
        initial.push(registry.block_id(&state).unwrap());
        put(patch, y, state)?;
    }
    let pos = at(base + target);
    let state = patch.block(pos).unwrap();
    assert_eq!(index::eligible(&state), ticking, "tick list {line}");
    patch.fertilizing = !natural;
    if natural {
        assert!(!used);
        crops::random_tick(patch, pos, &state, &mut random)?;
    } else {
        let applied = crops::bonemeal(patch, pos, &state, &mut random)?;
        assert_eq!(applied, used, "consumption {line}");
        if applied {
            // No listener is installed. Replay the same post-capture shape
            // updates as player use, without an inventory or a network peer.
            assert!(patch.approve_fertilization(&Chunks::default(), pos, [0; 16])?);
        }
    }
    assert!(
        patch.pending_bamboo.is_empty(),
        "uncommitted changes {line}"
    );
    assert_eq!(random.next_long(), next, "random stream {line}");
    for edit in &patch.batch.edits {
        let [x, y, z] = edit.pos;
        assert!(
            [x, y, z] == at(y) && (base..base + n).contains(&y),
            "unexpected edit {:?} {line}",
            edit.pos
        );
    }
    let mut changed = 0;
    for (y, old) in (base..base + n).zip(initial) {
        let expected = take::<u32>(fields);
        let actual = registry.block_id(&patch.block(at(y)).unwrap()).unwrap();
        assert_eq!(actual, expected, "Y {y} {line}");
        changed += usize::from(actual != old);
    }
    let counts = if natural {
        &mut totals.random
    } else {
        &mut totals.meals
    };
    counts[usize::from(changed != 0)] += 1;
    totals.consumed += usize::from(used);
    totals.cells += changed;
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn bamboo_placement_support_growth_and_bonemeal_match_canvas() -> io::Result<()> {
    let trace = canvas(
        "parity/farming/BambooTrace.gradle",
        ":canvas-server:rustoliaBambooTrace",
    )?;
    crops::with_owner(Default::default(), move |patch| {
        let registry = patch.registry;
        let flat = patch.terrain.clone();
        let mut placement = [0; 2];
        let mut shape = [0; 2];
        let mut tick = [0; 2];
        let mut growth = Growth::default();
        for line in trace.lines() {
            let mut fields = line.split_ascii_whitespace();
            patch.terrain.clone_from(&flat);
            patch.batch = Default::default();
            patch.fertilizing = false;
            match fields.next().unwrap() {
                "place" => {
                    for y in 63..=65 {
                        put(patch, y, block(registry, &mut fields))?;
                    }
                    let result = plant::bamboo_placement(patch, at(64));
                    let id = result
                        .as_ref()
                        .map_or(-1, |s| registry.block_id(s).unwrap() as i32);
                    assert_eq!(id, take::<i32>(&mut fields), "{line}");
                    placement[usize::from(result.is_some())] += 1;
                }
                "shape" => {
                    let below = block(registry, &mut fields);
                    let current = block(registry, &mut fields);
                    let above = block(registry, &mut fields);
                    let face = take(&mut fields);
                    let survives = take::<bool>(&mut fields);
                    let expected = block(registry, &mut fields);
                    let delay = take::<i32>(&mut fields);
                    assert_eq!(plant::supports_bamboo(&below), survives, "{line}");
                    let (result, schedule) = support::shape(&below, &current, &above, face);
                    assert_eq!(result, expected, "{line}");
                    assert_eq!(if schedule { 1 } else { -1 }, delay, "{line}");
                    shape[usize::from(schedule)] += 1;
                }
                "tick" => {
                    put(patch, 63, block(registry, &mut fields))?;
                    let current = block(registry, &mut fields);
                    put(patch, 64, current.clone())?;
                    support::tick(patch, at(64), &current)?;
                    let result = patch.block(at(64)).unwrap();
                    assert_eq!(result, block(registry, &mut fields), "{line}");
                    assert_eq!(
                        patch.batch.edits.len(),
                        usize::from(result != current),
                        "{line}"
                    );
                    tick[usize::from(result != current)] += 1;
                    patch.drops.clear();
                }
                "grow" => grow(patch, &mut fields, line, &mut growth)?,
                tag => panic!("unexpected bamboo row {tag}"),
            }
            assert_eq!(fields.next(), None, "{line}");
        }
        assert_eq!(placement, [144, 54]);
        assert_eq!(shape, [126, 108]);
        assert_eq!(tick, [12, 12]);
        assert_eq!(growth.random, [204, 70]);
        assert_eq!(growth.meals, [67, 229]);
        assert_eq!((growth.consumed, growth.cells), (229, 929));
        Ok(())
    })
}
