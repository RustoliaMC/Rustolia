//! A singly ridden vehicle is absent from simulation while the rider is
//! offline. Retain its real inventory in the same checkpoint as every
//! other resident, so stale player files cannot create duplicate entities.
use super::*;
use crate::mobs::Seat;
use crate::nbt::{Compound, Tag};
use std::collections::BTreeMap;

type Uuid = [u8; 16];
pub(super) type Riders = BTreeMap<Uuid, Uuid>;

#[derive(Clone)]
pub(in crate::play) enum Parked {
    Animal(Arc<Mob>),
    Boat(Arc<Boat>, Option<Arc<Mob>>),
}

impl Parked {
    // Keep the original rider together with the vehicle while the player
    // is offline. HitMob is only a collision view, never a saveable rider.
    pub(super) fn boat(boat: &Boat, mut rider: Option<Arc<Mob>>, id: i32) -> Self {
        let mut saved = boat.in_level(id, boat.pose);
        if let Some(rider) = &mut rider {
            saved.seat_mob(Arc::make_mut(rider));
        }
        Self::Boat(Arc::new(saved), rider)
    }

    pub(super) fn contains(&self, uuid: Uuid) -> bool {
        self.uuid() == uuid || matches!(self, Self::Boat(_, Some(rider)) if rider.uuid == uuid)
    }

    pub(in crate::play) fn id(&self) -> i32 {
        match self {
            Self::Animal(mob) => mob.id,
            Self::Boat(boat, _) => boat.id,
        }
    }

    pub(in crate::play) fn uuid(&self) -> Uuid {
        match self {
            Self::Animal(mob) => mob.uuid,
            Self::Boat(boat, _) => boat.uuid,
        }
    }
}

/// Under the rewards guard, take state before boats just as park_mount does.
/// A summon only needs state for a passenger. Resume already holds it while
/// removing the parked entry and must keep it until publication completes.
pub(super) fn publish_vehicle<'a>(
    vehicles: &Mutex<HashMap<ChunkPos, Vec<Boat>>>,
    state: impl FnOnce() -> std::sync::MutexGuard<'a, State>,
    boat: Boat,
    passenger: Option<Mob>,
) {
    let key = boat.pose.chunk();
    let mut residents = if passenger.is_some() {
        Some(state())
    } else {
        None
    };
    let mut boats = vehicles.lock().unwrap();
    if let (Some(state), Some(rider)) = (&mut residents, passenger) {
        state.insert(rider);
    }
    boats.entry(key).or_default().push(boat);
}

pub(super) fn mountable(mob: &Mob) -> bool {
    mob.health > 0.
        && mob.brain.cart.is_none()
        && mob.brain.mob_mount.is_none()
        && mob.mob_passenger().is_none()
        && mob.camel.rear_mob.is_none()
}

pub(super) fn capture(
    mobs: &mut Vec<Mob>,
    boats: &mut Vec<Boat>,
    parked: HashMap<Uuid, Parked>,
) -> Riders {
    let mut riders = Riders::new();
    for mob in mobs.iter() {
        if mountable(mob)
            && let Some(seat) = mob.sole_rider()
            && !parked.contains_key(&seat.uuid)
        {
            riders.insert(mob.uuid, seat.uuid);
        }
    }
    let nested: HashSet<_> = mobs.iter().filter(|mob| {
        mob.brain.cart.is_some() && (mob.mob_passenger().is_some() || mob.camel.rear_mob.is_some())
    }).filter_map(|mob| mob.brain.cart).collect();
    for boat in boats.iter() {
        if let Some(seat) = boat.sole_rider()
            && !parked.contains_key(&seat.uuid)
            && !nested.contains(&boat.id)
            && boat.mob_seats().count() <= 1
        {
            riders.insert(boat.uuid, seat.uuid);
        }
    }
    for (rider, mount) in parked {
        riders.insert(mount.uuid(), rider);
        match mount {
            Parked::Animal(mob) => mobs.push(Arc::unwrap_or_clone(mob)),
            Parked::Boat(boat, passenger) => {
                if let Some(mob) = passenger {
                    mobs.push(Arc::unwrap_or_clone(mob));
                }
                boats.push(Arc::unwrap_or_clone(boat));
            }
        }
    }
    riders
}

