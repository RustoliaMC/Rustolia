//! Compare every food tick, including the ticks between visible updates.
use rustolia::player_data::Vitals;
use rustolia::properties::Difficulty;
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn food_clock_and_default_landing_damage_match_canvas() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("vitals.txt");
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/vitals/trace.gradle",
        ":canvas-server:rustoliaVitalsTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", file.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut inputs = None;
    let mut counts = [0; 3];
    for (i, line) in std::fs::read_to_string(file).unwrap().lines().enumerate() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let float = |j: usize| fields[j].parse::<f32>().unwrap();
        let integer = |j: usize| fields[j].parse::<i32>().unwrap();
        match fields[0] {
            "initial" => {
                let level = [
                    Difficulty::Peaceful,
                    Difficulty::Easy,
                    Difficulty::Normal,
                    Difficulty::Hard,
                ][integer(1) as usize];
                inputs = Some((
                    level,
                    fields[2].parse::<bool>().unwrap(),
                    Vitals {
                        health: float(3),
                        food: integer(4),
                        saturation: float(5),
                        exhaustion: float(6),
                        ..Default::default()
                    },
                ));
                counts[0] += 1;
            }
            "tick" => {
                let (level, regen, state) = inputs.as_mut().unwrap();
                let damage = state.tick(*level, *regen);
                assert_eq!(damage, fields[6].parse::<bool>().unwrap(), "row {i}");
                let expected = Vitals {
                    health: float(1),
                    food: integer(2),
                    saturation: float(3),
                    exhaustion: float(4),
                    timer: integer(5),
                    fall_distance: 0.,
                };
                assert_eq!(
                    *state, expected,
                    "row {i}, {level:?}, natural regen {regen}"
                );
                counts[1] += 1;
            }
            "fall" => {
                let mut state = Vitals::default();
                let delta = -fields[1].parse::<f64>().unwrap();
                assert_eq!(state.fall(delta, true, float(2)), integer(3), "row {i}");
                assert_eq!(state.fall_distance, 0.);
                counts[2] += 1;
            }
            _ => panic!("unknown trace row {line}"),
        }
    }
    assert_eq!(counts, [72, 11428, 52]);
}
