use super::*;
use crate::entity::EntityHandle;
use crate::queue::{Priority, QueueTask};
use std::sync::{Arc, Weak, mpsc};

pub(in crate::scheduler) struct OwnerCompletion {
    world: Weak<TickWorld>,
    chunk: ChunkPos,
    release: Option<mpsc::Sender<(ChunkPos, Option<loads::LoadTicket>)>>,
    origin: ChunkPos,
}

impl OwnerCompletion {
    pub(in crate::scheduler) fn deliver(
        mut self,
        priority: Priority,
        callback: impl FnOnce(RegionDataMut<'_>) + Send + 'static,
    ) {
        let Some(world) = self.world.upgrade() else {
            return;
        };
        let mut batch = world.lock();
        if !batch.stopped {
            batch
                .world
                .submit_work(self.chunk, QueueKind::Chunk, priority, callback, None);
            // The queued task now owns the reservation.
            self.release = None;
            world.changed.notify_all();
        }
    }
}

impl Drop for OwnerCompletion {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send((self.origin, None));
        }
    }
}

mod columns;
mod handoff;
mod regions;

impl TickWorld {
    pub fn state(&self, id: RegionId) -> RegionState {
        self.lock().world.regions.state(id)
    }

    pub fn owner(&self, chunk: ChunkPos) -> Option<RegionId> {
        self.lock().world.regions.owner(chunk)
    }

    /// Keep holder status and ownership stable during a cross-level terrain
    /// publication. The callback must try-lock region data and must not
    /// dispatch work or call back into this scheduler.
    pub(crate) fn try_with_resident_columns<T>(
        &self,
        center: ChunkPos,
        columns: impl Iterator<Item = ChunkPos>,
        visit: impl FnOnce(RegionId) -> T,
    ) -> std::io::Result<Option<T>> {
        let batch = self
            .batch
            .try_lock()
            .map_err(|_| std::io::ErrorKind::WouldBlock)?;
        if batch.stopped {
            return Ok(None);
        }
        let world = &batch.world;
        let Some(owner) = world.regions.owner(center) else {
            return Ok(None);
        };
        if !columns.into_iter().chain([center]).all(|pos| {
            world.regions.owner(pos) == Some(owner)
                && world.chunk_state(pos).is_some_and(|state| {
                    !state.unloading
                        && state.level <= crate::ticket::FULL_CHUNK_LEVEL
                        && state.status != crate::ticket::FullChunkStatus::Inaccessible
                        && state.pending != crate::ticket::FullChunkStatus::Inaccessible
                })
        }) {
            return Ok(None);
        }
        Ok(Some(visit(owner)))
    }

    /// Include player handles attached while the region is ticking. They
    /// wait for release in a separate queue from the claimed handle.
    pub(crate) fn has_players(&self, id: RegionId) -> bool {
        let batch = self.lock();
        let world = &batch.world;
        if let Some(active) = world.in_flight.get(&id) {
            active.players != 0 || active.entities.players != 0
        } else {
            world
                .handles
                .get(&id)
                .is_some_and(|h| h.entities.players != 0)
        }
    }

    pub fn stats(&self) -> RuntimeStats {
        self.lock().stats
    }

    pub fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    /// Stop dispatching new ticks. Already claimed ticks finish on their owners.
    pub fn request_stop(&self) {
        self.batch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stop(Ok(()));
        self.changed.notify_all();
    }

    pub fn control(&self, chunk: ChunkPos) -> Option<TickSender> {
        let batch = self.lock();
        if batch.stopped {
            return None;
        }
        batch.world.control(chunk)
    }

    /// Live tick rate and frozen flag for the current owner of this chunk.
    /// The owner's last applied state remains visible during a tick.
    pub fn ticking_state(&self, chunk: ChunkPos) -> Option<(TickRate, bool)> {
        let batch = self.batch.lock().ok()?;
        if batch.stopped {
            return None;
        }
        let owner = batch.world.control(chunk)?;
        Some((batch.world.rate, owner.is_frozen()))
    }

    /// Five-second region display data, including a currently running tick.
    /// Resolve the chunk on each refresh so transfers and splits take effect.
    pub fn region_metrics(&self, chunk: ChunkPos) -> Option<RegionMetrics> {
        self.report_for_owner(
            |regions| regions.owner(chunk),
            crate::tick::TickWindow::FiveSeconds,
        )
    }

    /// Only persistent executors have a global tick.
    pub fn global_control(&self) -> Option<TickSender> {
        let (_, control) = self.global.as_ref()?;
        (!self.is_stopped()).then(|| control.clone())
    }

    pub fn ticket_level(&self, chunk: ChunkPos) -> u8 {
        self.lock().world.ticket_level(chunk)
    }

