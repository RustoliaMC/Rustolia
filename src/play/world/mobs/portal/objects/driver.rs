//! Each passenger connection prepares its own login on the far side.
//! The source retains the only saveable copy until both schedulers accept
//! the handoff. Neither tick owner waits on the other or on a client.
use super::*;
use crate::mobs::Seat;
use crate::play::roster::Pose;

mod group;
use group::Group;
pub(in crate::play::world::mobs::portal) use group::Offer;

impl Simulation {
    /// The rider can disconnect between contact and its next poll. Park
    /// exactly the vehicle referenced by the freshly saved RootVehicle.
    pub(in crate::play::world::mobs) fn park_pending_vehicle(
        &self,
        key: ChunkPos,
        uuid: [u8; 16],
        seat: &Arc<Seat>,
    ) -> Option<Parked> {
        let mut pending = self
            .portals
            .objects
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let record = pending.get(&uuid)?;
        let boat = record.value.vehicle()?;
        if record.token.strong_count() != 0
            || boat.pose.chunk() != key
            || boat.id != seat.entity
            || !boat.sole_rider().is_some_and(|s| Arc::ptr_eq(&s, seat))
            || record.riders().len() > 1
            || record.riders().any(|m| {
                m.mob_passenger().is_some()
                    || m.camel.rear_mob.is_some()
                    || !self.owner.upgrade().is_some_and(|live| live.owns(m.pose.chunk()))
            })
        {
            return None;
        }
        let passenger = record.riders().next().cloned().map(Arc::new);
        let saved = Parked::boat(boat, passenger, self.allocate().ok()?);
        let removed = pending.remove(&uuid);
        drop(pending);
        drop(removed);
        Some(saved)
    }
    pub(in crate::play::world::mobs) fn park_pending_animal(
        &self,
        key: ChunkPos,
        uuid: [u8; 16],
        seat: &Arc<Seat>,
    ) -> Option<Mob> {
        let mut pending = self
            .portals
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let record = pending.get(&uuid)?;
        let mob = record.source.first()?;
        if record.token.strong_count() != 0
            || record.source.len() != 1
            || mob.pose.chunk() != key
            || mob.id != seat.entity
            || !mob.sole_rider().is_some_and(|s| Arc::ptr_eq(&s, seat))
        {
            return None;
        }
        let mut saved = mob.clone();
        saved.id = self.allocate().ok()?;
        saved.brain.rider = Weak::new();
        saved.camel.rear = Weak::new();
        saved.brain.controlled = false;
        saved.brain.path.clear();
        saved.horse.jump_pending = 0.;
        let removed = pending.remove(&uuid);
        drop(pending);
        drop(removed);
        Some(saved)
    }
}

enum Reservation {
    Boat(Manifest),
    Animal(super::super::Manifest),
}

enum MountTree {
    Boat(Arc<Object>),
    Animal(Arc<Vec<Mob>>),
}

pub(in crate::play) struct Trip {
    source: Reservation,
    group: Arc<Group>,
    index: usize,
    mount: MountTree,
    request: Arc<Departure>,
}

impl Drop for Trip {
    fn drop(&mut self) {
        self.group.abort();
    }
}

impl World {
    /// RootVehicle must reflect the live rider, not the abbreviated
    /// HitMob used for collisions. The level checkpoint remains the
    /// authority if a player file outlives the matching vehicle.
    pub(in crate::play) fn saved_ridden_boat(
        &self,
        boat: &Boat,
    ) -> io::Result<crate::nbt::Compound> {
        use crate::nbt::Tag;
        let mut fields = boat.saved_vehicle()?;
        if let Some((id, actor)) = boat.occupant.as_deref()
            && let Some(sim) = self.mobs.get()
        {
            let matches = |m: &Mob| {
                m.id == *id
                    && m.uuid == actor.uuid
                    && m.brain.cart == Some(boat.id)
                    && m.health > 0.
            };
            let state = sim.state.lock().unwrap_or_else(|e| e.into_inner());
            let rider = grid(boat.pose.chunk())
                .filter_map(|key| state.by_chunk.get(&key))
                .flat_map(|group| group.iter())
                .find(|m| matches(m))
                .cloned()
                .map(Arc::new)
                .or_else(|| {
                    let pending = sim
                        .portals
                        .objects
                        .0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    pending.get(&boat.uuid)?.riders().find(|m| matches(m)).cloned().map(Arc::new)
                });
            drop(state);
            if let Some(rider) = rider {
                fields.insert("Passengers", Tag::List(vec![Tag::Compound(rider.save())]));
            }
        }
        Ok(fields)
    }

