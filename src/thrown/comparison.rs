use super::*;
use crate::random::LegacyRandomSource;
use crate::registry::VANILLA_SNAPSHOT;
use std::str::SplitWhitespace;

fn next<T: std::str::FromStr>(line: &mut SplitWhitespace<'_>) -> T
where
    T::Err: std::fmt::Debug,
{
    line.next().unwrap().parse().unwrap()
}

fn point(line: &mut SplitWhitespace<'_>) -> Point {
    std::array::from_fn(|_| next(line))
}

fn compare(registry: &RegistrySnapshot, trace: &str) {
    let air = registry.default_block_state("minecraft:air").unwrap();
    let water = registry.default_block_state("minecraft:water").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let mut targets = Vec::new();
    let mut shot: Option<Thrown> = None;
    let mut wall = 0;
    let mut wet = false;
    let mut counts = [0; 5];
    let mut old = None;
    for row in trace.lines() {
        let mut fields = row.split_whitespace();
        match fields.next().unwrap() {
            "shot" => {
                counts[0] += 1;
                targets.clear();
                let name = fields.next().unwrap();
                let mut rng = LegacyRandomSource::new(next(&mut fields));
                let shooter = EntityPose {
                    pos: [40.5, 64., 40.5],
                    rotation: [next(&mut fields), next(&mut fields)],
                    grounded: next(&mut fields),
                    motion: point(&mut fields),
                };
                wet = next(&mut fields);
                wall = next(&mut fields);
                let stack = Item::new(
                    name,
                    if matches!(name, "splash_potion" | "lingering_potion") {
                        1
                    } else {
                        9
                    },
                )
                .unwrap();
                let flight =
                    Thrown::launch(1, 2, stack, shooter, f64::from(1.62f32), &mut rng).unwrap();
                assert_eq!(flight.item, Item::new(name, 1).unwrap());
                assert_eq!(
                    flight.kind.id(),
                    match name {
                        "experience_bottle" => "minecraft:experience_bottle",
                        "snowball" => "minecraft:snowball",
                        "ender_pearl" => "minecraft:ender_pearl",
                        "splash_potion" => "minecraft:splash_potion",
                        "lingering_potion" => "minecraft:lingering_potion",
                        _ => "minecraft:egg",
                    }
                );
                shot = Some(flight);
            }
            "box" => targets.push((
                next(&mut fields),
                CollisionBox {
                    min: point(&mut fields),
                    max: point(&mut fields),
                },
            )),
            "old" => {
                counts[4] += 1;
                let pearl = shot.as_ref().unwrap();
                assert_eq!(pearl.kind, Kind::Pearl);
                assert!(pearl.hit.is_some());
                assert_eq!(old.take().unwrap(), point(&mut fields), "{row}");
            }
            "pose" => {
                counts[1] += 1;
                let flight = shot.as_mut().unwrap();
                let tick: i32 = next(&mut fields);
                if tick > 0 {
                    old = Some(flight.pose.pos);
                    let block = |[_, _, z]: [i32; 3]| {
                        Some(if z == wall {
                            stone
                        } else if wet {
                            water
                        } else {
                            air
                        })
                    };
                    assert!(
                        flight.step(registry, None, block, targets.iter().copied()),
                        "{row}"
                    );
                }
                // Keep the wet contact bit, owned item and precise velocity
                // through an in-flight checkpoint before resuming the trace.
                if tick == 1 && flight.kind == Kind::Experience && flight.hit.is_none() {
                    let shooter = [7; 16];
                    let (restored, owner) =
                        Thrown::load(3, &flight.save(shooter).unwrap()).unwrap();
                    assert_eq!(owner, shooter);
                    assert_eq!(restored.item, flight.item);
                    assert_eq!(restored.uuid, flight.uuid);
                    assert_eq!(restored.kind, Kind::Experience);
                    assert!(restored.kind.supports(&restored.item, None));
                    *flight = restored;
                }
                assert_eq!(flight.ticks, tick);
                assert_eq!(flight.pose.pos, point(&mut fields), "{row}");
                assert_eq!(flight.pose.motion, point(&mut fields), "{row}");
                assert_eq!(
                    flight.pose.rotation,
                    [next::<f32>(&mut fields), next::<f32>(&mut fields)],
                    "{row}"
                );
                let hit = match fields.next().unwrap() {
                    "miss" => None,
                    "entity" => {
                        counts[2] += 1;
                        Some(Hit::Entity(next(&mut fields)))
                    }
                    "block" => {
                        counts[3] += 1;
                        Some(Hit::Block(
                            std::array::from_fn(|_| next(&mut fields)),
                            next(&mut fields),
                        ))
                    }
                    _ => panic!("{row}"),
                };
                assert_eq!(flight.hit, hit, "{row}");
                if hit.is_some() {
                    assert!(!flight.step(registry, None, |_| Some(air), []));
                }
            }
            _ => panic!("{row}"),
        }
        assert!(fields.next().is_none(), "{row}");
    }
    assert_eq!(counts, [26, 218, 10, 5, 2]);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn missing_cell_cannot_commit_a_partial_flight_or_release_the_owner() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let owner = CollisionBox::standing([0., 64., 1.]);
    let target = [(2, owner)];
    let shooter = EntityPose {
        pos: [0., 64., 0.],
        ..Default::default()
    };
    let mut shot = Thrown::launch(
        1,
        2,
        Item::new("snowball", 1).unwrap(),
        shooter,
        1.62,
        &mut LegacyRandomSource::new(4),
    )
    .unwrap();
    let before = shot.pose;
    assert!(!shot.step(&registry, None, |p| (p[2] < 1).then_some(air), target));
    assert_eq!(shot.pose, before);
    assert_eq!(shot.ticks, 0);
    assert!(!shot.left_owner);
    for _ in 0..2 {
        assert!(shot.step(&registry, None, |_| Some(air), target));
        assert!(shot.hit.is_none());
    }
    assert!(shot.left_owner);
    shot.pose.motion[2] = -2.;
    assert!(shot.step(&registry, None, |_| Some(air), target));
    assert_eq!(shot.hit, Some(Hit::Entity(2)));
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn thrown_flight_matches_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("flight.txt");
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
        "parity/combat/thrown.gradle",
        ":canvas-server:rustoliaThrown",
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

#[test]
#[ignore = "requires the vanilla brewing and registry snapshots"]
fn splash_restore_checks_the_complete_effect_list() -> io::Result<()> {
    use crate::brewing::{Brewing, VANILLA_BREWING};
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let brewing = Brewing::load(VANILLA_BREWING, &registry)?;
    for kind in [Kind::Splash, Kind::Lingering] {
        let mut stack = Item::new(kind.id(), 1)?;
        assert!(kind.supports(&stack, None));
        assert!(!kind.supports(&Item::new(kind.id(), 2)?, Some(&brewing)));
        for contents in ["water", "healing", "long_swiftness"] {
            stack.set_potion(contents, &registry)?;
            let shot = Thrown::launch(
                1,
                2,
                stack.clone(),
                EntityPose::default(),
                1.62,
                &mut LegacyRandomSource::new(11),
            )?;
            let (restored, _) = Thrown::load(3, &shot.save([1; 16])?)?;
            assert_eq!(restored.kind, kind);
            assert_eq!(stack, restored.item);
            assert!(!restored.kind.supports(&restored.item, None));
            assert!(restored.kind.supports(&restored.item, Some(&brewing)));
        }
    }
    assert!(!Kind::Splash.supports(&Item::new("lingering_potion", 1)?, Some(&brewing)));
    Ok(())
}
