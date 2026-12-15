//! Run with a JDK 25 on PATH: cargo test --test tick_parity -- --ignored
//! This exercises the Java implementation straight from the checked-in patch.
//! Minecraft dependencies are isolated in parity/tick/TickOracle.java.

use rustolia::tick::{Action, DEFAULT_OVERLOADED_LOG_MILLIS, TickRate, TickState};
use std::{fs, process::Command};

// Each tick supplies the pre-increment counter, start and end nanoseconds,
// followed by queued actions. Signed integers in the action list mean sprint.
const STEPS: &[&str] = &[
    "config 0.01",
    "tick 0 0 1",
    "rate 20",
    "tick 1 50000001 50000002 pause 2",
    "tick 2 50000003 50000004 0",
    "tick 3 50000005 50000006",
    "tick 4 50000007 50000008",
    "tick 5 5100000007 5100000008 play pause play 50",
    "tick 6 10150000008 10150000009 -1",
    "tick 7 10150000010 10150000011 walk",
    "tick 8 10200000011 10200000012 walk 3 1",
    "tick 9 10200000013 10200000014",
    "tick 10 10200000015 10200000016 2 walk",
    "rate 0.009",
    "rate 10001",
    "tick 11 10250000016 10250000017",
    "rate 0.01",
    "tick 12 12400000000 12400000001",
    "rate 10000",
    "rate 159.5",
    "tick 13 12410000000 12410000001",
    "tick 9223372036854775806 12420000000 12420000001 2",
];

fn oracle_source() -> String {
    let patch =
        fs::read_to_string("canvas-server/minecraft-patches/base/0004-Region-Threading.patch")
            .unwrap();
    let added_source = |path: &str| {
        let (_, file) = patch.split_once(&format!("+++ b/{path}.java\n")).unwrap();
        let (hunk, _) = file.split_once("\ndiff --git ").unwrap();
        hunk.lines()
            .filter_map(|line| line.strip_prefix('+'))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let state = added_source("io/canvasmc/canvas/threadedregions/ScheduledHandleTickState");
    let scheduler = added_source("io/papermc/paper/threadedregions/TickRegionScheduler");
    let state_start = state
        .find("public final class ScheduledHandleTickState")
        .unwrap();
    let rate_start = scheduler
        .find("private static final float DEFAULT_TICK_RATE")
        .unwrap();
    let rate_end = scheduler
        .find("public static void reportAndHaltServer")
        .unwrap();
    include_str!("../parity/tick/TickOracle.java")
        .replace("// INSERT_STATE", &state[state_start..])
        .replace("// INSERT_RATE", &scheduler[rate_start..rate_end])
}

#[test]
#[ignore = "requires JDK 25"]
fn canvas_tick_trace() {
    let dir = std::env::temp_dir().join(format!("rustolia-tick-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("TickOracle.java");
    fs::write(&path, oracle_source()).unwrap();
    let result = Command::new("java").arg(&path).args(STEPS).output();
    fs::remove_dir_all(&dir).unwrap();
    let result = result.expect("run with a JDK 25 on PATH");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = String::from_utf8(result.stdout).unwrap();
    assert_eq!(output.lines().count(), STEPS.len(), "{output}");

    let mut state = TickState::default();
    let mut rate = TickRate::default();
    for (step, expected) in STEPS.iter().zip(output.lines()) {
        let mut fields = step.split_whitespace();
        let actual = match fields.next().unwrap() {
            "config" => {
                rate = TickRate::from_config(fields.next().unwrap().parse().unwrap()).unwrap();
                rate.interval_ns().to_string()
            }
            "rate" => match TickRate::new(fields.next().unwrap().parse().unwrap()) {
                Ok(new) => {
                    rate = new;
                    rate.interval_ns().to_string()
                }
                Err(_) => "invalid".to_string(),
            },
            "tick" => {
                let count = fields.next().unwrap().parse().unwrap();
                let start = fields.next().unwrap().parse().unwrap();
                let end = fields.next().unwrap().parse().unwrap();
                for field in fields {
                    state.post(match field {
                        "pause" => Action::Pause,
                        "play" => Action::Play,
                        "walk" => Action::Walk,
                        ticks => Action::Sprint(ticks.parse().unwrap()),
                    });
                }
                let result = state.tick_start(count, start, rate, DEFAULT_OVERLOADED_LOG_MILLIS);
                state.tick_end(end);
                format!(
                    "{} {} {} {} {} {} {} {}",
                    result.interval_ns,
                    u8::from(result.broadcast),
                    result
                        .overload_ns
                        .map_or_else(|| "-".to_string(), |v| v.to_string()),
                    state.runs_game_elements(),
                    state.is_sprinting(),
                    state.is_entity_frozen(true, 0),
                    state.is_entity_frozen(false, 0),
                    state.is_entity_frozen(false, 1),
                )
            }
            _ => unreachable!(),
        };
        assert_eq!(actual, expected, "{step}");
    }
}
