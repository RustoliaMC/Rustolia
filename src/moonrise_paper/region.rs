use super::{ChunkPos, lock};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub type RegionId = u64;
pub type WorldId = u64;
pub type TaskId = u64;
type Job = Box<dyn FnOnce() + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionKey {
    pub world: WorldId,
    pub region: RegionId,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Blocking,
    Highest,
    Higher,
    High,
    Normal,
    Low,
    Lower,
    Lowest,
    Idle,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueKind {
    Tick,
    Chunk,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueError {
    MissingRegion,
    Exhausted,
    InvalidTopology,
}

struct Task {
    pos: ChunkPos,
    region: RegionKey,
    kind: QueueKind,
    priority: Priority,
    order: i128,
    job: Job,
}
type WorkOrder = BTreeMap<(Priority, i128), TaskId>;
#[derive(Default)]
struct Queues {
    next_id: u64,
    next_order: i128,
    front_order: i128,
    owners: HashMap<(WorldId, ChunkPos), RegionId>,
    tasks: HashMap<TaskId, Task>,
    order: HashMap<(RegionKey, QueueKind), WorkOrder>,
    references: HashMap<(WorldId, ChunkPos), usize>,
    global: HashMap<WorldId, VecDeque<Job>>,
}

pub struct RegionizedTaskQueue {
    shift: u32,
    state: Mutex<Queues>,
}
impl RegionizedTaskQueue {
    pub fn new(shift: u32) -> Option<Self> {
        (shift < 32).then(|| Self {
            shift,
            state: Mutex::new(Queues::default()),
        })
    }
    pub fn section_lower_left(&self, pos: ChunkPos) -> ChunkPos {
        ChunkPos::new(
            (pos.x >> self.shift) << self.shift,
            (pos.z >> self.shift) << self.shift,
        )
    }
    pub fn bind_section(&self, world: WorldId, pos: ChunkPos, region: RegionId) {
        let section = self.section_lower_left(pos);
        let mut state = lock(&self.state);
        let Some(old) = state.owners.insert((world, section), region) else {
            return;
        };
        if old != region {
            let changes = HashMap::from([(section, region)]);
            self.transfer(&mut state, RegionKey { world, region: old }, &changes);
        }
    }

    /// Moves all sections of one region into another, prepending its queued work.
    pub fn merge(&self, from: RegionKey, into: RegionKey) -> Result<(), QueueError> {
        if from == into || from.world != into.world {
            return Err(QueueError::InvalidTopology);
        }
        let mut state = lock(&self.state);
        let changes = state
            .owners
            .iter()
            .filter_map(|(&(world, section), &region)| {
                (world == from.world && region == from.region).then_some((section, into.region))
            })
            .collect();
        self.transfer(&mut state, from, &changes);
        Ok(())
    }

    /// Routes each source section to its new region using section coordinates.
    pub fn split(
        &self,
        from: RegionKey,
        destinations: &HashMap<ChunkPos, RegionId>,
    ) -> Result<(), QueueError> {
        let mut state = lock(&self.state);
        let changes = state
            .owners
            .iter()
            .filter(|&(&(world, _), &region)| world == from.world && region == from.region)
            .map(|(&(_, section), _)| {
                let key = ChunkPos::new(section.x >> self.shift, section.z >> self.shift);
                let &region = destinations.get(&key).ok_or(QueueError::InvalidTopology)?;
                if region == from.region {
                    return Err(QueueError::InvalidTopology);
                }
                Ok((section, region))
            })
            .collect::<Result<HashMap<_, _>, _>>()?;
        self.transfer(&mut state, from, &changes);
        Ok(())
    }

    fn transfer(
        &self,
        state: &mut Queues,
        from: RegionKey,
        destinations: &HashMap<ChunkPos, RegionId>,
    ) {
        for (&section, &region) in destinations {
            state.owners.insert((from.world, section), region);
        }
        for kind in [QueueKind::Tick, QueueKind::Chunk] {
            let Some(queue) = state.order.get_mut(&(from, kind)) else {
                continue;
            };
            let mut moved = Vec::new();
            queue.retain(|&key, id| {
                let destination = state
                    .tasks
                    .get(id)
                    .and_then(|task| destinations.get(&self.section_lower_left(task.pos)));
                if let Some(&region) = destination {
                    moved.push((key.0, *id, region));
                }
                destination.is_none()
            });
            // Moving in reverse and prepending preserves FIFO order inside each priority.
            for (priority, id, region) in moved.into_iter().rev() {
                let region = RegionKey {
                    world: from.world,
                    region,
                };
                state.front_order -= 1;
                let order = state.front_order;
                if let Some(task) = state.tasks.get_mut(&id) {
                    task.region = region;
                    task.order = order;
                }
                state
                    .order
                    .entry((region, kind))
                    .or_default()
                    .insert((priority, order), id);
            }
        }
    }
    pub fn owner(&self, world: WorldId, pos: ChunkPos) -> Option<RegionKey> {
        let region = *lock(&self.state)
            .owners
            .get(&(world, self.section_lower_left(pos)))?;
        Some(RegionKey { world, region })
    }
    pub fn queue(
        &self,
        world: WorldId,
        pos: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        job: impl FnOnce() + Send + 'static,
    ) -> Result<TaskId, QueueError> {
        let mut state = lock(&self.state);
        let section = self.section_lower_left(pos);
        let region = *state
            .owners
            .get(&(world, section))
            .ok_or(QueueError::MissingRegion)?;
        let region = RegionKey { world, region };
        let id = state.next_id;
        let order = state.next_order;
        let next_id = id.checked_add(1).ok_or(QueueError::Exhausted)?;
        let next_order = order.checked_add(1).ok_or(QueueError::Exhausted)?;
        state.next_id = next_id;
        state.next_order = next_order;
        state.tasks.insert(
            id,
            Task {
                pos,
                region,
                kind,
                priority,
                order,
                job: Box::new(job),
            },
        );
        state
            .order
            .entry((region, kind))
            .or_default()
            .insert((priority, order), id);
        *state.references.entry((world, section)).or_default() += 1;
        Ok(id)
    }
    pub fn queue_or_execute_tick(
        &self,
        world: WorldId,
        pos: ChunkPos,
        current: Option<RegionKey>,
        priority: Priority,
        job: impl FnOnce() + Send + 'static,
    ) -> Result<Option<TaskId>, QueueError> {
        if current.is_some() && self.owner(world, pos) == current {
            job();
            Ok(None)
        } else {
            self.queue(world, pos, QueueKind::Tick, priority, job)
                .map(Some)
        }
    }
    pub fn queue_global_chunk(&self, world: WorldId, job: impl FnOnce() + Send + 'static) {
        lock(&self.state)
            .global
            .entry(world)
            .or_default()
            .push_back(Box::new(job));
    }
    pub fn references(&self, world: WorldId, pos: ChunkPos) -> usize {
        lock(&self.state)
            .references
            .get(&(world, self.section_lower_left(pos)))
            .copied()
            .unwrap_or(0)
    }
    pub fn set_priority(&self, id: TaskId, priority: Priority) -> bool {
        let mut state = lock(&self.state);
        let Some(task) = state.tasks.get(&id) else {
            return false;
        };
        if task.priority == priority {
            return true;
        }
        let queue = (task.region, task.kind);
        let old = (task.priority, task.order);
        let order = state.next_order;
        let Some(next) = order.checked_add(1) else {
            return false;
        };
        let Some(queue) = state.order.get_mut(&queue) else {
            return false;
        };
        queue.remove(&old);
        queue.insert((priority, order), id);
        state.next_order = next;
        if let Some(task) = state.tasks.get_mut(&id) {
            task.priority = priority;
            task.order = order;
        }
        true
    }
    fn remove(&self, state: &mut Queues, id: TaskId) -> Option<Task> {
        let task = state.tasks.remove(&id)?;
        if let Some(queue) = state.order.get_mut(&(task.region, task.kind)) {
            queue.remove(&(task.priority, task.order));
        }
        Some(task)
    }
    fn release(&self, world: WorldId, section: ChunkPos) {
        let mut state = lock(&self.state);
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            state.references.entry((world, section))
        {
            if *entry.get() <= 1 {
                entry.remove();
            } else {
                *entry.get_mut() -= 1;
            }
        }
    }
    pub fn cancel(&self, id: TaskId) -> bool {
        let task = self.remove(&mut lock(&self.state), id);
        if let Some(task) = task {
            self.release(task.region.world, self.section_lower_left(task.pos));
            return true;
        }
        false
    }
    fn execute(&self, region: RegionKey, kind: QueueKind) -> bool {
        let task = {
            let mut state = lock(&self.state);
            let id = state
                .order
                .get_mut(&(region, kind))
                .and_then(BTreeMap::pop_first)
                .map(|(_, id)| id);
            id.and_then(|id| state.tasks.remove(&id))
        };
        let Some(task) = task else { return false };
        let _release = TaskReference {
            queue: self,
            world: region.world,
            section: self.section_lower_left(task.pos),
        };
        (task.job)();
        true
    }
    fn execute_global(&self, world: WorldId) -> bool {
        let job = lock(&self.state)
            .global
            .get_mut(&world)
            .and_then(VecDeque::pop_front);
        if let Some(job) = job {
            job();
            true
        } else {
            false
        }
    }
    pub fn execute_tick(&self, region: RegionKey) -> bool {
        self.execute(region, QueueKind::Tick)
    }
    pub fn execute_chunk(&self, region: RegionKey) -> bool {
        self.execute_global(region.world) || self.execute(region, QueueKind::Chunk)
    }
    pub fn scheduled(&self, region: RegionKey, kind: QueueKind) -> usize {
        lock(&self.state)
            .order
            .get(&(region, kind))
            .map_or(0, BTreeMap::len)
    }
    pub fn drain(&self, region: RegionKey, mut process_ticket_updates: impl FnMut()) {
        let (mut ticks, mut chunks) = {
            let state = lock(&self.state);
            let count = |kind| state.order.get(&(region, kind)).map_or(0, BTreeMap::len);
            (count(QueueKind::Tick), count(QueueKind::Chunk))
        };
        let mut run_global = true;
        let mut tickets = false;
        loop {
            let tick = ticks > 0 && self.execute_tick(region);
            let chunk = chunks > 0 && self.execute(region, QueueKind::Chunk);
            run_global = run_global && self.execute_global(region.world);
            ticks = if tick { ticks - 1 } else { 0 };
            chunks = if chunk { chunks - 1 } else { 0 };
            tickets |= chunk || run_global;
            if !(tick || chunk || run_global) {
                break;
            }
        }
        if tickets {
            process_ticket_updates();
        }
    }
}
struct TaskReference<'a> {
    queue: &'a RegionizedTaskQueue,
    world: WorldId,
    section: ChunkPos,
}
impl Drop for TaskReference<'_> {
    fn drop(&mut self) {
        self.queue.release(self.world, self.section);
    }
}