    fn edit<T>(
        &self,
        update: impl FnOnce(&mut Scheduler) -> Result<T, RegionError>,
    ) -> Result<T, RegionError> {
        let mut batch = self.lock();
        if batch.stopped {
            return Err(RegionError::Stopped);
        }
        let result = update(&mut batch.world);
        drop(batch);
        self.changed.notify_all();
        result
    }

    /// Existing deadlines remain valid. Ticks claimed after this update use
    /// the new rate when calculating the following deadline.
    pub fn set_rate(&self, rate: TickRate) -> Result<(), RegionError> {
        self.edit(|world| {
            world.set_rate(rate);
            Ok(())
        })
    }

    pub fn load(&self, chunk: ChunkPos) -> Result<RegionId, RegionError> {
        self.edit(|world| world.load(chunk))
    }

    pub fn unload(&self, chunk: ChunkPos) -> Result<(), RegionError> {
        self.edit(|world| world.unload(chunk))
    }

    pub fn add_ticket(
        &self,
        chunk: ChunkPos,
        id: u32,
        level: u8,
        timeout: u64,
    ) -> Result<bool, RegionError> {
        self.edit(|world| Ok(world.add_ticket(chunk, id, level, timeout)))
    }

    /// Mark a synchronously installed column ready while its region is claimed.
    pub(crate) fn install_full(&self, pos: ChunkPos) -> bool {
        self.edit(|world| Ok(world.owns(pos) && world.holders.install_full(pos))).unwrap_or(false)
    }

    /// Apply a plugin's ticket removal and publish the target's new residency
    /// before returning to the plugin. The normal owner pass retires its data.
    pub(crate) fn release_plugin_ticket(&self, pos: ChunkPos, id: u32, level: u8) {
        let _ = self.edit(|world| {
            if world.owns(pos) && world.tickets.remove_immediate(pos, id.into(), level) {
                world.propagate();
                world.holders.process_status_where(|chunk| chunk == pos);
            }
            Ok(())
        });
    }

    pub fn remove_ticket(&self, chunk: ChunkPos, id: u32, level: u8) -> Result<bool, RegionError> {
        self.edit(|world| Ok(world.remove_ticket(chunk, id, level)))
    }

    /// Install a column batch in one propagation pass. Removing the
    /// batch retains the same one-tick grace as an individual ticket.
    pub(crate) fn column_tickets(
        &self,
        id: u32,
        columns: &[(ChunkPos, u8)],
        add: bool,
    ) -> Result<(), RegionError> {
        self.edit(|world| {
            for (index, &(pos, level)) in columns.iter().enumerate() {
                if !add {
                    world.remove_ticket(pos, id, level);
                } else if !world.tickets.add(pos, id.into(), level, 0) {
                    for &(previous, level) in &columns[..index] {
                        world.tickets.remove_immediate(previous, id.into(), level);
                    }
                    return Err(RegionError::DuplicateChunk(pos));
                }
            }
            if add {
                world.propagate();
            }
            Ok(())
        })
    }

    /// Check the ticket ceiling, actual promotion and any pending demotion
    /// under one topology lock. A section buffer alone never grants access.
    pub(crate) fn owns_columns(&self, mut columns: impl Iterator<Item = (ChunkPos, u8)>) -> bool {
        let state = self.lock();
        !state.stopped
            && columns.all(|(pos, level)| {
                let required = crate::ticket::full_status(level) as usize;
                state.world.owns(pos)
                    && state.world.chunk_state(pos).is_some_and(|s| {
                        !s.unloading
                            && s.level <= level
                            && s.status as usize >= required
                            && s.pending as usize >= required
                    })
            })
    }

    pub(crate) fn owns_full_columns(&self, columns: impl Iterator<Item = ChunkPos>) -> bool {
        self.owns_columns(columns.map(|pos| (pos, crate::ticket::FULL_CHUNK_LEVEL)))
    }

    pub(crate) fn owns_portal_columns(&self, columns: &[(ChunkPos, u8)]) -> bool {
        self.owns_columns(columns.iter().copied())
    }

    /// On-owner submissions use the current location scheduler clock. Other
    /// threads post a normal tick task to install the deadline on the owner.
    /// Both stages share a single location slot. A rejected callback drops unlocked.
    pub fn schedule(
        &self,
        chunk: ChunkPos,
        delay: i64,
        period: Option<i64>,
        callback: impl FnMut(&TaskHandle, Tick) + Send + 'static,
    ) -> Result<TaskHandle, ScheduleError> {
        validate_timing(delay, period)?;
        let mut batch = self.lock();
        if batch.stopped {
            return Err(ScheduleError::Stopped);
        }
        if batch.world.pending_tasks >= self.queue_limit {
            return Err(ScheduleError::QueueFull);
        }
        let task = ScheduledTask::new(period, Box::new(callback));
        let handle = task.handle();
        let world = &mut batch.world;
        let origin = world.regions.section_origin(chunk);
        world.pending_tasks += 1;
        if world.owns(chunk) {
            world.install_location(origin, delay, task);
        } else {
            world.hold(origin, chunks::QUEUE_HOLD);
            let id = world.regions.owner(origin).unwrap();
            world.region_queue(id).push_scoped(
                chunk,
                QueueKind::Tick,
                Priority::Normal,
                move |scope| {
                    let scope = scope.expect("location task runs on its owner");
                    scope.live.deliver_location(origin, delay, task);
                },
                || {},
            );
            world.enqueue(id);
        }
        drop(batch);
        self.changed.notify_all();
        Ok(handle)
    }

