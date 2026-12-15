//! Canvas propagates a single SaveAllTicket per scheduling identity. The
//! request is synchronous but waiting for a tick, saving players and writing
//! files all happen on the host save thread, never on a region worker.
use crate::level::BuiltinDimension;
use crate::play::{LocalServer, PearlSave};
use crate::region::RegionId;
use std::io;
use std::sync::{Arc, mpsc::RecvTimeoutError};
use std::time::Duration;

type SaveJob = Box<dyn FnOnce() -> io::Result<()> + Send>;

impl LocalServer {
    /// The host can retain this provider without keeping a server alive.
    /// None denotes an unavailable region or an already propagated ticket.
    pub fn region_save_provider(
        &self,
    ) -> impl Fn(BuiltinDimension, RegionId, bool) -> Option<SaveJob> + Send + Sync + 'static + use<>
    {
        let worlds = Arc::downgrade(&self.worlds);
        let checkpoints = Arc::downgrade(&self.roster.checkpoints);
        move |dimension, id, flush| {
            let levels = worlds.upgrade()?;
            let world = &levels.get(dimension)?.world;
            let ticket = world.live.save_ticket(id)?;
            let levels = worlds.clone();
            let checkpoints = checkpoints.clone();
            Some(Box::new(move || {
                let stopped = || io::Error::other("region save after server shutdown");
                let levels = levels.upgrade().ok_or_else(stopped)?;
                let world = &levels.get(dimension).ok_or_else(stopped)?.world;
                if crate::scheduler::TickWorld::is_worker() {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "region save on tick worker",
                    ));
                }
                loop {
                    match ticket.recv_timeout(Duration::from_millis(250)) {
                        Ok(()) => break,
                        // onRegionDestroy completes any unconsumed ticket.
                        Err(RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(RecvTimeoutError::Timeout) if world.live.is_stopped() => {
                            return Err(stopped());
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                }
                let checkpoints = checkpoints.upgrade().ok_or_else(stopped)?;
                let _pause = checkpoints.pause(Duration::from_secs(10))?;
                // Ground items and inventory transfers currently share a
                // dimension checkpoint. Save them together with all dirty
                // columns to avoid crossing a pickup or container mutation.
                world.save_ground_and_chunks(PearlSave::All)?;
                if flush && cfg!(unix) {
                    levels.flush_directories()?;
                }
                Ok(())
            }) as SaveJob)
        }
    }
}
