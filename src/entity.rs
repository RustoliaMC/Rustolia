//! Canvas EntityScheduler and FoliaEntityScheduler for simulated entities.
//! A worker owns the queue while ticking. Requests can come from any thread.
//! The entity clock and interrupted callbacks follow the queue between owners.
//! The same dispatcher can move between live worlds while detached.

mod list;
pub(crate) use list::{EntityList, EntityTickList};

use crate::region::{ChunkPos, DeadlineOrder};
use crate::scheduler::{ScheduleError, Tick, validate_timing};
use crate::task::{ExecutionState, ScheduledTask, TaskHandle};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, ThreadId};

pub type EntityId = u64;
pub type RetiredCallback = Box<dyn FnOnce() + Send>;

#[derive(Clone, Copy, Debug)]
pub struct EntityTick {
    pub id: EntityId,
    pub chunk: ChunkPos,
    /// Independent of region tick offsets. Only active queues advance.
    pub number: i64,
    pub region: Tick,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntityAction {
    #[default]
    Stay,
    Move(ChunkPos),
    Retire,
}

enum Event {
    Run(EntityTick),
    Retired,
}
type Task = ScheduledTask<Event>;

struct Queue {
    chunk: ChunkPos,
    action: EntityAction,
    detached: bool,
    arrival: Option<mpsc::Sender<ChunkPos>>,
    tick: i64,
    active: bool,
    registration: Option<(EntityId, EntityTickList)>,
    executing: Option<(ThreadId, EntityTick)>,
    pending: usize,
    ready: VecDeque<Task>,
    delayed: BTreeMap<i64, VecDeque<Task>>,
    order: DeadlineOrder,
}

impl Queue {
    fn refresh(&self) {
        if let Some((id, list)) = &self.registration {
            let scheduled = self.action != EntityAction::Stay || (self.active && !self.detached);
            list.set(*id, scheduled);
        }
    }

    fn unregister(&mut self) {
        if let Some((id, list)) = self.registration.take() {
            list.set(id, false);
        }
    }

    // A player crossing a chunk boundary needs a guaranteed receipt even
    // when plugins have filled the delayed callback queue. Allow just one
    // outstanding handoff for this dispatcher.
    fn transfer(&mut self, target: ChunkPos) -> Option<mpsc::Receiver<ChunkPos>> {
        if self.action != EntityAction::Stay || self.arrival.is_some() {
            return None;
        }
        let (send, receipt) = mpsc::channel();
        if self.chunk == target {
            send.send(target).ok()?;
        } else {
            self.arrival = Some(send);
            self.action = EntityAction::Move(target);
            if !self.detached {
                self.active = true;
            }
            self.refresh();
        }
        Some(receipt)
    }

    fn push(&mut self, delay: i64, task: Task) {
        if !self.active {
            self.active = true;
            self.refresh();
        }
        let at = self.tick.wrapping_add(delay);
        self.order.add(at);
        self.delayed.entry(at).or_default().push_back(task);
    }

    fn drain(&mut self) -> VecDeque<Task> {
        self.action = EntityAction::Retire;
        self.pending = 0;
        self.arrival = None;
        let mut tasks = std::mem::take(&mut self.ready);
        // EntityScheduler.retire drains currentlyExecuting first, then
        // the lists in oneTimeDelayed.values() iteration order.
        for deadline in std::mem::take(&mut self.order).keys() {
            tasks.append(&mut self.delayed.remove(&deadline).unwrap());
        }
        tasks
    }

    fn local_tick(&self) -> Option<EntityTick> {
        self.executing
            .filter(|(owner, _)| *owner == thread::current().id())
            .map(|(_, tick)| tick)
    }
}

/// A producer tied to the entity, independent of the current region.
#[derive(Clone)]
pub struct EntityHandle {
    id: EntityId,
    limit: usize,
    queue: Arc<Mutex<Queue>>,
}

/// Keep the entity scheduler and pending callbacks alive while the player
/// is absent from both levels. A transfer uses the dispatcher's release
/// acknowledgement, independent of the bounded user task queue.
pub(crate) struct DetachedEntity(EntityHandle);

impl DetachedEntity {
    pub(crate) fn id(&self) -> EntityId {
        self.0.id()
    }

