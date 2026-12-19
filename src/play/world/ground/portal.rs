//! ItemEntity.postChangeDimension runs the merge immediately on the
//! destination owner. Pending stacks do not participate in either world's
//! pickups or merges until that owner commits, or the source restores them.
use super::*;
use crate::play::checkpoint::Checkpoints;
use mobs::portal::{Arrival, Departure};

#[derive(Clone)]
pub(in crate::play::world) enum Resident {
    Item(GroundItem),
    Orb(Orb),
}

impl Resident {
    pub(super) fn id(&self) -> i32 {
        match self {
            Self::Item(v) => v.id(),
            Self::Orb(v) => v.id(),
        }
    }
    fn uuid(&self) -> [u8; 16] {
        match self {
            Self::Item(v) => v.uuid(),
            Self::Orb(v) => v.uuid(),
        }
    }
    pub(super) fn chunk(&self) -> ChunkPos {
        match self {
            Self::Item(v) => v.chunk(),
            Self::Orb(v) => v.chunk(),
        }
    }
}

struct Pending {
    item: Arc<Resident>,
    token: Weak<()>,
}

#[derive(Clone, Default)]
pub(super) struct Reservations(Arc<Mutex<HashMap<[u8; 16], Pending>>>);

impl Reservations {
    pub(super) fn reserved(&self, uuid: [u8; 16]) -> bool {
        self.0.lock().unwrap().contains_key(&uuid)
    }

    pub(super) fn snapshot(&self) -> Vec<Resident> {
        let mut items: Vec<_> = self
            .0
            .lock()
            .unwrap()
            .values()
            .map(|p| (*p.item).clone())
            .collect();
        items.sort_unstable_by_key(Resident::id);
        items
    }
}

impl State {
    pub(super) fn restore_transfers(&mut self, chunks: &Chunks, live: &TickWorld) {
        let mut restored: Vec<_> = self
            .portals
            .0
            .lock()
            .unwrap()
            .extract_if(|_, pending| {
                let key = pending.item.chunk();
                pending.token.strong_count() == 0 && chunks.contains_key(&key) && live.owns(key)
            })
            .map(|(_, pending)| Arc::unwrap_or_clone(pending.item))
            .collect();
        restored.sort_unstable_by_key(Resident::id);
        for item in restored {
            match item {
                Resident::Item(item) => self.add_item(item),
                Resident::Orb(orb) => self.add_orb(orb),
            }
        }
    }

    pub(super) fn detach_ground(&mut self, sim: &mobs::Simulation, departures: Vec<Departure>) {
        for request in departures {
            let origin = request.origin();
            let uuid = request.uuid;
            let id = request.id;
            let Some(resident) = self
                .items
                .get(&origin)
                .and_then(|group| {
                    group
                        .iter()
                        .find(|item| item.id() == id && item.uuid() == uuid)
                })
                .cloned()
                .map(Resident::Item)
                .or_else(|| {
                    self.orbs
                        .get(&origin)
                        .and_then(|group| {
                            group
                                .iter()
                                .find(|orb| orb.id() == id && orb.uuid() == uuid)
                        })
                        .cloned()
                        .map(Resident::Orb)
                })
            else {
                continue;
            };
            let orb = matches!(resident, Resident::Orb(_));
            let mut pending = self.portals.0.lock().unwrap();
            if pending.contains_key(&uuid) {
                continue;
            }
            let item = Arc::new(resident);
            let token = Arc::new(());
            pending.insert(
                uuid,
                Pending {
                    item: item.clone(),
                    token: Arc::downgrade(&token),
                },
            );
            let source = self.portals.clone();
            if !request.submit(sim, move |world, checkpoints, departure| {
                world.arrive_ground(checkpoints, departure, source, token, item)
            }) {
                pending.remove(&uuid);
                continue;
            }
            self.slices.remove(id);
            if orb {
                let group = self.orbs.get_mut(&origin).unwrap();
                Arc::make_mut(group).retain(|entry| entry.id() != id);
                if group.is_empty() {
                    self.orbs.remove(&origin);
                }
            } else {
                let group = self.items.get_mut(&origin).unwrap();
                Arc::make_mut(group).retain(|entry| entry.id() != id);
                if group.is_empty() {
                    self.items.remove(&origin);
                }
            }
        }
    }
}

