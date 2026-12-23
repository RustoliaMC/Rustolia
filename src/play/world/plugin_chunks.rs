//! API chunk acquisition uses the terrain workers for storage and generation,
//! then publishes and completes on the owning region.
use super::*;
use crate::queue::{Priority, QueueKind};
use crate::ticket::FULL_CHUNK_LEVEL;

pub(super) struct ChunkTicket {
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

    pub fn plugin_chunk_sync(&self, pos: ChunkPos, operation: i32) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !self.live.owns(pos) || self.live.in_shutdown_region() {
            return Err(WrongOwner);
        }
        let world = self.world.upgrade().ok_or(Unavailable)?;
        let _arrival = world.mount.arrive().ok_or(Unavailable)?;
        match operation {
            0..=2 => {
                let loaded = self.owned_chunk(pos).is_some();
                if loaded && (operation == 0 || world.plugin_loads.lock().unwrap().contains_key(&pos)) {
                    return Ok(true);
                }
                let ticket = if loaded {
                    Some(world.plugin_full_ticket(pos).map_err(|_| Unavailable)?)
                } else {
                    world.prepare_plugin_chunk(pos, operation != 1, Priority::Higher, true)
                        .map_err(|_| Unavailable)?
                };
                let Some(ticket) = ticket else { return Ok(false) };
                if !self.is_chunk_loaded(pos.x, pos.z) {
                    return Ok(false);
                }
                if operation != 0 {
                    world.plugin_loads.lock().unwrap().insert(pos, ticket);
                }
                Ok(true)
            }
            3 => Ok(self.is_chunk_loaded(pos.x, pos.z)),
            4..=6 => {
                if !self.is_chunk_loaded(pos.x, pos.z) {
                    return Ok(true);
                }
                if operation == 6
                    && let Some(chunk) = self.index.lock().unwrap().get(&pos).and_then(Weak::upgrade)
                {
                    world.dirty.discard(pos, &chunk);
                }
                let ticket = world.plugin_loads.lock().unwrap().remove(&pos);
                if operation == 4 {
                    drop(ticket);
                    return Ok(true);
                }
                if let Some(ticket) = ticket {
                    self.live.release_plugin_ticket(pos, ticket.id, FULL_CHUNK_LEVEL);
                }
                Ok(!self.is_chunk_loaded(pos.x, pos.z))
            }
            _ => Err(Unavailable),
        }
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
                .prepare_plugin_chunk(pos, generate, priority, false)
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
        Ok(self
            .save
            .read_disk_chunk(pos)?
            .is_some_and(|chunk| chunk.pos() == pos && *chunk.status() == "minecraft:full"))
    }

    fn prepare_plugin_chunk(
        &self,
        pos: ChunkPos,
        generate: bool,
        priority: Priority,
        synchronous: bool,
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
            synchronous,
        };
        let Some(reserved) =
            self.reserve_columns(pos, [pos].into_iter(), None, activation, None, || {
                !self.mount.is_active()
            })?
        else {
            return Ok(None);
        };
        let ticket = self.plugin_full_ticket(pos)?;
        self.activate_columns(
            pos,
            reserved.prepared,
            ticket.subscribers.clone(),
            activation,
        )?;
        Ok(Some(ticket))
    }

    fn plugin_full_ticket(&self, pos: ChunkPos) -> io::Result<ChunkTicket> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if !self
            .live
            .add_ticket(pos, id, FULL_CHUNK_LEVEL, 0)
            .map_err(io::Error::other)?
        {
            return Err(invalid("duplicate API chunk ticket"));
        }
        Ok(ChunkTicket {
            live: self.live.clone(),
            pos,
            id,
            subscribers: Arc::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_chunk_load_checks_owner_and_pins_before_return() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let world = Arc::new(world);
        world.weak.set(Arc::downgrade(&world)).unwrap();
        let center = ChunkPos::new(0, 0);
        let (view, _) = world.watch(center)?;
        let stored = ChunkPos::new(3, 0);
        let missing = ChunkPos::new(5, 0);
        let access = world.access();
        assert!(access.is_chunk_generated(stored));
        assert!(!access.is_chunk_loaded(stored.x, stored.z));
        assert!(!access.is_chunk_generated(missing));
        assert_eq!(access.plugin_chunk_sync(center, 0), Err(PluginBlockError::WrongOwner));
        let (send, recv) = mpsc::channel();
        world.live.queue_task(center, QueueKind::Chunk, Priority::Higher, move || {
            let result = (
                access.plugin_chunk_sync(missing, 1),
                access.plugin_chunk_sync(stored, 1),
                access.is_chunk_loaded(stored.x, stored.z),
                access.plugin_chunk_sync(stored, 3),
                access.plugin_chunk_sync(stored, 4),
                access.plugin_chunk_sync(missing, 0),
                access.is_chunk_loaded(missing.x, missing.z),
            );
            let _ = send.send(result);
        }).map_err(io::Error::other)?;
        assert_eq!(
            recv.recv_timeout(Duration::from_secs(5)).map_err(io::Error::other)?,
            (Ok(false), Ok(true), true, Ok(true), Ok(true), Ok(true), true)
        );
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }
    #[test]
    fn chunk_unload_request_and_sync_respect_owner_and_other_tickets() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let world = Arc::new(world);
        world.weak.set(Arc::downgrade(&world)).unwrap();
        let center = ChunkPos::new(0, 0);
        let (view, _) = world.watch(center)?;
        let target = ChunkPos::new(3, 0);
        let access = world.access();
        assert_eq!(access.plugin_chunk_sync(target, 4), Err(PluginBlockError::WrongOwner));
        let (send, recv) = mpsc::channel();
        let owner = world.clone();
        world.live.queue_task(center, QueueKind::Chunk, Priority::Higher, move || {
            assert_eq!(access.plugin_chunk_sync(target, 1), Ok(true));
            let region = owner.live.local_data_owner().unwrap();
            let store = owner.chunk_stores.lock().unwrap()[&region].upgrade().unwrap();
            owner.dirty.mark(target, &store.lock().unwrap()[&target]);
            assert_eq!(access.plugin_chunk_sync(target, 5), Ok(true));
            assert!(!access.is_chunk_loaded(target.x, target.z));
            assert!(owner.dirty.pending(target).is_some());
            assert_eq!(access.plugin_chunk_sync(target, 1), Ok(true));
            owner.dirty.mark(target, &store.lock().unwrap()[&target]);
            let other = owner.plugin_full_ticket(target).unwrap();
            assert_eq!(access.plugin_chunk_sync(target, 6), Ok(false));
            assert!(owner.dirty.pending(target).is_none());
            assert!(access.is_chunk_loaded(target.x, target.z));
            drop(other);
            assert_eq!(access.plugin_chunk_sync(target, 1), Ok(true));
            assert_eq!(access.plugin_chunk_sync(target, 4), Ok(true));
            let _ = send.send(());
        }).map_err(io::Error::other)?;
        recv.recv_timeout(Duration::from_secs(5)).map_err(io::Error::other)?;
        let access = world.access();
        let deadline = Instant::now() + Duration::from_secs(5);
        while access.is_chunk_loaded(target.x, target.z) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!access.is_chunk_loaded(target.x, target.z));
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

}
