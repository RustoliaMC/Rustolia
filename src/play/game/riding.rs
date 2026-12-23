//! The session owns a seat in a vehicle, on a riding animal or on a cushion.
//! Dropping it frees the seat even on a failed write or transfer.
use super::*;
use crate::auxiliary::EntityPose;
use crate::mobs::{Kind, Mount, Seat, VehicleMoveOutcome};
use std::sync::Arc;

mod command;
mod dismount;
mod portal;

pub(super) struct Ride {
    seat: Arc<Seat>,
    vehicle: Vehicle,
    pose: EntityPose,
    tick: i64,
    arrival: Option<(BuiltinDimension, u32)>,
    rear: f32,
    saddled: bool,
    camel_attachment: [f64; 3],
    animal_scale: f64,
    animal_size: [f64; 2],
    animal_anchor: [f64; 2],
    pub(super) submerged: bool,
    floating: motion::Floating,
    gravity: f64,
}

enum Vehicle {
    Player,
    Animal(Kind),
    Boat(Box<world::Boat>),
    Cushion,
}

impl Ride {
    fn controls(&self) -> bool {
        match &self.vehicle {
            Vehicle::Boat(boat) => !boat.is_cart() && boat.driver(&self.seat),
            Vehicle::Cushion | Vehicle::Player => false,
            Vehicle::Animal(kind) if kind.equine() || kind.nautilus() => self.saddled,
            Vehicle::Animal(_) => self
                .seat
                .steering
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some(),
        }
    }

    fn follow_conversion(&mut self, now: i64) -> bool {
        let conversion = self.seat.conversion.lock().unwrap().take();
        let Some((seat, kind)) = conversion else {
            return false;
        };
        self.seat = seat;
        self.vehicle = Vehicle::Animal(kind);
        self.tick = now.wrapping_sub(1);
        self.reset_floating();
        true
    }

    pub(super) fn reset_floating(&mut self) {
        self.floating = Default::default();
        *self.seat.vehicle_move.lock().unwrap() = Default::default();
    }

    pub(super) fn tick_floating(&mut self, exempt: bool, elapsed: i64) -> bool {
        let check = !exempt
            && self.controls()
            && !self.pose.grounded
            && !matches!(self.vehicle, Vehicle::Animal(Kind::HappyGhast));
        self.floating.advance(check, self.gravity, elapsed)
    }

    fn accept_movement(
        &mut self,
        view: &View,
        registry: &RegistrySnapshot,
        allow_flight: bool,
        from: EntityPose,
        to: EntityPose,
    ) {
        let delta = std::array::from_fn(|i| to.pos[i] - self.pose.pos[i]);
        self.floating.active = to.pos[1] - from.pos[1] >= -0.03125
            && !to.grounded
            && !allow_flight
            && self.gravity != 0.
            && !matches!(self.vehicle, Vehicle::Animal(Kind::HappyGhast))
            && motion::no_blocks_around(view, registry, self.body().translated(delta));
    }

    pub(super) fn vehicle_id(&self) -> i32 {
        self.seat.entity
    }

    fn seat(session: &Session<'_>, entity: i32) -> Arc<Seat> {
        Arc::new(Seat::new(entity, session.slot.id, session.slot.profile_id))
    }

    pub(super) fn equine_id(&self) -> Option<i32> {
        matches!(&self.vehicle, Vehicle::Animal(kind) if kind.horse_family() || kind.nautilus())
            .then_some(self.seat.entity)
    }

    pub(super) fn jump(&self, session: &Session<'_>, amount: i32) -> io::Result<()> {
        if amount > 0 && self.equine_id().is_some() {
            session
                .world
                .horse_jump(&session.view, &self.seat, amount, self.pose.pos)?;
        }
        Ok(())
    }

    pub(super) fn chest_boat(&self) -> Option<(i32, [u8; 16])> {
        match &self.vehicle {
            Vehicle::Boat(boat) if boat.chest.is_some() => Some((self.seat.entity, boat.uuid)),
            _ => None,
        }
    }

