//! Replay real DoorBlock placement, direct shape updates, hand use and
//! neighborChanged on both halves at a chunk seam.
use super::chain::{Action, Effect};
use super::*;
use crate::registry::VANILLA_SNAPSHOT;
use std::fmt::Write;

const LOWER: Pos = [47, 64, 42];
const UPPER: Pos = [47, 65, 42];

fn transition(view: &Signals<'_>, action: &str, at: Pos, row: &str) -> String {
    let state = view.state(at).unwrap();
    assert_eq!(kind(&state.name), Kind::Door);
    let input = match action {
        "hand" => door::by_hand(state).then_some(Action::Use(at)),
        "fall" | "rise" | "other" | "vetoFall" | "vetoRise" | "disabled" => {
            Some(Action::Recheck(at))
        }
        _ => panic!("unexpected door action {row}"),
    };
    let mut effects = String::new();
    let batch = view.propagate(input.as_slice(), 1_000_000, &mut |batch, pos, old, next| {
        assert_eq!(pos, at, "{row}");
        assert!(batch.effects.is_empty(), "late redstone callback {row}");
        let result = if action.starts_with("veto") {
            7
        } else {
            i32::from(next)
        };
        write!(effects, " vote={old},{next},{result}").unwrap();
        result
    });
    let id = |pos| {
        batch
            .states
            .get(&pos)
            .copied()
            .unwrap_or_else(|| (view.read)(pos).unwrap())
    };
    let mut actual = format!("{} {}", id(LOWER), id(UPPER));
    let meta = view.registry.block_metadata(id(at)).unwrap();
    let [bounds] = &*meta.collision else {
        panic!("unexpected door shape {row}")
    };
    for value in bounds.min.into_iter().chain(bounds.max) {
        write!(actual, " {}", value * 16.).unwrap();
    }
    let mut next = at;
    for effect in batch.effects {
        match effect {
            Effect::Set(pos, value) => {
                assert_eq!(pos, next, "{row}");
                next = if at == LOWER { UPPER } else { LOWER };
                write!(effects, " set={value}").unwrap();
            }
            Effect::TrapdoorSound(pos, sound, excluded) => {
                assert_eq!(pos, at, "{row}");
                write!(effects, " sound={sound},{excluded}").unwrap();
            }
            _ => panic!("unexpected {effect:?} in {row}"),
        }
    }
    actual.push_str(&effects);
    if action == "hand" {
        write!(actual, " used={}", batch.resume).unwrap();
    }
    actual
}

fn compare(registry: &RegistrySnapshot, trace: &str) {
    let air = registry.default_block_state("minecraft:air").unwrap();
    let (mut placements, mut shapes, mut transitions) = (0, 0, 0);
    let mut cells = Vec::new();
    for row in trace.lines() {
        let (inputs, expected) = row.split_once('|').unwrap();
        let mut fields = inputs.split_ascii_whitespace();
        let action = fields.next().unwrap();
        let mut args = fields.map(|n| n.parse::<i32>().unwrap());
        let place = (action == "place").then(|| {
            let id = args.next().unwrap() as u32;
            let yaw = args.next().unwrap() as f32;
            let hit = std::array::from_fn(|_| f64::from(args.next().unwrap()) / 16.);
            (id, yaw, hit)
        });
        let face = (action == "shape").then(|| args.next().unwrap() as usize);
        let at = [47, args.next().unwrap(), 42];
        cells.clear();
        while let Some(x) = args.next() {
            let pos = [x, args.next().unwrap(), args.next().unwrap()];
            cells.push((pos, args.next().unwrap() as u32));
        }
        let view = Signals {
            registry,
            read: &|pos| Some(cells.iter().find(|v| v.0 == pos).map_or(air, |v| v.1)),
            analog: &|_| Some(0),
            disabled: action == "disabled",
        };
        let actual = if let Some((id, yaw, hit)) = place {
            placements += 1;
            let name = &registry.block_state(id).unwrap().name;
            door::placement(&view, at, name, yaw, hit)
                .map_or_else(|| "-".to_owned(), |[lo, hi]| format!("{lo} {hi}"))
        } else if let Some(face) = face {
            shapes += 1;
            door::shape(&view, at, face).unwrap().to_string()
        } else {
            transitions += 1;
            transition(&view, action, at, row)
        };
        assert_eq!(actual, expected, "{row}");
    }
    assert_eq!((placements, shapes, transitions), (3420, 660, 2464));
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn doors_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("door.txt");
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
        "parity/redstone/door.gradle",
        ":canvas-server:rustoliaDoor",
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
