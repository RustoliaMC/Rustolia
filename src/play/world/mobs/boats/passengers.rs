//! Minecart and boat automatic pickup. Keep only collision and seat data
//! while callbacks run, then apply the changes to owner-local residents.
use super::collisions::MAX_VEHICLE_COLLISIONS;
use super::*;
use crate::play::{HitMob, RideAction, VehicleAction};

fn actor(mob: &Mob) -> HitMob {
    HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

impl Boat {
    pub(in crate::play::world::mobs) fn seat_mob(&mut self, mob: &mut Mob) {
        mob.pose.pos = self.mob_seat_pos(mob.kind);
        mob.pose.motion = [0.; 3];
        mob.pose.grounded = false;
        mob.fall_distance = 0.;
        mob.brain.cart = Some(self.id);
        self.set_occupant(mob);
    }

    pub(in crate::play::world::mobs) fn link_java_rider(&mut self, mob: &mut Mob, seat: usize) {
        mob.brain.cart = Some(self.id);
        if seat == 0 {
            self.set_occupant(mob);
        } else {
            self.rear_occupant = Some(Box::new((mob.id, actor(mob))));
        }
    }

    pub(in crate::play::world::mobs) fn replace_conversion_rider(
        &mut self,
        previous: (i32, [u8; 16]),
        mob: &Mob,
    ) -> bool {
        for seat in [&mut self.occupant, &mut self.rear_occupant] {
            if let Some(entry) = seat.as_deref_mut()
                && (entry.0, entry.1.uuid) == previous
            {
                *entry = (mob.id, actor(mob));
                return true;
            }
        }
        false
    }

    pub(in crate::play::world::mobs) fn set_occupant(&mut self, mob: &Mob) {
        self.occupant = Some(Box::new((mob.id, actor(mob))));
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn has_cart_seat(
        &self,
        pos: ChunkPos,
        id: i32,
        mob: &Mob,
    ) -> bool {
        let in_vehicle = {
            let boats = self.boats.lock().unwrap();
            neighbors(pos)
                .filter_map(|key| boats.get(&key))
                .any(|group| {
                    group.iter().any(|b| {
                        b.id == id
                            && b.mob_seats()
                                .any(|(who, m)| *who == mob.id && m.uuid == mob.uuid)
                    })
                })
        };
        in_vehicle || self.java_decoration_seat(pos, id, mob)
    }
}

struct Rider {
    from: ChunkPos,
    id: i32,
    mob: HitMob,
    kind: Kind,
    bounds: CollisionBox,
    cart: Option<i32>,
    can_board: bool,
    landing: Option<(f64, Option<u32>)>,
    changed: bool,
    collisions: usize,
}

impl Rider {
    fn action(&self, action: Option<RideAction>, forced: bool) -> VehicleAction {
        VehicleAction::Mob {
            id: self.id,
            mob: self.mob.clone(),
            action,
            forced,
        }
    }

    fn move_to(&mut self, pos: [f64; 3]) {
        self.mob.pose.pos = pos;
        self.mob.pose.motion = [0.; 3];
        self.mob.pose.grounded = false;
        self.changed = true;
    }
}

#[derive(Default)]
pub(super) struct Riders {
    nearby: HashMap<ChunkPos, Vec<i32>>,
    actors: HashMap<i32, Rider>,
}

fn neighbors(key: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| ChunkPos::new(key.x + dx, key.z + dz)))
}