    fn deliver_location(&self, origin: ChunkPos, delay: i64, task: ScheduledTask<Tick>) {
        let mut batch = self.lock();
        let world = &mut batch.world;
        debug_assert!(world.owns(origin));
        // FoliaRegionScheduler.queueTask skips tasks cancelled before
        // delivery. Otherwise transfer the hold before releasing the queue.
        if task.handle().is_cancelled() {
            world.pending_tasks -= 1;
        } else {
            world.install_location(origin, delay, task);
        }
        world.unhold(origin, chunks::QUEUE_HOLD);
    }

    pub fn schedule_global(
        &self,
        delay: i64,
        period: Option<i64>,
        callback: impl FnMut(&TaskHandle, GlobalTick) + Send + 'static,
    ) -> Result<TaskHandle, ScheduleError> {
        validate_timing(delay, period)?;
        let (queue, _) = self.global.as_ref().ok_or(ScheduleError::Stopped)?;
        if self.is_stopped() {
            return Err(ScheduleError::Stopped);
        }
        queue.add(delay, period, callback)
    }
}

impl Scheduler {
    fn owns(&self, chunk: ChunkPos) -> bool {
        self.regions
            .owner(chunk)
            .and_then(|id| self.in_flight.get(&id))
            .is_some_and(|claim| claim.thread == Some(thread::current().id()))
    }
}

impl TickWorld {
    /// A claim covers every owned section, including buffer sections, and
    /// remains stable until this worker returns to the dispatcher.
    pub fn owns(&self, chunk: ChunkPos) -> bool {
        if self.owns_tick_column(chunk) {
            return true;
        }
        let batch = self.lock();
        if let Some(id) = batch.shutdown_owner() {
            return batch.world.regions.owner(chunk) == Some(id);
        }
        batch.world.owns(chunk)
    }

    /// TickThread.isTickThreadFor checks each intersected region section,
    /// including empty buffers. Compare under one topology snapshot.
    pub fn owns_area(&self, min: ChunkPos, max: ChunkPos) -> bool {
        let state = self.lock();
        let world = &state.world;
        let shift = world.regions.section_shift();
        let xs = (min.x >> shift)..=(max.x >> shift);
        let mut zs = (min.z >> shift)..=(max.z >> shift);
        if let Some(id) = state.shutdown_owner() {
            return zs.all(|z| {
                xs.clone()
                    .all(|x| world.regions.owner(ChunkPos::new(x << shift, z << shift)) == Some(id))
            });
        }
        if xs.is_empty() || zs.is_empty() {
            // Canvas checks for a tick thread before scanning an empty range.
            return world
                .in_flight
                .values()
                .any(|claim| claim.thread == Some(thread::current().id()));
        }
        zs.all(|z| {
            xs.clone()
                .all(|x| world.owns(ChunkPos::new(x << shift, z << shift)))
        })
    }

    pub(crate) fn owns_teleport_area(&self, center: ChunkPos) -> bool {
        self.owns_area(
            ChunkPos::new(center.x - 8, center.z - 8),
            ChunkPos::new(center.x + 8, center.z + 8),
        )
    }

    /// A synchronous caller must never wait for another region from a tick owner.
    pub(crate) fn on_tick_owner(&self) -> bool {
        self.owns_global()
            || self
                .lock()
                .world
                .in_flight
                .values()
                .any(|claim| claim.thread == Some(thread::current().id()))
    }

