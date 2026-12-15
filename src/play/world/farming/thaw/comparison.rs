use super::*;
use crate::play::PlaySettings;
use crate::play::world::farming::comparisons::{block, canvas, take};
use crate::protocol::unpack_position;
use crate::random::LegacyRandomSource;
use std::str::SplitAsciiWhitespace;

const AT: Pos = [47, 70, 47];

fn records(
    registry: &RegistrySnapshot,
    fields: &mut SplitAsciiWhitespace<'_>,
) -> Vec<(Pos, BlockState)> {
    (0..take::<usize>(fields))
        .map(|_| (unpack_position(take(fields)), block(registry, fields)))
        .collect()
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn frosted_ice_ages_retries_and_neighbor_collapse_match_canvas() -> io::Result<()> {
    let trace = canvas(
        "parity/farming/FrostTrace.gradle",
        ":canvas-server:rustoliaFrostTrace",
    )?;
    let listener = Arc::new(Mutex::new((0usize, Vec::new())));
    let events = listener.clone();
    let settings = PlaySettings {
        decay_events: Some(Arc::new(move |event| {
            let [x, y, z] = event.pos;
            assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
            let mut guard = events.lock().unwrap();
            let (cancel, fades) = &mut *guard;
            fades.push((event.pos, event.fade.unwrap()));
            fades.len() != *cancel
        })),
        ..Default::default()
    };
    crops::with_owner(settings, move |patch| {
        let registry = patch.registry;
        let mut counts = [0; 6];
        let mut previous = Vec::new();
        for line in trace.lines() {
            let mut fields = line.split_ascii_whitespace();
            let mode = fields.next().unwrap();
            let mut random = LegacyRandomSource::new(take(&mut fields));
            let light = take::<u8>(&mut fields);
            *listener.lock().unwrap() = (take(&mut fields), Vec::new());
            for pos in previous.drain(..) {
                patch.set(pos, BlockState::new("minecraft:air"))?;
            }
            for (pos, state) in records(registry, &mut fields) {
                patch.set(pos, state)?;
                previous.push(pos);
            }
            patch.batch.edits.clear();
            let mut queued = Vec::new();
            match mode {
                "place" => {
                    counts[0] += 1;
                    queued.push((AT, initial(&mut random)));
                }
                "tick" => {
                    counts[1] += 1;
                    let state = patch.block(AT).unwrap();
                    step(
                        patch,
                        AT,
                        &state,
                        &mut random,
                        |_, _| Ok(light),
                        |p, ticks| queued.push((p, ticks)),
                    )?;
                }
                "remove" => {
                    counts[2] += 1;
                    recheck(patch, adjacent(AT).to_vec())?;
                }
                _ => panic!("{line}"),
            }
            let edits = patch
                .batch
                .edits
                .iter()
                .map(|e| (e.pos, e.new.clone()))
                .collect::<Vec<_>>();
            let fades = std::mem::take(&mut listener.lock().unwrap().1);
            assert_eq!(fades, records(registry, &mut fields), "{line}");
            assert_eq!(edits, records(registry, &mut fields), "{line}");
            // Record both onPlace and retry, even if the queue only
            // retains the former. The extra draw affects the next tick.
            let delays = (0..take::<usize>(&mut fields))
                .map(|_| (unpack_position(take(&mut fields)), take::<u8>(&mut fields)))
                .collect::<Vec<_>>();
            assert_eq!(queued, delays, "{line}");
            assert_eq!(random.next_long(), take::<i64>(&mut fields), "{line}");
            assert_eq!(fields.next(), None);
            counts[3] += fades.len();
            counts[4] += edits.len();
            counts[5] += queued.len();
        }
        assert_eq!(counts, [128, 181, 12, 239, 228, 405]);
        Ok(())
    })
}
