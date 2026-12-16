//! API chunk acquisition uses the terrain workers for storage and generation,
//! then publishes and completes on the owning region.
use super::*;
use crate::queue::{Priority, QueueKind};
use crate::storage::RegionPos;
use crate::ticket::FULL_CHUNK_LEVEL;

struct ChunkTicket {
    live: Arc<TickWorld>,
    pos: ChunkPos,
    id: u32,
    subscribers: Arc<Subscribers>,
}

impl Drop for ChunkTicket {
    fn drop(&mut self) {
        let _ = self.live.remove_ticket(self.pos, self.id, FULL_CHUNK_LEVEL);
    }
}

impl WorldAccess {
    pub fn is_chunk_generated(&self, pos: ChunkPos) -> bool {
        self.world.upgrade().is_some_and(|world| {
            world.mount.is_mounted() && world.generated_column(pos).unwrap_or(false)
        })
    }

    pub fn load_chunk_async(
        &self,
        pos: ChunkPos,
        generate: bool,
        urgent: bool,
        complete: impl FnOnce(bool) + Send + 'static,
    ) -> io::Result<()> {
        let world = self
            .world
            .upgrade()
            .ok_or_else(|| invalid("world is unavailable"))?;
        let access = self.clone();
        let priority = if urgent {
            Priority::Higher
        } else {
            Priority::Normal
        };
        world.queue_plugin_chunk(move |world| {
            let Some(world) = world else {
                complete(false);
                return;
            };
            let ticket = world
                .prepare_plugin_chunk(pos, generate, priority)
                .unwrap_or_else(|error| {
                    eprintln!("Async chunk load at {pos:?} failed: {error}");
                    None
                });
            let complete = Arc::new(Mutex::new(Some((complete, ticket))));
            let on_owner = complete.clone();
            let (finished, receipt) = mpsc::channel();
            let task = world
                .live
                .queue_task(pos, QueueKind::Chunk, priority, move || {
                    let callback = on_owner.lock().unwrap().take();
                    let _ = finished.send(());
                    if let Some((callback, ticket)) = callback {
                        callback(
                            ticket.is_some()
                                && access
                                    .world
                                    .upgrade()
                                    .is_some_and(|world| world.mount.is_active())
                                && access.owned_chunk(pos).is_some(),
                        );
                    }
                });
            if let Ok(task) = task {
                if receipt.recv_timeout(Duration::from_secs(10)).is_ok() {
                    return;
                }
                task.cancel();
            }
            let callback = complete.lock().unwrap().take();
            if let Some((callback, _ticket)) = callback {
                callback(false);
            }
        })
    }
}

impl World {
    fn generated_column(&self, pos: ChunkPos) -> io::Result<bool> {
        if self
            .resident_column(pos)
            .is_some_and(|chunk| *chunk.status() == "minecraft:full")
        {
            return Ok(true);
        }
        let Some(mut file) = self.save.open_region(RegionPos::from(pos))? else {
            return Ok(false);
        };
        Ok(file
            .read_chunk(pos)?
            .is_some_and(|chunk| chunk.pos() == pos && *chunk.status() == "minecraft:full"))
    }

    fn prepare_plugin_chunk(
        &self,
        pos: ChunkPos,
        generate: bool,
        priority: Priority,
    ) -> io::Result<Option<ChunkTicket>> {
        if !self.mount.is_active() {
            return Ok(None);
        }
        let generated = self.generated_column(pos)?;
        if !generated && (!generate || (self.copied() && self.save.generator().is_none())) {
            return Ok(None);
        }
        let activation = Activation::Plugin {
            generate,
            fresh: !generated,
            priority,
        };
        let Some(reserved) =
            self.reserve_columns(pos, [pos].into_iter(), None, activation, None, || {
                !self.mount.is_active()
            })?
        else {
            return Ok(None);
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if !self
            .live
            .add_ticket(pos, id, FULL_CHUNK_LEVEL, 0)
            .map_err(io::Error::other)?
        {
            return Err(invalid("duplicate API chunk ticket"));
        }
        let ticket = ChunkTicket {
            live: self.live.clone(),
            pos,
            id,
            subscribers: Arc::default(),
        };
        self.activate_columns(
            pos,
            reserved.prepared,
            ticket.subscribers.clone(),
            activation,
        )?;
        Ok(Some(ticket))
    }
}