pub(super) fn write(root: &mut Compound, riders: Riders) {
    if riders.is_empty() {
        return;
    }
    let records = riders
        .into_iter()
        .map(|(mount, rider)| {
            let numbers = [&mount, &rider]
                .into_iter()
                .flat_map(|id| {
                    id.as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                })
                .collect();
            Tag::IntArray(numbers)
        })
        .collect();
    root.insert("Mounts", Tag::List(records));
}

pub(super) fn read(tag: Option<&Tag>, mobs: &[Mob], boats: &[Boat]) -> io::Result<Riders> {
    let Some(tag) = tag else {
        return Ok(Riders::new());
    };
    let Tag::List(records) = tag else {
        return Err(invalid("invalid mount list"));
    };
    let mut mounts = Riders::new();
    let mut players = HashSet::new();
    for record in records {
        let Tag::IntArray(values) = record else {
            return Err(invalid("invalid rider record"));
        };
        let [a, b, c, d, e, f, g, h] = values.as_slice() else {
            return Err(invalid("invalid rider UUID pair"));
        };
        let mount: Uuid = [*a, *b, *c, *d]
            .map(i32::to_be_bytes)
            .as_flattened()
            .try_into()
            .unwrap();
        let player: Uuid = [*e, *f, *g, *h]
            .map(i32::to_be_bytes)
            .as_flattened()
            .try_into()
            .unwrap();
        if player == [0; 16] || !players.insert(player) || mounts.insert(mount, player).is_some() {
            return Err(invalid("duplicate or empty rider UUID"));
        }
    }
    if mobs
        .iter()
        .filter(|m| mounts.contains_key(&m.uuid) && mountable(m))
        .count()
        + boats
            .iter()
            .filter(|b| {
                mounts.contains_key(&b.uuid)
                    && (b.occupant.is_none() || !b.is_cart() && b.chest.is_none())
                    && (!b.is_cart() || b.kind == Boat::CART)
            })
            .count()
        != mounts.len()
    {
        return Err(invalid("unknown or unrideable mount"));
    }
    Ok(mounts)
}

impl World {
    pub(in crate::play) fn parked_mount(&self, uuid: Uuid) -> Option<Parked> {
        self.mobs
            .get()?
            .state
            .lock()
            .unwrap()
            .parked
            .get(&uuid)
            .cloned()
    }

