//! Live region identities are never retargeted to a successor when a
//! region retires. A copied snapshot leaves the dispatcher unlocked before
//! a plugin enumerates regions, calls the scheduler or runs a callback.
use super::*;
use crate::canvas_runtime::threadedregions::world::RegionTaskDepths;
use crate::region::ChunkBounds;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};

pub(crate) struct SaveAllTicket {
    live: Arc<TickWorld>,
    id: RegionId,
    ready: Receiver<()>,
}

impl SaveAllTicket {
    /// Retirement ends the tick wait. The caller still checkpoints the dimension.
    pub(crate) fn wait(&self) -> std::io::Result<bool> {
        loop {
            let ready = self.ready.recv_timeout(Duration::from_millis(250));
            if self.live.is_stopped() {
                return Err(std::io::Error::other("region save after server shutdown"));
            }
            match ready {
                Ok(()) => return Ok(true),
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Drop for SaveAllTicket {
    fn drop(&mut self) {
        let mut batch = self.live.batch.lock().unwrap_or_else(|e| e.into_inner());
        batch.world.save_tickets.remove(&self.id);
        batch.saving_regions.remove(&self.id);
    }
}

impl Batch {
    pub(super) fn shutdown_owner(&self) -> Option<RegionId> {
        let (owner, region) = self.shutdown_region?;
        (owner == thread::current().id()).then_some(region)
    }
}

impl TickWorld {
    pub fn in_shutdown_region(&self) -> bool {
        self.lock().shutdown_owner().is_some()
    }

    /// Run on the shutdown caller, never a worker. The region is stable
    /// after executor join and the callback may re-enter the normal read
    /// APIs, so release the dispatcher mutex before invoking it.
    pub fn with_shutdown_region(&self, region: RegionId, visit: impl FnOnce()) -> bool {
        struct Reset<'a>(&'a TickWorld);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.lock().shutdown_region = None;
            }
        }

        if !self.claim_shutdown_region(region) {
            return false;
        }
        let _reset = Reset(self);
        TickGuard::with_shutdown_scope(false, visit);
        true
    }

    fn claim_shutdown_region(&self, region: RegionId) -> bool {
        let mut batch = self.lock();
        if !batch.stopped
            || batch.shutdown_region.is_some()
            || !batch
                .shutdown_ticks
                .as_ref()
                .is_some_and(|ticks| ticks.contains_key(&region))
        {
            return false;
        }
        batch.shutdown_region = Some((thread::current().id(), region));
        true
    }

    pub(crate) fn component_shutdown_region(
        self: &Arc<Self>,
        region: RegionId,
    ) -> Option<Box<dyn Send>> {
        struct Claim(Arc<TickWorld>);
        impl Drop for Claim {
            fn drop(&mut self) {
                self.0.lock().shutdown_region = None;
                TickGuard::leave_component_shutdown_region();
            }
        }

        if !TickGuard::enter_component_shutdown_region() {
            return None;
        }
        if self.claim_shutdown_region(region) {
            Some(Box::new(Claim(self.clone())))
        } else {
            // No claim was installed. Restore only the thread-local scope.
            TickGuard::leave_component_shutdown_region();
            None
        }
    }

    pub fn tick_rate(&self) -> TickRate {
        self.lock().world.rate
    }

    pub fn tick_updates(&self) -> u64 {
        self.tick_updates.load(Ordering::Acquire)
    }

    pub fn request_tick_update(&self) {
        self.tick_updates.fetch_add(1, Ordering::Release);
    }

    pub fn enable_region_reports(&self) {
        self.extended_reports.store(true, Ordering::Relaxed);
    }

    /// Only an actual claim supplies the implicit getLocalRegionizedData target.
    pub fn local_data_owner(&self) -> Option<RegionId> {
        let thread = thread::current().id();
        let batch = self.lock();
        if batch.shutdown_ticks.is_some() {
            return batch.shutdown_owner();
        }
        batch
            .world
            .in_flight
            .iter()
            .find_map(|(&id, claim)| (claim.thread == Some(thread)).then_some(id))
    }

    /// Explicit region data lookups may originate on any thread. Check the
    /// identity and subscribe to changes under the same lock as migration.
    /// If there are no records the host can skip allocating an upcall.
    pub fn track_region_data(&self, target: Option<RegionId>) -> Option<bool> {
        let mut batch = self.lock();
        if let Some(id) = target {
            if batch.world.regions.state(id) == RegionState::Dead {
                return None;
            }
            batch.world.migration.track(id);
        }
        Some(batch.world.migration.pending())
    }

    pub fn take_region_migrations(&self) -> Vec<RegionMigration> {
        self.lock().world.migration.take()
    }

    pub(crate) fn save_ticket(self: &Arc<Self>, id: RegionId) -> Option<SaveAllTicket> {
        let mut batch = self.lock();
        if batch.stopped
            || batch.world.regions.state(id) == RegionState::Dead
            || batch.world.regions.chunks(id).next().is_none()
            || !batch.saving_regions.insert(id)
        {
            return None;
        }
        let (sender, ready) = mpsc::channel();
        batch.world.save_tickets.insert(id, sender);
        Some(SaveAllTicket {
            live: self.clone(),
            id,
            ready,
        })
    }

    pub fn region_ids(&self) -> Vec<RegionId> {
        self.lock().world.regions.region_ids().collect()
    }

    pub fn region_chunks(&self, id: RegionId) -> Vec<ChunkPos> {
        self.lock().world.regions.chunks(id).collect()
    }

    /// Loaded chunks only. Region ownership can extend into empty sections.
    pub fn region_chunk_bounds(&self, id: RegionId) -> Option<ChunkBounds> {
        self.lock().world.regions.region(id)?.chunk_bounds()
    }

    /// Samples the queues of a ready or claimed region without taking queue
    /// locks under the dispatcher. Counts use Canvas's physical-entry semantics.
    pub fn region_queue_depths(&self, id: RegionId) -> Option<RegionTaskDepths> {
        let (queue, control) = {
            let batch = self.batch.lock().ok()?;
            if batch.stopped {
                return None;
            }
            let world = &batch.world;
            let control = world.region_control(id)?;
            (world.region_queue(id).clone(), control)
        };
        let depths = RegionTaskDepths::read(&queue);
        control
            .same_handle(&self.region_control(id)?)
            .then_some(depths)
    }

    pub fn section_dimensions(&self) -> (u32, i32) {
        let batch = self.lock();
        let regions = &batch.world.regions;
        (
            regions.section_shift(),
            regions.empty_section_create_radius(),
        )
    }

    pub fn dead_section_fraction(&self, id: RegionId) -> Option<f64> {
        self.lock().world.regions.dead_section_fraction(id)
    }

    pub fn region_tick_number(&self, id: RegionId) -> Option<i64> {
        let timings = {
            let batch = self.lock();
            if let Some(ticks) = &batch.shutdown_ticks {
                return ticks.get(&id).copied();
            }
            if let Some(tick) = batch.world.current_tick(id) {
                return Some(tick);
            }
            batch.world.in_flight.get(&id)?.timings.clone()
        };
        Some(timings.lock().ok()?.current_tick())
    }

    /// Action senders can be posted from any thread. They stay bound to
    /// the original owner, including while its handle is off the queue.
    pub fn region_control(&self, id: RegionId) -> Option<TickSender> {
        let batch = self.lock();
        if batch.stopped {
            return None;
        }
        batch.world.region_control(id)
    }

    /// Canvas restricts the two handle queries to their own tick thread.
    pub fn owned_tick_flags(&self, id: Option<RegionId>) -> Option<(bool, bool)> {
        let control = if let Some(id) = id {
            let batch = self.lock();
            let claim = batch.world.in_flight.get(&id)?;
            if claim.thread != Some(thread::current().id()) {
                return None;
            }
            claim.control.clone()
        } else {
            if !self.owns_global() {
                return None;
            }
            let control = self.global_control()?;
            // The Java host's tick observer reads these flags from its first
            // global callback. Java admits that callback only after releasing
            // its plugin startup lock, including the ServerLoadEvent.
            self.watchdog_ready_at
                .lock()
                .unwrap()
                .get_or_insert_with(Instant::now);
            control
        };
        Some((!control.is_frozen(), control.is_sprinting()))
    }
}

impl Scheduler {
    fn region_control(&self, id: RegionId) -> Option<TickSender> {
        if let Some(claim) = self.in_flight.get(&id) {
            return Some(claim.control.clone());
        }
        Some(self.handles.get(&id)?.state.sender())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_inspection_reads_the_claimed_queue_and_stops_with_the_executor() {
        let chunk = ChunkPos::new(0, 0);
        let mut world = Scheduler::default();
        let id = world.load(chunk).unwrap();
        world.handles.get_mut(&id).unwrap().schedule.next = i64::MAX;
        world.prepare(None);
        let live = TickWorld::new(world, NonZeroUsize::new(3));
        live.lock().global.as_mut().unwrap().schedule.next = i64::MAX;

        assert_eq!(
            live.region_chunk_bounds(id),
            Some(ChunkBounds {
                min: chunk,
                max: chunk
            })
        );
        assert_eq!(live.region_queue_depths(id).unwrap().intermediate(), 0);
        let handle = live.lock().claim_region(id);
        live.queue_task(chunk, QueueKind::Chunk, Priority::Normal, || {})
            .unwrap();
        live.queue_task(chunk, QueueKind::Tick, Priority::Normal, || {})
            .unwrap();
        live.queue_task(chunk, QueueKind::Tick, Priority::Normal, || {})
            .unwrap();
        assert_eq!(
            live.region_queue_depths(id),
            Some(RegionTaskDepths { chunk: 1, tick: 2 })
        );
        assert_eq!(live.region_queue_depths(id).unwrap().intermediate(), 3);
        assert!(
            live.region_tick_report(id)
                .unwrap()
                .windows
                .iter()
                .all(|(_, row)| row.is_none())
        );

        handle.timings.lock().unwrap().begin(nanos(live.epoch), 1);
        let report = live.region_tick_report(id).unwrap();
        assert!(report.windows.iter().all(|(_, row)| row.unwrap().tick == 1));
        handle.timings.lock().unwrap().finish(nanos(live.epoch));
        live.intermediate(handle);
        assert_eq!(
            live.region_queue_depths(id),
            Some(RegionTaskDepths { chunk: 0, tick: 1 })
        );
        live.request_stop();
        assert_eq!(live.region_queue_depths(id), None);
        assert_eq!(live.region_tick_report(id), None);
    }
}

#[test]
fn splitting_a_region_releases_its_unacknowledged_save_ticket() {
    let live = Arc::new(TickWorld::new(Scheduler::default(), None));
    let left = ChunkPos::new(0, 0);
    let right = ChunkPos::new(96, 0);
    let bridge = ChunkPos::new(48, 0);
    let id = live.load(left).unwrap();
    live.load(right).unwrap();
    assert_eq!(live.load(bridge).unwrap(), id);
    let ticket = live.save_ticket(id).unwrap();
    live.unload(bridge).unwrap();
    live.edit(|scheduler| {
        let changes = scheduler.regions.end_tick(id)?;
        scheduler.apply(changes);
        Ok(())
    })
    .unwrap();
    let children = live.region_ids();
    assert_eq!(children.len(), 2);
    assert!(!children.contains(&id));
    assert!(!ticket.wait().unwrap());
}
