use crate::canvas_runtime::threadedregions::SchedulerKind;
use crate::region::RegionId;
use std::collections::{BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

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
        }
    }
}

impl ReadyQueue {
    pub(in crate::scheduler) fn configure(&mut self, policy: SchedulerPolicy, workers: usize) {
        let workers = workers.max(1);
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

    pub(super) fn select(&mut self, worker: usize, now: i64, interval: i64) -> Option<Deadline> {
        let oldest = self
            .ordered
            .first()
            .copied()
            .filter(|entry| entry.0 <= now)?;
        // A full period of lateness overrides locality, including a queue
        // continuously replenished by another region on this worker.
        if now.saturating_sub(oldest.0) >= interval {
            return Some(oldest);
        }

        Some(match &mut self.lanes {
            Lanes::Edf => oldest,
            Lanes::Affinity(local) => local[worker]
                .first()
                .copied()
                .filter(|entry| entry.0 <= now)
                .unwrap_or(oldest),
            Lanes::Stealing {
                pending,
                local,
                admitted,
                sequence,
            } => {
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
        queue.configure(SchedulerPolicy::Affinity, 2);
        queue.insert((30, own));
        queue.insert((20, remote));

        assert_eq!(queue.select(0, 29, 50), Some((20, remote)));
        assert_eq!(queue.select(0, 30, 50), Some((30, own)));
        assert_eq!(queue.select(0, 70, 50), Some((20, remote)));
        queue.remove(&(20, remote));
        assert_eq!(queue.select(1, 70, 50), Some((30, own)));
    }

    #[test]
    fn stealing_uses_local_lifo_and_remote_fifo_with_deadline_order() {
        let mut queue = ReadyQueue::default();
        let mut ids = (1..).filter(|&id| preferred(id, 3) == 0);
        let first = (20, ids.next().unwrap());
        let second = (25, ids.next().unwrap());
        let third = (30, ids.next().unwrap());
        let other = (22, (1..).find(|&id| preferred(id, 3) == 1).unwrap());
        queue.configure(SchedulerPolicy::WorkStealing, 3);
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
