//! Location tasks installed by queue work, off-owner producers and repeats.
use rustolia::queue::{Priority, QueueKind};
use rustolia::region::ChunkPos;
use rustolia::scheduler::{Scheduler, TickWorld};
use rustolia::task::TaskHandle;
use rustolia::tick::TickRate;
use rustolia::ticket::UNLOADED;
use std::num::NonZeroUsize;
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const POS: ChunkPos = ChunkPos::new(-1, -18);
const WAIT: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Trace {
    log: mpsc::Sender<String>,
    repeat: Arc<Mutex<Option<TaskHandle>>>,
}

impl Trace {
    fn submit(&self, live: &Arc<TickWorld>) {
        assert!(!live.owns(POS));
        let log = self.log.clone();
        live.schedule(POS, 1, None, move |_, tick| {
            log.send(format!("{} external", tick.number)).unwrap();
        })
        .unwrap();
        let log = self.log.clone();
        let cancelled = live
            .schedule(POS, 99, None, move |_, tick| {
                log.send(format!("{} unexpected", tick.number)).unwrap();
            })
            .unwrap();
        self.log
            .send(format!("1 cancel {:?}", cancelled.cancel()))
            .unwrap();

        let trace = self.clone();
        let owner = live.clone();
        live.queue_task(POS, QueueKind::Tick, Priority::High, move || {
            trace.tick_work(owner)
        })
        .unwrap();
        let owner = live.clone();
        let log = self.log.clone();
        live.queue_task(POS, QueueKind::Chunk, Priority::Normal, move || {
            assert!(owner.owns(POS));
            log.send(format!("{} chunk-work", owner.stats().region_ticks + 1))
                .unwrap();
            owner
                .schedule(POS, 3, None, move |_, tick| {
                    log.send(format!("{} chunk-delay", tick.number)).unwrap();
                })
                .unwrap();
        })
        .unwrap();
    }

    fn tick_work(self, live: Arc<TickWorld>) {
        assert!(live.owns(POS));
        self.log
            .send(format!("{} tick-work", live.stats().region_ticks + 1))
            .unwrap();
        let log = self.log.clone();
        let owner = live.clone();
        let repeat = live
            .schedule(POS, 1, Some(2), move |task, tick| {
                assert!(owner.owns(POS));
                log.send(format!("{} repeat", tick.number)).unwrap();
                if tick.number == 2 {
                    let log = log.clone();
                    owner
                        .schedule(POS, 2, None, move |_, tick| {
                            log.send(format!("{} nested", tick.number)).unwrap();
                        })
                        .unwrap();
                } else {
                    log.send(format!("{} stop {:?}", tick.number, task.cancel()))
                        .unwrap();
                }
            })
            .unwrap();
        *self.repeat.lock().unwrap() = Some(repeat);
        let owner = live.clone();
        let log = self.log.clone();
        live.schedule(POS, 1, None, move |_, tick| {
            log.send(format!("{} once", tick.number)).unwrap();
            let log = log.clone();
            owner
                .schedule(POS, 2, None, move |_, tick| {
                    log.send(format!("{} peer", tick.number)).unwrap();
                })
                .unwrap();
        })
        .unwrap();

        // Submit from a different thread after the queue took its snapshot.
        std::thread::spawn(move || {
            assert!(!live.owns(POS));
            live.schedule(POS, 1, None, move |_, tick| {
                self.log.send(format!("{} late", tick.number)).unwrap();
            })
            .unwrap();
        })
        .join()
        .unwrap();
    }
}

fn trace() -> Vec<String> {
    // A continuously overdue clock keeps the worker on the same path as
    // the Java driver, draining queues at tick start instead of between ticks.
    let mut world = Scheduler::new(4, TickRate::from_config(1_000_000_000.).unwrap());
    world.load(POS).unwrap();
    let (log, events) = mpsc::channel();
    let trace = Trace {
        log,
        repeat: Arc::default(),
    };
    let visitor = trace.clone();
    let (started, start) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let executor = world
        .start(
            NonZeroUsize::MIN,
            NonZeroUsize::new(16).unwrap(),
            move |tick, live, _| {
                visitor.log.send(format!("{} visit", tick.number)).unwrap();
                if tick.number == 1 {
                    started.send(()).unwrap();
                    wait.lock().unwrap().recv_timeout(WAIT).unwrap();
                }
                if let Some(task) = &*visitor.repeat.lock().unwrap() {
                    visitor
                        .log
                        .send(format!(
                            "{} state {:?}",
                            tick.number,
                            task.execution_state()
                        ))
                        .unwrap();
                }
                if tick.number == 5 {
                    assert_eq!(live.ticket_level(ChunkPos::new(-16, -32)), UNLOADED);
                    live.request_stop();
                }
            },
            |_, _| {},
        )
        .unwrap();
    start.recv_timeout(WAIT).unwrap();
    trace.submit(&executor.handle());
    resume.send(()).unwrap();
    assert_eq!(executor.join().unwrap().region_ticks, 5);
    events.try_iter().collect()
}

#[test]
fn location_deadlines_follow_the_owner_queue_and_nested_submission_order() {
    assert_eq!(
        trace(),
        [
            "1 visit",
            "1 cancel CancelledByCaller",
            "2 tick-work",
            "2 chunk-work",
            "2 repeat",
            "2 once",
            "2 external",
            "2 visit",
            "2 state Idle",
            "3 late",
            "3 visit",
            "3 state Idle",
            "4 chunk-delay",
            "4 nested",
            "4 repeat",
            "4 stop NextRunsCancelled",
            "4 peer",
            "4 visit",
            "4 state CancelledRunning",
            "5 visit",
            "5 state CancelledRunning"
        ]
    );
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn location_callbacks_and_states_match_canvas() {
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
        "parity/scheduler/trace.gradle",
        ":canvas-server:rustoliaLocationTrace",
    ])
    .output()
    .expect("run the Canvas location scheduler fixture");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reference: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("TRACE "))
        .map(|line| line.replace('_', "").to_ascii_lowercase())
        .collect();
    let rust: Vec<_> = trace()
        .into_iter()
        .map(|line| line.to_ascii_lowercase())
        .collect();
    assert_eq!(rust, reference);
}
