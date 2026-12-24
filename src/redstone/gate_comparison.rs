use super::chain::{Action, Effect};
use super::*;
use crate::registry::VANILLA_SNAPSHOT;
use std::fmt::Write;

const AT: Pos = [47, 64, 42];

fn compare(registry: &RegistrySnapshot, trace: &str) {
    let default = |name| registry.default_block_state(name).unwrap();
    let air = default("minecraft:air");
    let source = default("minecraft:redstone_block");
    let wall = default("minecraft:cobblestone_wall");
    let mut totals = [0; 4];
    for row in trace.lines() {
        let mut fields = row.splitn(7, ' ');
        let action = fields.next().unwrap();
        let initial = fields.next().unwrap().parse().unwrap();
        let arg: i32 = fields.next().unwrap().parse().unwrap();
        let walls: u8 = fields.next().unwrap().parse().unwrap();
        let powered: bool = fields.next().unwrap().parse().unwrap();
        let disabled = fields.next().unwrap().parse().unwrap();
        let expected = fields.next().unwrap();
        let state = registry.block_state(initial).unwrap();
        assert_eq!(kind(&state.name), Kind::Gate);
        let view = Signals {
            registry,
            read: &|pos| {
                Some(if pos == AT && action != "place" {
                    initial
                } else if powered && pos == offset(AT, 0) {
                    source
                } else if (2..6).any(|d| walls & (1 << d) != 0 && pos == offset(AT, d)) {
                    if matches!(action, "place" | "shape") {
                        wall
                    } else {
                        let side = (2..6).find(|&d| pos == offset(AT, d)).unwrap() ^ 1;
                        if gate::connects(state, side) {
                            change(registry, registry.block_state(wall).unwrap(), NAMES[side], "low")
                        } else {
                            wall
                        }
                    }
                } else {
                    air
                })
            },
            analog: &|_| Some(0),
            disabled,
        };
        let mut effects = String::new();
        let id = match action {
            "place" => {
                totals[0] += 1;
                gate::placement(&view, AT, &state.name, arg as f32).unwrap()
            }
            "shape" => {
                totals[1] += 1;
                gate::shape(&view, AT, arg as usize).unwrap()
            }
            _ => {
                let input = if action == "hand" {
                    totals[2] += 1;
                    Action::UseGate(AT, gate::heading(arg as f32))
                } else {
                    totals[3] += 1;
                    Action::Recheck(AT)
                };
                let batch = view.propagate(&[input], 1_000_000, &mut |batch, pos, old, next| {
                    assert_eq!(pos, AT);
                    assert!(batch.effects.is_empty(), "late redstone callback {row}");
                    let result = if action.starts_with("veto") {
                        7
                    } else {
                        i32::from(next)
                    };
                    write!(effects, " vote={old},{next},{result}").unwrap();
                    result
                });
                for effect in batch.effects {
                    match effect {
                        Effect::Set(AT, id) => write!(effects, " set={id}").unwrap(),
                        Effect::TrapdoorSound(AT, id, excluded) => {
                            write!(effects, " sound={id},{excluded}").unwrap()
                        }
                        _ => panic!("unexpected {effect:?} in {row}"),
                    }
                }
                if action == "hand" {
                    assert!(batch.resume, "{row}");
                }
                batch.states.get(&AT).copied().unwrap_or(initial)
            }
        };
        let mut actual = id.to_string();
        for bounds in &*registry.block_metadata(id).unwrap().collision {
            for value in bounds.min.into_iter().chain(bounds.max) {
                write!(actual, " {}", value * 16.).unwrap();
            }
        }
        actual.push_str(&effects);
        assert_eq!(actual, expected, "{} {row}", state.name);
    }
    assert_eq!(totals, [936, 576, 1664, 2080]);
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn fence_gates_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("gate.txt");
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
        "parity/redstone/gate.gradle",
        ":canvas-server:rustoliaGate",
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
    compare(&registry, &std::fs::read_to_string(trace).unwrap());
}
