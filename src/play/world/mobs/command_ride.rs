//! RideCommand runs on the target's owner. The selected vehicle must be
//! present on that same owner when it executes. Never unload or steal a
//! passenger while the plugin hook is deciding whether the link may change.
use super::*;
use crate::commands::{data::Candidate, view::RideResult as Status};
use crate::mobs::Seat;
use husbandry::ride::Hook;

fn resident(chunks: &Chunks, owner: &TickWorld, key: ChunkPos) -> bool {
    owner.owns(key)
        && chunks.get(&key).is_some_and(|c| c.editable && !c.copied)
        && owner
            .chunk_state(key)
            .is_some_and(|c| c.status == FullChunkStatus::EntityTicking)
}

fn animal(sim: &Simulation, key: ChunkPos, id: i32, uuid: Option<[u8; 16]>) -> Option<Mob> {
    let state = sim.state.lock().unwrap();
    state
        .by_chunk
        .get(&key)?
        .iter()
        .find(|m| m.id == id && m.health > 0. && uuid.is_none_or(|uid| uid == m.uuid))
        .cloned()
}

fn replace(state: &mut State, from: ChunkPos, mob: Mob) -> bool {
    let Some(group) = state.by_chunk.get_mut(&from) else {
        return false;
    };
    let Some(index) = group
        .iter()
        .position(|m| m.id == mob.id && m.uuid == mob.uuid && m.health > 0.)
    else {
        return false;
    };
    if from == mob.pose.chunk() {
        Arc::make_mut(group)[index] = mob;
    } else {
        Arc::make_mut(group).remove(index);
        if group.is_empty() {
            state.by_chunk.remove(&from);
        }
        state.insert(mob);
    }
    true
}

fn boat_space(boat: &Boat) -> bool {
    let capacity = if boat.chest.is_some() || boat.is_cart() {
        1
    } else {
        2
    };
    (!boat.is_cart() || boat.kind == Boat::CART) && boat.passengers().len() < capacity
}

impl WorldAccess {
    // Vehicle first, then the real seat order (including non-player riders).
    pub fn plugin_mounts(&self, id: i32) -> Option<Vec<i32>> {
        let mobs = self.mobs.upgrade()?;
        let sim = mobs.get()?;
        {
            let state = sim.state.try_lock().ok()?;
            if let Some(mob) = state.by_chunk.values().flat_map(|group| group.iter())
                .find(|mob| mob.id == id && mob.health > 0.)
            {
                let mut links = vec![mob.brain.mob_mount.or(mob.brain.cart).unwrap_or(0)];
                links.extend(mob.rider_ids().into_iter().flatten());
                return Some(links);
            }
        }
        let boats = sim.boats.try_lock().ok()?;
        let boat = boats.values().flat_map(|group| group.iter()).find(|boat| boat.id == id)?;
        let mut links = vec![0];
        links.extend(boat.passengers());
        Some(links)
    }

    pub fn plugin_player_riders(&self, id: i32) -> Option<Vec<i32>> {
        let mobs = self.mobs.upgrade()?;
        let state = mobs.get()?.state.try_lock().ok()?;
        let mut riders: Vec<_> = state.by_chunk.values().flat_map(|group| group.iter())
            .filter(|mob| mob.health > 0. && mob.brain.mob_mount == Some(id))
            .map(|mob| mob.id).collect();
        riders.sort_unstable();
        Some(riders)
    }