    pub(crate) fn chunk(&self) -> ChunkPos {
        self.0.chunk()
    }

    /// Claim the exact paused queue before its dispatcher changes worlds.
    /// A concurrent retirement that wins this check stays on the old owner.
    pub(crate) fn relocate(&self, dispatcher: &mut EntityQueue, target: ChunkPos) -> bool {
        if !Arc::ptr_eq(&self.0.queue, &dispatcher.handle.queue) {
            return false;
        }
        let mut queue = self.0.queue.lock().unwrap();
        if !queue.detached || queue.action != EntityAction::Stay || queue.executing.is_some() {
            return false;
        }
        queue.chunk = target;
        true
    }

    pub(crate) fn transfer(&self, chunk: ChunkPos) -> Option<mpsc::Receiver<ChunkPos>> {
        self.0.queue.lock().unwrap().transfer(chunk)
    }
}

impl Drop for DetachedEntity {
    fn drop(&mut self) {
        let mut queue = self.0.queue.lock().unwrap();
        queue.detached = false;
        queue.arrival = None;
        queue.refresh();
    }
}

impl EntityHandle {
    pub fn id(&self) -> EntityId {
        self.id
    }

    pub fn chunk(&self) -> ChunkPos {
        self.queue.lock().unwrap().chunk
    }

    /// Chunk used for plugin ownership checks. The scheduler retains a
    /// source hold while a respawn is in flight, even without a player.
    pub fn attached_chunk(&self) -> Option<ChunkPos> {
        let queue = self.queue.lock().unwrap();
        (!queue.detached).then_some(queue.chunk)
    }

    /// Serialize a short owner-side commit against transfer, detachment and
    /// retirement requests. The closure must not reenter the scheduler, call
    /// listeners or use this handle while the entity queue is locked.
    pub(crate) fn while_attached<T>(
        &self,
        chunk: ChunkPos,
        commit: impl FnOnce() -> T,
    ) -> Option<T> {
        let queue = self.queue.lock().unwrap();
        (!queue.detached && queue.action == EntityAction::Stay && queue.chunk == chunk).then(commit)
    }

    /// Called on the source owner between entity dispatches.
    pub(crate) fn detach(&self) -> Option<DetachedEntity> {
        let mut queue = self.queue.lock().unwrap();
        if queue.detached
            || queue.action != EntityAction::Stay
            || queue.executing.is_some()
            || queue.arrival.is_some()
        {
            return None;
        }
        queue.detached = true;
        queue.refresh();
        Some(DetachedEntity(self.clone()))
    }

    pub fn current_tick(&self) -> i64 {
        self.queue.lock().unwrap().tick
    }

    /// Cancelled entries occupy a slot through their deadline. A running
    /// repeater retains its slot while the callback is outside the lock.
    pub fn pending(&self) -> usize {
        self.queue.lock().unwrap().pending
    }

    pub fn is_retired(&self) -> bool {
        self.queue.lock().unwrap().action == EntityAction::Retire
    }

    /// The login can already have left the roster while the last owner
    /// invokes callbacks for this exact dispatcher.
    pub fn owns_retirement(&self) -> bool {
        let queue = self.queue.lock().unwrap();
        queue.action == EntityAction::Retire && queue.local_tick().is_some()
    }

    /// A move takes effect on owner release. Reject a second pending move.
    pub fn request_move(&self, chunk: ChunkPos) -> bool {
        let mut queue = self.queue.lock().unwrap();
        if queue.detached || queue.action != EntityAction::Stay || queue.arrival.is_some() {
            return false;
        }
        if chunk != queue.chunk {
            queue.action = EntityAction::Move(chunk);
            queue.refresh();
        }
        true
    }

    /// A live connection resumes after its first destination entity phase.
    pub(crate) fn move_player(&self, target: ChunkPos) -> Option<mpsc::Receiver<ChunkPos>> {
        let mut queue = self.queue.lock().unwrap();
        if queue.detached {
            return None;
        }
        queue.transfer(target)
    }

