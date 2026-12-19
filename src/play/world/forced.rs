//! Dimension-scoped forced tickets. Global commands edit the desired set.
//! A loader per active dimension supplies the FULL columns without blocking
//! a global or region owner on disk, generation or another region.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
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
    worker: Mutex<Loader>,
}

struct Desired {
    positions: BTreeSet<ChunkPos>,
    plugins: BTreeMap<ChunkPos, BTreeSet<u32>>,
    revision: u64,
}

#[derive(Default)]
enum Loader {
    #[default]
    Idle,
    Running(Worker),
    Closed,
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
    pub(super) fn open(save: &Save) -> io::Result<Self> {
        let (disk, positions) = saved::Disk::open(save)?;
        Ok(Self {
            desired: Mutex::new(Desired {
                positions,
                plugins: BTreeMap::new(),
                revision: 0,
            }),
            disk: Mutex::new(disk),
            worker: Mutex::default(),
        })
    }

    fn notify(&self, world: &Arc<World>) -> io::Result<()> {
        let mut worker = self.worker.lock().unwrap();
        if matches!(*worker, Loader::Idle) {
            let (wake, rx) = mpsc::sync_channel(1);
            let level = Arc::downgrade(world);
            let join = thread::Builder::new()
                .name("forced-chunks".into())
                .spawn(move || maintain(level, rx))?;
            *worker = Loader::Running(Worker { wake, join });
        }
        let Loader::Running(worker) = &*worker else {
            return Err(io::Error::other("forced chunk loader stopped"));
        };
        match worker.wake.try_send(()) {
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
        if !self.forced.desired.lock().unwrap().positions.is_empty() {
            self.forced.notify(self)?;
        }
        Ok(())
    }

    pub(in crate::play) fn force_chunks(
        self: &Arc<Self>,
        command: Force,
    ) -> io::Result<Vec<ChunkPos>> {
        if self.staged_copy() {
            return Err(invalid("cannot force chunks in a staged copy"));
        }
        if TickWorld::is_worker() || self.live.is_stopped() {
            return Err(io::Error::other(
                "forced chunk commands need an active command worker",
            ));
        }
        let clock = self
            .time
            .as_ref()
            .ok_or_else(|| io::Error::other("world clock unavailable"))?;
        let owner = Arc::downgrade(self);
        let (changed, dirty) = clock.on_global(self, move |_| {
            let world = owner
                .upgrade()
                .ok_or_else(|| io::Error::other("world closed"))?;
            world
                .mount
                .while_active(|| {
                    let (changed, dirty) = world.forced.apply(command);
                    if dirty {
                        world.forced.notify(&world)?;
                    }
                    Ok((changed, dirty))
                })
                .unwrap_or_else(|| Err(invalid("world is unloading")))
        })?;
        if dirty {
            self.save_forced_chunks()?;
        }
        Ok(changed)
    }

    pub(in crate::play) fn save_forced_chunks(&self) -> io::Result<()> {
        self.forced.disk.lock().unwrap().save(&self.forced.desired)
    }

    /// Drain before region executors stop. In-flight activation may still
    /// need an owner to finish publishing generated or dirty columns.
    pub(in crate::play) fn stop_forced_chunks(&self) -> io::Result<()> {
        let worker = std::mem::replace(&mut *self.forced.worker.lock().unwrap(), Loader::Closed);
        self.forced.desired.lock().unwrap().plugins.clear();
        if let Loader::Running(worker) = worker {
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

impl WorldAccess {
    pub fn plugin_chunk_ticket(&self, pos: ChunkPos, plugin: u32, add: bool) -> Option<bool> {
        let world = self.world.upgrade()?;
        world.mount.while_active(|| {
            let force = &world.forced;
            let mut desired = force.desired.lock().unwrap();
            let present = desired
                .plugins
                .get(&pos)
                .is_some_and(|plugins| plugins.contains(&plugin));
            if present == add {
                return Some(false);
            }
            force.notify(&world).ok()?;
            if add {
                desired.plugins.entry(pos).or_default().insert(plugin);
            } else {
                let plugins = desired.plugins.get_mut(&pos).unwrap();
                plugins.remove(&plugin);
                if plugins.is_empty() {
                    desired.plugins.remove(&pos);
                }
            }
            Some(true)
        })?
    }

    pub fn remove_plugin_chunk_tickets(&self, plugin: u32) -> Option<()> {
        let world = self.world.upgrade()?;
        let force = &world.forced;
        let mut desired = force.desired.lock().unwrap();
        let mut changed = false;
        desired.plugins.retain(|_, plugins| {
            changed |= plugins.remove(&plugin);
            !plugins.is_empty()
        });
        drop(desired);
        // Plugin disable also runs after the loaders have stopped during server shutdown.
        if changed {
            world
                .mount
                .while_active(|| {
                    if self.live.is_stopped() {
                        Some(())
                    } else {
                        force.notify(&world).ok()
                    }
                })
                .unwrap_or(Some(()))?;
        }
        Some(())
    }

    pub fn plugin_chunk_tickets(&self, pos: Option<ChunkPos>) -> Option<Vec<(ChunkPos, u32)>> {
        let world = self.world.upgrade()?;
        let desired = world.forced.desired.lock().unwrap();
        fn rows<'a>(
            (&pos, plugins): (&ChunkPos, &'a BTreeSet<u32>),
        ) -> impl Iterator<Item = (ChunkPos, u32)> + 'a {
            plugins.iter().map(move |&plugin| (pos, plugin))
        }
        Some(match pos {
            Some(pos) => desired
                .plugins
                .get_key_value(&pos)
                .into_iter()
                .flat_map(rows)
                .collect(),
            None => desired.plugins.iter().flat_map(rows).collect(),
        })
    }

    pub fn is_chunk_force_loaded(&self, pos: ChunkPos) -> Option<bool> {
        let world = self.world.upgrade()?;
        Some(
            world
                .forced
                .desired
                .lock()
                .unwrap()
                .positions
                .contains(&pos),
        )
    }

    pub fn force_loaded_chunks(&self) -> Option<Vec<ChunkPos>> {
        let world = self.world.upgrade()?;
        Some(world.forced.apply(Force::List).0)
    }

    pub fn set_chunk_force_loaded(&self, pos: ChunkPos, add: bool) -> Option<()> {
        let world = self.world.upgrade()?;
        world.mount.while_active(|| {
            let force = &world.forced;
            let mut desired = force.desired.lock().unwrap();
            if desired.positions.contains(&pos) != add {
                force.notify(&world).ok()?;
                if add {
                    desired.positions.insert(pos);
                } else {
                    desired.positions.remove(&pos);
                }
                desired.revision = desired.revision.wrapping_add(1);
            }
            Some(())
        })?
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
            let wanted: BTreeSet<_> = {
                let desired = world.forced.desired.lock().unwrap();
                desired
                    .positions
                    .iter()
                    .chain(desired.plugins.keys())
                    .copied()
                    .collect()
            };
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