impl Riders {
    pub(super) fn nearby(
        sim: &Simulation,
        terrain: &Terrain,
        carts: &[Boat],
        live: &TickWorld,
    ) -> Self {
        let mut result = Self::default();
        let keys = carts
            .iter()
            .filter(|c| c.kind == Boat::CART || !c.is_cart())
            .flat_map(|c| neighbors(c.pose.chunk()))
            .filter(|p| terrain.contains_key(p))
            .collect::<HashSet<_>>();
        if keys.is_empty() {
            return result;
        }
        // A passenger offset can straddle the boundary. Look up its seat
        // without recruiting dormant neighbors as new riders.
        let seated: HashSet<_> = carts
            .iter()
            .flat_map(Boat::mob_seats)
            .map(|(id, _)| *id)
            .collect();
        let state = sim.state.lock().unwrap();
        for key in keys {
            let ticking = live
                .tick_readiness(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking);
            if !ticking && seated.is_empty() {
                continue;
            }
            let Some(group) = state.by_chunk.get(&key) else {
                continue;
            };
            let mut ids = Vec::new();
            for mob in group.iter() {
                if !ticking && !seated.contains(&mob.id)
                    || mob.health <= 0.
                    || mob.brain.cart.is_none() && matches!(mob.kind, Kind::Shulker | Kind::Bat)
                {
                    continue;
                }
                if mob.brain.cart.is_none() {
                    // Do not sever a leash or construct a nested player mount
                    // without the corresponding leash/seat transaction.
                    if !mob.collidable
                        || mob.leash.is_some()
                        || mob.passenger().is_some()
                        || mob.brain.mob_mount.is_some()
                        || mob.mob_passenger().is_some()
                        || mob.brain.climbing
                        || sim
                            .reload
                            .get(sim.spawner.spawned_entities_have_no_collision, |s| {
                                s.spawner.spawned_entities_have_no_collision
                            })
                            && mob.from_spawner
                    {
                        continue;
                    }
                    ids.push(mob.id);
                }
                result.actors.insert(
                    mob.id,
                    Rider {
                        from: key,
                        id: mob.id,
                        mob: actor(mob),
                        kind: mob.kind,
                        bounds: mob.body(mob.pose.pos),
                        cart: mob.brain.cart,
                        can_board: mob.brain.boarding_cooldown == 0,
                        changed: false,
                        landing: None,
                        collisions: mob.brain.collisions.clamp(0, MAX_VEHICLE_COLLISIONS as i32)
                            as usize,
                    },
                );
            }
            if !ids.is_empty() {
                ids.sort_unstable();
                result.nearby.insert(key, ids);
            }
        }
        result
    }

    pub(super) fn boat_contacts(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        boat: &mut Boat,
        area: CollisionBox,
        allowed: impl Fn([u8; 16]) -> bool,
        collisions: &mut usize,
    ) {
        for id in neighbors(boat.pose.chunk())
            .filter_map(|k| self.nearby.get(&k))
            .flatten()
        {
            if *collisions == MAX_VEHICLE_COLLISIONS {
                break;
            }
            let Some(rider) = self.actors.get_mut(id) else {
                continue;
            };
            if rider.collisions == MAX_VEHICLE_COLLISIONS
                || rider.cart.is_some()
                || !area.intersects_entity(&rider.bounds)
                || !allowed(rider.mob.uuid)
            {
                continue;
            }
            *collisions += 1;
            rider.collisions += 1;
            // EntityTypeTags.CANNOT_BE_PUSHED_ONTO_BOATS. Unlike a fast
            // minecart, boarding a boat precedes any push collision event.
            let excluded = matches!(
                rider.mob.kind,
                "minecraft:elder_guardian"
                    | "minecraft:cod"
                    | "minecraft:pufferfish"
                    | "minecraft:salmon"
                    | "minecraft:tropical_fish"
                    | "minecraft:dolphin"
                    | "minecraft:squid"
                    | "minecraft:glow_squid"
                    | "minecraft:tadpole"
                    | "minecraft:creaking"
                    | "minecraft:nautilus"
                    | "minecraft:zombie_nautilus"
                    | "minecraft:sulfur_cube"
            );
            if boat.occupied()
                || !rider.can_board
                || rider.bounds.max[0] - rider.bounds.min[0] >= WIDTH
                || excluded
            {
                if rider.bounds.min[1] <= boat.pose.pos[1]
                    && sim.cart_event(terrain, boat, || rider.action(None, false))
                {
                    boat.push_living(rider.mob.pose.pos, &mut rider.mob.pose.motion);
                    rider.changed = true;
                }
                continue;
            }
            if !boat.underwater()
                && [RideAction::Enter, RideAction::Mount]
                    .into_iter()
                    .all(|a| sim.cart_event(terrain, boat, || rider.action(Some(a), false)))
            {
                rider.cart = Some(boat.id);
                boat.occupant = Some(Box::new((rider.id, rider.mob.clone())));
            }
        }
    }

