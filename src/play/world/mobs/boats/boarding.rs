use super::super::husbandry::ride::Hook;
use super::*;

impl Boat {
    pub(in crate::play::world::mobs) fn driver_seats(
        &self,
    ) -> impl Iterator<Item = Arc<Seat>> + '_ {
        self.seats.iter().filter_map(std::sync::Weak::upgrade)
    }

    pub(in crate::play::world::mobs) fn attach_transferred(&mut self, seats: &[Arc<Seat>]) {
        self.seats = seats.iter().map(Arc::downgrade).collect();
    }

    pub fn sole_rider(&self) -> Option<Arc<Seat>> {
        let mut riders = self.seats.iter().filter_map(|seat| seat.upgrade());
        let rider = riders.next()?;
        riders.next().is_none().then_some(rider)
    }

    pub(in crate::play::world::mobs) fn attach_saved(&mut self, seat: &Arc<Seat>) {
        self.seats.clear();
        self.seats.push(Arc::downgrade(seat));
    }

    pub fn must_eject(&self) -> bool {
        self.submerged >= 60
    }

    pub fn underwater(&self) -> bool {
        matches!(
            self.status,
            Some(motion::Status::Under | motion::Status::Flowing)
        )
    }

    pub fn carries(&self, seat: &Arc<Seat>) -> bool {
        self.seats.iter().any(|s| s.as_ptr() == Arc::as_ptr(seat))
    }

    pub fn driver(&self, seat: &Arc<Seat>) -> bool {
        self.seats
            .iter()
            .find_map(|s| s.upgrade())
            .is_some_and(|first| Arc::ptr_eq(&first, seat))
    }

    pub fn rider_pos(&self, seat: &Arc<Seat>) -> [f64; 3] {
        let offset = if self.chest.is_some() {
            0.15f32 // AbstractChestBoat.getSinglePassengerXOffset
        } else if self.occupant.is_some() || self.driver_seats().nth(1).is_some() {
            if self.driver(seat) { 0.2 } else { -0.6 }
        } else {
            0.
        };
        let mut pos = self.seat_pos(offset);
        pos[1] -= 0.6;
        pos
    }

    pub(super) fn mob_seat_pos(&self, kind: Kind) -> [f64; 3] {
        let offset = if self.is_cart() {
            0.
        } else if self.chest.is_some() {
            0.15
        } else if self.driver_seats().next().is_some() {
            // Entity.addPassenger prepends a player ahead of a mob.
            -0.6f32 + if kind.farm_animal() { 0.2 } else { 0. }
        } else {
            0.
        };
        self.seat_pos(offset)
    }

    fn seat_pos(&self, offset: f32) -> [f64; 3] {
        let mut pos = self.pose.pos;
        let height = if self.is_cart() {
            0.1875
        } else if self.kind.ends_with("_raft") {
            HEIGHT as f32 * 0.8888889
        } else {
            HEIGHT as f32 / 3.
        };
        pos[1] += f64::from(height);
        if offset != 0. {
            let (sin, cos) = crate::physics::sin_cos_degrees(-self.pose.rotation[0]);
            pos[0] += f64::from(offset) * f64::from(sin);
            pos[2] += f64::from(offset) * f64::from(cos);
        }
        pos
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn find_boat(
        &self,
        center: ChunkPos,
        id: i32,
    ) -> Option<Boat> {
        let groups = self.boats.lock().unwrap();
        if groups.is_empty() {
            return None;
        }
        grid(center)
            .filter_map(|key| groups.get(&key))
            .flatten()
            .find(|boat| boat.id == id)
            .cloned()
    }
}

impl World {
    pub(in crate::play) fn find_boat(&self, center: ChunkPos, id: i32) -> Option<Boat> {
        self.mobs.get()?.find_boat(center, id)
    }

