//! Compare the compiled RegionizedTaskQueue with the same merge, split,
//! priority changes and callback submissions on Rust's region queues.

use rustolia::queue::{Priority, QueueKind, QueueTask, RegionQueue};
use rustolia::region::{ChunkPos, RegionChange, Regionizer};
use std::fmt::Display;
use std::process::Command;
use std::sync::mpsc;

const WEST: ChunkPos = ChunkPos::new(-1, -1);
const EAST: ChunkPos = ChunkPos::new(95, -1);
const BRIDGE: ChunkPos = ChunkPos::new(47, -1);

#[derive(Clone)]
struct Trace(mpsc::Sender<String>);

impl Trace {
    fn record(&self, action: &str, value: impl Display) {
        self.0.send(format!("{action} {value}")).unwrap();
    }

    fn add(
        &self,
        queue: &RegionQueue,
        pos: ChunkPos,
        kind: QueueKind,
        name: &str,
        priority: Priority,
    ) -> QueueTask {
        let trace = self.clone();
        let name = name.to_owned();
        queue.push(
            pos,
            kind,
            priority,
            move || {
                trace.record(
                    if kind == QueueKind::Tick {
                        "tick"
                    } else {
                        "chunk"
                    },
                    name,
                )
            },
            || {},
        )
    }

    fn priority(&self, action: &str, task: &QueueTask) {
        self.record(
            action,
            task.priority()
                .map_or_else(|| "completing".into(), |p| format!("{p:?}")),
        );
    }
}

fn rust_trace() -> Vec<String> {
    use Priority::*;
    use QueueKind::*;
    let (send, receive) = mpsc::channel();
    let trace = Trace(send);
    let mut map = Regionizer::default();
    map.add_chunk(WEST).unwrap();
    map.add_chunk(EAST).unwrap();
    let west_id = map.owner(WEST).unwrap();
    let east_id = map.owner(EAST).unwrap();
    let west = RegionQueue::default();
    let east = RegionQueue::default();

    for priority in [
        Idle, Lowest, Lower, Low, Normal, High, Higher, Highest, Blocking,
    ] {
        trace.add(&west, WEST, Tick, &format!("{priority:?}"), priority);
    }
    let changed = trace.add(&west, WEST, Tick, "changed", Normal);
    trace.add(&west, WEST, Tick, "peer", Normal);
    let cancelled = trace.add(&west, WEST, Chunk, "cancelled", Highest);
    trace.record("lower", changed.lower_priority(Idle));
    trace.record("lowerAgain", changed.lower_priority(High));
    trace.record("raise", changed.raise_priority(Higher));
    trace.record("raiseAgain", changed.raise_priority(Low));
    trace.record("set", changed.set_priority(Normal));
    trace.record("same", changed.set_priority(Normal));
    trace.record("cancel", cancelled.cancel());
    trace.record("cancelAgain", cancelled.cancel());
    trace.priority("cancelled", &cancelled);
    trace.record("chunkPoll", west.execute(Chunk));
    trace.add(&west, WEST, Chunk, "first", Normal);
    trace.add(&west, WEST, Chunk, "second", Normal);
    trace.add(&east, EAST, Chunk, "target", Normal);
    trace.add(&east, EAST, Tick, "target", Normal);

    assert!(map.begin_tick(east_id).unwrap());
    map.add_chunk(BRIDGE).unwrap();
    assert_eq!(
        map.end_tick(east_id).unwrap(),
        [RegionChange::Merged {
            from: west_id,
            into: east_id
        }]
    );
    east.merge(west);
    trace.record("ready", east.has_tasks());
    east.drain(|| false);
    trace.priority("after", &changed);
    trace.record("cancelAfter", changed.cancel());
    trace.record("changeAfter", changed.set_priority(High));
    trace.record("empty", east.has_tasks());

    let moved = trace.add(&east, WEST, Tick, "moved", Idle);
    trace.add(&east, WEST, Tick, "west", High);
    trace.add(&east, EAST, Tick, "east", Normal);
    trace.add(&east, EAST, Chunk, "east", High);
    trace.add(&east, WEST, Chunk, "west", Low);
    map.remove_chunk(BRIDGE).unwrap();
    assert!(map.begin_tick(east_id).unwrap());
    assert!(matches!(
        map.end_tick(east_id).unwrap().as_slice(),
        [RegionChange::Split { .. }]
    ));
    let children = east.split(&map);
    let west = &children[&map.owner(WEST).unwrap()];
    let east = &children[&map.owner(EAST).unwrap()];
    trace.record("reroute", moved.raise_priority(Blocking));
    east.drain(|| false);
    west.drain(|| false);

    let nested = west.clone();
    let inner = trace.clone();
    west.push(
        WEST,
        Tick,
        Normal,
        move || {
            inner.record("tick", "outer");
            inner.add(&nested, WEST, Tick, "inner", Blocking);
        },
        || {},
    );
    west.drain(|| false);
    trace.record("pending", west.has_tasks());
    trace.record("executed", west.execute(Tick));
    trace.record("exhausted", west.execute(Tick));
    receive.try_iter().map(|s| s.to_ascii_lowercase()).collect()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn prioritized_queues_match_canvas() {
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
        "parity/queues/trace.gradle",
        ":canvas-server:rustoliaQueueTrace",
    ])
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas queue driver failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.split_once("TRACE "))
        .map(|(_, result)| result.trim().to_ascii_lowercase())
        .collect();
    assert_eq!(rust_trace(), expected);
}
