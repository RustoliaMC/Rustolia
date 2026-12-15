//! Dimension-scoped forced tickets. Global commands edit the desired set.
//! A loader per active dimension supplies the FULL columns without blocking
//! a global or region owner on disk, generation or another region.
use super::*;
use std::collections::BTreeSet;
use std::thread::{self, JoinHandle};

mod saved;

pub(in crate::play) const MAX_AREA: u64 = 256;

#[derive(Clone, Copy)]
pub(in crate::play) enum Force {
    List,
    Query(ChunkPos),
    Clear,
    Change {
        min: ChunkPos,
        max: ChunkPos,
        add: bool,
    },
}

pub(super) struct Forced {
    desired: Mutex<Desired>,
    disk: Mutex<saved::Disk>,
    worker: Mutex<Option<Worker>>,
}

struct Desired {
    positions: BTreeSet<ChunkPos>,
    revision: u64,
}

struct Worker {
    wake: mpsc::SyncSender<()>,
    join: JoinHandle<()>,
}

struct Pin {
    center: ChunkPos,
    ticket: u32,
    live: Arc<TickWorld>,
    // Empty subscriber group is only a liveness token. No per-player
    // channels, packet snapshots, View or additional simulation ticket.
    _active: Arc<Subscribers>,
}

impl Drop for Pin {
    fn drop(&mut self) {
        let _ = self
            .live
            .remove_ticket(self.center, self.ticket, ENTITY_TICKING_LEVEL);
    }
}

impl Forced {
    pub(super) fn open(save: &Save) -> io::Result<Option<Self>> {
        if save.is_copy() {
            return Ok(None);
        }
        let (disk, positions) = saved::Disk::open(save)?;
        Ok(Some(Self {
            desired: Mutex::new(Desired {
                positions,
                revision: 0,
            }),
            disk: Mutex::new(disk),
            worker: Mutex::default(),
        }))
    }

    fn notify(&self, world: &Arc<World>) -> io::Result<()> {
        let mut worker = self.worker.lock().unwrap();
        if worker.is_none() {
            let (wake, rx) = mpsc::sync_channel(1);
            let level = Arc::downgrade(world);
            let join = thread::Builder::new()
                .name("forced-chunks".into())
                .spawn(move || maintain(level, rx))?;
            *worker = Some(Worker { wake, join });
        }
        match worker.as_ref().unwrap().wake.try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(_)) => Ok(()),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                Err(io::Error::other("forced chunk loader stopped"))
            }
        }
    }

    fn apply(&self, command: Force) -> (Vec<ChunkPos>, bool) {
        let mut desired = self.desired.lock().unwrap();
        let positions = &mut desired.positions;
        let changed = match command {
            Force::List => return (positions.iter().copied().collect(), false),
            Force::Query(pos) => {
                return (positions.get(&pos).copied().into_iter().collect(), false);
            }
            Force::Clear => std::mem::take(positions).into_iter().collect(),
            Force::Change { min, max, add } => {
                let mut changed = Vec::new();
                for x in min.x..=max.x {
                    for z in min.z..=max.z {
                        let pos = ChunkPos::new(x, z);
                        let updated = if add {
                            positions.insert(pos)
                        } else {
                            positions.remove(&pos)
                        };
                        if updated {
                            changed.push(pos);
                        }
                    }
                }
                changed
            }
        };
        let dirty = !changed.is_empty();
        if dirty {
            desired.revision = desired.revision.wrapping_add(1);
        }
        (changed, dirty)
    }
}

impl World {
    pub(in crate::play) fn load_forced_chunks(self: &Arc<Self>) -> io::Result<()> {
        if let Some(force) = &self.forced
            && !force.desired.lock().unwrap().positions.is_empty()
        {
            force.notify(self)?;
        }
        Ok(())
    }