    /// Stop accepting work immediately. Inside this entity's callback,
    /// retirement drains its peers synchronously, as in EntityScheduler.retire.
    /// Other threads leave delivery to the owner.
    pub fn request_retire(&self) -> bool {
        let mut queue = self.queue.lock().unwrap();
        if queue.action == EntityAction::Retire {
            return false;
        }
        queue.action = EntityAction::Retire;
        queue.refresh();
        if queue.local_tick().is_some() {
            let tasks = queue.drain();
            drop(queue);
            retire(tasks);
        }
        true
    }

    pub fn add(
        &self,
        delay: i64,
        period: Option<i64>,
        mut callback: impl FnMut(&TaskHandle, EntityTick) + Send + 'static,
        mut retired: Option<RetiredCallback>,
    ) -> Result<TaskHandle, ScheduleError> {
        validate_timing(delay, period)?;
        let task = Task::new(
            period,
            Box::new(move |handle, event| match event {
                Event::Run(tick) => callback(handle, tick),
                Event::Retired => {
                    if let Some(callback) = retired.take() {
                        callback();
                    }
                }
            }),
        );
        let mut queue = self.queue.lock().unwrap();
        if queue.action == EntityAction::Retire {
            return Err(ScheduleError::Stopped);
        }
        if queue.pending >= self.limit {
            return Err(ScheduleError::QueueFull);
        }
        let handle = task.handle();
        queue.push(delay, task);
        queue.pending += 1;
        Ok(handle)
    }

    /// Folia's execute clamps even negative delays to the next tick.
    pub fn execute(
        &self,
        delay: i64,
        mut callback: impl FnMut(EntityTick) + Send + 'static,
        retired: Option<RetiredCallback>,
    ) -> bool {
        self.add(delay.max(1), None, move |_, tick| callback(tick), retired)
            .is_ok()
    }

    /// Execute inline when this worker is currently dispatching the entity.
    /// Outside that context the next owner tick is the first safe opportunity.
    pub fn schedule_or_execute(
        &self,
        mut callback: impl FnMut(EntityTick) + Send + 'static,
    ) -> Result<Option<TaskHandle>, ScheduleError> {
        let queue = self.queue.lock().unwrap();
        if queue.action == EntityAction::Retire {
            return Err(ScheduleError::Stopped);
        }
        let local = queue
            .local_tick()
            .filter(|_| queue.action == EntityAction::Stay);
        drop(queue);
        if let Some(tick) = local {
            callback(tick);
            Ok(None)
        } else {
            self.add(1, None, move |_, tick| callback(tick), None)
                .map(Some)
        }
    }
}

fn retire(tasks: VecDeque<Task>) {
    for task in tasks {
        task.run_retired(Event::Retired);
    }
}

/// The unique dispatcher travels between region workers. Dropping it cancels
/// pending work on shutdown without simulating removal on an arbitrary thread.
pub struct EntityQueue {
    handle: EntityHandle,
}

impl EntityQueue {
    pub fn new(id: EntityId, chunk: ChunkPos, limit: usize) -> Self {
        Self {
            handle: EntityHandle {
                id,
                limit,
                queue: Arc::new(Mutex::new(Queue {
                    chunk,
                    action: EntityAction::Stay,
                    detached: false,
                    arrival: None,
                    tick: 0,
                    active: false,
                    registration: None,
                    executing: None,
                    pending: 0,
                    ready: VecDeque::new(),
                    delayed: BTreeMap::new(),
                    order: DeadlineOrder::default(),
                })),
            },
        }
    }

    pub fn handle(&self) -> EntityHandle {
        self.handle.clone()
    }

    pub(crate) fn register_to(&self, list: &EntityTickList) {
        let mut queue = self.handle.queue.lock().unwrap();
        if queue
            .registration
            .as_ref()
            .is_some_and(|(_, active)| active.same(list))
        {
            return;
        }
        queue.unregister();
        queue.registration = Some((self.id(), list.clone()));
        queue.refresh();
    }

    pub fn id(&self) -> EntityId {
        self.handle.id()
    }

    pub fn chunk(&self) -> ChunkPos {
        self.handle.chunk()
    }