pub(in crate::play::world) struct GroundArrival {
    item: Resident,
    source: Reservations,
    token: Weak<()>,
}

impl World {
    fn arrive_ground(
        &self,
        checkpoints: &Arc<Checkpoints>,
        departure: Departure,
        source: Reservations,
        token: Arc<()>,
        original: Arc<Resident>,
    ) -> io::Result<()> {
        let Some(ground) = self.ground.get().filter(|_| !self.staged_copy()) else {
            return Ok(());
        };
        // Restore health, age, pickup delay, owner, thrower, metadata and UUID
        // through the same entity codec as a restart. Runtime IDs are local.
        let (mut item, original_pose, size) = match original.as_ref() {
            Resident::Item(item) => (
                Resident::Item(if departure.same_world() {
                    item.clone()
                } else {
                    GroundItem::from_nbt(ground.id()?, &item.to_nbt()?, &ground.registry)?
                }),
                item.tracking_pose().pose,
                [0.25; 2],
            ),
            Resident::Orb(orb) => (
                Resident::Orb(if departure.same_world() {
                    orb.clone()
                } else {
                    Orb::from_nbt(ground.id()?, &orb.to_nbt()?)?
                }),
                orb.tracking_pose().pose,
                [0.5; 2],
            ),
        };
        let Some((pose, ready)) =
            self.entity_portal_destination(&ground.registry, original_pose, size, &departure)?
        else {
            return Ok(());
        };
        if !game::allowed(pose.pos) {
            return Ok(());
        }
        match &mut item {
            Resident::Item(item) => item.arrive_portal(pose),
            Resident::Orb(orb) => orb.arrive_portal(pose),
        }
        let request = Arrival::Ground(Box::new(GroundArrival {
            item,
            source,
            token: Arc::downgrade(&token),
        }));
        self.place_entity(checkpoints, &departure, &ready, pose, request)
    }
}

impl GroundArrival {
    pub(in crate::play::world) fn survivor(&self, world: &World) -> Option<Resident> {
        let state = world.ground.get()?.state.lock().unwrap();
        match &self.item {
            Resident::Item(item) => state
                .items
                .get(&item.chunk())?
                .iter()
                .find(|v| v.id() == item.id())
                .cloned()
                .map(Resident::Item),
            Resident::Orb(orb) => Some(Resident::Orb(orb.clone())),
        }
    }

