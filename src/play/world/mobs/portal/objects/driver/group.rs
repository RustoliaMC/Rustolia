//! One arrival and one source reservation per passenger tree. The only
//! callers waiting here are login connections with paused dispatchers.
//! No tick owner needs the rendezvous lock, including the publication job.
use super::*;
use std::sync::{Condvar, atomic::AtomicU8};

pub(in crate::play::world::mobs::portal) struct Offer {
    seats: Vec<Weak<Seat>>,
    until: Instant,
    request: Arc<Departure>,
    taken: u8,
    sharing: Weak<Group>,
}

impl Offer {
    pub(in crate::play::world::mobs::portal) fn new(
        request: Departure,
        seats: impl Iterator<Item = Arc<Seat>>,
    ) -> Self {
        Self {
            seats: seats.map(|s| Arc::downgrade(&s)).collect(),
            until: Instant::now() + Duration::from_secs(5),
            request: Arc::new(request),
            taken: 0,
            sharing: Weak::new(),
        }
    }

    pub(in crate::play::world::mobs::portal) fn waiting(&self) -> bool {
        self.taken == 0
            && !self.seats.is_empty()
            && Instant::now() < self.until
            && self.seats.iter().all(|s| s.strong_count() != 0)
    }

    pub(super) fn claim(
        &mut self,
        seat: &Arc<Seat>,
        from: Dimension,
        token: &mut Weak<()>,
        source: Reservation,
        mount: impl FnOnce() -> MountTree,
    ) -> Option<Trip> {
        if self.request.id != seat.entity
            || self.request.entry.from != from
            || Instant::now() >= self.until
            || self.seats.len() > 2
        {
            return None;
        }
        let index = self
            .seats
            .iter()
            .position(|s| s.as_ptr() == Arc::as_ptr(seat))?;
        let bit = 1 << index;
        if self.taken & bit != 0 {
            return None;
        }
        let group = if self.taken == 0 {
            let actors = self
                .seats
                .iter()
                .map(|s| {
                    let seat = s.upgrade()?;
                    Some((seat.player, seat.uuid))
                })
                .collect::<Option<Vec<_>>>()?;
            let group = Arc::new(Group {
                token: Arc::new(()),
                actors,
                plan: OnceLock::new(),
                ready: Mutex::new(Stage::Open),
                changed: Condvar::new(),
                installed: AtomicU8::new(0),
            });
            *token = Arc::downgrade(&group.token);
            self.sharing = Arc::downgrade(&group);
            group
        } else {
            self.sharing.upgrade()?
        };
        self.taken |= bit;
        Some(Trip {
            source,
            group,
            index,
            mount: mount(),
            request: self.request.clone(),
        })
    }
}

enum Stage {
    Open,
    First(ChunkPos),
    Decided(bool),
}

pub(super) struct Group {
    pub(super) token: Arc<()>,
    pub(super) plan: OnceLock<io::Result<Option<Plan>>>,
    actors: Vec<(i32, [u8; 16])>,
    ready: Mutex<Stage>,
    changed: Condvar,
    installed: AtomicU8,
}

impl Group {
    pub(super) fn seats(&self, entity: i32) -> Vec<Arc<Seat>> {
        self.actors
            .iter()
            .map(|&(id, uuid)| Arc::new(Seat::new(entity, id, uuid)))
            .collect()
    }

    pub(super) fn accept(&self, rider: ChunkPos, publish: impl FnOnce(ChunkPos) -> bool) -> bool {
        if self.actors.len() == 1 {
            return publish(rider);
        }
        let mut stage = self.ready.lock().unwrap();
        match *stage {
            Stage::Open => {
                *stage = Stage::First(rider);
                let (mut stage, _) = self
                    .changed
                    .wait_timeout_while(stage, Duration::from_secs(2), |stage| {
                        matches!(stage, Stage::First(_))
                    })
                    .unwrap();
                if let Stage::Decided(approved) = *stage {
                    return approved;
                }
                *stage = Stage::Decided(false);
                false
            }
            Stage::First(other) => {
                // Keep the first connection from timing out while the
                // bounded publication call is already being decided.
                let approved = publish(other);
                *stage = Stage::Decided(approved);
                self.changed.notify_all();
                approved
            }
            Stage::Decided(approved) => approved,
        }
    }

    pub(super) fn last_installed(&self) -> bool {
        usize::from(self.installed.fetch_add(1, Ordering::AcqRel)) + 1 == self.actors.len()
    }

    pub(super) fn abort(&self) {
        if self.actors.len() == 1 {
            return;
        }
        let mut stage = self.ready.lock().unwrap();
        if !matches!(*stage, Stage::Decided(_)) {
            *stage = Stage::Decided(false);
            self.changed.notify_all();
        }
    }
}