    pub fn plugin_ride_player(&self, id: i32, player: i32, mount: bool) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        sim.players.check_plugin_owner(player)?;
        let Some(target) = sim.players.mob_targets().into_iter().find(|target| target.id == player)
            else { return Ok(false) };
        let key = EntityPose { pos: target.pos, ..Default::default() }.chunk();
        let mut state = sim.state.try_lock().map_err(|_| Unavailable)?;
        let Some((source, mut mob)) = state.by_chunk.iter().find_map(|(&key, group)| {
            group.iter().find(|mob| mob.id == id && mob.health > 0.).map(|mob| (key, mob.clone()))
        }) else { return Ok(false) };
        if !self.live.owns(source) || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if mount {
            if mob.brain.mob_mount.is_some() || mob.brain.cart.is_some() {
                return Ok(false);
            }
            mob.brain.mob_mount = Some(player);
            mob.pose.pos = target.pos;
            mob.pose.pos[1] = target.body.max[1];
            mob.pose.motion = [0.; 3];
            mob.pose.grounded = false;
            mob.fall_distance = 0.;
        } else if mob.brain.mob_mount == Some(player) {
            release(&mut mob, target.body.max[1]);
        } else {
            return Ok(false);
        }
        Ok(replace(&mut state, source, mob))
    }

    pub fn plugin_ride_mob(&self, id: i32, mount: i32) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let world = self.world.upgrade().ok_or(Unavailable)?;
        let rider = world.ride_candidate(id).ok_or(Unavailable)?;
        let vehicle = if mount == 0 {
            None
        } else {
            let target = world.ride_candidate(mount).ok_or(Unavailable)?;
            self.check_plugin_entity_owner(target.chunk(), mount)?;
            Some(target)
        };
        let apply = world.ride_mob_action(rider, vehicle);
        self.with_plugin_entity_column(rider.chunk(), id, |chunks| {
            Ok(matches!(apply(chunks), Status::Mounted | Status::Dismounted(_)))
        })
    }
}

impl World {
    pub(in crate::play) fn ride_candidate(&self, id: i32) -> Option<Candidate> {
        let sim = self.mobs.get()?;
        let mut target = None;
        let selector = crate::commands::data::Selector::all_entities();
        {
            let state = sim.state.try_lock().ok()?;
            if let Some(mob) = state.by_chunk.values().flat_map(|group| group.iter())
                .find(|mob| mob.id == id && mob.health > 0.)
            {
                selector.consider(&mut target, [0.; 3], mob.pose.pos, id, mob.uuid, mob.kind.id(), None);
                return target;
            }
        }
        let boats = sim.boats.try_lock().ok()?;
        let boat = boats.values().flat_map(|group| group.iter()).find(|boat| boat.id == id)?;
        selector.consider(&mut target, [0.; 3], boat.pose.pos, id, boat.uuid, boat.kind, None);
        target
    }

    pub(in crate::play) fn command_board(
        &self,
        center: ChunkPos,
        seat: &Arc<Seat>,
        target: Candidate,
        fire_events: bool,
    ) -> io::Result<Result<Parked, Status>> {
        if self.staged_copy() {
            return Ok(Err(Status::Failed));
        }
        let simulation = self.mobs.clone();
        let owner = self.live.clone();
        let seat = seat.clone();
        let events = if fire_events { Hook::new(self, &seat) } else { None };
        self.dispatch(center, RequestMode::Resident, move |chunks| {
            let key = target.chunk();
            if !owner.owns(key) {
                return Err(Status::CrossRegion);
            }
            if target.kind == "minecraft:player" {
                return Err(Status::Player);
            }
            if !resident(chunks, &owner, key) {
                return Err(Status::Missing);
            }
            let sim = simulation.get().ok_or(Status::Missing)?;
            let (result, pos) = if Kind::from_id(target.kind).is_some() {
                let mut vehicle =
                    animal(sim, key, target.id, Some(target.uuid)).ok_or(Status::Missing)?;
                vehicle.promote_rider();
                let rear = vehicle.front_rider().is_some();
                if (rear && (!vehicle.kind.camel() || vehicle.camel.rear.strong_count() > 0))
                    || fire_events && (vehicle.brain.cart.is_some() || vehicle.brain.mob_mount.is_some())
                    || vehicle.mob_passenger().is_some()
                    || events.is_some_and(|h| !h.fire(chunks, &vehicle, true, true))
                {
                    return Err(Status::Failed);
                }
                if rear {
                    vehicle.camel.rear = Arc::downgrade(&seat)
                } else {
                    vehicle.brain.rider = Arc::downgrade(&seat)
                }
                let pos = vehicle.pose.pos;
                if !replace(&mut sim.state.lock().unwrap(), key, vehicle.clone()) {
                    return Err(Status::Missing);
                }
                (Parked::Animal(Arc::new(vehicle)), pos)
            } else {
                let vehicle = sim
                    .find_boat(key, target.id)
                    .filter(|b| b.uuid == target.uuid && b.pose.chunk() == key)
                    .ok_or(Status::Failed)?;
                if !boat_space(&vehicle)
                    || events.is_some_and(|h| !h.boat(chunks, &vehicle, true, true))
                {
                    return Err(Status::Failed);
                }
                let mut boats = sim.boats.lock().unwrap();
                let current = boats
                    .get_mut(&key)
                    .and_then(|list| {
                        list.iter_mut()
                            .find(|b| b.id == vehicle.id && b.uuid == vehicle.uuid)
                    })
                    .ok_or(Status::Missing)?;
                let mut riders = current.driver_seats().collect::<Vec<_>>();
                riders.push(seat.clone());
                current.attach_transferred(&riders);
                (
                    Parked::Boat(Arc::new(current.clone()), None),
                    current.pose.pos,
                )
            };
            sim.vehicle_event(chunks, pos, "minecraft:entity_mount", seat.player);
            Ok(result)
        })
    }