    /// Called only after the player's saved RootVehicle has been committed.
    /// The original vehicle must still carry only this rider.
    pub(in crate::play) fn park_mount(
        &self,
        seat: &Arc<Seat>,
        pos: ChunkPos,
        mount: Uuid,
        animal: bool,
    ) -> io::Result<()> {
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let seat = seat.clone();
        self.call(pos, move |chunks| {
            let Some(sim) = simulation.get() else { return };
            // Exclude checkpoint capture while transferring a chest between
            // the active boat collection and the parked vehicle map.
            let _checkpoint = sim.rewards.read().unwrap();
            for key in grid(pos) {
                if !live.owns(key) || !chunks.get(&key).is_some_and(|c| c.editable && !c.copied) {
                    continue;
                }
                let mut state = sim.state.lock().unwrap();
                if state.parked.contains_key(&seat.uuid) {
                    return;
                }
                if !animal {
                    if let Some(boat) = sim.park_pending_vehicle(key, mount, &seat) {
                        state.parked.insert(seat.uuid, boat);
                        return;
                    }
                    let mut boats = sim.boats.lock().unwrap();
                    let Some(group) = boats.get_mut(&key) else {
                        continue;
                    };
                    let Some(index) = group.iter().position(|boat| {
                        boat.uuid == mount
                            && boat.id == seat.entity
                            && boat.sole_rider().is_some_and(|r| Arc::ptr_eq(&r, &seat))
                    }) else {
                        continue;
                    };
                    // Retire the runtime ID along with its open inventory handles.
                    let Ok(id) = sim.allocate() else { return };
                    let passenger = if let Some((entity, actor)) = group[index].occupant.as_deref()
                    {
                        let pos = actor.pose.chunk();
                        if !live.owns(pos) {
                            return;
                        }
                        let Some(residents) = state.by_chunk.get_mut(&pos) else {
                            return;
                        };
                        let Some(at) = residents.iter().position(|mob| {
                            mob.id == *entity
                                && mob.uuid == actor.uuid
                                && mob.health > 0.
                                && mob.brain.cart == Some(seat.entity)
                        }) else {
                            return;
                        };
                        if residents[at].mob_passenger().is_some()
                            || residents[at].camel.rear_mob.is_some()
                            || group[index].mob_seats().count() > 1
                        {
                            return;
                        }
                        let mut mob = Arc::make_mut(residents).remove(at);
                        if residents.is_empty() {
                            state.by_chunk.remove(&pos);
                        }
                        mob.brain.cart = Some(id);
                        Some(Arc::new(mob))
                    } else {
                        None
                    };
                    let boat = group.remove(index);
                    if group.is_empty() {
                        boats.remove(&key);
                    }
                    state
                        .parked
                        .insert(seat.uuid, Parked::boat(&boat, passenger, id));
                    return;
                }
                if let Some(mob) = sim.park_pending_animal(key, mount, &seat) {
                    state
                        .parked
                        .insert(seat.uuid, Parked::Animal(Arc::new(mob)));
                    return;
                }
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let Some(index) = group.iter().position(|m| {
                    m.uuid == mount
                        && m.id == seat.entity
                        && mountable(m)
                        && m.sole_rider().is_some_and(|r| Arc::ptr_eq(&r, &seat))
                }) else {
                    continue;
                };
                // A later reattachment is a new entity lifetime on the wire.
                let Ok(id) = sim.allocate() else { return };
                let mut mob = Arc::make_mut(group).remove(index);
                if group.is_empty() {
                    state.by_chunk.remove(&key);
                }
                mob.id = id;
                mob.brain.rider = Default::default();
                mob.camel.rear = Default::default();
                mob.brain.ghast.extra = None;
                mob.brain.ghast.aboard = 0;
                mob.brain.controlled = false;
                mob.brain.path.clear();
                mob.horse.jump_pending = 0.;
                state
                    .parked
                    .insert(seat.uuid, Parked::Animal(Arc::new(mob)));
                break;
            }
        })
    }

    pub(in crate::play) fn resume_mount(
        &self,
        view: &View,
        seat: &Arc<Seat>,
        feet: [f64; 3],
        ride: bool,
    ) -> io::Result<Option<Parked>> {
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let events = husbandry::ride::Hook::new(self, seat);
        let seat = seat.clone();
        self.call(view.center, move |chunks| {
            let sim = simulation.get()?;
            let mut parked = sim.state.lock().unwrap().parked.get(&seat.uuid)?.clone();
            if parked.id() != seat.entity
                || sim.players.shot_player(seat.player, &live) != Some(seat.uuid)
            {
                return None;
            }
            let pose = match &mut parked {
                Parked::Animal(mob) => &mut Arc::make_mut(mob).pose,
                Parked::Boat(boat, _) => &mut Arc::make_mut(boat).pose,
            };
            // Folia only snaps a mount more than five blocks from its rider.
            let distance = pose
                .pos
                .into_iter()
                .zip(feet)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>();
            if distance > 25. {
                pose.pos = feet;
            }
            let key = pose.chunk();
            let loaded = chunks.get(&key)?;
            if !live.owns(key) || loaded.copied || !loaded.editable || !game::allowed(pose.pos) {
                return None;
            }
            // Cancellation of the initial spawn keeps the vehicle parked.
            // After spawn, a mount veto leaves it in the level without a rider.
            let chunk = || loaded.chunk.read().unwrap().clone();
            if let Parked::Boat(boat, Some(rider)) = &mut parked {
                Arc::make_mut(boat).seat_mob(Arc::make_mut(rider));
                if !sim.approve_creature(rider, CreatureSpawnReason::Mount, chunk) {
                    return None;
                }
            }
            let attached = match &parked {
                Parked::Animal(mob) => {
                    if !sim.approve_creature(mob, CreatureSpawnReason::Mount, chunk) {
                        return None;
                    }
                    ride && events
                        .as_ref()
                        .is_none_or(|hook| hook.fire(chunks, mob, true, true))
                }
                Parked::Boat(boat, _) => {
                    if events
                        .as_ref()
                        .is_some_and(|hook| !hook.create_boat(boat, chunk()))
                    {
                        return None;
                    }
                    ride && events
                        .as_ref()
                        .is_none_or(|hook| hook.boat(chunks, boat, true, true))
                }
            } && sim.players.shot_player(seat.player, &live) == Some(seat.uuid);
            if attached {
                match &mut parked {
                    Parked::Animal(mob) => Arc::make_mut(mob).brain.rider = Arc::downgrade(&seat),
                    Parked::Boat(boat, passenger) => {
                        let boat = Arc::make_mut(boat);
                        boat.attach_saved(&seat);
                        if let Some(rider) = passenger {
                            boat.seat_mob(Arc::make_mut(rider));
                            let cell = rider.pose.chunk();
                            if !live.owns(cell)
                                || !chunks.get(&cell).is_some_and(|c| c.editable && !c.copied)
                            {
                                return None;
                            }
                        }
                    }
                }
            }
            let _checkpoint = sim.rewards.read().unwrap();
            let mut state = sim.state.lock().unwrap();
            if state.parked.get(&seat.uuid)?.id() != seat.entity {
                return None;
            }
            state.parked.remove(&seat.uuid);
            let result = attached.then(|| parked.clone());
            match parked {
                Parked::Animal(mob) => state.insert(Arc::unwrap_or_clone(mob)),
                Parked::Boat(boat, passenger) => {
                    publish_vehicle(
                        &sim.boats,
                        || state,
                        Arc::unwrap_or_clone(boat),
                        passenger.map(Arc::unwrap_or_clone),
                    );
                }
            }
            result
        })
    }
}