    pub(super) fn contacts(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        cart: &mut Boat,
        area: CollisionBox,
        allowed: impl Fn([u8; 16]) -> bool,
        collisions: &mut usize,
    ) {
        for id in neighbors(cart.pose.chunk())
            .filter_map(|k| self.nearby.get(&k))
            .flatten()
        {
            if *collisions == MAX_VEHICLE_COLLISIONS {
                break;
            }
            let Some(m) = self.actors.get_mut(id) else {
                continue;
            };
            if m.collisions == MAX_VEHICLE_COLLISIONS
                || m.cart.is_some()
                || !area.intersects_entity(&m.bounds)
                || !allowed(m.mob.uuid)
            {
                continue;
            }
            *collisions += 1;
            m.collisions += 1;
            if !sim.cart_event(terrain, cart, || m.action(None, false)) {
                continue;
            }
            if cart.occupied() || m.kind == Kind::IronGolem {
                cart.push_living(m.mob.pose.pos, &mut m.mob.pose.motion);
                m.changed = true;
            } else if m.can_board
                && [RideAction::Enter, RideAction::Mount]
                    .into_iter()
                    .all(|a| sim.cart_event(terrain, cart, || m.action(Some(a), false)))
            {
                m.cart = Some(cart.id);
                cart.occupant = Some(Box::new((m.id, m.mob.clone())));
            }
        }
    }

    pub(super) fn position(&mut self, cart: &mut Boat) {
        // Promote the rear rider if the front rider died or dismounted.
        let valid = |seat: &(i32, HitMob)| {
            self.actors
                .get(&seat.0)
                .is_some_and(|rider| rider.cart == Some(cart.id) && rider.mob.uuid == seat.1.uuid)
        };
        if cart.occupant.as_deref().is_some_and(|seat| !valid(seat)) {
            cart.occupant = None;
        }
        if cart
            .rear_occupant
            .as_deref()
            .is_some_and(|seat| !valid(seat))
        {
            cart.rear_occupant = None;
        }
        if cart.occupant.is_none() {
            cart.occupant = cart.rear_occupant.take();
        }
        let paired = cart.rear_occupant.is_some();
        let mut snapshots = [None, None];
        for (index, (id, _)) in cart.mob_seats().enumerate() {
            let Some(rider) = self.actors.get_mut(id) else {
                continue;
            };
            let pos = if paired {
                let offset = if index == 0 { 0.2 } else { -0.6 };
                cart.seat_pos(offset + if rider.kind.farm_animal() { 0.2 } else { 0. })
            } else {
                cart.mob_seat_pos(rider.kind)
            };
            rider.move_to(pos);
            if !cart.is_cart() && rider.kind != Kind::Breeze {
                let sideways = rider.kind.farm_animal()
                    && (paired || cart.chest.is_some() || cart.driver_seats().next().is_some());
                let yaw = cart.pose.rotation[0]
                    + match (sideways, rider.id & 1) {
                        (false, _) => 0.,
                        (true, 0) => 90.,
                        (true, _) => 270.,
                    };
                rider.mob.pose.rotation[0] = yaw;
            }
            snapshots[index] = Some(Box::new((*id, rider.mob.clone())));
        }
        [cart.occupant, cart.rear_occupant] = snapshots;
    }

    pub(super) fn release(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        cart: &mut Boat,
        forced: bool,
    ) -> io::Result<()> {
        let mut seats = [cart.occupant.clone(), cart.rear_occupant.clone()];
        let result = (|| {
            for seat in &mut seats {
                let Some((id, actor)) = seat.as_deref_mut() else {
                    continue;
                };
                let Some(m) = self
                    .actors
                    .get_mut(id)
                    .filter(|m| m.cart == Some(cart.id) && m.mob.uuid == actor.uuid)
                else {
                    *seat = None;
                    continue;
                };
                *actor = m.mob.clone();
                if [RideAction::Exit, RideAction::Dismount]
                    .into_iter()
                    .any(|action| {
                        !sim.cart_event(terrain, cart, || m.action(Some(action), forced)) && !forced
                    })
                {
                    continue;
                }
                let pos = if forced {
                    m.mob.pose.pos
                } else {
                    landing(&sim.registry, terrain, cart, m.bounds)?
                };
                m.move_to(pos);
                m.cart = None;
                m.can_board = false;
                *seat = None;
            }
            Ok(())
        })();
        [cart.occupant, cart.rear_occupant] = seats;
        result
    }

