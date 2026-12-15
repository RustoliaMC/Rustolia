use super::chain::{Action, Effect};
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::registry::VANILLA_SNAPSHOT;
use std::fmt::Write;

const AT: Pos = [47, 64, 42];
const EAST: Pos = [48, 64, 42];

fn compare(registry: &RegistrySnapshot, trace: &str) {
    let air = registry.default_block_state("minecraft:air").unwrap();
    let block = registry
        .default_block_state("minecraft:redstone_block")
        .unwrap();
    let (mut placements, mut transitions) = (0, 0);
    for row in trace.lines() {
        let mut fields = row.splitn(3, ' ');
        let action = fields.next().unwrap();
        let initial = fields.next().unwrap().parse().unwrap();
        let expected = fields.next().unwrap();
        let state = registry.block_state(initial).unwrap();
        assert_eq!(kind(&state.name), Kind::Trapdoor);
        let source = match action {
            "place" => expected.split_whitespace().nth(5).unwrap().parse().unwrap(),
            "rise" | "vetoRise" | "disabled" => true,
            "fall" | "vetoFall" | "hand" | "shape" => false,
            _ => panic!("unexpected trapdoor row {row}"),
        };
        let view = Signals {
            registry,
            read: &|pos| {
                Some(match pos {
                    AT if action != "place" => initial,
                    EAST if source => block,
                    _ => air,
                })
            },
            analog: &|_| Some(0),
            disabled: action == "disabled",
        };
        if action == "place" {
            let mut inputs = expected.split_whitespace();
            let face = inputs.next().unwrap().parse().unwrap();
            let height = inputs.next().unwrap().parse::<f64>().unwrap() / 16.;
            let replacing = inputs.next().unwrap().parse().unwrap();
            let yaw = inputs.next().unwrap().parse().unwrap();
            let wet = inputs.next().unwrap().parse().unwrap();
            let id = inputs.nth(1).unwrap().parse::<u32>().unwrap();
            let placed = placement::trapdoor(&state.name, face, height, yaw, replacing, wet);
            let base = registry
                .block_state(registry.block_id(&placed).unwrap())
                .unwrap();
            let on = view.powered_at(AT).unwrap();
            assert_eq!(trapdoor::signal(registry, base, on), id, "{row}");
            placements += 1;
            continue;
        }

        // World::use_switch returns Pass for iron without invoking the chain.
        let input = match action {
            "hand" => trapdoor::by_hand(state).then_some(Action::Use(AT)),
            "shape" => Some(Action::Shape(EAST)),
            _ => Some(Action::Recheck(AT)),
        };
        let mut effects = String::new();
        let batch = view.propagate(input.as_slice(), 1_000_000, &mut |batch, pos, old, next| {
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
                Effect::TrapdoorWater(AT) => effects.push_str(" water"),
                Effect::TrapdoorSound(AT, id, excluded) => {
                    write!(effects, " sound={id},{excluded}").unwrap()
                }
                _ => panic!("unexpected {effect:?} in {row}"),
            }
        }
        if action == "hand" {
            write!(effects, " used={}", batch.resume).unwrap();
        }
        let id = batch.states.get(&AT).copied().unwrap_or(initial);
        let meta = registry.block_metadata(id).unwrap();
        assert_eq!(
            meta.has_fluid,
            trapdoor::wet(registry.block_state(id).unwrap())
        );
        let [bounds] = &*meta.collision else {
            panic!("unexpected trapdoor shape {row}")
        };
        let mut actual = format!("{id} {}", meta.has_fluid);
        for value in bounds.min.into_iter().chain(bounds.max) {
            write!(actual, " {}", value * 16.).unwrap();
        }
        actual.push_str(&effects);
        assert_eq!(actual, expected, "{} {row}", state.name);
        transitions += 1;
    }
    assert_eq!((placements, transitions), (576, 672));
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn trapdoors_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("trapdoor.txt");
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
        "parity/redstone/trapdoor.gradle",
        ":canvas-server:rustoliaTrapdoor",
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