    pub(in crate::play::world) fn publish(
        &self,
        world: &World,
        chunks: &Chunks,
        checkpoints: &Checkpoints,
    ) -> io::Result<Option<bool>> {
        let (Some(_token), Some(ground)) = (self.token.upgrade(), world.ground.get()) else {
            return Ok(None);
        };
        let uuid = self.item.uuid();
        let key = match &self.item {
            Resident::Item(item) => item.chunk(),
            Resident::Orb(orb) => orb.tracking_pose().pose.chunk(),
        };
        if !ground.can_store(chunks, key) {
            return Ok(None);
        }
        let radius = ground.settings.merge_radius + 0.25;
        let [x, _, z] = match &self.item {
            Resident::Item(item) => item.pos(),
            Resident::Orb(orb) => orb.pos(),
        };
        let within = |coord: f64, key: i32| {
            let start = f64::from(key) * 16.;
            start <= coord + radius && start + 16. >= coord - radius
        };
        // Keep immutable groups while testing the collision ray. Never
        // consult a block or run a callback under the ground publication lock.
        let nearby: Vec<_> = {
            let Ok(mut state) = ground.state.try_lock() else {
                return Ok(Some(false));
            };
            if state
                .items
                .values()
                .any(|group| group.iter().any(|item| item.uuid() == uuid))
                || state
                    .orbs
                    .values()
                    .any(|group| group.iter().any(|orb| orb.uuid() == uuid))
            {
                return Ok(None);
            }
            if !Arc::ptr_eq(&self.source.0, &state.portals.0) {
                let Ok(pending) = state.portals.0.try_lock() else {
                    return Ok(Some(false));
                };
                if pending.contains_key(&uuid) {
                    return Ok(None);
                }
            }
            // ExperienceOrb has no postChangeDimension merge. A restored
            // orb selects a local follower and merges in the ordinary tick.
            if let Resident::Orb(orb) = &self.item {
                let Ok(mut source) = self.source.0.try_lock() else {
                    return Ok(Some(false));
                };
                if !source
                    .get(&uuid)
                    .is_some_and(|pending| pending.token.ptr_eq(&self.token))
                {
                    return Ok(None);
                }
                return Ok(Some(checkpoints.try_transfer(|| {
                    state.add_orb(orb.clone());
                    source.remove(&uuid);
                })));
            }
            chunks
                .iter()
                .filter(|(key, cell)| {
                    cell.editable
                        && !cell.copied
                        && ground.writable_entities(**key)
                        && within(x, key.x)
                        && within(z, key.z)
                })
                .filter_map(|(key, _)| state.items.get(key).map(|group| (*key, group.clone())))
                .collect()
        };
        let Resident::Item(mut item) = self.item.clone() else {
            return Ok(None);
        };
        let mut others: Vec<_> = nearby
            .iter()
            .flat_map(|(_, group)| group.iter())
            .filter(|other| {
                let [ox, _, oz] = other.pos();
                (x - ox).abs() <= radius && (z - oz).abs() <= radius
            })
            .collect();
        others.sort_unstable_by_key(|other| pickup::order(other));
        let mut edits = Vec::new();
        for other in others {
            let mut candidate = other.clone();
            if item.try_merge_with(
                &mut candidate,
                &ground.drop_rules(),
                &ground.registry,
                |[x, y, z]| ground.block(chunks, x, y, z),
            )? {
                edits.push(candidate);
                if item.is_removed() {
                    break;
                }
            }
        }
        let Ok(mut state) = ground.state.try_lock() else {
            return Ok(Some(false));
        };
        if !nearby.iter().all(|(key, group)| {
            state
                .items
                .get(key)
                .is_some_and(|now| Arc::ptr_eq(now, group))
        }) {
            return Ok(Some(false));
        }
        drop(nearby);
        let Ok(mut source) = self.source.0.try_lock() else {
            return Ok(Some(false));
        };
        if !source
            .get(&uuid)
            .is_some_and(|pending| pending.token.ptr_eq(&self.token))
        {
            return Ok(None);
        }
        Ok(Some(checkpoints.try_transfer(|| {
            // Moonrise inserts before merging. Keep the resulting swap-remove
            // order in the chunk list even if the new entity is consumed.
            item.pickup_order = state.slices.enter(item.id(), item.chunk());
            for replacement in edits {
                let key = replacement.chunk();
                let id = replacement.id();
                let group = Arc::make_mut(state.items.get_mut(&key).unwrap());
                let index = group.iter().position(|other| other.id() == id).unwrap();
                if replacement.is_removed() {
                    group.remove(index);
                    if group.is_empty() {
                        state.items.remove(&key);
                    }
                    state.slices.remove(id);
                } else {
                    group[index] = replacement;
                }
            }
            if item.is_removed() {
                state.slices.remove(item.id());
            } else {
                Arc::make_mut(state.items.entry(item.chunk()).or_default()).push(item);
            }
            source.remove(&uuid);
        })))
    }
}