    pub(in crate::play) fn spear_mob_effects(
        &self,
        view: &View,
        hit: Hit,
        rider: Option<Candidate>,
    ) -> io::Result<Option<[f64; 3]>> {
        let center = view.center;
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let dismount = rider
            .filter(|target| target.id == hit.entity)
            .map(|target| self.ride_mob_action(target, None));
        self.call(center, move |chunks| {
            let sim = simulation.get()?;
            let (key, _, mob) = sim.melee_target(chunks, center, &hit)?;
            if !live.owns(key) || mob.likes(hit.uuid) || mob.invulnerable {
                return None;
            }
            let dismounted =
                dismount.is_some_and(|apply| matches!(apply(chunks), Status::Dismounted(_)));
            if hit.knockback == [0.; 2] {
                return dismounted.then_some(mob.pose.pos);
            }
            // Re-read after vehicle exit, which can change position and
            // clears passenger motion. Never overwrite a replacement actor.
            let mut state = sim.state.lock().unwrap();
            let group = state.by_chunk.get_mut(&key)?;
            let target = Arc::make_mut(group).iter_mut().find(|other| {
                other.id == mob.id && other.uuid == mob.uuid && other.health > 0.
            })?;
            let motion = hit.spear_push(
                target.pose.motion,
                target.pose.grounded,
                target.knockback_scale(),
            );
            if target.pose.motion != motion {
                target.pose.motion = motion;
                target.brain.impulse_revision = target.brain.impulse_revision.wrapping_add(1);
            }
            Some(target.pose.pos)
        })
    }

    pub(in crate::play) fn command_ride_mob(
        &self,
        target: Candidate,
        vehicle: Option<Candidate>,
    ) -> io::Result<Status> {
        let center = target.chunk();
        if self.staged_copy()
            || !self
                .live
                .chunk_state(center)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
        {
            return Ok(Status::Missing);
        }
        let apply = self.ride_mob_action(target, vehicle);
        self.dispatch(center, RequestMode::Resident, move |chunks| apply(chunks))
    }

