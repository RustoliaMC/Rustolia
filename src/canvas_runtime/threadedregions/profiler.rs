//! Thread grouping, sampling filters, and region profiling tickets.

use super::super::lock;
use super::scheduler::{ChunkCoord, ScheduleHandle, SchedulerCallbacks, TickThreadRunner};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Groups {
    cache: HashMap<u64, String>,
    seen: HashMap<String, HashSet<u64>>,
}

#[derive(Default)]
pub struct ByNameThreadGrouper {
    groups: Mutex<Groups>,
}

impl ByNameThreadGrouper {
    pub const METADATA: &str = "BY_POOL";

    pub fn group(&self, id: u64, thread_name: &str) -> String {
        let mut groups = lock(&self.groups);
        if let Some(cached) = groups.cache.get(&id) {
            return cached.clone();
        }
        let prefix = thread_name.trim_end_matches(|ch: char| ch.is_ascii_digit());
        let base = prefix.trim_end_matches(['-', '#', ' ']);
        if prefix.len() == thread_name.len() || prefix.len() == base.len() {
            return thread_name.to_owned();
        }
        let group = base.trim().to_owned();
        groups.cache.insert(id, group.clone());
        groups.seen.entry(group.clone()).or_default().insert(id);
        group
    }

    pub fn label<'a>(&self, group: &'a str) -> &'a str {
        group
    }
}

#[derive(Default)]
pub struct RegionThreadDumper {
    cache: Mutex<HashMap<u64, bool>>,
}

impl RegionThreadDumper {
    pub const METADATA: &str = "SPECIFIC";

