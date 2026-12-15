//! Schedulable saved brutes for one Nether executor. Activation is separate
//! from storage so an owner never has to wait on an Anvil write.
use super::{Compound, EntityRecord, Promotion, promote::NETHER};
use crate::{
    auxiliary::Auxiliary,
    entity::{EntityHandle, EntityTick, RetiredCallback},
    region::ChunkPos,
    scheduler::TickWorld,
    ticket::FullChunkStatus,
};
use std::{
    collections::HashMap,
    io,
    num::NonZeroUsize,
    sync::{Arc, Weak},
};

pub struct ActiveBrutes {
    live: Weak<TickWorld>,
    world: [u8; 16],
    entities: HashMap<[u8; 16], ActiveBrute>,
}

/// Keep subtype data such as equipment and memories with the owner's
/// scheduler. The saved pose is stationary until mob simulation is added.
pub struct ActiveBrute {
    pub record: EntityRecord,
    pub saved: Compound,
    handle: EntityHandle,
}

impl ActiveBrute {
    /// Schedule an owner callback. The owning collection retains exclusive
    /// control of the stationary queue's lifetime and location.
    pub fn execute(
        &self,
        delay: i64,
        callback: impl FnMut(EntityTick) + Send + 'static,
        retired: Option<RetiredCallback>,
    ) -> bool {
        self.handle.execute(delay, callback, retired)
    }
}

impl Drop for ActiveBrute {
    fn drop(&mut self) {
        // Also covers interrupted registration and world shutdown.
        self.handle.request_retire();
    }
}

impl ActiveBrutes {
    /// Construct once per disposable dimension, outside the tick callback.
    pub fn new(live: &Arc<TickWorld>, store: &Auxiliary<'_>) -> io::Result<Self> {
        Ok(Self {
            live: Arc::downgrade(live),
            world: store.checked_world_uuid(NETHER)?,
            entities: HashMap::new(),
        })
    }

    fn owner(&self, pos: ChunkPos) -> io::Result<Arc<TickWorld>> {
        let live = self
            .live
            .upgrade()
            .ok_or_else(|| io::Error::other("executor stopped"))?;
        if live.is_stopped() || !live.owns(pos) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "not the brute chunk owner",
            ));
        }
        Ok(live)
    }

    /// Register every surviving root together on its entity-ticking owner.
    /// A second delivery is rejected before any additional queue is created.
    pub fn activate(&mut self, batch: &Promotion, capacity: NonZeroUsize) -> io::Result<usize> {
        let pos = batch.chunk.pos();
        let live = self.owner(pos)?;
        if batch.world != self.world {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "different Nether world",
            ));
        }
        if !live
            .chunk_state(pos)
            .is_some_and(|state| !state.unloading && state.status == FullChunkStatus::EntityTicking)
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "chunk is not entity ticking",
            ));
        }
        if batch.roots.iter().any(|id| self.entities.contains_key(id)) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "brute already active",
            ));
        }
        let mut staged = Vec::with_capacity(batch.roots.len());
        for &id in &batch.roots {
            let record = batch.chunk.find(id).expect("validated promotion").clone();
            let saved = batch
                .chunk
                .record_nbt(id)
                .expect("validated promotion")
                .clone();
            let handle = live.spawn_entity(pos, capacity).map_err(io::Error::other)?;
            staged.push((
                id,
                ActiveBrute {
                    record,
                    saved,
                    handle,
                },
            ));
        }
        self.entities.extend(staged);
        Ok(batch.roots.len())
    }

    /// Access saved mob data and schedule callbacks on the region owner.
    pub fn get(&self, uuid: [u8; 16]) -> Option<&ActiveBrute> {
        self.entities.get(&uuid)
    }

    /// Retire this chunk's queues without removing any saved entities.
    pub fn unload(&mut self, pos: ChunkPos) -> io::Result<()> {
        self.owner(pos)?;
        self.entities
            .retain(|_, member| member.record.pose.chunk() != pos);
        Ok(())
    }
}