    fn ride_mob_action(
        &self,
        target: Candidate,
        vehicle: Option<Candidate>,
    ) -> impl FnOnce(&mut Chunks) -> Status + Send + 'static + use<> {
        let center = target.chunk();
        let simulation = self.mobs.clone();
        let owner = self.live.clone();
        move |chunks| {
            if !resident(chunks, &owner, center) {
                return Status::Missing;
            }
            if vehicle.is_some_and(|v| !owner.owns(v.chunk())) {
                return Status::CrossRegion;
            }
            if Kind::from_id(target.kind).is_none() {
                return if vehicle.is_none() {
                    Status::NotRiding
                } else if vehicle.is_some_and(|v| v.id == target.id) {
                    Status::Loop
                } else {
                    Status::Failed
                };
            }
            let Some(sim) = simulation.get() else {
                return Status::Missing;
            };
            let Some(rider) = animal(sim, center, target.id, Some(target.uuid)) else {
                return Status::Missing;
            };
            let current = rider.brain.mob_mount.or(rider.brain.cart);
            let (key, id, uuid, boarding) = match (current, vehicle) {
                (Some(id), _) => (center, id, None, false),
                (None, None) => return Status::NotRiding,
                (None, Some(v)) => {
                    if v.kind == "minecraft:player" {
                        return Status::Player;
                    }
                    if v.id == rider.id || rider.mob_passenger() == Some(v.id) {
                        return Status::Loop;
                    }
                    if rider.mob_passenger().is_some() || rider.front_rider().is_some() {
                        return Status::Failed;
                    }
                    (v.chunk(), v.id, Some(v.uuid), true)
                }
            };
            let duplicate = current.is_some() && vehicle.is_some();
            let outcome = if let Some(mount) = animal(sim, key, id, uuid) {
                if !resident(chunks, &owner, key) {
                    return Status::CrossRegion;
                }
                if duplicate {
                    return Status::Already(mount.kind.id());
                }
                sim.link_animals(chunks, rider, mount, boarding)
            } else if let Some(boat) = sim
                .find_boat(key, id)
                .filter(|b| uuid.is_none_or(|u| b.uuid == u))
            {
                if !resident(chunks, &owner, boat.pose.chunk()) {
                    return Status::CrossRegion;
                }
                if duplicate {
                    return Status::Already(boat.kind);
                }
                sim.link_vehicle(chunks, &owner, rider, boat, boarding)
            } else {
                return Status::Failed;
            };
            match outcome {
                Ok((kind, pos)) => {
                    let event = if boarding {
                        "minecraft:entity_mount"
                    } else {
                        "minecraft:entity_dismount"
                    };
                    sim.vehicle_event(chunks, pos, event, 0);
                    if boarding {
                        Status::Mounted
                    } else {
                        Status::Dismounted(kind)
                    }
                }
                Err(reason) => reason,
            }
        }
    }
}

