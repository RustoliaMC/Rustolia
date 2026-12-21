use crate::canvas_runtime::threadedregions::SchedulerKind;
use crate::config::CanvasConfig;
use crate::region::RegionId;
use std::collections::{BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AffinityTuning {
    pub steal_threshold_nanos: u64,
    pub run_tasks_buffer_nanos: u64,
    pub cpu_affinity: Vec<i32>,
    pub enable_cpu_affinity: bool,
}

impl AffinityTuning {
    pub fn from_config(config: &CanvasConfig) -> Self {
        let affinity = &config.server.region_scheduler.affinity_scheduler;
        Self {
            steal_threshold_nanos: (affinity.steal_threshold_millis as u64)
                .saturating_mul(1_000_000),
            run_tasks_buffer_nanos: (affinity.run_tasks_buffer_millis * 1_000_000.0) as u64,
            cpu_affinity: affinity.tick_region_affinity.clone(),
            enable_cpu_affinity: affinity.enable_affinity_scheduler_cpu_affinity,
        }
    }
}

impl Default for AffinityTuning {
    fn default() -> Self {
        Self::from_config(&CanvasConfig::default())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct CpuAffinityPlan {
    pub assignments: Vec<Option<i32>>,
    pub warnings: Vec<String>,
}

pub fn resolve_cpu_affinity(
    enable: bool,
    is_linux: bool,
    configured: &[i32],
    available_cpus: usize,
    worker_count: usize,
) -> io::Result<CpuAffinityPlan> {
    let mut plan = CpuAffinityPlan {
        assignments: vec![None; worker_count],
        warnings: Vec::new(),
    };
    if !enable {
        return Ok(plan);
    }
    if !is_linux {
        plan.warnings
            .push("Affinity setting is only supported on Linux".into());
        return Ok(plan);
    }

    let mut cpus: BTreeSet<_> = configured.iter().copied().collect();
    cpus.remove(&-1);
    cpus.retain(|&cpu| {
        let valid = usize::try_from(cpu).is_ok_and(|index| index < available_cpus);
        if !valid {
            plan.warnings
                .push(format!("Invalid cpu id {cpu}, ignoring."));
        }
        valid
    });
    if cpus.is_empty() {
        plan.warnings
            .push("No affinity set configured, backing off".into());
        return Ok(plan);
    }
    if cpus.len() < worker_count {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            std::iter::once("Affinity setting needs 1 allocated core per tick thread")
                .chain(plan.warnings.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
        ));
    }
    for (assignment, cpu) in plan.assignments.iter_mut().zip(cpus) {
        *assignment = Some(cpu);
    }
    Ok(plan)
}

/// Selects the next ready region. Only the dispatcher can claim its handle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulerPolicy {
    #[default]
    Edf,
    Affinity,
    WorkStealing,
}

impl From<SchedulerKind> for SchedulerPolicy {
    fn from(kind: SchedulerKind) -> Self {
        match kind {
            SchedulerKind::Edf => Self::Edf,
            SchedulerKind::Affinity => Self::Affinity,
            SchedulerKind::WorkStealing => Self::WorkStealing,
        }
    }
}

impl SchedulerPolicy {
    pub fn from_config(config: &crate::config::CanvasConfig) -> std::io::Result<Self> {
        let server = &config.server;
        let invalid = |message| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
        // The Canvas schema retains runtime extensions in the source YAML.
        if server.ignored_paths().iter().any(|path| {
            matches!(
                path.as_str(),
                "region-scheduler.policy" | "region-scheduler.scheduler"
            )
        }) {
            let yaml: serde_json::Value =
                serde_saphyr::from_str(server.original_yaml().trim_start_matches('\u{feff}'))
                    .map_err(|error| invalid(format!("canvas-server.yml: {error}")))?;
            let scheduler = &yaml["region-scheduler"];
            let value = scheduler
                .get("policy")
                .or_else(|| scheduler.get("scheduler"));
            let kind = match value.and_then(serde_json::Value::as_str).map(str::to_ascii_lowercase).as_deref() {
                Some("edf") => SchedulerKind::Edf,
                Some("affinity") => SchedulerKind::Affinity,
                Some("work_stealing" | "work-stealing" | "workstealing") => SchedulerKind::WorkStealing,
                _ => return Err(invalid(
                    "canvas-server.yml: region-scheduler.policy must be EDF, AFFINITY, or WORK_STEALING".into(),
                )),
            };
            return Ok(kind.into());
        }
        let paper = config.paper.global.original_yaml();
        if !paper.is_empty() {
            let yaml: crate::paper_config_runtime::Node = serde_saphyr::from_str(paper)
                .map_err(|error| invalid(format!("paper-global.yml: {error}")))?;
            if yaml.get(&["threaded-regions", "scheduler"]).is_some() {
                return Ok(config.moonrise().scheduler.into());
            }
        }
        Ok(Self::default())
    }
}

type Deadline = (i64, RegionId);

// Let an owner keep steady work locally, but give an overloaded lane a
// chance to drain before it falls a full tick behind.
pub(super) fn affinity_grace(interval: i64) -> u64 {
    (interval as u64) / 4
}

enum Lanes {
    Edf,
    Affinity(Vec<BTreeSet<Deadline>>),
    Stealing {
        pending: BTreeSet<Deadline>,
        // Sequence numbers give each worker a double-ended ready queue with
        // logarithmic removal when a merge, split or intermediate claim wins.
        local: Vec<BTreeSet<(u128, Deadline)>>,
        admitted: HashMap<Deadline, u128>,
        sequence: u128,
    },
}

pub(in crate::scheduler) struct ReadyQueue {
    ordered: BTreeSet<Deadline>,
    lanes: Lanes,
    steal_threshold_nanos: u64,
}

fn preferred(id: RegionId, workers: usize) -> usize {
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    (hash.finish() % workers as u64) as usize
}

impl Default for ReadyQueue {
    fn default() -> Self {
        Self {
            ordered: BTreeSet::new(),
            lanes: Lanes::Edf,
            steal_threshold_nanos: 0,
        }
    }
}

impl ReadyQueue {
    pub(super) fn configure(
        &mut self,
        policy: SchedulerPolicy,
        workers: usize,
        steal_threshold_nanos: u64,
    ) {
        let workers = workers.max(1);
        self.steal_threshold_nanos = steal_threshold_nanos;
        self.lanes = match policy {
            SchedulerPolicy::Edf => Lanes::Edf,
            SchedulerPolicy::Affinity => {
                let mut local = vec![BTreeSet::new(); workers];
                for &entry in &self.ordered {
                    local[preferred(entry.1, workers)].insert(entry);
                }
                Lanes::Affinity(local)
            }
            SchedulerPolicy::WorkStealing => Lanes::Stealing {
                pending: self.ordered.clone(),
                local: vec![BTreeSet::new(); workers],
                admitted: HashMap::new(),
                sequence: 0,
            },
        };
    }

    pub(in crate::scheduler) fn insert(&mut self, entry: Deadline) {
        if !self.ordered.insert(entry) {
            return;
        }
        match &mut self.lanes {
            Lanes::Edf => {}
            Lanes::Affinity(local) => {
                let slot = preferred(entry.1, local.len());
                local[slot].insert(entry);
            }
            Lanes::Stealing { pending, .. } => {
                pending.insert(entry);
            }
        }
    }

    pub(in crate::scheduler) fn remove(&mut self, entry: &Deadline) {
        if !self.ordered.remove(entry) {
            return;
        }
        match &mut self.lanes {
            Lanes::Edf => {}
            Lanes::Affinity(local) => {
                let slot = preferred(entry.1, local.len());
                local[slot].remove(entry);
            }
            Lanes::Stealing {
                pending,
                local,
                admitted,
                ..
            } => {
                if let Some(seq) = admitted.remove(entry) {
                    let slot = preferred(entry.1, local.len());
                    local[slot].remove(&(seq, *entry));
                } else {
                    pending.remove(entry);
                }
            }
        }
    }

    pub(in crate::scheduler) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn first(&self) -> Option<&Deadline> {
        self.ordered.first()
    }

    fn steal_delay(&self, interval: i64) -> u64 {
        self.steal_threshold_nanos.min(interval as u64)
    }

    pub(super) fn next_deadline(&self, worker: usize, interval: i64) -> Option<Deadline> {
        let &(oldest, id) = self.ordered.first()?;
        let Lanes::Affinity(local) = &self.lanes else {
            return Some((oldest, id));
        };
        let steal_at = (
            oldest.saturating_add_unsigned(self.steal_delay(interval)),
            id,
        );
        Some(
            local
                .get(worker)
                .and_then(|lane| lane.first())
                .map_or(steal_at, |own| (*own).min(steal_at)),
        )
    }

    pub(super) fn select(&mut self, worker: usize, now: i64, interval: i64) -> Option<Deadline> {
        let oldest = self.first().copied().filter(|entry| entry.0 <= now)?;
        let overdue = now.saturating_sub(oldest.0);
        let steal_delay = self.steal_delay(interval);
        Some(match &mut self.lanes {
            Lanes::Edf => oldest,
            Lanes::Affinity(local) => {
                let own = local
                    .get(worker)
                    .and_then(|lane| lane.first())
                    .copied()
                    .filter(|entry| entry.0 <= now);
                let overdue = overdue as u64;
                // Preserve local EDF for nearby deadlines. Rescue older
                // foreign work even while this worker's lane has ready ticks.
                if overdue >= steal_delay.max(affinity_grace(interval)) {
                    oldest
                } else {
                    return own.or((overdue >= steal_delay).then_some(oldest));
                }
            }
            Lanes::Stealing {
                pending,
                local,
                admitted,
                sequence,
            } => {
                if overdue >= interval {
                    return Some(oldest);
                }
                while pending.first().is_some_and(|entry| entry.0 <= now) {
                    let entry = pending.pop_first().unwrap();
                    let slot = preferred(entry.1, local.len());
                    local[slot].insert((*sequence, entry));
                    admitted.insert(entry, *sequence);
                    *sequence += 1;
                }
                local[worker]
                    .last()
                    .or_else(|| {
                        local
                            .iter()
                            .filter_map(BTreeSet::first)
                            .min_by_key(|item| item.1)
                    })
                    .expect("a due region is in a worker queue")
                    .1
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinity_uses_its_lane_then_steals_or_rescues_the_oldest() {
        let mut queue = ReadyQueue::default();
        let own = (1..).find(|&id| preferred(id, 2) == 0).unwrap();
        let remote = (1..).find(|&id| preferred(id, 2) == 1).unwrap();
        queue.configure(SchedulerPolicy::Affinity, 2, 0);
        queue.insert((30, own));
        queue.insert((20, remote));

        assert_eq!(queue.select(0, 29, 50), Some((20, remote)));
        assert_eq!(queue.select(0, 30, 50), Some((30, own)));
        assert_eq!(queue.select(0, 70, 50), Some((20, remote)));
        queue.remove(&(20, remote));
        assert_eq!(queue.select(1, 70, 50), Some((30, own)));
    }

    #[test]
    fn affinity_waits_for_the_foreign_lane_threshold() {
        let mut queue = ReadyQueue::default();
        let own = (1..).find(|&id| preferred(id, 2) == 0).unwrap();
        let remote = (1..).find(|&id| preferred(id, 2) == 1).unwrap();
        queue.configure(SchedulerPolicy::Affinity, 2, 15);
        queue.insert((20, remote));
        queue.insert((30, own));

        assert_eq!(queue.next_deadline(0, 50), Some((30, own)));
        assert_eq!(queue.select(0, 29, 50), None);
        assert_eq!(queue.select(0, 30, 50), Some((30, own)));
        assert_eq!(queue.select(1, 20, 50), Some((20, remote)));
        queue.remove(&(30, own));
        assert_eq!(queue.next_deadline(0, 50), Some((35, remote)));
        assert_eq!(queue.select(0, 34, 50), None);
        assert_eq!(queue.select(0, 35, 50), Some((20, remote)));
    }

    #[test]
    fn affinity_retains_steady_work_and_drains_a_late_foreign_lane() {
        let mut queue = ReadyQueue::default();
        let own = (1..).find(|&id| preferred(id, 2) == 0).unwrap();
        let remote = (1..).find(|&id| preferred(id, 2) == 1).unwrap();
        queue.configure(SchedulerPolicy::Affinity, 2, 3);
        queue.insert((20, remote));
        queue.insert((22, own));

        assert_eq!(queue.select(0, 23, 20), Some((22, own)));
        assert_eq!(queue.select(0, 25, 20), Some((20, remote)));
        assert_eq!(queue.select(1, 22, 20), Some((20, remote)));

        queue.configure(SchedulerPolicy::Affinity, 2, u64::MAX);
        assert_eq!(queue.select(0, 39, 20), Some((22, own)));
        assert_eq!(queue.select(0, 40, 20), Some((20, remote)));
        queue.remove(&(22, own));
        assert_eq!(queue.next_deadline(0, 20), Some((40, remote)));
    }

    #[test]
    fn affinity_tuning_uses_fractional_milliseconds_and_retains_cpu_ids() {
        let config = CanvasConfig::from_yaml(
            "region-scheduler:
  affinity-scheduler:
    steal-threshold-millis: 2
    run-tasks-buffer-millis: 0.0625
    tick-region-affinity: [4, 1, 6]
    enable-affinity-scheduler-cpu-affinity: true",
            "",
        )
        .unwrap();
        assert_eq!(
            AffinityTuning::from_config(&config),
            AffinityTuning {
                steal_threshold_nanos: 2_000_000,
                run_tasks_buffer_nanos: 62_500,
                cpu_affinity: vec![4, 1, 6],
                enable_cpu_affinity: true,
            }
        );
    }

    #[test]
    fn affinity_cpu_plan_sorts_deduplicates_and_reports_invalid_ids_once() {
        let plan = resolve_cpu_affinity(true, true, &[4, -1, -2, 1, 4, 6, -2, 3], 6, 2).unwrap();
        assert_eq!(plan.assignments, [Some(1), Some(3)]);
        assert_eq!(
            plan.warnings,
            [
                "Invalid cpu id -2, ignoring.",
                "Invalid cpu id 6, ignoring."
            ]
        );
        let error = resolve_cpu_affinity(true, true, &[2, 2, -1], 3, 2).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "Affinity setting needs 1 allocated core per tick thread"
        );
    }

    #[test]
    fn affinity_cpu_plan_backs_off_when_disabled_unsupported_or_empty() {
        let disabled = resolve_cpu_affinity(false, true, &[-2, 0], 4, 2).unwrap();
        assert_eq!(disabled.assignments, [None, None]);
        assert!(disabled.warnings.is_empty());
        let unsupported = resolve_cpu_affinity(true, false, &[0], 4, 2).unwrap();
        assert_eq!(unsupported.assignments, [None, None]);
        assert_eq!(
            unsupported.warnings,
            ["Affinity setting is only supported on Linux"]
        );
        let empty = resolve_cpu_affinity(true, true, &[-1], 4, 2).unwrap();
        assert_eq!(empty.assignments, [None, None]);
        assert_eq!(empty.warnings, ["No affinity set configured, backing off"]);
    }

    #[test]
    fn stealing_uses_local_lifo_and_remote_fifo_with_deadline_order() {
        let mut queue = ReadyQueue::default();
        let mut ids = (1..).filter(|&id| preferred(id, 3) == 0);
        let first = (20, ids.next().unwrap());
        let second = (25, ids.next().unwrap());
        let third = (30, ids.next().unwrap());
        let other = (22, (1..).find(|&id| preferred(id, 3) == 1).unwrap());
        queue.configure(SchedulerPolicy::WorkStealing, 3, 15);
        for entry in [third, other, second, first] {
            queue.insert(entry);
        }
        assert_eq!(queue.select(0, 30, 50), Some(third));
        queue.remove(&third);
        assert_eq!(queue.select(2, 30, 50), Some(first));
        queue.remove(&first);
        assert_eq!(queue.select(2, 30, 50), Some(other));
        queue.remove(&other);
        assert_eq!(queue.select(0, 30, 50), Some(second));
        queue.remove(&second);
        assert_eq!(queue.select(2, 30, 50), None);
    }
}
