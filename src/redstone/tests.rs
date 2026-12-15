use super::*;
use crate::chunk_wire::ChunkIds;
use crate::registry::VANILLA_SNAPSHOT;
use std::collections::HashMap;

#[test]
fn control_placement_requires_the_inward_support_face() {
    let pos = [47, 64, 42];
    let actual = placement::control("minecraft:lever", pos, 1, [0., 0.], |p| {
        if p == offset(pos, 0) {
            // The clicked block below has a sturdy bottom but no top.
            1 << 0
        } else if p == offset(pos, 3) {
            // Only the north face of the southern neighbor is sturdy.
            1 << 2
        } else {
            0
        }
    });
    assert_eq!(
        actual,
        Some(
            crate::chunk::BlockState::new("minecraft:lever")
                .with_property("face", "wall")
                .with_property("facing", "north")
                .with_property("powered", "false")
        )
    );
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn signal_getter_wire_controls_and_receivers_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("signal.bin");
    let run = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        "parity/redstone/trace.gradle",
        ":canvas-server:rustoliaRedstone",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .output()
    .unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let data = std::fs::read(&trace).unwrap();
    let mut input = data.as_slice();
    fn byte(input: &mut &[u8]) -> u8 {
        input.split_off_first().copied().unwrap()
    }
    fn num(input: &mut &[u8]) -> u32 {
        u32::from_be_bytes(input.split_off(..4).unwrap().try_into().unwrap())
    }
    let mut cases = [0; 7];
    loop {
        let test = byte(&mut input) as usize;
        if test == 0 {
            break;
        }
        cases[test] += 1;
        match test {
            1 => {
                let disabled = byte(&mut input) != 0;
                let mut grid = HashMap::new();
                for _ in 0..num(&mut input) {
                    let pos = std::array::from_fn(|_| byte(&mut input) as i8 as i32);
                    grid.insert(pos, num(&mut input));
                }
                let at = [0; 3];
                let air = registry.default_block_state("minecraft:air").unwrap();
                let view = Signals {
                    analog: &|_| Some(0),
                    registry: &registry,
                    disabled,
                    read: &|p| Some(grid.get(&p).copied().unwrap_or(air)),
                };
                let shape = registry.block_state(num(&mut input)).unwrap();
                let current = grid[&at];
                let state = registry.block_state(current).unwrap();
                let actual = registry
                    .block_state(view.dust(at, current, false, false))
                    .unwrap();
                for n in &NAMES[2..] {
                    assert_eq!(prop(actual, n), prop(shape, n), "shape {cases:?} {n}");
                }
                assert_eq!(view.supported(at, state), Some(byte(&mut input) != 0));
                assert_eq!(number(actual), byte(&mut input), "target {cases:?}");
                assert_eq!(view.best(at, true), byte(&mut input), "best {cases:?}");
                assert_eq!(
                    view.direct_to(at, true),
                    byte(&mut input),
                    "direct {cases:?}"
                );
                for d in 0..6 {
                    assert_eq!(
                        view.signal(at, d, true),
                        byte(&mut input),
                        "output {cases:?} {d}"
                    );
                }
            }
            2 => {
                let start = num(&mut input);
                let (id, delay) = press(&registry, start);
                assert_eq!(
                    id,
                    num(&mut input),
                    "switch {:?}",
                    registry.block_state(start)
                );
                assert_eq!(u32::from(delay), num(&mut input));
                let view = Signals {
                    analog: &|_| Some(0),
                    registry: &registry,
                    disabled: false,
                    read: &|_| Some(id),
                };
                for d in 0..6 {
                    assert_eq!(view.output([0; 3], d, true, true), byte(&mut input));
                }
                assert_eq!(receiver(&registry, id, false, true).0, num(&mut input));
            }
            3 => {
                let id = num(&mut input);
                let bits = byte(&mut input);
                let (next, delay) = receiver(&registry, id, bits & 5 == 1, false);
                assert_eq!(next, num(&mut input));
                assert_eq!(u32::from(delay), num(&mut input));
                let after = if delay > 0 {
                    receiver(&registry, next, bits & 6 == 2, true).0
                } else {
                    next
                };
                assert_eq!(after, num(&mut input));
            }
            4 => {
                let disabled = byte(&mut input) != 0;
                let mut pos = || std::array::from_fn(|_| byte(&mut input) as i8 as i32);
                let at = pos();
                let mut grid = HashMap::new();
                let mut expected = HashMap::new();
                for _ in 0..num(&mut input) {
                    let p = std::array::from_fn(|_| byte(&mut input) as i8 as i32);
                    grid.insert(p, num(&mut input));
                    expected.insert(p, (num(&mut input), byte(&mut input)));
                }
                let air = registry.default_block_state("minecraft:air").unwrap();
                let mut actual: HashMap<_, _> = grid.iter().map(|(&p, &id)| (p, (id, 0))).collect();
                let view = Signals {
                    analog: &|_| Some(0),
                    registry: &registry,
                    disabled,
                    read: &|p| Some(grid.get(&p).copied().unwrap_or(air)),
                };
                // Compare the stable wire field independently of ordering.
                // Receivers here sample after the full Java sweeps. The chain
                // comparison below also observes every transient transition.
                let run = view.propagate(
                    &[chain::Action::Changed(at, None)],
                    1_000_000,
                    &mut |_, _, _, value| i32::from(value),
                );
                let settled = Signals {
                    analog: &|_| Some(0),
                    registry: &registry,
                    disabled,
                    read: &|p| run.states.get(&p).copied().or_else(|| (view.read)(p)),
                };
                for (&p, &id) in &grid {
                    let value = match kind(&registry.block_state(id).unwrap().name) {
                        Kind::Lamp | Kind::Bulb => {
                            receiver(&registry, id, settled.powered_at(p).unwrap(), false)
                        }
                        _ => ((settled.read)(p).unwrap(), 0),
                    };
                    actual.insert(p, value);
                }
                for (p, v) in expected {
                    assert_eq!(actual[&p], v, "layout {cases:?} at {at:?}, {p:?}");
                }
            }
            5 => {
                let name = &registry.block_state(num(&mut input)).unwrap().name;
                let rotation = std::array::from_fn(|_| f32::from_bits(num(&mut input)));
                let clicked = usize::from(byte(&mut input));
                let mask = byte(&mut input);
                let state = placement::control(name, [0; 3], clicked, rotation, |pos| {
                    let side = DIRECTIONS.iter().position(|&d| d == pos).unwrap();
                    if mask & (1 << side) != 0 { 0x3f } else { 0 }
                });
                let actual = state.map_or(u32::MAX, |s| registry.block_id(&s).unwrap());
                assert_eq!(
                    actual,
                    num(&mut input),
                    "{name} look {rotation:?} clicked {clicked} supports {mask:06b}"
                );
            }
            6 => {
                let rotation = std::array::from_fn(|_| f32::from_bits(num(&mut input)));
                let clicked = usize::from(byte(&mut input));
                let mask = byte(&mut input);
                let state = placement::torch([0; 3], clicked, rotation, |pos| {
                    let d = DIRECTIONS.iter().position(|&p| p == pos).unwrap();
                    let name = if mask & (1 << d) == 0 {
                        "minecraft:air"
                    } else if d == 0 {
                        "minecraft:oak_fence"
                    } else {
                        "minecraft:stone"
                    };
                    let metadata = registry
                        .block_metadata(registry.default_block_state(name).unwrap())
                        .unwrap();
                    (metadata.sturdy_faces, metadata.center_support_faces)
                });
                assert_eq!(
                    state.map_or(u32::MAX, |s| registry.block_id(&s).unwrap()),
                    num(&mut input),
                    "torch {rotation:?} {clicked} {mask:06b}"
                );
            }
            _ => panic!("unknown signal record"),
        }
    }
    assert_eq!(cases, [0, 384, 384, 272, 96, 9216, 4608]);
    assert!(input.is_empty());
    let bytes = std::fs::read(trace.with_extension("bin.chains")).unwrap();
    compare_chains(&registry, &bytes);
}