pub trait RegionDataCallbacks<T> {
    fn merge(&mut self, from: T, into: &mut T, tick_offset: i64);
    fn split(
        &mut self,
        from: T,
        sections: &HashMap<ChunkPos, RegionKey>,
        into: &mut HashMap<RegionKey, T>,
    );
}
pub struct RegionizedData<T> {
    world: Option<WorldId>,
    supplier: Arc<dyn Fn(RegionKey) -> T + Send + Sync>,
    values: HashMap<RegionKey, T>,
}
impl<T> RegionizedData<T> {
    pub fn new(
        world: Option<WorldId>,
        supplier: impl Fn(RegionKey) -> T + Send + Sync + 'static,
    ) -> Self {
        Self {
            world,
            supplier: Arc::new(supplier),
            values: HashMap::new(),
        }
    }
    pub fn get(&mut self, current: Option<RegionKey>) -> Option<&mut T> {
        let key = current?;
        if self.world.is_some_and(|world| world != key.world) {
            return None;
        }
        Some(
            self.values
                .entry(key)
                .or_insert_with(|| (self.supplier)(key)),
        )
    }
    pub fn merge(
        &mut self,
        from: RegionKey,
        into: RegionKey,
        tick_offset: i64,
        callbacks: &mut impl RegionDataCallbacks<T>,
    ) -> bool {
        if from == into || from.world != into.world {
            return false;
        }
        let Some(from) = self.values.remove(&from) else {
            return false;
        };
        let Some(into) = self.get(Some(into)) else {
            return false;
        };
        callbacks.merge(from, into, tick_offset);
        true
    }
    pub fn split(
        &mut self,
        from: RegionKey,
        sections: &HashMap<ChunkPos, RegionKey>,
        callbacks: &mut impl RegionDataCallbacks<T>,
    ) -> bool {
        if sections
            .values()
            .any(|region| region.world != from.world || *region == from)
        {
            return false;
        }
        let Some(value) = self.values.remove(&from) else {
            return false;
        };
        let mut destinations = HashMap::new();
        for &region in sections.values() {
            destinations.entry(region).or_insert_with(|| {
                self.values
                    .remove(&region)
                    .unwrap_or_else(|| (self.supplier)(region))
            });
        }
        callbacks.split(value, sections, &mut destinations);
        self.values.extend(destinations);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queue_ownership_priorities_and_references_follow_split() {
        let queue = RegionizedTaskQueue::new(2).unwrap();
        let pos = ChunkPos::new(-1, 3);
        assert_eq!(queue.section_lower_left(pos), ChunkPos::new(-4, 0));
        queue.bind_section(1, pos, 7);
        let log = Arc::new(Mutex::new(Vec::new()));
        for (value, kind, priority) in [
            (1, QueueKind::Tick, Priority::Normal),
            (2, QueueKind::Tick, Priority::High),
            (3, QueueKind::Chunk, Priority::Normal),
        ] {
            let log = Arc::clone(&log);
            queue
                .queue(1, pos, kind, priority, move || lock(&log).push(value))
                .unwrap();
        }
        queue.bind_section(1, pos, 8);
        assert_eq!(queue.references(1, pos), 3);
        assert!(!queue.execute_tick(RegionKey {
            world: 1,
            region: 7
        }));
        let mut tickets = 0;
        queue.drain(
            RegionKey {
                world: 1,
                region: 8,
            },
            || tickets += 1,
        );
        assert_eq!(*lock(&log), [2, 3, 1]);
        assert_eq!(tickets, 1);
        assert_eq!(queue.references(1, pos), 0);
    }

    #[test]
    fn merge_prepends_source_fifo_and_split_routes_by_negative_section() {
        let queue = RegionizedTaskQueue::new(2).unwrap();
        let a = ChunkPos::new(-1, 0);
        let b = ChunkPos::new(4, 0);
        let from = RegionKey {
            world: 0,
            region: 1,
        };
        let into = RegionKey {
            world: 0,
            region: 2,
        };
        queue.bind_section(0, a, 1);
        queue.bind_section(0, b, 2);
        let log = Arc::new(Mutex::new(Vec::new()));
        for (pos, value) in [(b, 1), (a, 2), (a, 3)] {
            let log = Arc::clone(&log);
            queue
                .queue(0, pos, QueueKind::Tick, Priority::Normal, move || {
                    lock(&log).push(value)
                })
                .unwrap();
        }
        queue.merge(from, into).unwrap();
        queue.drain(into, || {});
        assert_eq!(*lock(&log), [2, 3, 1]);
        assert_eq!(
            queue.split(into, &HashMap::new()),
            Err(QueueError::InvalidTopology)
        );
        queue
            .split(
                into,
                &HashMap::from([(ChunkPos::new(-1, 0), 3), (ChunkPos::new(1, 0), 4)]),
            )
            .unwrap();
        assert_eq!(queue.owner(0, a).unwrap().region, 3);
        assert_eq!(queue.owner(0, b).unwrap().region, 4);
    }

    #[test]
    fn drain_limits_regional_tasks_to_tick_snapshot() {
        let queue = Arc::new(RegionizedTaskQueue::new(0).unwrap());
        let pos = ChunkPos::default();
        let region = RegionKey {
            world: 1,
            region: 5,
        };
        queue.bind_section(1, pos, region.region);
        let nested = Arc::clone(&queue);
        queue
            .queue(1, pos, QueueKind::Tick, Priority::Normal, move || {
                nested
                    .queue(1, pos, QueueKind::Tick, Priority::Normal, || {})
                    .unwrap();
            })
            .unwrap();
        queue.drain(region, || {});
        assert_eq!(queue.scheduled(region, QueueKind::Tick), 1);
        assert_eq!(queue.references(1, pos), 1);
    }
}