#[test]
fn passenger_summon_allows_disconnect_owner_to_park_while_holding_state() -> io::Result<()> {
    use std::sync::{Barrier, RwLock};

    let rewards = RwLock::new(());
    let state = Mutex::new(State::default());
    let pose = EntityPose::default();
    let mut cart = Boat::new(1, [1; 16], Boat::CART, pose);
    let mut rider = Mob::new(2, Kind::Cow, pose, false)?;
    cart.seat_mob(&mut rider);
    let remote = EntityPose {
        pos: [4096., 64., 0.],
        ..pose
    };
    let mut boat = Boat::new(3, [3; 16], "minecraft:oak_boat", remote);
    let seat = Arc::new(Seat::new(3, 7, [4; 16]));
    boat.attach_saved(&seat);
    let boats = Mutex::new(HashMap::from([(remote.chunk(), vec![boat])]));
    let entering_state = Barrier::new(2);

    std::thread::scope(|scope| {
        let _checkpoint = rewards.read().unwrap();
        let mut parking = state.lock().unwrap();
        scope.spawn(|| {
            let _checkpoint = rewards.read().unwrap();
            publish_vehicle(
                &boats,
                || {
                    entering_state.wait();
                    state.lock().unwrap()
                },
                cart,
                Some(rider),
            );
        });
        // Try once instead of hanging both owners on a lock-order regression.
        entering_state.wait();
        let mut vehicles = boats
            .try_lock()
            .expect("summon held boats while awaiting state");
        let vehicle = vehicles.remove(&remote.chunk()).unwrap().pop().unwrap();
        assert!(Arc::ptr_eq(&vehicle.sole_rider().unwrap(), &seat));
        parking
            .parked
            .insert(seat.uuid, Parked::boat(&vehicle, None, 4));
    });

    let state = state.into_inner().unwrap();
    assert_eq!(state.parked[&seat.uuid].uuid(), [3; 16]);
    let rider = &state.by_chunk[&pose.chunk()][0];
    let boats = boats.into_inner().unwrap();
    let cart = &boats[&pose.chunk()][0];
    assert_eq!(rider.brain.cart, Some(cart.id));
    let (id, occupant) = cart.occupant.as_deref().unwrap();
    assert_eq!((*id, occupant.uuid), (rider.id, rider.uuid));
    Ok(())
}