    // Read in publication order. The owner may have parked or restored a
    // mount between this connection's polls, but it cannot do either between
    // the resident lookup and the corresponding pending lookup.
    pub(in crate::play) fn ridden_vehicle(
        &self,
        center: ChunkPos,
        uuid: [u8; 16],
        seat: &Arc<Seat>,
    ) -> Option<Boat> {
        let sim = self.mobs.get()?;
        let boats = sim.boats.lock().unwrap_or_else(|e| e.into_inner());
        let matches = |b: &Boat| b.uuid == uuid && b.id == seat.entity && b.carries(seat);
        if let Some(boat) = grid(center)
            .filter_map(|key| boats.get(&key))
            .flatten()
            .find(|b| matches(b))
        {
            return Some(boat.clone());
        }
        let pending = sim
            .portals
            .objects
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let boat = pending.get(&uuid)?.value.vehicle()?;
        matches(boat).then(|| boat.clone())
    }

    pub(in crate::play) fn ridden_animal(
        &self,
        center: ChunkPos,
        seat: &Arc<Seat>,
    ) -> Option<(Arc<Vec<Mob>>, usize)> {
        let sim = self.mobs.get()?;
        let state = sim.state.lock().unwrap_or_else(|e| e.into_inner());
        let matches = |m: &Mob| m.id == seat.entity && m.carries_player(seat);
        for group in grid(center).filter_map(|key| state.by_chunk.get(&key)) {
            if let Some(index) = group.iter().position(matches) {
                return Some((group.clone(), index));
            }
        }
        let pending = sim
            .portals
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let record = pending
            .values()
            .find(|record| record.source.first().is_some_and(matches))?;
        Some((record.source.clone(), 0))
    }

    pub(in crate::play) fn claim_vehicle(&self, uuid: [u8; 16], seat: &Arc<Seat>) -> Option<Trip> {
        let source = &self.mobs.get()?.portals.objects.0;
        let mut pending = source.lock().unwrap_or_else(|e| e.into_inner());
        let record = pending.get_mut(&uuid)?;
        let tree = record.value.clone();
        record.driver.as_mut()?.claim(
            seat,
            self.dimension(),
            &mut record.token,
            Reservation::Boat(source.clone()),
            || MountTree::Boat(tree),
        )
    }

    pub(in crate::play) fn claim_animal(&self, seat: &Arc<Seat>) -> Option<Trip> {
        let source = &self.mobs.get()?.portals.pending;
        let mut pending = source.lock().unwrap_or_else(|e| e.into_inner());
        let record = pending.values_mut().find(|record| {
            record
                .source
                .first()
                .is_some_and(|mob| mob.id == seat.entity && mob.carries_player(seat))
        })?;
        let tree = record.source.clone();
        record.driver.as_mut()?.claim(
            seat,
            self.dimension(),
            &mut record.token,
            Reservation::Animal(source.clone()),
            || MountTree::Animal(tree),
        )
    }
}

// Both connections hold the same destination tickets and every new seat
// until each has installed its own. A rear passenger cannot become driver
// just by reaching the destination owner first.
struct Plan {
    _ready: PortalSnapshot,
    mount: Parked,
    tree: Arc<Vec<Mob>>,
    seats: Vec<Arc<Seat>>,
    positions: Vec<[f64; 3]>,
}

pub(in crate::play) struct DriverLanding {
    trip: Trip,
    pub(in crate::play) seat: Arc<Seat>,
    pub(in crate::play) mount: Parked,
    tree: Arc<Vec<Mob>>,
    pub(in crate::play) rider: Pose,
}

impl Trip {
    pub(in crate::play) fn destination(&self) -> Dimension {
        self.request.entry.to
    }