    pub(super) fn cart_landing(&mut self, cart: &Boat, distance: f64, support: Option<u32>) {
        if let Some((id, actor)) = cart.occupant.as_deref()
            && let Some(rider) = self.actors.get_mut(id)
            && rider.mob.uuid == actor.uuid
            && rider.cart == Some(cart.id)
        {
            rider.landing = Some((distance, support));
        }
    }

    pub(super) fn publish(self, sim: &Simulation) {
        let mut changed = self
            .actors
            .into_values()
            .filter(|m| m.changed)
            .collect::<Vec<_>>();
        if changed.is_empty() {
            return;
        }
        changed.sort_unstable_by_key(|m| m.id);
        let mut state = sim.state.lock().unwrap();
        for m in changed {
            let Some(group) = state.by_chunk.get_mut(&m.from) else {
                continue;
            };
            let group = Arc::make_mut(group);
            let Some(index) = group
                .iter()
                .position(|mob| mob.id == m.id && mob.uuid == m.mob.uuid)
            else {
                continue;
            };
            let mob = &mut group[index];
            mob.pose = m.mob.pose;
            // A passenger picked up after the collision did not share this fall.
            if let Some((distance, support)) = m.landing
                && mob.brain.cart == m.cart
            {
                mob.land_on(
                    &sim.registry,
                    distance,
                    support.and_then(|id| sim.registry.block_state(id)),
                );
            }
            if mob.brain.cart.is_some() && m.cart.is_none() {
                mob.brain.boarding_cooldown = 60;
            }
            if mob.brain.cart.is_some() || m.cart.is_some() {
                mob.fall_distance = 0.;
                mob.brain.path.clear();
            }
            mob.brain.cart = m.cart;
            if mob.pose.chunk() != m.from {
                let mob = group.remove(index);
                if group.is_empty() {
                    state.by_chunk.remove(&m.from);
                }
                state.insert(mob);
            }
        }
    }
}

/// AbstractMinecart.getDismountLocationForPassenger, standing pose. Search
/// the two sides first, then diagonals and finally behind and in front.
fn landing(
    registry: &RegistrySnapshot,
    terrain: &Terrain,
    cart: &Boat,
    bounds: CollisionBox,
) -> io::Result<[f64; 3]> {
    let [x, y, z] = cart.pose.pos;
    let yaw = cart.pose.rotation[0] + if cart.flipped { -90. } else { 90. };
    let [fx, fz] = match ((yaw / 90. + 0.5).floor() as i32) & 3 {
        0 => [0, 1],
        1 => [-1, 0],
        2 => [0, -1],
        _ => [1, 0],
    };
    let half = (bounds.max[0] - bounds.min[0]).min(1.) * 0.5;
    let height = bounds.max[1] - bounds.min[1];
    let mut blocks = blocks(registry, terrain);
    let top = |x, y, z| {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let block = terrain.get(&key)?.block(x, y, z)?;
        registry
            .chunk_metadata(block)?
            .collision
            .iter()
            .map(|shape| shape.max[1])
            .reduce(f64::max)
    };
    for dy in [0, 1, -1] {
        for [f, r] in [
            [0, 1],
            [0, -1],
            [-1, 1],
            [-1, -1],
            [1, 1],
            [1, -1],
            [-1, 0],
            [1, 0],
        ] {
            let a = x.floor() as i32 + fx * f - fz * r;
            let b = y.floor() as i32 + dy;
            let c = z.floor() as i32 + fz * f + fx * r;
            let Some(floor) =
                top(a, b, c).or_else(|| top(a, b - 1, c).filter(|&n| n >= 1.).map(|n| n - 1.))
            else {
                continue;
            };
            if floor >= 1. {
                continue;
            }
            let [x, y, z] = [f64::from(a) + 0.5, f64::from(b) + floor, f64::from(c) + 0.5];
            let body = CollisionBox {
                min: [x - half, y, z - half],
                max: [x + half, y + height, z + half],
            };
            if game::allowed([x, y, z])
                && loaded(terrain, body)
                && blocks.obstacles(body)?.is_empty()
            {
                return Ok([x, y, z]);
            }
        }
    }
    Ok([x, cart.body().max[1], z])
}
