//! Sparse FenceBlock and IronBarsBlock placement and neighbor callbacks.
//! Include water tick requests even when a connection bit doesn't change.
use super::chain::{Action, Effect};
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::fluids::{FluidKind, FluidSettings};
use crate::registry::VANILLA_SNAPSHOT;

const AT: Pos = [47, 64, 42];

fn shape(registry: &RegistrySnapshot, id: u32, face: usize, neighbor: u32) -> (u32, i32) {
    let air = registry.default_block_state("minecraft:air").unwrap();
    let changed = offset(AT, face);
    let view = Signals {
        registry,
        read: &|pos| {
            Some(if pos == AT {
                id
            } else if pos == changed {
                neighbor
            } else {
                air
            })
        },
        analog: &|_| Some(0),
        disabled: false,
    };
    let batch = view.propagate(&[Action::Shape(changed)], 1_000_000, &mut |_, _, _, _| {
        panic!("unexpected redstone event")
    });
    let mut delay = -1;
    for effect in batch.effects {
        match effect {
            Effect::Set(AT, _) => {}
            Effect::TrapdoorWater(AT) if delay < 0 => {
                delay = FluidKind::Water.delay(&FluidSettings::default());
            }
            _ => panic!("unexpected effect {effect:?}"),
        }
    }
    (batch.states.get(&AT).copied().unwrap_or(id), delay)
}

fn compare(registry: &RegistrySnapshot, trace: &str) {
    let (mut sweep, mut placements, mut shapes, mut scheduled) = (0, 0, 0, 0);
    for row in trace.lines() {
        let mut fields = row.split_ascii_whitespace();
        let op = fields.next().unwrap();
        let mut number = || fields.next().unwrap().parse::<i32>().unwrap();
        let id = number() as u32;
        match op {
            "all" => {
                let neighbor = number() as u32;
                for face in 2..6 {
                    assert_eq!(
                        fence::update(registry, id, face, neighbor),
                        Some(number() as u32),
                        "{row} face {face}"
                    );
                    sweep += 1;
                }
            }
            "place" => {
                let target = number() as u32;
                let sides: [u32; 4] = std::array::from_fn(|_| number() as u32);
                let name = &registry.block_state(id).unwrap().name;
                let fluid = registry.block_metadata(target).unwrap().fluid_state;
                let wet = registry.fluid_state(fluid).unwrap().name == "minecraft:water";
                assert!(fence::supports(name));
                let placed =
                    fence::placement(registry, name, wet, |face| Some(sides[face - 2])).unwrap();
                assert_eq!(registry.block_id(&placed), Some(number() as u32), "{row}");
                // The east neighbor is in the adjacent chunk. Missing data cannot
                // be treated as an air block when placing against that seam.
                assert!(
                    fence::placement(registry, name, wet, |face| (face != 5)
                        .then_some(sides[face - 2]))
                    .is_none()
                );
                placements += 1;
            }
            "shape" => {
                let actual = shape(registry, id, number() as usize, number() as u32);
                assert_eq!(actual, (number() as u32, number()), "{row}");
                shapes += 1;
                scheduled += i32::from(actual.1 >= 0);
            }
            _ => panic!("unexpected row {row}"),
        }
        assert!(fields.next().is_none(), "{row}");
    }
    assert_eq!(
        (sweep, placements, shapes, scheduled),
        (428_676, 3840, 15_360, 7680)
    );
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn fences_panes_and_bars_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("fence.txt");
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
        "parity/redstone/fence.gradle",
        ":canvas-server:rustoliaFence",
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