type Change = Result<(&'static str, [f64; 3]), Status>;

fn release(rider: &mut Mob, top: f64) {
    rider.brain.cart = None;
    rider.brain.mob_mount = None;
    rider.brain.boarding_cooldown = 60;
    rider.pose.pos[1] = top;
    rider.pose.motion = [0.; 3];
    rider.pose.grounded = false;
    rider.fall_distance = 0.;
}

impl Simulation {
    fn link_animals(
        &self,
        chunks: &Chunks,
        mut rider: Mob,
        mut vehicle: Mob,
        boarding: bool,
    ) -> Change {
        let from = rider.pose.chunk();
        let key = vehicle.pose.chunk();
        let hook = Hook::for_mob(self, &rider);
        let kind = vehicle.kind.id();
        let pos = vehicle.pose.pos;
        let mut promoted = None;
        if boarding {
            let mut next = vehicle.clone();
            if !next.mount_command(&mut rider) {
                return Err(Status::Failed);
            }
            if hook.is_some_and(|h| !h.fire(chunks, &vehicle, true, true)) {
                return Err(Status::Failed);
            }
            vehicle = next;
        } else {
            let rear = vehicle.camel.rear_mob == Some(rider.id);
            if !rear && vehicle.mob_passenger() != Some(rider.id) {
                return Err(Status::Missing);
            }
            if hook.is_some_and(|h| !h.fire(chunks, &vehicle, false, true)) {
                return Err(Status::Dismounted(kind));
            }
            let remaining = vehicle.camel.rear_mob.take();
            if !rear {
                vehicle.set_mob_passenger(remaining);
                promoted = remaining.map(|id| (id, vehicle.clone()));
            }
            rider.pose.pos = vehicle.pose.pos;
            release(&mut rider, vehicle.body(pos).max[1]);
        }
        let _checkpoint = self.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        // Both actors are still on this region, never replace one without
        // first finding the other in the same publication.
        if !state.by_chunk.get(&from).is_some_and(|g| {
            g.iter()
                .any(|m| m.id == rider.id && m.uuid == rider.uuid && m.health > 0.)
        }) || !replace(&mut state, key, vehicle)
        {
            return Err(Status::Missing);
        }
        replace(&mut state, from, rider);
        if let Some((id, mount)) = promoted
            && let Some(group) = state.by_chunk.get_mut(&key)
            && let Some(passenger) = Arc::make_mut(group)
                .iter_mut()
                .find(|m| m.id == id && m.brain.mob_mount == Some(mount.id))
        {
            passenger.ride_jockey(&mount);
        }
        Ok((kind, pos))
    }

    fn link_vehicle(
        &self,
        chunks: &Chunks,
        owner: &TickWorld,
        mut rider: Mob,
        mut vehicle: Boat,
        boarding: bool,
    ) -> Change {
        let from = rider.pose.chunk();
        let key = vehicle.pose.chunk();
        let hook = Hook::for_mob(self, &rider);
        if boarding {
            if !boat_space(&vehicle)
                || vehicle.mob_seats().next().is_some()
                || matches!(rider.kind, Kind::Shulker | Kind::Bat)
            {
                return Err(Status::Failed);
            }
            if hook.is_some_and(|h| !h.boat(chunks, &vehicle, true, true)) {
                return Err(Status::Failed);
            }
            vehicle.seat_mob(&mut rider);
            if !resident(chunks, owner, rider.pose.chunk()) {
                return Err(Status::CrossRegion);
            }
        } else {
            if !vehicle
                .mob_seats()
                .any(|(id, m)| *id == rider.id && m.uuid == rider.uuid)
            {
                return Err(Status::Missing);
            }
            if hook.is_some_and(|h| !h.boat(chunks, &vehicle, false, true)) {
                return Err(Status::Dismounted(vehicle.kind));
            }
            release(&mut rider, vehicle.body().max[1]);
            vehicle.remove_mob_seat(rider.id);
        }
        let _checkpoint = self.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        let mut boats = self.boats.lock().unwrap();
        let current = boats
            .get_mut(&key)
            .and_then(|g| {
                g.iter_mut()
                    .find(|b| b.id == vehicle.id && b.uuid == vehicle.uuid)
            })
            .ok_or(Status::Missing)?;
        if !replace(&mut state, from, rider) {
            return Err(Status::Missing);
        }
        let result = (vehicle.kind, vehicle.pose.pos);
        current.copy_mob_seats(vehicle);
        Ok(result)
    }
}

#[test]
fn spear_push_detaches_a_passenger_without_damaging_it() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings {
        mob_damage_events: Some(Arc::new(|_| panic!("unexpected damage event"))),
        ..Default::default()
    };
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    let mount = world.summon(&view, "minecraft:cow", [40.5, 64., 43.5])?;
    let rider = world.summon(&view, "minecraft:pig", [40.5, 64., 42.5])?;
    let vehicle = world.ride_candidate(mount).unwrap();
    assert!(matches!(
        world.command_ride_mob(world.ride_candidate(rider).unwrap(), Some(vehicle))?,
        Status::Mounted
    ));
    let snapshot = || animal(world.mobs.get().unwrap(), CENTER, rider, None).unwrap();
    let before = snapshot();
    assert_eq!(before.brain.mob_mount, Some(mount));
    let hit = Hit {
        entity: rider,
        player: 1,
        uuid: [7; 16],
        eye: [40.5, 65.62, 40.5],
        reach: 4.75,
        damage: 0.,
        knockback: [0., 0.4],
        sweep: None,
        critical: false,
        cooled: 1.,
        disable_shield: false,
    };
    let passenger = world.ride_candidate(rider).unwrap();
    assert!(world.spear_mob_effects(&view, hit, Some(passenger))?.is_some());
    let after = snapshot();
    assert_eq!(after.brain.mob_mount, None);
    assert_eq!(after.health, before.health);
    assert_eq!(after.damage_sequence, before.damage_sequence);
    assert!(after.pose.motion[2] > 0.);
    let vehicle = animal(world.mobs.get().unwrap(), CENTER, mount, None).unwrap();
    assert!(vehicle.mob_passenger().is_none());
    executor.shutdown().unwrap();
    Ok(())
}
