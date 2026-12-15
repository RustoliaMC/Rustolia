use super::*;
use crate::chunk_wire::ChunkIds;
use crate::redstone::chain::{Action, Effect};
use crate::redstone::tests::{byte, diode_trace, id, schedule};
use crate::registry::VANILLA_SNAPSHOT;
use std::collections::HashMap;

const AT: Pos = [3, 64, 5];

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn comparator_inputs_placement_priorities_modes_and_output_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let trace = diode_trace("Comparator");
    let mut data = trace.as_slice();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let click = registry
        .id("minecraft:sound_event", "minecraft:block.comparator.click")
        .unwrap();
    let mut counts = [0; 5];
    let mut proposals = 0;
    let mut vetoes = 0;
    loop {
        let test = usize::from(byte(&mut data));
        if test == 0 {
            break;
        }
        counts[test] += 1;
        if test == 4 {
            let slots: Vec<_> = (0..byte(&mut data))
                .map(|_| {
                    let name = ["stone", "snowball", "iron_pickaxe"][usize::from(byte(&mut data))];
                    let count = byte(&mut data);
                    (count != 0).then(|| Item::new(name, count).unwrap())
                })
                .collect();
            assert_eq!(
                fullness(&registry, &slots),
                Some(byte(&mut data)),
                "inventory {counts:?}"
            );
            continue;
        }
        let initial = id(&mut data);
        let state = registry.block_state(initial).unwrap();
        let output = byte(&mut data);
        let flags = byte(&mut data);
        let facing = usize::from(byte(&mut data));
        let mut cells = HashMap::from([(AT, (initial, output))]);
        for _ in 0..byte(&mut data) {
            let pos = AT.map(|v| v + i32::from(byte(&mut data) as i8));
            cells.insert(pos, (id(&mut data), byte(&mut data)));
        }
        let read = |p| Some(cells.get(&p).map_or(air, |c| c.0));
        let analog = |p| cells.get(&p).map(|c| c.1);
        let v = Signals {
            registry: &registry,
            read: &read,
            analog: &analog,
            disabled: flags & 1 != 0,
        };
        assert_eq!(
            input_strength(&v, AT, state),
            Some(byte(&mut data)),
            "rear {counts:?}"
        );
        assert_eq!(
            alternate(&v, AT, state),
            Some(byte(&mut data)),
            "side {counts:?}"
        );
        assert_eq!(
            repeater::prioritize(&v, AT, state),
            Some(byte(&mut data) != 0)
        );
        let due = schedule(&mut data);
        let expected_event = byte(&mut data);
        let updates = byte(&mut data);
        let success = byte(&mut data) != 0;
        let pitch = byte(&mut data);
        let next = id(&mut data);
        let final_strength = byte(&mut data);
        let may_build = flags & 8 != 0;
        assert_eq!(success, test == 3 && may_build);
        let action = match test {
            1 => {
                let yaw = [180., 0., 90., -90.][facing - 2];
                assert_eq!(
                    registry.block_id(&placement::comparator(yaw)),
                    Some(initial)
                );
                assert_eq!(v.supported(AT, state), Some(true));
                assert_eq!(placement_schedule(&v, AT, state), due);
                Some(Action::Changed(AT, Some(air)))
            }
            2 => {
                let check = v.propagate(
                    &[Action::Recheck(AT)],
                    1_000_000,
                    &mut |_, _, _, _| panic!(),
                );
                assert!(check.states.is_empty() && check.outputs.is_empty());
                assert!(check.notifications.is_empty());
                let request = match check.effects.as_slice() {
                    [Effect::Schedule(AT, delay, priority)] => Some((*delay, *priority)),
                    [] => None,
                    other => panic!("unexpected effects {other:?}"),
                };
                // The owner suppresses requests already due in this tick.
                assert_eq!(
                    request.filter(|_| flags & 2 == 0),
                    due,
                    "schedule {counts:?}"
                );
                Some(Action::Tick(AT))
            }
            3 => {
                assert_eq!(due, None);
                may_build.then_some(Action::Use(AT))
            }
            _ => unreachable!(),
        };
        let mut event = 0;
        let result = v.propagate(action.as_slice(), 1_000_000, &mut |batch, p, old, new| {
            // The sparse Java level records front notifications and stops.
            // Ignore receiver changes caused by a full placement in Rust.
            if p != AT {
                return i32::from(new);
            }
            assert_eq!(event, 0);
            assert_eq!(old, 15 - new);
            assert_eq!(
                batch.outputs.get(&p).copied().unwrap_or(output),
                final_strength
            );
            assert_eq!(
                batch.states.get(&p).copied(),
                success.then(|| cycle(&registry, state))
            );
            event = if new == 0 { 1 } else { 2 };
            proposals += 1;
            if flags & 4 != 0 {
                vetoes += 1;
                7
            } else {
                i32::from(new)
            }
        });
        assert_eq!(event, expected_event, "event {counts:?}");
        // UPDATE_CLIENTS can probe the output for shape changes even when
        // DiodeBlock.updateNeighborsInFront never runs. Compare its two
        // actual calls, including their order and the skipped return face.
        let d = direction(state);
        let front = offset(AT, d ^ 1);
        let calls = [(AT, 1 << (d ^ 1)), (front, !(1 << d))];
        let notifications = result.notifications.as_slice();
        if test == 1 {
            // Java invokes onPlace directly. Rust then continues with the
            // ordinary placement group and any resulting receiver changes.
            assert_eq!(updates, 2);
            assert_eq!(
                notifications.get(..2),
                Some(calls.as_slice()),
                "front {counts:?}"
            );
            assert_eq!(notifications.get(2), Some(&(AT, u8::MAX)));
        } else {
            assert!(matches!(updates, 0 | 2));
            assert_eq!(
                notifications,
                &calls[..usize::from(updates)],
                "front {counts:?}"
            );
        }
        let mut sounds = result.effects.iter().filter_map(|e| match e {
            Effect::Sound(AT, cue) => Some(*cue),
            _ => None,
        });
        if pitch > 0 {
            let cue = sounds.next().unwrap();
            assert!(cue.predicted);
            assert_eq!(
                (cue.id, cue.volume, cue.pitch),
                (click, 0.3, f32::from(pitch) / 100.)
            );
        }
        assert!(sounds.next().is_none());
        let after = result.states.get(&AT).copied().unwrap_or(initial);
        let strength = result.outputs.get(&AT).copied().unwrap_or(output);
        assert_eq!(
            (after, strength),
            (next, final_strength),
            "state and entity {counts:?}"
        );
        let updated = Signals {
            read: &|p| if p == AT { Some(after) } else { read(p) },
            analog: &|p| if p == AT { Some(strength) } else { analog(p) },
            ..v
        };
        for d in 0..6 {
            assert_eq!(updated.signal(AT, d, true), byte(&mut data));
            let direct = if updated.disabled {
                0
            } else {
                updated.output(AT, d, true, true)
            };
            assert_eq!(direct, byte(&mut data));
        }
    }
    assert_eq!(counts, [0, 256, 2048, 2048, 512]);
    assert_eq!((proposals, vetoes), (1597, 454));
    assert!(data.is_empty());
}