    fn refresh(&mut self, world: &World, center: ChunkPos, now: i64) -> bool {
        match &mut self.vehicle {
            Vehicle::Player => false, // Resolved from the login roster in poll_ride.
            Vehicle::Cushion => world
                .cushion(center, self.seat.entity)
                .is_some_and(|c| c.carries(&self.seat)),
            Vehicle::Boat(previous) => {
                let Some(boat) = world.ridden_vehicle(center, previous.uuid, &self.seat) else {
                    return false;
                };
                self.pose = boat.pose;
                **previous = boat;
                true
            }
            Vehicle::Animal(_) => {
                let Some((group, index)) = world.ridden_animal(center, &self.seat) else {
                    return false;
                };
                let mob = &group[index];
                self.pose = mob.pose;
                self.animal_scale = f64::from(mob.body_scale());
                let key = crate::attributes::Key::Gravity;
                self.gravity = if mob.no_gravity {
                    0.
                } else {
                    mob.native_attribute(key)
                        .map_or(0.08, |native| mob.attributes.value(key, &native))
                };
                self.animal_size = mob.dimensions();
                self.animal_anchor = mob.passenger_anchor();
                self.rear = mob.horse.stand_anim[0];
                let front = mob.passenger() == Some(self.seat.player);
                self.saddled = front && mob.saddle.is_some();
                if mob.kind == Kind::HappyGhast {
                    self.saddled = front && mob.horse.armor.is_some() && mob.brain.ghast.still == 0;
                    self.camel_attachment = mob.ghast_attachment(&self.seat);
                } else if mob.kind.camel() {
                    self.camel_attachment = mob.camel_attachment(front, now);
                }
                true
            }
        }
    }

    fn leave(&self, world: &World, center: ChunkPos, cancellable: bool) -> io::Result<bool> {
        match &self.vehicle {
            Vehicle::Player => Ok(true),
            Vehicle::Cushion => world.leave_cushion(center, &self.seat, cancellable),
            Vehicle::Boat(boat) => world.leave_boat(center, &self.seat, boat, cancellable),
            Vehicle::Animal(_) => world.leave_animal(center, &self.seat, cancellable),
        }
    }

    fn body(&self) -> crate::registry::CollisionBox {
        match &self.vehicle {
            Vehicle::Player => {
                let [x, y, z] = self.pose.pos;
                crate::registry::CollisionBox {
                    min: [x - 0.3, y, z - 0.3],
                    max: [x + 0.3, y + 1.8, z + 0.3],
                }
            }
            Vehicle::Cushion => {
                let [x, y, z] = self.pose.pos;
                crate::registry::CollisionBox {
                    min: [x - 0.5, y, z - 0.5],
                    max: [x + 0.5, y + 0.25, z + 0.5],
                }
            }
            Vehicle::Boat(boat) => boat.body(),
            Vehicle::Animal(_) => {
                let [x, y, z] = self.pose.pos;
                let [width, height] = self.animal_size;
                crate::registry::CollisionBox {
                    min: [x - width * 0.5, y, z - width * 0.5],
                    max: [x + width * 0.5, y + height, z + width * 0.5],
                }
            }
        }
    }

    pub(super) fn underwater_mount(&self) -> bool {
        matches!(&self.vehicle, Vehicle::Animal(kind) if kind.nautilus() || *kind == crate::mobs::Kind::SkeletonHorse)
    }

    pub(super) fn animal(&self) -> bool {
        matches!(self.vehicle, Vehicle::Animal(_))
    }

    pub(super) fn hull_top(&self) -> Option<f64> {
        match &self.vehicle {
            Vehicle::Boat(boat) if !boat.is_cart() && !boat.underwater() => {
                Some(boat.body().max[1])
            }
            _ => None,
        }
    }
}

impl Player {
    pub(super) fn sit_cushion(
        &mut self,
        session: &Session<'_>,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
    ) -> io::Result<bool> {
        let seat = Ride::seat(session, entity);
        let Some(cushion) = session
            .world
            .sit_cushion(session.view.center, &seat, eye, reach)?
        else {
            return Ok(false);
        };
        self.attach(session, seat, Vehicle::Cushion, cushion.pose);
        Ok(true)
    }

    pub(super) fn mount(
        &mut self,
        session: &mut Session<'_>,
        entity: i32,
        index: usize,
        eye: [f64; 3],
        reach: f64,
        animal: bool,
    ) -> io::Result<bool> {
        let seat = Ride::seat(session, entity);
        let (vehicle, pose) = if session
            .world
            .find_boat(session.view.center, entity)
            .is_some()
        {
            let Some(boat) = session.world.board_boat(&session.view, &seat, eye, reach)? else {
                return Ok(false);
            };
            let pose = boat.pose;
            (Vehicle::Boat(Box::new(boat)), pose)
        } else {
            if !animal {
                return Ok(false);
            }
            let Some(board) = session.world.mount_animal(
                &session.view,
                &seat,
                eye,
                reach,
                self.inventory[index].as_ref(),
            )?
            else {
                return Ok(false);
            };
            // Pig/Strider.mobInteract returns SUCCESS even when startRiding was
            // vetoed. Do not fall through to the held item's interaction.
            let Mount::Attached(kind, pose) = board else {
                return Ok(true);
            };
            (Vehicle::Animal(kind), pose)
        };
        self.attach(session, seat, vehicle, pose);
        Ok(true)
    }