    fn plan(&self, destination: &World) -> io::Result<Option<Plan>> {
        let Some(sim) = destination
            .mobs
            .get()
            .filter(|sim| sim.dimension == self.destination() && !destination.staged_copy())
        else {
            return Ok(None);
        };
        let (old, size) = match &self.mount {
            MountTree::Animal(tree) => (tree[0].pose, tree[0].dimensions().map(|v| v as f32)),
            MountTree::Boat(tree) => {
                let b = tree.vehicle().expect("vehicle portal reservation");
                let body = b.body();
                (
                    b.pose,
                    [
                        (body.max[0] - body.min[0]) as f32,
                        (body.max[1] - body.min[1]) as f32,
                    ],
                )
            }
        };
        let Some((pose, ready)) =
            destination.entity_portal_destination(&sim.registry, old, size, &self.request)?
        else {
            return Ok(None);
        };
        if !game::allowed(pose.pos) {
            return Ok(None);
        }
        let (mount, tree, seats, positions) = match &self.mount {
            MountTree::Boat(value) => {
                let source = value.vehicle().expect("vehicle portal reservation");
                let id = if self.request.same_world() {
                    source.id
                } else {
                    sim.allocate()?
                };
                let mut boat = source.in_level(id, pose);
                // portalToAsync calls setPortalCooldown on the detached
                // tree, before the passengers are reattached. A gateway
                // instead uses teleportAsync and keeps the contact timer.
                if self.request.entry.gateway.is_none() {
                    boat.portal_cooldown = DELAY.into();
                }
                let seats = self.group.seats(id);
                boat.attach_transferred(&seats);
                let tree = restore_vehicle_riders(
                    sim, &self.request, source, value.riders().as_slice(), &mut boat,
                )?;
                let positions = seats.iter().map(|seat| boat.rider_pos(seat)).collect();
                (Parked::Boat(Arc::new(boat), None), tree, seats, positions)
            }
            MountTree::Animal(originals) => {
                let source = &originals[0];
                let mut tree = originals.iter()
                    .map(|original| restore_mob(sim, original, &self.request))
                    .collect::<io::Result<Vec<_>>>()?;
                let mob = &mut tree[0];
                let seats = self.group.seats(mob.id);
                if self.request.entry.gateway.is_some() {
                    mob.portal_cooldown = source.portal_cooldown;
                }
                mob.pose = pose;
                mob.brain.head_yaw = pose.rotation[0];
                mob.brain.last_head_yaw = pose.rotation[0];
                mob.brain.rider = Weak::new();
                mob.camel.rear = Weak::new();
                let slots: Vec<_> = source.portal_player_seats().map(|(slot, _)| slot).collect();
                if slots.len() != seats.len() {
                    return Ok(None);
                }
                for (&slot, seat) in slots.iter().zip(&seats) {
                    if slot == 0 {
                        mob.brain.rider = Arc::downgrade(seat);
                    } else {
                        mob.camel.rear = Arc::downgrade(seat);
                    }
                }
                let now = sim.clock.game_time();
                if mob.kind.camel() {
                    mob.camel.stand_at(now);
                    mob.camel.locked = false;
                }
                let mut positions = Vec::with_capacity(seats.len());
                for slot in slots {
                    let mut pos = pose.pos;
                    if mob.kind.camel() {
                        let offset = mob.camel_attachment(slot == 0, now);
                        pos = std::array::from_fn(|i| pos[i] + offset[i]);
                    } else {
                        pos[1] += mob.kind.seat_height();
                    }
                    pos[1] -= 0.6;
                    positions.push(pos);
                }
                for rider in &mut tree[1..] {
                    rotate_passenger(sim, &self.request, rider, source.pose.rotation[0], pose.rotation[0]);
                }
                restore_mob_seats(originals, &mut tree);
                restore_rider_leashes(originals, &mut tree, None);
                (Parked::Animal(Arc::new(tree[0].clone())), tree, seats, positions)
            }
        };
        if positions.iter().any(|&pos| !game::allowed(pos)) {
            return Ok(None);
        }
        Ok(Some(Plan {
            _ready: ready,
            mount,
            tree: Arc::new(tree),
            seats,
            positions,
        }))
    }

    pub(in crate::play) fn prepare(
        self,
        destination: &World,
        rider: Pose,
    ) -> io::Result<Option<DriverLanding>> {
        let plan = self.group.plan.get_or_init(|| self.plan(destination));
        let Some(plan) = plan
            .as_ref()
            .map_err(|e| io::Error::new(e.kind(), e.to_string()))?
        else {
            return Ok(None);
        };
        let mount = plan.mount.clone();
        let seat = plan.seats[self.index].clone();
        let pos = plan.positions[self.index];
        let pose = |m: &Parked| match m {
            Parked::Animal(mob) => mob.pose,
            Parked::Boat(boat, _) => boat.pose,
        };
        let old = match &self.mount {
            MountTree::Animal(tree) => tree[0].pose,
            MountTree::Boat(tree) => tree.vehicle().expect("vehicle portal reservation").pose,
        };
        let pose = pose(&mount);
        let mut rotation = rider.rotation;
        let entry = self.request.entry;
        if let Some(gateway) = entry.gateway {
            rotation = gateway.target.rotation;
        } else if entry.end {
            if entry.to == Dimension::End {
                rotation[0] = 90.;
            }
        } else if pose.rotation[0] != old.rotation[0] {
            rotation[0] += 90.;
        }
        if matches!(&mount, Parked::Boat(boat, _) if !boat.is_cart()) {
            let yaw = (rotation[0] - pose.rotation[0] + 180.).rem_euclid(360.) - 180.;
            rotation[0] += yaw.clamp(-105., 105.) - yaw;
        }
        let rider = Pose {
            pos,
            rotation,
            grounded: false,
        };
        let tree = plan.tree.clone();
        Ok(Some(DriverLanding {
            trip: self,
            seat,
            mount,
            tree,
            rider,
        }))
    }
}