    pub fn is_thread_included(
        &self,
        callbacks: &dyn SchedulerCallbacks,
        id: u64,
        thread_name: &str,
    ) -> bool {
        if callbacks.is_region_profiling() {
            return callbacks.is_profiling_thread(id, thread_name);
        }
        const PREFIX: &str = "Folia Region Scheduler Thread #";
        *lock(&self.cache).entry(id).or_insert_with(|| {
            thread_name
                .get(..PREFIX.len())
                .is_some_and(|text| text.eq_ignore_ascii_case(PREFIX))
                && thread_name.get(PREFIX.len()..).is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
                })
        })
    }

    pub fn dump_threads<T>(
        &self,
        callbacks: &dyn SchedulerCallbacks,
        threads: impl IntoIterator<Item = (u64, String)>,
        mut inspect: impl FnMut(u64) -> Option<T>,
    ) -> Vec<T> {
        threads
            .into_iter()
            .filter(|(id, name)| self.is_thread_included(callbacks, *id, name))
            .filter_map(|(id, _)| inspect(id))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldBorder {
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkRange {
    min: ChunkCoord,
    max: ChunkCoord,
}

impl ChunkRange {
    pub fn min(self) -> ChunkCoord {
        self.min
    }
    pub fn max(self) -> ChunkCoord {
        self.max
    }

    pub fn chunks(self) -> impl Iterator<Item = ChunkCoord> {
        (self.min.0..=self.max.0).flat_map(move |x| (self.min.1..=self.max.1).map(move |z| (x, z)))
    }

    fn width(self) -> i64 {
        i64::from(self.max.0) - i64::from(self.min.0) + 1
    }

    fn count(self) -> i64 {
        self.width() * (i64::from(self.max.1) - i64::from(self.min.1) + 1)
    }

    pub fn center(self) -> ChunkCoord {
        let middle = self.count() / 2;
        (
            self.min.0 + (middle % self.width()) as i32,
            self.min.1 + (middle / self.width()) as i32,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PinError {
    OutOfWorld,
    TooManyChunks { requested: i64 },
    MissingRegion,
    WrongRegion,
    Host(String),
}

impl fmt::Display for PinError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfWorld => out.write_str("argument.pos.outofworld"),
            Self::TooManyChunks { requested } => {
                write!(out, "commands.forceload.toobig: 512, {requested}")
            }
            Self::MissingRegion => {
                out.write_str("region must be present at the profiling coordinates")
            }
            Self::WrongRegion => out.write_str("not ticking on the scheduled region"),
            Self::Host(reason) => out.write_str(reason),
        }
    }
}

impl std::error::Error for PinError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinTarget {
    Global,
    LoadRegion {
        world: u64,
        chunks: ChunkRange,
    },
    LoadCenter {
        world: u64,
        center_block: (i32, i32),
        radius: u8,
    },
}

pub struct RunningTick {
    pub handle: ScheduleHandle,
    pub runner: Arc<dyn TickThreadRunner>,
    pub owns_requested_chunks: bool,
}

pub type OnTick = Box<dyn FnOnce(Result<RunningTick, PinError>) + Send>;
pub type OnPin = Box<dyn FnOnce(Result<RunningTick, PinError>) + Send>;
pub type OnUnpin = Box<dyn FnOnce(Result<ScheduleHandle, PinError>) + Send>;

pub trait PinningHost: Send + Sync + 'static {
    fn border(&self, world: u64) -> Option<WorldBorder>;
    fn add_profiling_ticket(&self, world: u64, chunk: ChunkCoord);
    fn remove_profiling_ticket(&self, world: u64, chunk: ChunkCoord);
    fn process_ticket_updates(&self, world: u64);
    /// Runs on the owning tick, loading the region at highest priority when needed.
    fn schedule(&self, target: PinTarget, callback: OnTick) -> Result<(), PinError>;
}

pub trait RegionScheduleHandlePinner {
    fn pin(&self, host: Arc<dyn PinningHost>, finish: OnPin) -> Result<(), PinError>;
    fn unpin(&self, host: Arc<dyn PinningHost>, finish: OnUnpin) -> Result<(), PinError>;
    fn logger_name(&self) -> &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionPinner {
    pub from: (i32, i32),
    pub to: (i32, i32),
    pub world: u64,
}

impl RegionPinner {
    fn block_bounds(&self) -> ((i32, i32), (i32, i32)) {
        (
            (self.from.0.min(self.to.0), self.from.1.min(self.to.1)),
            (self.from.0.max(self.to.0), self.from.1.max(self.to.1)),
        )
    }

    pub fn chunk_range(&self) -> ChunkRange {
        let (min, max) = self.block_bounds();
        ChunkRange {
            min: (min.0 >> 4, min.1 >> 4),
            max: (max.0 >> 4, max.1 >> 4),
        }
    }

    pub fn gather_chunks_to_profile(&self) -> impl Iterator<Item = ChunkCoord> {
        self.chunk_range().chunks()
    }

    pub fn center(&self) -> ChunkCoord {
        self.chunk_range().center()
    }

    fn validate_count(&self) -> Result<ChunkRange, PinError> {
        let chunks = self.chunk_range();
        if chunks.count() > 512 {
            return Err(PinError::TooManyChunks {
                requested: chunks.count(),
            });
        }
        Ok(chunks)
    }
}

struct Holds {
    host: Arc<dyn PinningHost>,
    world: u64,
    chunks: Option<ChunkRange>,
}

impl Drop for Holds {
    fn drop(&mut self) {
        if let Some(chunks) = self.chunks {
            for chunk in chunks.chunks() {
                self.host.remove_profiling_ticket(self.world, chunk);
            }
        }
    }
}

impl RegionScheduleHandlePinner for RegionPinner {
    fn pin(&self, host: Arc<dyn PinningHost>, finish: OnPin) -> Result<(), PinError> {
        let border = host.border(self.world).ok_or(PinError::MissingRegion)?;
        let (min, max) = self.block_bounds();
        if f64::from(min.0) < border.min_x
            || f64::from(min.1) < border.min_z
            || f64::from(max.0) > border.max_x
            || f64::from(max.1) > border.max_z
        {
            return Err(PinError::OutOfWorld);
        }
        let chunks = self.validate_count()?;
        let world = self.world;
        for chunk in chunks.chunks() {
            host.add_profiling_ticket(world, chunk);
        }
        let mut holds = Holds {
            host: host.clone(),
            world,
            chunks: Some(chunks),
        };
        host.process_ticket_updates(world);
        host.schedule(
            PinTarget::LoadRegion { world, chunks },
            Box::new(move |running| {
                let running = running.and_then(|tick| {
                    if tick.owns_requested_chunks {
                        Ok(tick)
                    } else {
                        Err(PinError::WrongRegion)
                    }
                });
                let success = running.is_ok();
                finish(running);
                if success {
                    holds.chunks = None;
                }
                drop(holds);
            }),
        )
    }

    fn unpin(&self, host: Arc<dyn PinningHost>, finish: OnUnpin) -> Result<(), PinError> {
        let chunks = self.validate_count()?;
        let center = chunks.center();
        let world = self.world;
        let holds = Holds {
            host: host.clone(),
            world,
            chunks: Some(chunks),
        };
        host.schedule(
            PinTarget::LoadCenter {
                world,
                center_block: ((center.0 << 4) + 8, (center.1 << 4) + 8),
                radius: 16,
            },
            Box::new(move |running| {
                finish(running.map(|tick| tick.handle));
                drop(holds);
            }),
        )
    }

    fn logger_name(&self) -> &'static str {
        "SparkRegionPinner"
    }
}

pub struct GlobalTickPinner;

impl RegionScheduleHandlePinner for GlobalTickPinner {
    fn pin(&self, host: Arc<dyn PinningHost>, finish: OnPin) -> Result<(), PinError> {
        host.schedule(PinTarget::Global, finish)
    }

    fn unpin(&self, host: Arc<dyn PinningHost>, finish: OnUnpin) -> Result<(), PinError> {
        host.schedule(
            PinTarget::Global,
            Box::new(move |running| finish(running.map(|tick| tick.handle))),
        )
    }

    fn logger_name(&self) -> &'static str {
        "SparkGlobalPinner"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_pinner_uses_x_major_ticket_order_and_z_major_median() {
        let pinner = RegionPinner {
            from: (31, 16),
            to: (-1, 0),
            world: 1,
        };
        assert_eq!(
            pinner.gather_chunks_to_profile().collect::<Vec<_>>(),
            [(-1, 0), (-1, 1), (0, 0), (0, 1), (1, 0), (1, 1)]
        );
        assert_eq!(pinner.center(), (-1, 1));
        let huge = RegionPinner {
            from: (i32::MIN, i32::MIN),
            to: (i32::MAX, i32::MAX),
            world: 1,
        };
        assert!(matches!(
            huge.validate_count(),
            Err(PinError::TooManyChunks { .. })
        ));
    }

    struct TestRunner;

    impl TickThreadRunner for TestRunner {
        fn name(&self) -> &str {
            "test runner"
        }
        fn is_linked_to(&self, _: ScheduleHandle) -> bool {
            false
        }
        fn link(&self, _: ScheduleHandle, _: bool) {}
        fn unlink(&self) {}
    }

    #[derive(Default)]
    struct TestHost {
        held: Mutex<HashSet<ChunkCoord>>,
        events: Mutex<Vec<&'static str>>,
        reject: bool,
    }

    impl PinningHost for TestHost {
        fn border(&self, _: u64) -> Option<WorldBorder> {
            Some(WorldBorder {
                min_x: -32.0,
                min_z: -32.0,
                max_x: 32.0,
                max_z: 32.0,
            })
        }

        fn add_profiling_ticket(&self, _: u64, chunk: ChunkCoord) {
            assert!(lock(&self.held).insert(chunk));
        }

        fn remove_profiling_ticket(&self, _: u64, chunk: ChunkCoord) {
            assert!(lock(&self.held).remove(&chunk));
        }

        fn process_ticket_updates(&self, _: u64) {
            lock(&self.events).push("process");
        }

        fn schedule(&self, target: PinTarget, callback: OnTick) -> Result<(), PinError> {
            if self.reject {
                return Err(PinError::Host("submission failed".into()));
            }
            let event = match target {
                PinTarget::Global => "global",
                PinTarget::LoadRegion { .. } => "region",
                PinTarget::LoadCenter {
                    center_block: (8, 24),
                    radius: 16,
                    ..
                } => "center",
                _ => panic!("unexpected pin target"),
            };
            lock(&self.events).push(event);
            callback(Ok(RunningTick {
                handle: 17,
                runner: Arc::new(TestRunner),
                owns_requested_chunks: true,
            }));
            Ok(())
        }
    }

    #[test]
    fn region_pinner_retains_tickets_through_unpin_callback_and_cleans_up_failed_submission() {
        let host = Arc::new(TestHost::default());
        let pinner = RegionPinner {
            from: (0, 0),
            to: (15, 16),
            world: 1,
        };
        let check = host.clone();
        pinner
            .pin(
                host.clone(),
                Box::new(move |running| {
                    assert_eq!(running.unwrap().handle, 17);
                    assert_eq!(lock(&check.held).len(), 2);
                    lock(&check.events).push("pin");
                }),
            )
            .unwrap();
        assert_eq!(lock(&host.held).len(), 2);
        let check = host.clone();
        pinner
            .unpin(
                host.clone(),
                Box::new(move |handle| {
                    assert_eq!(handle.unwrap(), 17);
                    assert_eq!(lock(&check.held).len(), 2);
                    lock(&check.events).push("unpin");
                }),
            )
            .unwrap();
        assert!(lock(&host.held).is_empty());
        assert_eq!(
            *lock(&host.events),
            ["process", "region", "pin", "center", "unpin"]
        );

        let failed = Arc::new(TestHost {
            reject: true,
            ..TestHost::default()
        });
        assert!(
            pinner
                .pin(failed.clone(), Box::new(|_| panic!("rejected task ran")))
                .is_err()
        );
        assert!(lock(&failed.held).is_empty());
    }

    #[test]
    fn thread_groups_and_dumps_follow_canvas_filters() {
        let groups = ByNameThreadGrouper::default();
        assert_eq!(
            groups.group(2, "Folia Region Scheduler Thread #2"),
            "Folia Region Scheduler Thread"
        );
        assert_eq!(groups.group(2, "renamed"), "Folia Region Scheduler Thread");
        let dumper = RegionThreadDumper::default();
        let noop = super::super::scheduler::NoOpCallbacks;
        assert!(dumper.is_thread_included(&noop, 1, "folia Region Scheduler Thread #25"));
        assert!(!dumper.is_thread_included(&noop, 2, "Folia Region Scheduler Thread #"));
        assert!(!dumper.is_thread_included(&noop, 3, "Folia Region Scheduler Thread #٣"));
    }
}