    /// Commit a move at owner release. A concurrent retirement request
    /// remains pending for the destination.
    pub fn relocate(&mut self, chunk: ChunkPos) {
        let mut queue = self.handle.queue.lock().unwrap();
        queue.chunk = chunk;
        if matches!(queue.action, EntityAction::Move(_)) {
            queue.action = EntityAction::Stay;
            queue.refresh();
            // A detached dispatcher cannot run tasks until the connection
            // accepts this placement and restores the player.
            if queue.detached
                && let Some(send) = queue.arrival.take()
            {
                let _ = send.send(chunk);
            }
        }
    }

    /// Run after location tasks even when game elements are frozen. The caller
    /// applies moves and removals only after this method returns.
    pub fn run_due(&mut self, region: Tick) -> EntityAction {
        let tick = {
            let mut queue = self.handle.queue.lock().unwrap();
            if queue.action == EntityAction::Stay {
                if queue.detached || !queue.active {
                    return EntityAction::Stay;
                }
                // Canvas unregisters on the first empty tick after the last task.
                queue.active = queue.pending > 0 || queue.arrival.is_some();
                if !queue.active {
                    queue.refresh();
                }
                queue.tick = queue.tick.wrapping_add(1);
                let number = queue.tick;
                if let Some(mut due) = queue.delayed.remove(&number) {
                    queue.order.remove_key(number);
                    queue.ready.append(&mut due);
                }
            }
            EntityTick {
                id: self.id(),
                chunk: queue.chunk,
                number: queue.tick,
                region,
            }
        };
        loop {
            let task = {
                let mut queue = self.handle.queue.lock().unwrap();
                let action = queue.action;
                if action != EntityAction::Stay || queue.ready.is_empty() {
                    if action == EntityAction::Retire {
                        queue.executing = Some((thread::current().id(), tick));
                        let tasks = queue.drain();
                        drop(queue);
                        retire(tasks);
                        self.handle.queue.lock().unwrap().executing = None;
                    } else {
                        queue.executing = None;
                        if action == EntityAction::Stay
                            && let Some(send) = queue.arrival.take()
                        {
                            let _ = send.send(tick.chunk);
                        }
                    }
                    return action;
                }
                queue.executing = Some((thread::current().id(), tick));
                let task = queue.ready.pop_front().unwrap();
                if !task.is_repeating() {
                    queue.pending -= 1;
                }
                task
            };
            let delay = task.run(Event::Run(tick), ExecutionState::Cancelled);
            if task.is_repeating() {
                let mut queue = self.handle.queue.lock().unwrap();
                if queue.action != EntityAction::Retire {
                    if let Some(delay) = delay {
                        queue.push(delay, task);
                    } else {
                        queue.pending -= 1;
                    }
                }
            }
        }
    }
}

impl Drop for EntityQueue {
    fn drop(&mut self) {
        let mut queue = self.handle.queue.lock().unwrap();
        queue.unregister();
        let tasks = queue.drain();
        drop(queue);
        drop(tasks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::CancelledState;
    use crate::tick::TickStart;
    use std::sync::mpsc;
    use std::time::Duration;

    const A: ChunkPos = ChunkPos::new(0, 0);
    const B: ChunkPos = ChunkPos::new(96, 0);

    fn frozen(region: u64, number: i64) -> Tick {
        Tick {
            lateness_ns: 0,
            region,
            number,
            runs_game_elements: false,
            sprinting: false,
            start: TickStart {
                interval_ns: 50_000_000,
                broadcast: false,
                overload_ns: None,
            },
        }
    }

    #[test]
    fn detached_scheduler_preserves_deadlines_across_owner_transfer_with_a_full_queue() {
        let mut queue = EntityQueue::new(42, A, 1);
        let entity = queue.handle();
        let (send, events) = mpsc::channel();
        assert!(entity.execute(
            2,
            move |tick| send.send((tick.chunk, tick.number)).unwrap(),
            None
        ));
        assert_eq!(queue.run_due(frozen(1, 1)), EntityAction::Stay);
        let detached = entity.detach().unwrap();
        assert!(entity.attached_chunk().is_none());
        assert!(entity.detach().is_none());
        assert!(!entity.request_move(B));
        assert_eq!(detached.transfer(A).unwrap().recv().unwrap(), A);
        for n in 2..7 {
            assert_eq!(queue.run_due(frozen(1, n)), EntityAction::Stay);
        }
        let arrived = detached.transfer(B).unwrap();
        assert_eq!(queue.run_due(frozen(1, 7)), EntityAction::Move(B));
        assert!(arrived.try_recv().is_err());
        queue.relocate(B);
        assert_eq!(arrived.recv().unwrap(), B);
        assert_eq!(queue.run_due(frozen(2, 81)), EntityAction::Stay);
        assert_eq!(entity.current_tick(), 1);
        assert!(events.try_recv().is_err());
        drop(detached);
        assert_eq!(entity.attached_chunk(), Some(B));
        assert_eq!(queue.run_due(frozen(2, 82)), EntityAction::Stay);
        assert_eq!(events.recv().unwrap(), (B, 2));
    }

    #[test]
    fn retirement_while_detached_cancels_placement_and_runs_retired_once() {
        let mut queue = EntityQueue::new(43, A, 1);
        let entity = queue.handle();
        let detached = entity.detach().unwrap();
        let (send, events) = mpsc::channel();
        assert!(entity.execute(
            1,
            |_| panic!("unexpected live callback"),
            Some(Box::new(move || send.send(()).unwrap()))
        ));
        let arrived = detached.transfer(B).unwrap();
        assert!(entity.request_retire());
        assert_eq!(queue.run_due(frozen(1, 1)), EntityAction::Retire);
        assert!(arrived.recv().is_err());
        assert!(detached.transfer(B).is_none());
        drop(detached);
        assert!(entity.is_retired());
        assert_eq!(events.try_iter().count(), 1);
    }

    #[test]
    fn interrupted_peers_precede_new_deadlines_on_the_destination() {
        let mut queue = EntityQueue::new(8, A, 3);
        let entity = queue.handle();
        let (send, receive) = mpsc::channel();
        let moving = entity.clone();
        assert!(entity.execute(
            0,
            move |_| {
                moving.request_move(A);
            },
            None
        ));
        for delay in [1, 2] {
            let send = send.clone();
            assert!(entity.execute(
                delay,
                move |tick| {
                    send.send((delay, tick.id, tick.chunk, tick.number, tick.region.region))
                        .unwrap();
                },
                None
            ));
        }
        assert!(entity.request_move(B));
        assert!(!entity.request_move(A));
        assert_eq!(queue.run_due(frozen(3, 100)), EntityAction::Move(B));
        assert_eq!(entity.current_tick(), 0);
        queue.relocate(B);
        assert_eq!(queue.run_due(frozen(4, 1)), EntityAction::Move(A));
        assert_eq!(entity.current_tick(), 1);
        assert!(receive.try_recv().is_err());
        queue.relocate(A);
        assert_eq!(queue.run_due(frozen(3, 105)), EntityAction::Stay);
        assert_eq!(
            receive.try_iter().collect::<Vec<_>>(),
            [(1, 8, A, 2, 3), (2, 8, A, 2, 3)]
        );
        assert_eq!(entity.pending(), 0);
        for number in 106..115 {
            queue.run_due(frozen(3, number));
        }
        assert_eq!(entity.current_tick(), 3);
        let next = entity.schedule_or_execute(|_| {}).unwrap().unwrap();
        queue.run_due(frozen(3, 115));
        assert_eq!(next.execution_state(), ExecutionState::Finished);
        assert_eq!(entity.current_tick(), 4);
    }

    #[test]
    fn an_external_removal_runs_retire_callbacks_on_the_owner() {
        let mut queue = EntityQueue::new(1, A, 2);
        let entity = queue.handle();
        let (started, entered) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let (send, receive) = mpsc::channel();
        let timeout = Duration::from_secs(5);
        let running = entity
            .add(
                1,
                Some(1),
                move |_, _| {
                    started.send(thread::current().id()).unwrap();
                    wait.recv_timeout(timeout).unwrap();
                },
                None,
            )
            .unwrap();
        let external = entity.clone();
        let peer = entity
            .add(
                1,
                None,
                |_, _| {},
                Some(Box::new(move || {
                    send.send((thread::current().id(), external.pending()))
                        .unwrap();
                })),
            )
            .unwrap();
        let owner = thread::scope(|scope| {
            let worker = scope.spawn(|| queue.run_due(frozen(3, 1)));
            let owner = entered.recv_timeout(timeout).unwrap();
            assert!(entity.request_retire());
            assert!(!entity.request_retire());
            assert!(!entity.request_move(B));
            assert!(!entity.execute(1, |_| {}, None));
            assert!(receive.try_recv().is_err());
            resume.send(()).unwrap();
            assert_eq!(worker.join().unwrap(), EntityAction::Retire);
            owner
        });
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), [(owner, 0)]);
        assert_eq!(running.execution_state(), ExecutionState::Cancelled);
        assert_eq!(peer.cancel(), CancelledState::CancelledAlready);
        assert_eq!(
            entity.add(1, None, |_, _| {}, None).err(),
            Some(ScheduleError::Stopped)
        );
    }