impl DriverLanding {
    pub(in crate::play) fn resets_cooldown(&self) -> bool {
        self.trip.request.entry.gateway.is_none()
    }

    fn pose(&self) -> EntityPose {
        match &self.mount {
            Parked::Animal(m) => m.pose,
            Parked::Boat(b, _) => b.pose,
        }
    }

    /// Called after the paused player dispatcher has moved. A checkpoint
    /// can be waiting for this connection, so a busy barrier must refuse
    /// immediately. The dispatcher can then return to its original owner.
    pub(in crate::play) fn publish(&self, world: &World, checks: &Arc<Checkpoints>) -> bool {
        self.trip.group.accept(self.rider.chunk(), |other| {
            self.commit(world, checks, other)
        })
    }

    fn commit(&self, world: &World, checks: &Arc<Checkpoints>, other: ChunkPos) -> bool {
        let key = self.pose().chunk();
        let rider = self.rider.chunk();
        let mobs = world.mobs.clone();
        let live = world.live.clone();
        let checks = checks.clone();
        let token = Arc::downgrade(&self.trip.group.token);
        let arrival = match (&self.trip.source, &self.mount) {
            (Reservation::Boat(source), Parked::Boat(boat, _)) => {
                Arrival::Object(Box::new(Delivery {
                    source: source.clone(),
                    token,
                    dest: Object::VehicleTree(boat.as_ref().clone(), self.tree.clone()),
                }))
            }
            (Reservation::Animal(source), Parked::Animal(_)) => Arrival::Living(Party {
                source: source.clone(),
                token,
                tree: self.tree.as_ref().clone(),
            }),
            _ => return false,
        };
        let tree = self.tree.clone();
        let result = world.call(key, move |chunks| {
            let Some(sim) = mobs.get() else { return false };
            if !live.owns(key)
                || !live.owns(rider)
                || !live.owns(other)
                || tree.iter().any(|mob| !chunks.get(&mob.pose.chunk()).is_some_and(|cell|
                    cell.editable && !cell.copied && cell.writing.strong_count() == 0))
                || !chunks
                    .get(&key)
                    .is_some_and(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            {
                return false;
            }
            let Ok(_publication) = sim.rewards.try_read() else {
                return false;
            };
            match arrival {
                Arrival::Object(record) => record.publish(sim, &checks) == Some(true),
                Arrival::Living(record) => record.publish(sim, &checks) == Some(true),
                _ => false,
            }
        });
        if matches!(result, Ok(true)) {
            return true;
        }
        // A timed-out owner task can still be running. Invalidate the
        // exact uncommitted callback under the lock checked at insertion.
        let uuid = self.mount.uuid();
        let cancelled = |token: &mut Weak<()>| {
            if token.ptr_eq(&Arc::downgrade(&self.trip.group.token)) {
                *token = Weak::new();
                true
            } else {
                false
            }
        };
        !match &self.trip.source {
            Reservation::Boat(source) => source
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&uuid)
                .is_some_and(|r| cancelled(&mut r.token)),
            Reservation::Animal(source) => source
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&uuid)
                .is_some_and(|r| cancelled(&mut r.token)),
        }
    }

    pub(in crate::play) fn finish(&self, world: &World) -> io::Result<()> {
        if !self.trip.group.last_installed() {
            return Ok(());
        }
        let pose = self.pose();
        let key = pose.chunk();
        world.retain_portal(key)?;
        if world
            .mobs
            .get()
            .is_none_or(|sim| sim.portals.events.is_none())
        {
            return Ok(());
        }
        let mobs = world.mobs.clone();
        let seat = self.seat.clone();
        let animal = matches!(self.mount, Parked::Animal(_));
        let mut entry = self.trip.request.entry;
        entry.origin.rotation = pose.rotation;
        entry.pos = pose.pos.map(|n| n.floor() as i32);
        world.call(key, move |chunks| {
            let (Some(sim), Some(cell)) = (mobs.get(), chunks.get(&key)) else {
                return;
            };
            let chunk = cell.chunk.read().unwrap().clone();
            let groups;
            let vehicle;
            let actor = if animal {
                groups = sim.mob_snapshot(key);
                let Some(mob) = groups
                    .iter()
                    .flat_map(|g| g.iter())
                    .find(|m| m.id == seat.entity && m.carries_player(&seat))
                else {
                    return;
                };
                Actor::Mob(mob)
            } else {
                let Some(boat) = sim.find_boat(key, seat.entity).filter(|b| b.carries(&seat))
                else {
                    return;
                };
                vehicle = boat;
                Actor::Object(vehicle.subject())
            };
            let _ = sim.portal_event(actor, entry, MobPortalAction::Post, &chunk);
        })
    }
}
