//! Region scheduler registration, command callbacks, and profiling adapters.

pub mod command;
pub mod profiler;
pub mod scheduler;
/// Package boundary for region lifecycle tickets.
pub mod ticket {}
pub mod world;

use scheduler::{AffinitySchedulerCallbacks, NoOpCallbacks, SchedulerCallbacks};
use std::io;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SchedulerKind {
    #[default]
    Affinity,
    Edf,
    WorkStealing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AffinityConfig {
    pub run_tasks_buffer_millis: f64,
    pub steal_threshold_millis: u64,
    pub cpu_affinity: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulerSetup {
    Edf {
        threads: usize,
    },
    WorkStealing {
        numa: bool,
        schedule_evenly: bool,
    },
    Affinity {
        threads: usize,
        run_tasks_buffer_ns: u64,
        steal_threshold_ns: u64,
        cpu_affinity: bool,
    },
}

pub trait SchedulerBackend {
    fn core_thread_count(&self) -> usize;
    fn start(&mut self) -> io::Result<()>;
    fn set_thread_allocation(
        &mut self,
        per_node: &[usize],
        steal_threshold: Duration,
        task_slice: Duration,
    ) -> io::Result<bool>;
}

pub struct SchedulerRegistry<S> {
    backend: S,
    kind: SchedulerKind,
    profiler_disabled: bool,
    numa_nodes: Option<usize>,
    affinity_callbacks: AffinitySchedulerCallbacks,
}

impl<S: SchedulerBackend> SchedulerRegistry<S> {
    pub const DEFAULT_SCHEDULER: SchedulerKind = SchedulerKind::Affinity;
    pub const DISABLE_PROFILER_FLAG: &str = "Canvas.DisableRegionProfiler";

    pub fn create(
        kind: SchedulerKind,
        threads: usize,
        numa_nodes: Option<usize>,
        config: AffinityConfig,
        profiler_disabled: bool,
        make: impl FnOnce(SchedulerSetup) -> io::Result<S>,
    ) -> io::Result<Self> {
        validate_thread_count(threads)?;
        let setup = match kind {
            SchedulerKind::Edf => SchedulerSetup::Edf { threads },
            SchedulerKind::WorkStealing => SchedulerSetup::WorkStealing {
                numa: numa_nodes.is_some(),
                schedule_evenly: true,
            },
            SchedulerKind::Affinity => SchedulerSetup::Affinity {
                threads,
                run_tasks_buffer_ns: (config.run_tasks_buffer_millis * 1_000_000.0) as u64,
                steal_threshold_ns: config.steal_threshold_millis.saturating_mul(1_000_000),
                cpu_affinity: config.cpu_affinity,
            },
        };
        Ok(Self {
            backend: make(setup)?,
            kind,
            numa_nodes,
            profiler_disabled,
            affinity_callbacks: AffinitySchedulerCallbacks::default(),
        })
    }

    pub fn scheduler(&self) -> &S {
        &self.backend
    }

    pub fn entry(&self) -> SchedulerKind {
        self.kind
    }

    pub fn callbacks(&self) -> &dyn SchedulerCallbacks {
        match self.kind {
            SchedulerKind::Affinity => &self.affinity_callbacks,
            _ => &NoOpCallbacks,
        }
    }

    pub fn affinity_callbacks(&self) -> Option<&AffinitySchedulerCallbacks> {
        (self.kind == SchedulerKind::Affinity).then_some(&self.affinity_callbacks)
    }

    pub fn supports_region_profiling(&self) -> bool {
        !self.profiler_disabled
            && self.kind == SchedulerKind::Affinity
            && self.backend.core_thread_count() >= 2
    }

    pub fn adjust_thread_count(&mut self, threads: usize) -> io::Result<bool> {
        validate_thread_count(threads)?;
        if self.kind != SchedulerKind::WorkStealing {
            return Ok(false);
        }
        let allocation = match self.numa_nodes {
            Some(nodes @ 1..) => vec![(threads / nodes).max(1); nodes],
            _ => vec![threads],
        };
        self.backend.set_thread_allocation(
            &allocation,
            Duration::from_millis(3),
            Duration::from_millis(2),
        )
    }

    pub fn start(&mut self, tick_threads: usize) -> io::Result<()> {
        self.adjust_thread_count(tick_threads)?;
        if self.kind != SchedulerKind::WorkStealing {
            self.backend.start()?;
        }
        Ok(())
    }
}

fn validate_thread_count(threads: usize) -> io::Result<()> {
    if threads == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "scheduler thread count must be positive",
        ));
    }
    Ok(())
}

pub fn scheduler_thread_name(index: usize) -> String {
    format!("Folia Region Scheduler Thread #{index}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Backend {
        nodes: Vec<usize>,
        started: bool,
    }

    impl SchedulerBackend for Backend {
        fn core_thread_count(&self) -> usize {
            2
        }
        fn start(&mut self) -> io::Result<()> {
            self.started = true;
            Ok(())
        }
        fn set_thread_allocation(
            &mut self,
            per_node: &[usize],
            steal: Duration,
            slice: Duration,
        ) -> io::Result<bool> {
            assert_eq!(steal, Duration::from_millis(3));
            assert_eq!(slice, Duration::from_millis(2));
            self.nodes = per_node.to_vec();
            Ok(true)
        }
    }

    #[test]
    fn scheduler_registry_keeps_canvas_numa_allocation_and_start_order() {
        let config = AffinityConfig {
            run_tasks_buffer_millis: 1.25,
            steal_threshold_millis: 3,
            cpu_affinity: true,
        };
        let mut work = SchedulerRegistry::create(
            SchedulerKind::WorkStealing,
            5,
            Some(2),
            config,
            false,
            |setup| {
                assert_eq!(
                    setup,
                    SchedulerSetup::WorkStealing {
                        numa: true,
                        schedule_evenly: true
                    }
                );
                Ok(Backend::default())
            },
        )
        .unwrap();
        work.start(5).unwrap();
        assert_eq!(work.scheduler().nodes, [2, 2]);
        assert!(!work.scheduler().started);
        assert!(!work.supports_region_profiling());
        assert!(work.adjust_thread_count(0).is_err());
        work.adjust_thread_count(1).unwrap();
        assert_eq!(work.scheduler().nodes, [1, 1]);

        let mut affinity =
            SchedulerRegistry::create(SchedulerKind::Affinity, 2, None, config, false, |_| {
                Ok(Backend::default())
            })
            .unwrap();
        affinity.start(2).unwrap();
        assert!(affinity.scheduler().started);
        assert!(affinity.supports_region_profiling());
    }
}