    pub(crate) fn reserve_entity_destination(
        &self,
        chunk: ChunkPos,
    ) -> std::io::Result<Option<super::EntityDestination<'_>>> {
        use std::io::{Error, ErrorKind};
        let mut batch = self.lock();
        let world = &batch.world;
        let id = world.regions.owner(chunk).filter(|_| {
            world.chunk_state(chunk).is_some_and(|state| !state.unloading && state.status == crate::ticket::FullChunkStatus::EntityTicking)
        }).ok_or_else(|| Error::other("Entity data position is outside the ticking region"))?;
        if batch.shutdown_owner() == Some(id) || world.owns(chunk) {
            return Ok(None);
        }
        if batch.stopped || world.regions.state(id) != RegionState::Ready {
            return Err(ErrorKind::WouldBlock.into());
        }
        let handle = batch.claim_region(id);
        batch.world.in_flight.get_mut(&id).unwrap().thread = None;
        Ok(Some(super::EntityDestination { world: self, handle: Some(handle) }))
    }

    pub fn chunk_state(&self, chunk: ChunkPos) -> Option<ChunkState> {
        self.lock().world.chunk_state(chunk)
    }

    pub fn spawn_entity(
        &self,
        chunk: ChunkPos,
        capacity: NonZeroUsize,
    ) -> Result<EntityHandle, RegionError> {
        self.edit(|world| Ok(world.spawn_entity(chunk, capacity)))
    }

    pub(crate) fn spawn_player(
        &self,
        chunk: ChunkPos,
        capacity: NonZeroUsize,
    ) -> Result<(EntityHandle, std::sync::Arc<RegionSamples>), RegionError> {
        let samples = std::sync::Arc::<RegionSamples>::default();
        self.edit(|world| {
            Ok((
                world.spawn_at(chunk, capacity, Some(samples.clone())),
                samples,
            ))
        })
    }

    /// Deliver a readiness result on the chunk owner. The load and queued
    /// completion share a single admission slot until the callback finishes.
    pub fn schedule_chunk(
        &self,
        chunk: ChunkPos,
        target: ChunkTarget,
        add_ticket: bool,
        priority: Priority,
        callback: impl FnOnce(Option<ChunkState>) + Send + 'static,
    ) -> Result<(), ScheduleError> {
        let mut batch = self.admit_work()?;
        batch
            .world
            .schedule_chunk(chunk, target, add_ticket, priority, callback);
        drop(batch);
        self.changed.notify_all();
        Ok(())
    }

    pub(in crate::scheduler) fn reserve_owner_completion(
        self: &Arc<Self>,
        chunk: ChunkPos,
    ) -> Result<OwnerCompletion, ScheduleError> {
        let mut batch = self.admit_work()?;
        batch.world.reserve_work(chunk);
        let completion = OwnerCompletion {
            world: Arc::downgrade(self),
            chunk,
            release: Some(batch.world.work.release.clone()),
            origin: batch.world.regions.section_origin(chunk),
        };
        drop(batch);
        self.changed.notify_all();
        Ok(completion)
    }

    fn admit_work(&self) -> Result<MutexGuard<'_, Batch>, ScheduleError> {
        let mut batch = self.lock();
        if batch.stopped {
            return Err(ScheduleError::Stopped);
        }
        batch.world.drain_work_releases();
        if batch.world.work.pending >= self.queue_limit {
            return Err(ScheduleError::QueueFull);
        }
        Ok(batch)
    }

    pub fn queue_task(
        &self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce() + Send + 'static,
    ) -> Result<QueueTask, ScheduleError> {
        self.queue_task_with_data(chunk, kind, priority, move |_| callback())
    }

    /// Run a one-shot job with the same region data as the tick visitor.
    /// The view cannot escape the callback or overlap a simultaneous tick.
    pub fn queue_task_with_data(
        &self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce(RegionDataMut<'_>) + Send + 'static,
    ) -> Result<QueueTask, ScheduleError> {
        let mut batch = self.admit_work()?;
        let task = batch
            .world
            .queue_task_with_data(chunk, kind, priority, callback);
        drop(batch);
        self.changed.notify_all();
        Ok(task)
    }

    /// Run synchronously only on the current owner. Off-owner calls acquire
    /// a section ticket and return a cancellable task.
    pub fn queue_or_execute(
        &self,
        chunk: ChunkPos,
        priority: Priority,
        callback: impl FnOnce() + Send + 'static,
    ) -> Result<Option<QueueTask>, ScheduleError> {
        if self.is_stopped() {
            return Err(ScheduleError::Stopped);
        }
        if self.owns(chunk) {
            callback();
            Ok(None)
        } else {
            self.queue_task(chunk, QueueKind::Tick, priority, callback)
                .map(Some)
        }
    }

    /// Chunk work that is safe on any owner, including the global worker.
    /// This is distinct from delayed tasks bound to the global tick counter.
    pub fn queue_world_task(
        &self,
        callback: impl FnOnce() + Send + 'static,
    ) -> Result<(), ScheduleError> {
        let mut batch = self.lock();
        if batch.stopped {
            return Err(ScheduleError::Stopped);
        }
        if batch.world.work.world.len() >= self.queue_limit {
            return Err(ScheduleError::QueueFull);
        }
        batch.world.work.world.push_back(Box::new(callback));
        drop(batch);
        self.changed.notify_all();
        Ok(())
    }
}