    #[test]
    fn cancelling_releases_both_callbacks_but_keeps_the_slot_until_due() {
        let mut queue = EntityQueue::new(1, A, 1);
        let entity = queue.handle();
        let (send, receive) = mpsc::channel::<()>();
        let run = send.clone();
        let task = entity
            .add(
                2,
                Some(1),
                move |_, _| run.send(()).unwrap(),
                Some(Box::new(move || send.send(()).unwrap())),
            )
            .unwrap();
        assert_eq!(
            entity.add(0, None, |_, _| {}, None).err(),
            Some(ScheduleError::InvalidDelay)
        );
        assert_eq!(
            entity.add(1, Some(-1), |_, _| {}, None).err(),
            Some(ScheduleError::InvalidPeriod)
        );
        assert_eq!(task.cancel(), CancelledState::CancelledByCaller);
        assert_eq!(receive.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        queue.run_due(frozen(3, 1));
        assert_eq!(
            entity.add(1, None, |_, _| {}, None).err(),
            Some(ScheduleError::QueueFull)
        );
        queue.run_due(frozen(3, 2));
        assert_eq!(entity.pending(), 0);
        assert!(entity.execute(-1, |_| {}, None));
    }

    #[test]
    fn retiring_inside_a_callback_is_synchronous_and_panics_are_isolated() {
        let mut queue = EntityQueue::new(1, A, 4);
        let entity = queue.handle();
        let (send, receive) = mpsc::channel();
        let stop = send.clone();
        let local = entity.clone();
        let remove = entity
            .add(
                1,
                None,
                move |_, _| {
                    local.request_retire();
                    stop.send("returned").unwrap();
                },
                None,
            )
            .unwrap();
        let broken = entity
            .add(1, None, |_, _| {}, Some(Box::new(|| panic!("retired"))))
            .unwrap();
        let due = send.clone();
        assert!(entity.execute(1, |_| {}, Some(Box::new(move || due.send("due").unwrap()))));
        assert!(entity.execute(
            2,
            |_| {},
            Some(Box::new(move || send.send("later").unwrap()))
        ));
        assert_eq!(queue.run_due(frozen(3, 1)), EntityAction::Retire);
        assert_eq!(
            receive.try_iter().collect::<Vec<_>>(),
            ["due", "later", "returned"]
        );
        assert_eq!(remove.execution_state(), ExecutionState::Finished);
        assert_eq!(broken.execution_state(), ExecutionState::Cancelled);
    }

    #[test]
    fn shutdown_breaks_capture_cycles_without_invoking_retirement() {
        let queue = EntityQueue::new(1, A, 1);
        let entity = queue.handle();
        let captured = entity.clone();
        let (send, receive) = mpsc::channel();
        let task = entity
            .add(
                5,
                None,
                move |_, _| {
                    captured.request_move(B);
                },
                Some(Box::new(move || send.send(()).unwrap())),
            )
            .unwrap();
        drop(queue);
        assert_eq!(task.execution_state(), ExecutionState::Cancelled);
        assert!(entity.is_retired());
        assert_eq!(receive.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