    fn attach(
        &mut self,
        session: &Session<'_>,
        seat: Arc<Seat>,
        vehicle: Vehicle,
        pose: EntityPose,
    ) {
        if matches!(&vehicle,Vehicle::Animal(kind) if kind.horse_family()) {
            self.pose.rotation = pose.rotation;
        }
        self.ride = Some(Ride {
            seat,
            animal_anchor: match &vehicle {
                Vehicle::Animal(kind) => [kind.seat_height(), 0.],
                _ => [0.; 2],
            },
            animal_size: match &vehicle {
                Vehicle::Animal(kind) => kind.dimensions(),
                _ => [0.; 2],
            },
            vehicle,
            pose,
            tick: session.slot.tick(),
            arrival: None,
            rear: 0.,
            saddled: false,
            camel_attachment: [0., 2., 0.5],
            animal_scale: 1.,
            submerged: false,
            floating: Default::default(),
            gravity: 0.04,
        });
        if let Some(ride) = &mut self.ride
            && matches!(ride.vehicle, Vehicle::Animal(_))
        {
            ride.refresh(session.world, pose.chunk(), session.level_time.game_time());
        }
        self.update_steering();
        self.sit();
    }

    pub(super) fn resume_ride(
        &mut self,
        session: &mut Session<'_>,
        data: &mut crate::player_data::PlayerData,
    ) -> io::Result<()> {
        let can_ride = !self.dead()
            && self.ride.is_none()
            && self.abilities.mode != GameMode::Spectator
            && data.dimension_key() == session.world.dimension_key();
        let restored = if let Some(parked) = session.world.parked_mount(data.uuid) {
            let seat = Ride::seat(session, parked.id());
            let ride = can_ride && data.native_mount() == Some(parked.uuid());
            session.world.resume_mount(&session.view, &seat, self.pose.pos, ride)?
                .map(|mount| (seat, mount))
        } else if can_ride && let Some((attach, entity)) = data.java_mount() {
            let result = session.world.resume_java_mount(
                &session.view,
                session.slot,
                self.pose.pos,
                attach,
                entity,
            )?;
            if result.is_some() && !self.disable_player_saving {
                data.consume_java_mount();
            }
            result
        } else {
            None
        };
        if let Some((seat, restored)) = restored {
            let (vehicle, pose) = match restored {
                world::Parked::Animal(mob) => (Vehicle::Animal(mob.kind), mob.pose),
                world::Parked::Boat(boat, _) => {
                    (Vehicle::Boat(Box::new((*boat).clone())), boat.pose)
                }
            };
            self.attach(session, seat, vehicle, pose);
            session.refresh(self)?;
            self.confirm_pose(session.world);
        }
        Ok(())
    }

    pub(super) fn save_vehicle(
        &self,
        world: &World,
        data: &mut crate::player_data::PlayerData,
    ) -> io::Result<()> {
        // Preserve the parked record through an early disconnect or a
        // cancelled spawn callback. Other player fields still save.
        if self.disable_player_saving
            || self.confirmed.is_none()
            || (world.copied() && !world.in_place_java())
            || world.parked_mount(data.uuid).is_some()
        {
            return Ok(());
        }
        let current = match self
            .ride
            .as_ref()
            .filter(|_| !self.dead() && self.confirmed_dimension == world.dimension_key())
        {
            Some(ride) if ride.animal() => world
                .ridden_animal(ride.pose.chunk(), &ride.seat)
                .and_then(|(group, index)| {
                    let mob = &group[index];
                    mob.sole_rider()
                        .filter(|r| Arc::ptr_eq(r, &ride.seat))
                        .map(|_| (mob.uuid, mob.save()))
                }),
            Some(ride) if matches!(ride.vehicle, Vehicle::Cushion) => {
                // The cushion stays in its region checkpoint. Store the
                // dismounted feet instead of the rider attachment offset.
                let mut exit = self.pose;
                exit.pos = ride.pose.pos;
                exit.pos[1] += 0.25;
                data.set_pose(exit.into())?;
                None
            }
            Some(ride) => match &ride.vehicle {
                Vehicle::Boat(boat) => {
                    world.ridden_vehicle(ride.pose.chunk(), boat.uuid, &ride.seat)
                }
                _ => None,
            }
            .filter(|boat| {
                boat.sole_rider()
                    .is_some_and(|seat| Arc::ptr_eq(&seat, &ride.seat))
            })
            .map(|boat| world.saved_ridden_boat(&boat).map(|tag| (boat.uuid, tag)))
            .transpose()?,
            None => None,
        };
        data.set_native_mount(current)
    }