    pub(in crate::play) fn board_boat(
        &self,
        view: &View,
        seat: &Arc<Seat>,
        eye: [f64; 3],
        reach: f64,
    ) -> io::Result<Option<Boat>> {
        let simulation = self.mobs.clone();
        let owner = self.live.clone();
        let center = view.center;
        let entity = seat.entity;
        let player = seat.player;
        let rider = Arc::downgrade(seat);
        let events = Hook::new(self, seat);
        self.call(center, move |chunks| {
            let sim = simulation.get()?;
            let mut boat = sim.find_boat(center, entity)?;
            let pos = boat.pose.chunk();
            let loaded = chunks.get(&pos)?;
            if !owner.owns(pos)
                || !loaded.editable
                || loaded.copied
                || (boat.is_cart() && boat.kind != Boat::CART)
                || boat.must_eject()
                || boat.underwater()
            {
                return None;
            }
            boat.seats.retain(|s| s.strong_count() != 0);
            let body = boat.body();
            let distance = (0..3)
                .map(|i| (eye[i] - eye[i].clamp(body.min[i], body.max[i])).powi(2))
                .sum::<f64>();
            let capacity = if boat.chest.is_some() || boat.is_cart() {
                1
            } else {
                2
            };
            if boat.seats.len() + usize::from(boat.occupant.is_some()) >= capacity
                || distance >= reach * reach
                || !distance.is_finite()
            {
                return None;
            }
            // Gate the actual eye as well as the per-tick submerged status,
            // including a boat placed under water earlier in this tick.
            let [x, y, z] = boat.pose.pos;
            let top = y + HEIGHT;
            let cell = [x.floor() as i32, top.floor() as i32, z.floor() as i32];
            let chunk = loaded.chunk.read().unwrap().clone();
            if !boat.is_cart()
                && let Some(state) = chunk.block(cell[0], cell[1], cell[2])
                && let Some(meta) = sim.registry.chunk_metadata(state)
                && let Some(("water", height)) = sim.registry.fluid_properties(meta).ok()?
                && (top <= f64::from(cell[1]) + f64::from(height)
                    || chunk
                        .block(cell[0], cell[1] + 1, cell[2])
                        .and_then(|state| sim.registry.chunk_metadata(state))
                        .and_then(|m| sim.registry.fluid_properties(m).ok().flatten())
                        .is_some_and(|(name, _)| name == "water"))
            {
                return None;
            }
            if let Some(hook) = events
                && !hook.boat(chunks, &boat, true, true)
            {
                return None;
            }
            boat.seats.push(rider);
            let mut groups = sim.boats.lock().unwrap();
            let live = groups
                .get_mut(&pos)?
                .iter_mut()
                .find(|entry| entry.id == entity && entry.uuid == boat.uuid)?;
            live.seats = boat.seats;
            let mounted = live.clone();
            drop(groups);
            sim.vehicle_event(chunks, mounted.pose.pos, "minecraft:entity_mount", player);
            Some(mounted)
        })
    }

    pub(in crate::play) fn leave_boat(
        &self,
        center: ChunkPos,
        seat: &Arc<Seat>,
        last: &Boat,
        cancellable: bool,
    ) -> io::Result<bool> {
        let hook = Hook::new(self, seat);
        let player = seat.player;
        let simulation = self.mobs.clone();
        let last = last.clone();
        self.call(center, move |chunks| {
            let current = simulation
                .get()
                .and_then(|sim| sim.find_boat(center, last.id));
            // A destroyed boat has already been retired from the live list.
            // Release its occupants even if listeners deny a voluntary exit.
            let boat = current.as_ref().unwrap_or(&last);
            if let Some(hook) = hook
                && !hook.boat(chunks, boat, false, cancellable && current.is_some())
            {
                return false;
            }
            if let Some(sim) = simulation.get() {
                sim.vehicle_event(chunks, boat.pose.pos, "minecraft:entity_dismount", player);
            }
            true
        })
    }
}