fn compare_chains(registry: &RegistrySnapshot, mut input: &[u8]) {
    use chain::{Action, Effect, Sound};
    fn byte(data: &mut &[u8]) -> u8 {
        data.split_off_first().copied().unwrap()
    }
    fn int(data: &mut &[u8]) -> i32 {
        i32::from_be_bytes(data.split_off(..4).unwrap().try_into().unwrap())
    }
    fn position(data: &mut &[u8]) -> Pos {
        std::array::from_fn(|_| int(data))
    }
    let mut counts = [0; 5];
    let air = registry.default_block_state("minecraft:air").unwrap();
    loop {
        let step = byte(&mut input);
        if step == 0 {
            break;
        }
        counts[0] += 1;
        let at = position(&mut input);
        let action = match step {
            1 => Action::Use(at),
            2 => Action::Tick(at),
            3 => Action::Changed(at, None),
            _ => panic!("unknown step"),
        };
        let policy = int(&mut input);
        let limit = int(&mut input);
        let mut grid = HashMap::new();
        for _ in 0..int(&mut input) {
            grid.insert(position(&mut input), int(&mut input) as u32);
        }
        let mut expected_events = Vec::new();
        let mut expected_effects = Vec::new();
        loop {
            let tag = byte(&mut input);
            if tag == 0 {
                break;
            }
            counts[usize::from(tag)] += 1;
            let p = position(&mut input);
            match tag {
                1 => expected_events.push((
                    p,
                    int(&mut input) as u32,
                    int(&mut input),
                    int(&mut input),
                    int(&mut input),
                )),
                2 => expected_effects.push(Effect::Set(p, int(&mut input) as u32)),
                3 => expected_effects.push(Effect::Schedule(p, int(&mut input) as u8, 0)),
                4 => expected_effects.push(Effect::Sound(
                    p,
                    Sound {
                        id: int(&mut input) as u32,
                        predicted: byte(&mut input) != 0,
                        volume: f32::from_bits(int(&mut input) as u32),
                        pitch: f32::from_bits(int(&mut input) as u32),
                    },
                )),
                _ => panic!("unknown chain observation"),
            }
        }
        let view = Signals {
            analog: &|_| Some(0),
            registry,
            read: &|p| Some(grid.get(&p).copied().unwrap_or(air)),
            disabled: policy == 7,
        };
        let mut actual = Vec::new();
        let result = view.propagate(&[action], limit, &mut |snapshot, p, old, next| {
            let id = snapshot.states.get(&p).copied().unwrap_or_else(|| grid[&p]);
            let ty = kind(&registry.block_state(id).unwrap().name);
            let value = match (policy, ty) {
                (1, Kind::Lever | Kind::Button(_)) => 7,
                (2, Kind::Wire) => next.min(6),
                (3, Kind::Wire) => old,
                (4, Kind::Lamp) => 8,
                (5, Kind::Bulb) => old,
                (6, _) if next == 0 => 15,
                _ => next,
            };
            actual.push((p, id, i32::from(old), i32::from(next), i32::from(value)));
            i32::from(value)
        });
        assert_eq!(
            actual, expected_events,
            "events at step {} {action:?} policy {policy}",
            counts[0]
        );
        assert_eq!(
            result.effects, expected_effects,
            "effects at step {} {action:?} policy {policy}",
            counts[0]
        );
    }
    assert!(input.is_empty());
    assert_eq!(counts, [204, 2655, 2676, 41, 124]);
}

pub(super) fn diode_trace(device: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.bin");
    let run = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        &format!("parity/redstone/{}.gradle", device.to_ascii_lowercase()),
        &format!(":canvas-server:rustolia{device}"),
    ])
    .arg(format!("-PrustoliaTrace={}", path.display()))
    .output()
    .unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    std::fs::read(path).unwrap()
}

pub(super) fn byte(data: &mut &[u8]) -> u8 {
    data.split_off_first().copied().unwrap()
}

pub(super) fn id(data: &mut &[u8]) -> u32 {
    u32::from_be_bytes(data.split_off(..4).unwrap().try_into().unwrap())
}

pub(super) fn schedule(data: &mut &[u8]) -> Option<(u8, i32)> {
    let delay = byte(data);
    let priority = i32::from(byte(data) as i8);
    if delay == 0 {
        assert_eq!(priority, 0);
        None
    } else {
        Some((delay, priority))
    }
}
