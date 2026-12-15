use super::*;
use crate::brewing::Effect;
use crate::effects::{ActiveEffects, Kind};
use crate::nbt::{Limits, read_file};

fn reload(cloud: &Cloud, hex: &str) -> Cloud {
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let fields = read_file(&bytes, Limits::default()).unwrap();
    let mut native = Compound::new();
    cloud.save(&mut native).unwrap();
    let mut potion = Compound::new();
    potion.insert("potion", Tag::String("minecraft:swiftness".into()));
    native.insert("potion_contents", Tag::Compound(potion));
    assert_eq!(native, fields);
    Cloud::load(&fields).unwrap()
}

fn compare(trace: &str) {
    let mut cloud = Cloud::default();
    let mut targets = Vec::new();
    let mut inactive = false;
    let mut counts = [0; 7];
    for row in trace.lines() {
        let fields: Vec<_> = row.split_whitespace().collect();
        match fields[0] {
            "launch" => {
                let spawn = !matches!(fields[1], "empty" | "water");
                assert_eq!(row, format!("launch {} true {spawn}", fields[1]));
                counts[0] += 1;
                inactive = fields[1] == "inactive";
                cloud = Cloud::default();
                targets.clear();
            }
            "target" => {
                let x: f64 = fields[1].parse().unwrap();
                let y: f64 = fields[2].parse().unwrap();
                let body = CollisionBox {
                    min: [x - 0.3, y, -0.3],
                    max: [x + 0.3, y + 1.8, 0.3],
                };
                targets.push((targets.len() as i32, body, [x, y, 0.]));
            }
            "tick" => {
                let step = if inactive {
                    cloud.inactive_tick()
                } else {
                    cloud.tick()
                };
                let scan = step == Step::Apply;
                let mut removed = step == Step::Discard;
                let mut hits = 0u32;
                if scan {
                    let candidates: Vec<_> = targets
                        .iter()
                        .filter_map(|&(id, body, pos)| {
                            cloud.eligible(id, [0.; 3], body, pos).then_some(id)
                        })
                        .collect();
                    for id in candidates {
                        hits |= 1 << id;
                        if cloud.applied(id) == Step::Discard {
                            removed = true;
                            break;
                        }
                    }
                }
                counts[1] += 1;
                counts[2] += u32::from(scan);
                counts[3] += hits.count_ones();
                counts[4] += u32::from(removed);
                assert_eq!(
                    row,
                    format!(
                        "tick {} {} {} {scan} {removed} {hits}",
                        cloud.age,
                        cloud.radius.to_bits(),
                        cloud.waiting
                    )
                );
            }
            "reload" => {
                cloud = reload(&cloud, fields[2]);
                assert_eq!(cloud.waiting, fields[1].parse::<bool>().unwrap());
                counts[5] += 1;
            }
            "swiftness" => {
                counts[6] += 1;
                let mut effects = ActiveEffects::default();
                effects
                    .cloud(&[Effect {
                        effect: Kind::Speed.name().into(),
                        duration: fields[1].parse().unwrap(),
                        amplifier: 0,
                        ambient: false,
                        visible: true,
                        icon: true,
                        instant: false,
                    }])
                    .unwrap();
                assert_eq!(
                    effects.get(Kind::Speed).unwrap().current().duration,
                    fields[2].parse::<i32>().unwrap()
                );
            }
            _ => panic!("unexpected cloud trace {row}"),
        }
    }
    assert_eq!(counts, [7, 1294, 132, 15, 5, 2, 1]);
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas"]
fn lingering_cloud_ticks_targets_and_saved_state_match_canvas() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("cloud.txt");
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
        "parity/effects/cloud.gradle",
        ":canvas-server:rustoliaCloud",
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
    compare(&std::fs::read_to_string(trace).unwrap());
}