    pub(super) fn quit_ride(&mut self, world: &World) {
        if let Some(ride) = &self.ride
            && !self.dead()
        {
            // Run the forced dismount callbacks while the player is still
            // visible, retaining the seat until the profile write succeeds.
            let _ = ride.leave(world, ride.pose.chunk(), false);
        } else {
            self.release_ride(world);
        }
    }

    pub(super) fn park_ride(
        &mut self,
        world: &World,
        data: &crate::player_data::PlayerData,
    ) -> io::Result<()> {
        if let Some(ride) = self.ride.take()
            && let Some(uuid) = data.native_mount()
        {
            world.park_mount(&ride.seat, ride.pose.chunk(), uuid, ride.animal())?;
        }
        Ok(())
    }

    pub(super) fn use_steering_stick(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<bool> {
        let (Some(ride), Some(stack)) = (&self.ride, &self.inventory[slot]) else {
            return Ok(false);
        };
        let Vehicle::Animal(kind) = &ride.vehicle else {
            return Ok(false);
        };
        if !kind.controls(&stack.id) {
            return Ok(false);
        }
        if self.life.active.is_some() || self.menus.active.id() != 0 || self.has_transient_items() {
            return Ok(true);
        }
        let max = crate::menu::metadata(session.registry, stack)?.max_damage;
        if max == 0 || stack.count != 1 {
            return Ok(true);
        }
        self.update_steering();
        if !session
            .world
            .boost_animal(&session.view, &ride.seat, self.pose.pos)?
        {
            return Ok(true);
        }
        let offhand = slot == 40;
        if self.vulnerable() {
            let amount = if *kind == Kind::Pig { 7 } else { 1 };
            let mut original = stack.clone();
            if self.apply_wear(session, slot, amount, max)? {
                let broken = self.inventory[slot].is_none();
                if broken {
                    // hurtAndConvertOnBreak keeps the existing component patch.
                    original.id = "minecraft:fishing_rod".into();
                    original.set_damage(0)?;
                    self.inventory[slot] = Some(original);
                }
                self.update_steering();
                session.publish(self);
                if broken {
                    let mut event = session.slot.id.to_be_bytes().to_vec();
                    event.push(if offhand { 48 } else { 47 });
                    session.entity_event(crate::armor::ENTITY_EVENT, &event)?;
                }
                self.send_slot(session.conn, session.registry, slot)?;
            }
        }
        self.swing_interaction(session, offhand, false)?;
        Ok(true)
    }

    fn sit(&mut self) {
        let Some(ride) = &self.ride else { return };
        let offset = 0.6 * f64::from(self.scale());
        match &ride.vehicle {
            Vehicle::Player => {
                self.pose.pos = ride.pose.pos;
                self.pose.pos[1] += 1.8 - offset;
            }
            Vehicle::Cushion => {
                self.pose.pos = ride.pose.pos;
                self.pose.pos[1] += 0.25 - offset;
            }
            Vehicle::Animal(Kind::Camel | Kind::CamelHusk | Kind::HappyGhast) => {
                self.pose.pos = std::array::from_fn(|i| {
                    ride.pose.pos[i] + ride.camel_attachment[i] * ride.animal_scale
                });
                self.pose.pos[1] -= offset;
            }
            Vehicle::Animal(_) => {
                self.pose.pos = ride.pose.pos;
                let [height, back] = ride.animal_anchor;
                self.pose.pos[1] += height - offset;
                if back != 0. {
                    let (sin, cos) = crate::physics::sin_cos_degrees(ride.pose.rotation[0]);
                    self.pose.pos[0] -= f64::from(sin) * back;
                    self.pose.pos[2] += f64::from(cos) * back;
                } else if ride.rear > 0. {
                    let (sin, cos) = crate::physics::sin_cos_degrees(ride.pose.rotation[0]);
                    let rear = f64::from(ride.rear) * ride.animal_scale;
                    self.pose.pos[0] += f64::from(sin) * 0.7 * rear;
                    self.pose.pos[1] += 0.15 * rear;
                    self.pose.pos[2] -= f64::from(cos) * 0.7 * rear;
                }
            }
            Vehicle::Boat(boat) => {
                self.pose.pos = boat.rider_pos(&ride.seat);
                self.pose.pos[1] += 0.6 - offset;
                if !boat.is_cart() {
                    let delta = (self.pose.rotation[0] - ride.pose.rotation[0] + 180.)
                        .rem_euclid(360.)
                        - 180.;
                    self.pose.rotation[0] += delta.clamp(-105., 105.) - delta;
                }
            }
        }
        self.pose.grounded = false;
        self.life.state.fall_distance = 0.;
        if !matches!(ride.vehicle, Vehicle::Animal(Kind::Camel | Kind::CamelHusk)) || !ride.saddled
        {
            self.motion.sprint = false;
        }
        self.motion.swimming = false;
    }

    pub(super) fn update_steering(&self) {
        if let Some(ride) = &self.ride {
            let mut input = self.motion.input & 15;
            if matches!(ride.vehicle, Vehicle::Animal(Kind::HappyGhast)) {
                input |= self.motion.input & 16;
            }
            if matches!(ride.vehicle, Vehicle::Animal(Kind::Camel | Kind::CamelHusk))
                && self.motion.sprint
            {
                input |= 64;
            }
            ride.seat
                .input
                .store(input, std::sync::atomic::Ordering::Relaxed);
            let Vehicle::Animal(kind) = &ride.vehicle else {
                if matches!(&ride.vehicle,Vehicle::Boat(b) if b.is_cart()) {
                    *ride.seat.steering.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(self.pose.rotation);
                }
                return;
            };
            let steering = kind.equine()
                || ((kind.nautilus() || *kind == Kind::HappyGhast) && ride.saddled)
                || [self.selected, 40].into_iter().any(|slot| {
                    self.inventory[slot]
                        .as_ref()
                        .is_some_and(|item| kind.controls(&item.id))
                });
            *ride.seat.steering.lock().unwrap_or_else(|e| e.into_inner()) =
                steering.then_some(self.pose.rotation);
        }
    }

    pub(super) fn pickup_area(&self) -> crate::physics::PickupArea {
        let body = self.geometry().body(self.pose.pos);
        match &self.ride {
            Some(ride) => crate::physics::PickupArea::mounted(body, ride.body()),
            None => crate::physics::PickupArea::new(body),
        }
    }

    pub(super) fn release_ride(&mut self, world: &World) {
        if let Some(ride) = self.ride.take() {
            // Teleport, retirement and death release the lease even if
            // shutdown has already stopped the owner's request queue.
            let _ = ride.leave(world, ride.pose.chunk(), false);
        }
    }

    fn finish_dismount(&mut self, session: &Session<'_>) -> io::Result<()> {
        let Some(ride) = self.ride.take() else {
            return Ok(());
        };
        let (pos, stance) = match &ride.vehicle {
            Vehicle::Player => (ride.pose.pos, crate::play::roster::Stance::Standing),
            Vehicle::Cushion => {
                let [x, y, z] = ride.pose.pos;
                ([x, y + 0.25, z], crate::play::roster::Stance::Standing)
            }
            Vehicle::Boat(boat) => {
                dismount::boat(session, boat, self.pose.rotation[0], self.scale())?
            }
            Vehicle::Animal(Kind::HappyGhast) => {
                let [x, y, z] = ride.pose.pos;
                (
                    [x, y + ride.animal_size[1], z],
                    crate::play::roster::Stance::Standing,
                )
            }
            Vehicle::Animal(kind) => dismount::landing(
                session,
                *kind,
                ride.pose,
                self.pose.rotation[0],
                ride.animal_size,
                self.scale(),
            )?,
        };
        self.motion.shift = false;
        self.motion.stance = stance;
        self.begin_teleport(pos);
        Ok(())
    }

    /// A vehicle exit may move the passenger even if the following search
    /// finds no destination. Send that correction after SetPassengers.
    pub(super) fn stop_ride_for_teleport(
        &mut self,
        session: &Session<'_>,
        force: bool,
    ) -> io::Result<()> {
        if let Some(ride) = &self.ride
            && ride.leave(session.world, session.view.center, !force)?
        {
            self.finish_dismount(session)?;
            self.life.dismount_correction = Some((self.teleport, [0.; 3]));
        }
        Ok(())
    }

    /// Follow the live owner's publication at most once per simulation tick.
    /// Return true when dismount needs a correction after SetPassengers.
    pub(super) fn poll_ride(&mut self, session: &mut Session<'_>) -> io::Result<bool> {
        let Some(ride) = &mut self.ride else {
            return Ok(false);
        };
        ride.follow_conversion(session.slot.tick());
        let landing = ride.seat.landing.lock().unwrap().take();
        if let Some(mut landing) = landing
            && self.vulnerable()
            && !self.dead()
        {
            let boost = self.life.effects.level(crate::effects::Kind::JumpBoost);
            let safe = self.command_value(crate::attributes::Key::SafeFall, 3. + f64::from(boost));
            landing.modifier *= self.command_value(crate::attributes::Key::FallDamage, 1.) as f32;
            let damage = landing.damage(safe);
            if damage > 0. {
                self.hurt(
                    session,
                    landing
                        .cause
                        .strip_prefix("minecraft:")
                        .unwrap_or(landing.cause),
                    damage,
                )?;
                if self.ride.is_none() {
                    return Ok(false);
                }
            }
        }
        if !self.dead()
            && (self.waiting || !self.client_load.ready())
            && self.arriving_ride(session.world)
        {
            return Ok(false);
        }
        if self.dead() || self.waiting || self.sleeping_pos().is_some() || !self.client_load.ready()
        {
            self.release_ride(session.world);
            return Ok(false);
        }
        self.update_steering();
        let ride = self.ride.as_mut().unwrap();
        ride.arrival = None;
        let now = session.slot.tick();
        let submerged = std::mem::take(&mut ride.submerged);
        let dismount = submerged || self.motion.shift || self.abilities.mode == GameMode::Spectator;
        if ride.tick == now && !submerged {
            return Ok(false);
        }
        ride.tick = now;
        let previous = match &ride.vehicle {
            Vehicle::Boat(boat) => Some((boat.bubble_event.0, boat.activations)),
            _ => None,
        };
        let outcome = ride.seat.vehicle_move.lock().unwrap().outcome.take();
        let live = if matches!(ride.vehicle, Vehicle::Player) {
            session.slot.player_mount_pose(ride.seat.entity).is_some_and(|pose| {
                ride.pose.pos = pose.pos;
                ride.pose.rotation = pose.rotation;
                true
            })
        } else {
            let now = session.level_time.game_time();
            let moved = match &outcome {
                Some(VehicleMoveOutcome::Accepted { to, .. }) => {
                    ride.refresh(session.world, to.chunk(), now)
                }
                _ => false,
            };
            moved
                || ride.refresh(session.world, session.view.center, now)
                || ride.follow_conversion(session.slot.tick())
                    && ride.refresh(session.world, session.view.center, now)
        };
        if live && ride.controls() {
            match outcome {
                Some(VehicleMoveOutcome::Accepted { from, to }) => ride.accept_movement(
                    &session.view,
                    session.registry,
                    session.allow_flight,
                    from,
                    to,
                ),
                Some(VehicleMoveOutcome::Rejected) => {
                    let mut body = Vec::with_capacity(32);
                    for value in ride.pose.pos {
                        body.extend(value.to_be_bytes());
                    }
                    for value in ride.pose.rotation {
                        body.extend(value.to_be_bytes());
                    }
                    session.conn.send(58, &body)?;
                }
                None => {}
            }
        }
        let eject = matches!(&ride.vehicle,Vehicle::Boat(boat) if boat.must_eject()
            || previous.is_some_and(|(bubble,activations)| activations != boat.activations || (bubble!=boat.bubble_event.0 && boat.bubble_event.1==71)));
        if (dismount || eject || !live)
            && ride.leave(
                session.world,
                session.view.center,
                live && self.abilities.mode != GameMode::Spectator,
            )?
        {
            self.finish_dismount(session)?;
            return Ok(true);
        }
        let statistic = match &ride.vehicle {
            Vehicle::Cushion | Vehicle::Player => {
                self.sit();
                return Ok(false);
            }
            Vehicle::Boat(boat) if boat.is_cart() => "minecraft:minecart_one_cm",
            Vehicle::Boat(_) => "minecraft:boat_one_cm",
            Vehicle::Animal(Kind::Pig) => "minecraft:pig_one_cm",
            Vehicle::Animal(Kind::Strider) => "minecraft:strider_one_cm",
            Vehicle::Animal(kind) if kind.horse_family() => "minecraft:horse_one_cm",
            Vehicle::Animal(kind) if kind.nautilus() => "minecraft:nautilus_one_cm",
            Vehicle::Animal(Kind::HappyGhast) => "minecraft:happy_ghast_one_cm",
            Vehicle::Animal(_) => "",
        };
        let old = self.pose;
        self.sit();
        if self.pose.pos != old.pos && !self.redirect_move(session, old)? {
            // ServerPlayer.checkRidingStatistics includes vertical motion.
            let [dx, dy, dz] = std::array::from_fn(|i| self.pose.pos[i] - old.pos[i]);
            let cm = ((dx * dx + dy * dy + dz * dz).sqrt() as f32 * 100.).round() as i32;
            if cm > 0 && !statistic.is_empty() {
                self.stats.custom(session, statistic, cm);
            }
            session.refresh(self)?;
            self.confirm_pose(session.world);
        }
        Ok(false)
    }

    pub(super) fn paddle_boat(&self, mut data: &[u8]) -> io::Result<()> {
        let [left, right] = read(&mut data)?;
        end(data)?;
        if let Some(ride) = &self.ride
            && let Vehicle::Boat(boat) = &ride.vehicle
            && !boat.is_cart()
            && boat.driver(&ride.seat)
        {
            ride.seat.paddles.store(
                u8::from(left != 0) | (u8::from(right != 0) << 1),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        Ok(())
    }

    /// The owner uses the latest prediction as this tick's movement proposal.
    pub(super) fn vehicle_packet(
        &mut self,
        _session: &Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let mut requested = [0.; 3];
        for n in &mut requested {
            *n = f64::from_be_bytes(read(&mut data)?);
            if !n.is_finite() {
                return Err(invalid("invalid vehicle position"));
            }
        }
        let mut rotation = [0.; 2];
        for angle in &mut rotation {
            *angle = f32::from_be_bytes(read(&mut data)?);
            if !angle.is_finite() {
                return Err(invalid("invalid vehicle angle"));
            }
        }
        let [grounded] = read(&mut data)?;
        end(data)?;
        if self.waiting || !self.client_load.ready() || self.dead() {
            return Ok(());
        }
        let Some(ride) = &mut self.ride else {
            return Ok(());
        };
        if !ride.controls() {
            return Ok(());
        }
        self.motion.vehicle_move(requested != ride.pose.pos);
        ride.seat.vehicle_move.lock().unwrap().requested = Some(EntityPose {
            pos: requested,
            rotation: rotation.map(|angle| (angle % 360. + 180.).rem_euclid(360.) - 180.),
            grounded: grounded != 0,
            ..Default::default()
        });
        Ok(())
    }
}

#[cfg(test)]
mod floating_tests {
    use super::*;

    #[test]
    fn controlled_mount_floating_uses_server_support_and_resets_on_control_loss() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let registry = crate::registry::terrain_registry(&["minecraft:water"]);
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let (view, _) = world.watch(ChunkPos::new(2, 2))?;
        let pos = [40.5, 200., 40.5];
        let mut ride = Ride {
            seat: Arc::new(Seat::new(1, 2, [0; 16])),
            vehicle: Vehicle::Animal(Kind::Horse),
            pose: EntityPose {
                pos,
                ..Default::default()
            },
            tick: 0,
            arrival: None,
            rear: 0.,
            saddled: true,
            camel_attachment: [0.; 3],
            animal_scale: 1.,
            animal_size: Kind::Horse.dimensions(),
            animal_anchor: [0.; 2],
            submerged: false,
            gravity: 0.08,
            floating: Default::default(),
        };
        let from = ride.pose;
        ride.accept_movement(&view, &registry, false, from, from);
        assert!(!ride.tick_floating(false, 80));
        assert!(ride.tick_floating(false, 1));
        ride.saddled = false;
        assert!(!ride.tick_floating(false, 1));
        ride.saddled = true;
        ride.accept_movement(&view, &registry, false, from, from);
        assert!(!ride.tick_floating(false, 80));
        ride.accept_movement(
            &view,
            &registry,
            false,
            from,
            EntityPose {
                pos: [40.5, 199.96, 40.5],
                ..from
            },
        );
        assert!(!ride.tick_floating(false, 1));
        ride.accept_movement(&view, &registry, true, from, from);
        assert!(!ride.tick_floating(false, 81));
        ride.gravity = 0.;
        ride.accept_movement(&view, &registry, false, from, from);
        assert!(!ride.floating.active);
        ride.gravity = 0.08;
        world.edit(
            &view,
            [40, 199, 40],
            Some(BlockState::new("minecraft:water")),
        )?;
        ride.accept_movement(&view, &registry, false, from, from);
        assert!(!ride.tick_floating(false, 81));
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn minecart_seat_delivers_one_fall_hit_to_the_player() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        let pose = EntityPose {
            pos: [40.5, 64., 40.5],
            grounded: true,
            ..Default::default()
        };
        let seat = Arc::new(Seat::new(123, session.slot.id, [3; 16]));
        let cart = world::Boat::new(123, [1; 16], world::Boat::CART, pose);
        player.attach(session, seat.clone(), Vehicle::Boat(Box::new(cart)), pose);
        seat.land_on(7., None);
        player.poll_ride(session)?;
        assert!(seat.landing.lock().unwrap().is_none());
        assert_eq!(player.life.state.health, 16.);
        Ok(())
    })
}

#[test]
fn controlled_vehicle_packet_commits_once_through_owner_collision_travel() -> io::Result<()> {
    use crate::mobs::Mob;

    mining::tests::with_event_session(Default::default(), |player, session, _| {
        let pose = EntityPose {
            pos: [40.5, 200., 40.5],
            motion: [0.3, 0., 0.],
            grounded: true,
            ..Default::default()
        };
        let mut horse = Mob::new(123, Kind::Horse, pose, true)?;
        let seat = Ride::seat(session, horse.id);
        horse.brain.rider = Arc::downgrade(&seat);
        horse.saddle = Some(crate::player_data::Item::new("minecraft:saddle", 1)?);
        player.attach(session, seat.clone(), Vehicle::Animal(Kind::Horse), pose);
        let packet = |pos: [f64; 3]| {
            let mut packet = Vec::new();
            for n in pos {
                packet.extend(n.to_be_bytes());
            }
            packet.extend(45_f32.to_be_bytes());
            packet.extend((-20_f32).to_be_bytes());
            packet.push(1);
            packet
        };
        let target = [42.5, 200., 40.5];
        player.vehicle_packet(session, &packet(target))?;
        assert!(seat.vehicle_move.lock().unwrap().requested.is_none());
        player.ride.as_mut().unwrap().saddled = true;
        player.vehicle_packet(session, &packet(target))?;

        let air = session
            .registry
            .default_block_state("minecraft:air")
            .unwrap();
        let stone = session
            .registry
            .default_block_state("minecraft:stone")
            .unwrap();
        let terrain = |x, y, _| Some(if y < 200 || x == 44 { stone } else { air });
        horse.travel(session.registry, None, &terrain, [0.; 2], false)?;
        assert_eq!(horse.pose.pos, target);
        assert_eq!(horse.pose.rotation, [45., -20.]);
        assert!(horse.pose.grounded);
        assert!(matches!(
            seat.vehicle_move.lock().unwrap().outcome.take(),
            Some(VehicleMoveOutcome::Accepted { .. })
        ));
        assert!(seat.vehicle_move.lock().unwrap().requested.is_none());

        for rejected in [[45.5, 200., 40.5], [62.5, 200., 40.5]] {
            player.vehicle_packet(session, &packet(rejected))?;
            horse.travel(session.registry, None, &terrain, [0.; 2], false)?;
            assert!(horse.pose.pos[0] < 44.);
            assert!(matches!(
                seat.vehicle_move.lock().unwrap().outcome.take(),
                Some(VehicleMoveOutcome::Rejected)
            ));
        }
        horse.travel(session.registry, None, &terrain, [0.; 2], false)?;
        assert!(seat.vehicle_move.lock().unwrap().outcome.is_none());

        let airborne = [42.5, 201., 40.5];
        player.vehicle_packet(session, &packet(airborne))?;
        horse.travel(session.registry, None, &terrain, [0.; 2], false)?;
        assert_eq!(horse.pose.pos, airborne);
        assert!(!horse.pose.grounded);
        Ok(())
    })
}
