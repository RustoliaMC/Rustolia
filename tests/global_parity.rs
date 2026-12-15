//! Compare global callback ordering and handle states with the compiled
//! FoliaGlobalRegionScheduler. Requires JDK 25 and ./gradlew applyAllPatches.

use rustolia::global::{GlobalQueue, GlobalTick};
use rustolia::tick::TickStart;
use std::fmt::Debug;
use std::process::Command;
use std::sync::mpsc;

fn rust_trace() -> Vec<String> {
    let queue = GlobalQueue::default();
    let (send, receive) = mpsc::channel();
    let record = move |tick: i64, event: &str, value: &dyn Debug| {
        send.send(format!("{tick} {event} {value:?}")).unwrap();
    };
    let repeating = {
        let record = record.clone();
        let nested = queue.clone();
        queue
            .add(1, Some(2), move |task, tick| {
                record(tick.number, "repeat", &task.execution_state());
                if tick.number == 1 {
                    let record = record.clone();
                    nested
                        .add(2, None, move |task, tick| {
                            record(tick.number, "nested", &task.execution_state());
                        })
                        .unwrap();
                } else {
                    record(tick.number, "stop", &task.cancel());
                    record(tick.number, "stopping", &task.execution_state());
                    record(tick.number, "stopAgain", &task.cancel());
                }
            })
            .unwrap()
    };

    let once = {
        let record = record.clone();
        queue
            .add(1, None, move |task, tick| {
                record(tick.number, "once", &task.cancel())
            })
            .unwrap()
    };
    let later = record.clone();
    queue
        .add(3, None, move |task, tick| {
            later(tick.number, "later", &task.execution_state())
        })
        .unwrap();
    let unexpected = record.clone();
    let cancelled = queue
        .add(1, None, move |task, tick| {
            unexpected(tick.number, "unexpected", &task.execution_state())
        })
        .unwrap();
    record(0, "cancel", &cancelled.cancel());
    record(0, "cancelAgain", &cancelled.cancel());
    for number in 1..=5 {
        queue.run_due(GlobalTick {
            number,
            runs_game_elements: true,
            sprinting: false,
            start: TickStart {
                interval_ns: 50_000_000,
                broadcast: false,
                overload_ns: None,
            },
        });
        record(number, "repeatState", &repeating.execution_state());
        record(number, "onceState", &once.execution_state());
    }
    record(queue.current_tick(), "cancelAfter", &repeating.cancel());
    record(queue.current_tick(), "onceAfter", &once.cancel());
    assert_eq!(queue.pending(), 0);
    receive.try_iter().collect()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn global_tasks_match_canvas() {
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
        "parity/global/trace.gradle",
        ":canvas-server:rustoliaGlobalTrace",
    ])
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas global scheduler failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Java uses SCREAMING_SNAKE_CASE, Rust uses PascalCase for the same enums.
    let expected: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("TRACE "))
        .map(|line| line.replace('_', "").to_ascii_lowercase())
        .collect();
    let actual: Vec<_> = rust_trace()
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    assert_eq!(actual, expected);
}
