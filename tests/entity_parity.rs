//! Compare the compiled Canvas task, tick-list and retirement logic with a
//! simulated transfer. See parity/entity/README.md for fixture boundaries.

use rustolia::entity::{EntityAction, EntityHandle, EntityQueue, EntityTick, RetiredCallback};
use rustolia::region::ChunkPos;
use rustolia::scheduler::Tick;
use rustolia::tick::TickStart;
use std::fmt::Debug;
use std::process::Command;
use std::sync::mpsc;

const DESTINATION: ChunkPos = ChunkPos::new(96, 0);

#[derive(Clone)]
struct Trace {
    entity: EntityHandle,
    send: mpsc::Sender<String>,
}

impl Trace {
    fn record(&self, event: &str, value: impl Debug) {
        let tick = self.entity.current_tick();
        self.send.send(format!("{tick} {event} {value:?}")).unwrap();
    }

    fn retired(&self, event: &'static str) -> Option<RetiredCallback> {
        let log = self.clone();
        Some(Box::new(move || {
            let region = if log.entity.chunk() == DESTINATION {
                2
            } else {
                1
            };
            log.record(event, region);
        }))
    }

    fn run(&self, event: &'static str) -> impl FnMut(EntityTick) + use<> {
        let log = self.clone();
        move |tick| log.record(event, tick.region.region)
    }
}

fn rust_trace() -> Vec<String> {
    let mut queue = EntityQueue::new(100, ChunkPos::new(0, 0), 16);
    let entity = queue.handle();
    let (send, receive) = mpsc::channel();
    let trace = Trace {
        entity: entity.clone(),
        send,
    };
    let queued = entity.schedule_or_execute(trace.run("first")).unwrap();
    trace.record("queued", queued.is_some());

    let log = trace.clone();
    assert!(entity.execute(
        -4,
        move |tick| {
            log.record("clamped", tick.region.region);
            let result = log.entity.schedule_or_execute(log.run("nested")).unwrap();
            log.record("immediate", result.is_none());
        },
        None
    ));
    let log = trace.clone();
    let repeat = entity
        .add(
            1,
            Some(2),
            move |task, tick| {
                log.record("repeat", tick.region.region);
                if tick.number == 1 {
                    log.entity.request_move(DESTINATION);
                } else {
                    log.record("stop", task.cancel());
                    log.record("stopping", task.execution_state());
                }
            },
            None,
        )
        .unwrap();
    let mut interrupted = trace.run("interrupted");
    let peer = entity
        .add(1, None, move |_, tick| interrupted(tick), None)
        .unwrap();
    assert!(entity.execute(2, trace.run("destination"), None));
    let log = trace.clone();
    let remove = entity
        .add(
            4,
            Some(1),
            move |task, _| {
                log.record("removing", task.execution_state());
                log.entity.request_retire();
                log.record("removed", log.entity.is_retired());
            },
            trace.retired("unexpected"),
        )
        .unwrap();
    let wait = |delay, event| {
        let mut unexpected = trace.run("unexpected");
        entity
            .add(
                delay,
                None,
                move |_, tick| unexpected(tick),
                trace.retired(event),
            )
            .unwrap()
    };
    let due = wait(4, "retireDue");
    let future = wait(7, "retireFuture");
    trace.record("cancel", wait(7, "unexpected").cancel());

    let mut region = 1;
    for number in 1..=4 {
        let action = queue.run_due(Tick {
            lateness_ns: 0,
            region,
            number,
            runs_game_elements: true,
            sprinting: false,
            start: TickStart {
                interval_ns: 50_000_000,
                broadcast: false,
                overload_ns: None,
            },
        });
        match action {
            EntityAction::Move(pos) => {
                assert_eq!(pos, DESTINATION);
                queue.relocate(pos);
                region = 2;
            }
            EntityAction::Retire => assert_eq!(number, 4),
            EntityAction::Stay => {}
        }
        trace.record("repeatState", repeat.execution_state());
        trace.record("peerState", peer.execution_state());
    }
    trace.record("removeState", remove.execution_state());
    trace.record("dueState", due.execution_state());
    trace.record("futureState", future.execution_state());
    trace.record("after", entity.execute(1, |_| {}, None));
    assert_eq!(entity.pending(), 0);
    receive.try_iter().collect()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn entity_tasks_match_canvas() {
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
        "parity/entity/trace.gradle",
        ":canvas-server:rustoliaEntityTrace",
    ])
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas entity scheduler failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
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
