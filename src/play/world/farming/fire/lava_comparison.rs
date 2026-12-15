use super::super::comparisons::{block, canvas, take};
use super::*;
use crate::random::LegacyRandomSource;
use std::collections::BTreeSet;
use std::str::SplitAsciiWhitespace;

const SOURCE: Pos = [47, 70, 47];

fn position(fields: &mut SplitAsciiWhitespace<'_>) -> Pos {
    SOURCE.map(|base| base + take::<i32>(fields))
}

#[derive(Default)]
struct Ignitions {
    cancel: u8,
    targets: Vec<Pos>,
}

impl Ignitions {
    fn handle(&mut self, event: FireEvent) -> FireReply {
        assert!(matches!(event.action, FireAction::Lava));
        assert_eq!(event.source, SOURCE);
        for at @ [x, y, z] in [SOURCE, event.pos] {
            assert!(event.owner.owns(cell(at)));
            let state = event.chunks[&cell(at)].block(x, y, z).unwrap();
            assert_eq!(
                *state.name(),
                if at == SOURCE {
                    "minecraft:lava"
                } else {
                    "minecraft:air"
                }
            );
        }
        // A veto may continue the upward walk or leave a target eligible for
        // a second attempt. Number attempts in callback order, including repeats.
        let veto = self.cancel & (1 << self.targets.len()) != 0;
        self.targets.push(event.pos);
        if veto {
            FireReply::Cancel
        } else {
            FireReply::Allow
        }
    }
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn lava_random_tick_and_ignition_events_match_canvas() -> io::Result<()> {
    let trace = canvas("parity/farming/lava.gradle", ":canvas-server:rustoliaLava")?;
    let calls = Arc::new(Mutex::new(Ignitions::default()));
    let listener = calls.clone();
    let settings = PlaySettings {
        fire_events: Some(Arc::new(move |event| {
            listener.lock().unwrap().handle(event)
        })),
        ..Default::default()
    };
    crops::with_owner(settings, move |patch| {
        let registry = patch.registry;
        let flat = patch.terrain.clone();
        let (mut states, mut ticks, mut events) = (0, 0, 0);
        let mut fires = [0; 2];
        for line in trace.lines() {
            let mut fields = line.split_ascii_whitespace();
            match fields.next().unwrap() {
                "rules" => {
                    let id = take::<u32>(&mut fields);
                    assert_eq!(id as usize, states, "{line}");
                    let meta = registry.block_metadata(id).unwrap();
                    assert_eq!(meta.ignited_by_lava, take::<bool>(&mut fields), "{line}");
                    assert_eq!(
                        patch.sim.lava_barriers[id as usize],
                        take::<bool>(&mut fields),
                        "{line}"
                    );
                    states += 1;
                }
                "tick" => {
                    ticks += 1;
                    let mut random = LegacyRandomSource::new(take(&mut fields));
                    let enabled = take::<bool>(&mut fields);
                    let mask = take::<u8>(&mut fields);
                    patch.fire_players =
                        std::cell::OnceCell::from((if enabled { -1 } else { 0 }, vec![]));
                    patch.terrain.clone_from(&flat);
                    for _ in 0..take::<usize>(&mut fields) {
                        let at = position(&mut fields);
                        patch.set(at, block(registry, &mut fields))?;
                    }
                    patch.batch = Default::default();
                    calls.lock().unwrap().cancel = mask;
                    lava::tick::<false>(patch, SOURCE, &mut random)?;
                    assert_eq!(random.next_int(), take::<i32>(&mut fields), "RNG {line}");

                    let targets = std::mem::take(&mut calls.lock().unwrap().targets);
                    assert_eq!(targets.len(), take::<usize>(&mut fields), "events {line}");
                    events += targets.len();
                    for target in targets {
                        assert_eq!(target, position(&mut fields), "event order {line}");
                    }
                    // Match the captured writes before onPlace or neighbor
                    // survival checks can remove unsupported fire.
                    let mut edits: BTreeSet<_> = patch.batch.edits.iter().map(|e| e.pos).collect();
                    assert_eq!(
                        edits.len(),
                        patch.batch.edits.len(),
                        "duplicate writes {line}"
                    );
                    while fields.clone().next().is_some() {
                        let at = position(&mut fields);
                        assert!(edits.remove(&at), "missing write {at:?} {line}");
                        let expected = block(registry, &mut fields);
                        fires[usize::from(*expected.name() == "minecraft:soul_fire")] += 1;
                        assert_eq!(patch.block(at), Some(expected), "{at:?} {line}");
                    }
                    assert!(edits.is_empty(), "unexpected writes {edits:?} {line}");
                }
                _ => panic!("unexpected row {line}"),
            }
            assert_eq!(fields.next(), None, "{line}");
        }
        assert_eq!(states, registry.block_states().len());
        assert_eq!((ticks, events), (272, 159));
        assert_eq!(fires, [71, 27]);
        Ok(())
    })
}