    pub(in crate::play) fn force_chunks(
        self: &Arc<Self>,
        command: Force,
    ) -> io::Result<Vec<ChunkPos>> {
        if TickWorld::is_worker() || self.live.is_stopped() {
            return Err(io::Error::other(
                "forced chunk commands need an active command worker",
            ));
        }
        let force = self
            .forced
            .as_ref()
            .ok_or_else(|| invalid("cannot force chunks on a copied world"))?;
        let clock = self
            .time
            .as_ref()
            .ok_or_else(|| io::Error::other("world clock unavailable"))?;
        let owner = Arc::downgrade(self);
        let (changed, dirty) = clock.on_global(self, move |_| {
            let world = owner
                .upgrade()
                .ok_or_else(|| io::Error::other("world closed"))?;
            Ok(world.forced.as_ref().unwrap().apply(command))
        })?;
        if dirty {
            force.notify(self)?;
            self.save_forced_chunks()?;
        }
        Ok(changed)
    }

    pub(in crate::play) fn save_forced_chunks(&self) -> io::Result<()> {
        if let Some(force) = &self.forced {
            force.disk.lock().unwrap().save(&force.desired)?;
        }
        Ok(())
    }

    /// Drain before region executors stop. In-flight activation may still
    /// need an owner to finish publishing generated or dirty columns.
    pub(in crate::play) fn stop_forced_chunks(&self) -> io::Result<()> {
        if let Some(force) = &self.forced
            && let Some(worker) = force.worker.lock().unwrap().take()
        {
            drop(worker.wake);
            worker
                .join
                .join()
                .map_err(|_| io::Error::other("forced chunk loader failed"))?;
        }
        Ok(())
    }

    fn pin_forced(&self, center: ChunkPos, active: &HashMap<ChunkPos, Pin>) -> io::Result<Pin> {
        // Level 31 propagates to block-ticking at radius 1 and FULL at
        // radius 2. The owner must have the border for neighbor reads.
        // Only this loader modifies active. Overlapping pins stay alive
        // until the publication gains its own retention token.
        let missing = grid(center).filter(|&pos| !grid(pos).any(|p| active.contains_key(&p)));
        let reserved = self
            .reserve_columns(center, missing, None, Activation::Forced, None, || false)?
            .ok_or_else(|| invalid("forced terrain loader stopped"))?;
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        if !self
            .live
            .add_ticket(center, ticket, ENTITY_TICKING_LEVEL, 0)
            .map_err(io::Error::other)?
        {
            return Err(invalid("duplicate forced ticket"));
        }
        let subscribers = Arc::new(Subscribers::default());
        let pin = Pin {
            center,
            ticket,
            live: self.live.clone(),
            _active: subscribers.clone(),
        };
        self.activate_columns(center, reserved.prepared, subscribers, Activation::Forced)?;
        Ok(pin)
    }
}

fn maintain(level: Weak<World>, rx: mpsc::Receiver<()>) {
    let mut pins = HashMap::new();
    let mut retry = false;
    loop {
        if retry {
            if matches!(
                rx.recv_timeout(Duration::from_secs(5)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ) {
                return;
            }
        } else if rx.recv().is_err() {
            return;
        }
        'refresh: loop {
            retry = false;
            let Some(world) = level.upgrade() else {
                return;
            };
            let wanted = world
                .forced
                .as_ref()
                .unwrap()
                .desired
                .lock()
                .unwrap()
                .positions
                .clone();
            drop(world);
            pins.retain(|pos, _| wanted.contains(pos));
            for center in wanted {
                match rx.try_recv() {
                    Ok(()) => continue 'refresh,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                if pins.contains_key(&center) {
                    continue;
                }
                let Some(world) = level.upgrade() else {
                    return;
                };
                if world.live.is_stopped() {
                    return;
                }
                match world.pin_forced(center, &pins) {
                    Ok(pin) => {
                        pins.insert(center, pin);
                    }
                    Err(error) => {
                        if !retry {
                            eprintln!(
                                "Could not activate forced chunk {center:?} in {}, retrying. {error}",
                                world.dimension().id()
                            );
                        }
                        retry = true;
                    }
                }
            }
            break;
        }
    }
}
