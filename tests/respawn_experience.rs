use rustolia::experience::Experience;
use rustolia::player_data::RespawnExperience;
use std::{fs, process::Command};

fn row(current: Experience, pending: RespawnExperience) -> String {
    format!(
        "{} {} {} {} {} {} {} {} {}",
        current.level,
        current.total,
        current.progress.to_bits(),
        current.score,
        current.seed,
        pending.keep_level,
        pending.new_level,
        pending.new_total_exp,
        pending.new_exp,
    )
}

#[test]
#[ignore = "requires JDK 25 and the assembled Canvas server"]
fn deferred_level_progress_and_score_match_server_player_reset() {
    let current = Experience {
        level: 17,
        total: 402,
        progress: 0.6875,
        score: 777,
        seed: -312,
    };
    let pending = |keep_level, new_level, new_total_exp, new_exp| RespawnExperience {
        keep_level,
        new_level,
        new_total_exp,
        new_exp,
    };
    let cases = [
        ("retain", current, pending(true, 0, 0, 0)),
        ("retain despite edits", current, pending(true, 3, 24, 99)),
        ("lose XP", current, pending(false, 0, 0, 0)),
        ("replace without points", current, pending(false, 3, 24, 0)),
        ("new life", current, pending(false, 3, 24, 3)),
        ("first level", current, pending(false, 0, 0, 7)),
        ("cross 15", current, pending(false, 14, 280, 72)),
        ("cross 30", current, pending(false, 29, 1234, 402)),
        ("large award", current, pending(false, 0, 0, 100_000)),
        ("negative points", current, pending(false, 20, 555, -137)),
        ("below zero", current, pending(false, 1, 9, -10)),
        (
            "overflow",
            Experience {
                score: i32::MAX - 1,
                ..current
            },
            pending(false, 3, i32::MAX - 1, 5),
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let before = cases.map(|(_, xp, next)| row(xp, next));
    fs::write(dir.path().join("before"), before.join("\n")).unwrap();
    let result = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        "parity/client_load/reset.gradle",
        ":canvas-server:rustoliaResetTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.path().display()))
    .output()
    .expect("start Gradle");
    assert!(
        result.status.success(),
        "Canvas reset trace failed\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let after = fs::read_to_string(dir.path().join("after")).unwrap();
    assert_eq!(after.lines().count(), cases.len());
    for ((case, xp, mut next), java) in cases.into_iter().zip(after.lines()) {
        let experience = next.reset(xp);
        assert_eq!(row(experience, next), java, "{case}");
    }
}
