//! Vehicles visit nearby actors in tick order. Mutate one owner-local vector
//! in both directions so later ticks see earlier impulses before publication.
use super::*;
use crate::drops::motion::{MAX_COMPONENT, finite_or_zero};
use crate::physics::sin_cos_degrees;
use crate::play::{VehicleAction, VehicleEvent, VehicleSnapshot};
use std::collections::BTreeSet;
use std::ops::Bound::{Excluded, Unbounded};

const MAX_CART_PUSH_SPEED: f64 = 50.;

pub(super) fn clamp_vehicle_motion(value: f64) -> f64 {
    finite_or_zero(value).clamp(-MAX_CART_PUSH_SPEED, MAX_CART_PUSH_SPEED)
}

fn finite_pose(mut pose: EntityPose) -> EntityPose {
    pose.pos = pose.pos.map(finite_or_zero);
    pose.motion = pose.motion.map(finite_or_zero);
    pose.rotation = pose.rotation.map(|v| if v.is_finite() { v } else { 0. });
    pose
}

impl Boat {
    pub(in crate::play::world) fn snapshot(&self) -> VehicleSnapshot {
        VehicleSnapshot {
            id: self.id,
            uuid: self.uuid,
            kind: self.kind,
            pose: finite_pose(self.pose),
            passengers: self.passengers(),
            occupant: self.occupant_snapshot().map(|mut rider| {
                rider.pose = finite_pose(rider.pose);
                rider
            }),
        }
    }

    fn nearby(&self) -> CollisionBox {
        let mut bounds = self.body();
        for i in [0, 2] {
            bounds.min[i] -= f64::from(0.2f32);
            bounds.max[i] += f64::from(0.2f32);
        }
        bounds
    }

    pub(super) fn push_living(&mut self, pos: [f64; 3], velocity: &mut [f64; 3]) {
        let dx = self.pose.pos[0] - pos[0];
        let dz = self.pose.pos[2] - pos[2];
        let d = dx.abs().max(dz.abs());
        if d.is_finite() && d >= f64::from(0.01f32) && dx.is_finite() && dz.is_finite() {
            let len = d.sqrt();
            for (axis, delta) in [(0, dx), (2, dz)] {
                let push = delta / len * (1. / len).min(1.) * f64::from(0.05f32);
                velocity[axis] = clamp_vehicle_motion(finite_or_zero(velocity[axis]) - push);
                if !self.occupied() {
                    self.pose.motion[axis] = clamp_vehicle_motion(self.pose.motion[axis] + push);
                }
            }
        }
    }

    fn push_vehicle(&mut self, other: &mut Boat) {
        // Entity.push skips the velocity write independently for each
        // vehicle carrying a passenger.
        let mut motion = other.pose.motion;
        self.push_living(other.pose.pos, &mut motion);
        if !other.occupied() {
            other.pose.motion = motion;
        }
    }

    fn picks_up(&self) -> bool {
        let [x, _, z] = self.pose.motion;
        self.kind == Self::CART && x * x + z * z >= 0.01
    }

    // AbstractMinecart.push handles the contact from the other cart's
    // tick. Ignore sideways glancing contacts and coincident centers.
    fn push_cart(&mut self, other: &mut Boat) {
        let Some((direction, impulse)) = radial(self.pose.pos, other.pose.pos) else {
            return;
        };
        let (sin, cos) = sin_cos_degrees(self.pose.rotation[0]);
        let facing = [f64::from(cos), f64::from(sin)];
        let dot = direction[0] * facing[0] + direction[1] * facing[1];
        if dot.abs() < f64::from(0.8f32) * facing[0].hypot(facing[1]) {
            return;
        }
        for (axis, push) in [0, 2].into_iter().zip(impulse) {
            let a = &mut self.pose.motion[axis];
            let b = &mut other.pose.motion[axis];
            *a = clamp_vehicle_motion(*a);
            *b = clamp_vehicle_motion(*b);
            // Furnace carts have priority even if they are out of fuel.
            match (self.engine.is_some(), other.engine.is_some()) {
                (true, false) => {
                    *b = clamp_vehicle_motion(*b * 0.2 + (*a + push));
                    *a = clamp_vehicle_motion(*a * 0.95);
                }
                (false, true) => {
                    *a = clamp_vehicle_motion(*a * 0.2 + (*b - push));
                    *b = clamp_vehicle_motion(*b * 0.95);
                }
                _ => {
                    let average = (*a + *b) / 2.;
                    *a = clamp_vehicle_motion(*a * 0.2 + (average - push));
                    *b = clamp_vehicle_motion(*b * 0.2 + (average + push));
                }
            }
        }
    }
}

fn radial(from: [f64; 3], to: [f64; 3]) -> Option<([f64; 2], [f64; 2])> {
    let offset = [to[0] - from[0], to[2] - from[2]];
    let squared = offset[0] * offset[0] + offset[1] * offset[1];
    if !squared.is_finite() || squared < f64::from(1e-4f32) {
        return None;
    }
    let distance = squared.sqrt();
    let unit = offset.map(|n| n / distance);
    let push = unit.map(|n| n * (1. / distance).min(1.) * f64::from(0.1f32) * 0.5);
    Some((unit, push))
}

fn can_push(a: u8, b: u8, same_team: bool) -> bool {
    let blocked = if same_team { 3 } else { 2 };
    a != 1 && b != 1 && a != blocked && b != blocked
}

impl Simulation {
    pub(super) fn cart_event(
        &self,
        terrain: &Terrain,
        cart: &Boat,
        action: impl FnOnce() -> VehicleAction,
    ) -> bool {
        let Some(hook) = &self.vehicle_events else {
            return true;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let key = cart.pose.chunk();
        if !owner.owns(key) || !terrain.contains_key(&key) {
            return false;
        }
        let chunks = grid(key)
            .filter_map(|p| terrain.get(&p).map(|c| (p, c.clone())))
            .collect();
        hook(VehicleEvent {
            vehicle: cart.snapshot(),
            action: action(),
            chunks,
            owner,
        })
    }

    pub(super) fn tick_vehicles(
        &self,
        live: &TickWorld,
        terrain: &Terrain,
        hulls: &moving::Hulls<'_>,
        vehicles: &mut [Boat],
        riders: &mut passengers::Riders,
        exposure: &mut environment::Exposure<'_>,
    ) -> io::Result<Vec<Option<[f64; 3]>>> {
        let mut starts = Vec::with_capacity(vehicles.len());
        if vehicles.is_empty() {
            return Ok(starts);
        }
        let collisions = &self.player_cramming;
        let vehicle_limit = collisions.collision_limit as usize;
        let non_player_contacts = !collisions.only_players || collisions.allow_vehicles;
        let teams = self.clock.teams();
        let mut players = self.players.cart_contacts(
            live,
            vehicles[0].pose.chunk(),
            |key| terrain.contains_key(&key),
            &teams,
        );
        let mut index = HashMap::<ChunkPos, BTreeSet<usize>>::new();
        let mut rules = Vec::with_capacity(vehicles.len());
        let mut vehicle_hits = vec![0usize; vehicles.len()];
        for (i, cart) in vehicles.iter().enumerate() {
            index.entry(cart.pose.chunk()).or_default().insert(i);
            rules.push(if teams.all().is_empty() {
                None
            } else {
                teams.by_member(&crate::play::operators::format_uuid(cart.uuid))
            });
        }
        for i in 0..vehicles.len() {
            let cart = &mut vehicles[i];
            cart.pose = finite_pose(cart.pose);
            cart.pose.motion = cart.pose.motion.map(clamp_vehicle_motion);
            cart.pose.motion[1] = cart.pose.motion[1].clamp(-MAX_COMPONENT, MAX_COMPONENT);
            let old = cart.pose;
            let before = cart.activations;
            let rail = cart.is_cart();
            if rail {
                cart.roll(self, terrain, hulls)?;
            } else {
                cart.step(self, live, terrain, hulls)?;
            }
            if self.outside_world(cart.pose.pos[1]) {
                riders.release(self, terrain, cart, true)?;
                if let Some(entries) = index.get_mut(&old.chunk()) {
                    entries.remove(&i);
                }
                starts.push(None);
                continue;
            }
            if cart.activations != before {
                riders.release(self, terrain, cart, false)?;
            }
            let bubble = cart.bubble_event.0;
            if !rail {
                self.cart_event(terrain, cart, || VehicleAction::Tick(old));
            }
            if exposure.removed(cart, old.pos, riders)? {
                if let Some(entries) = index.get_mut(&old.chunk()) {
                    entries.remove(&i);
                }
                starts.push(None);
                continue;
            }
            starts.push(Some(old.pos));
            let mut nearby = cart.nearby();
            let fast = cart.picks_up();
            let rule = rules[i].map_or(0, |team| team.collision);
            let allowed = |uuid| {
                if teams.all().is_empty() {
                    return true;
                }
                let team = teams.by_member(&crate::play::operators::format_uuid(uuid));
                let same = team.zip(rules[i]).is_some_and(|(a, b)| a.name == b.name);
                can_push(rule, team.map_or(0, |t| t.collision), same)
            };
            if !rail {
                cart.strokes(self);
                nearby.min[1] += f64::from(0.01f32);
                nearby.max[1] -= f64::from(0.01f32);
                if cart.must_eject() {
                    riders.release(self, terrain, cart, true)?;
                } else if bubble != cart.bubble_event.0 && cart.bubble_event.1 == 71 {
                    riders.release(self, terrain, cart, false)?;
                } else if non_player_contacts {
                    riders.boat_contacts(
                        self,
                        terrain,
                        cart,
                        nearby,
                        allowed,
                        &mut vehicle_hits[i],
                    );
                }
            } else if fast && non_player_contacts {
                riders.contacts(self, terrain, cart, nearby, allowed, &mut vehicle_hits[i]);
            }
            riders.position(cart);
            for player in &mut players {
                if vehicle_hits[i] >= vehicle_limit {
                    break;
                }
                if player.hits >= vehicle_limit {
                    continue;
                }
                let same = rules[i].is_some_and(|t| player.team.as_ref() == Some(&t.name));
                if !nearby.intersects_entity(&player.body)
                    || !rail && player.body.min[1] > cart.pose.pos[1]
                    || !can_push(rule, player.collision, same)
                    || cart
                        .seats
                        .iter()
                        .filter_map(|s| s.upgrade())
                        .any(|s| s.player == player.id)
                {
                    continue;
                }
                let allowed = |vehicle: &Boat| {
                    self.cart_event(terrain, vehicle, || VehicleAction::Player(player.id))
                };
                // A moving rideable cart calls Entity.push on the player,
                // using the square root of max(|dx|, |dz|).
                if (!rail || fast) && allowed(cart) {
                    vehicle_hits[i] += 1;
                    player.hits += 1;
                    cart.push_living(player.pos, &mut player.velocity);
                }
                // The player's own LivingEntity.doPush pass can start an
                // idle cart. AbstractMinecart returns a quarter impulse.
                if self
                    .reload
                    .get(self.collision_mode, |s| s.entity_collision_mode)
                    == crate::config::EntityCollisionMode::Vanilla
                    && player.hits < vehicle_limit
                    && vehicle_hits[i] < vehicle_limit
                    && cart.body().intersects_entity(&player.body)
                {
                    player.hits += 1;
                    vehicle_hits[i] += 1;
                    if !allowed(cart) {
                        continue;
                    }
                    if !rail {
                        cart.push_living(player.pos, &mut player.velocity);
                    } else if let Some((_, push)) = radial(cart.pose.pos, player.pos) {
                        for (axis, v) in [0, 2].into_iter().zip(push) {
                            cart.pose.motion[axis] =
                                clamp_vehicle_motion(cart.pose.motion[axis] - v);
                            player.velocity[axis] =
                                clamp_vehicle_motion(player.velocity[axis] + v / 4.);
                        }
                    }
                }
            }
            let center = old.chunk();
            'vehicle_scan: for dz in (-1..=1).filter(|_| non_player_contacts) {
                for dx in -1..=1 {
                    let key = ChunkPos::new(center.x + dx, center.z + dz);
                    let Some(indices) = index.get_mut(&key) else {
                        continue;
                    };
                    let mut next = indices.first().copied();
                    while let Some(j) = next {
                        if vehicle_hits[i] >= vehicle_limit {
                            break 'vehicle_scan;
                        }
                        next = indices.range((Excluded(j), Unbounded)).next().copied();
                        if i == j || !nearby.intersects_entity(&vehicles[j].body()) {
                            continue;
                        }
                        if (!rail || fast)
                            && !can_push(
                                rule,
                                rules[j].map_or(0, |team| team.collision),
                                rules[i]
                                    .zip(rules[j])
                                    .is_some_and(|(a, b)| a.name == b.name),
                            )
                        {
                            continue;
                        }
                        let Ok([source, target]) = vehicles.get_disjoint_mut([i, j]) else {
                            continue;
                        };
                        vehicle_hits[i] += 1;
                        vehicle_hits[j] += 1;
                        if vehicle_hits[j] == vehicle_limit {
                            indices.remove(&j);
                        }
                        if !rail {
                            if (!target.is_cart() || target.pose.pos[1] <= source.pose.pos[1])
                                && self.cart_event(terrain, source, || {
                                    VehicleAction::Cart(target.snapshot())
                                })
                            {
                                source.push_vehicle(target);
                            }
                            continue;
                        }
                        if !target.is_cart() {
                            // A fast, occupied cart can push a boat. Nested
                            // vehicle seating is outside the rider model.
                            if fast
                                && source.occupied()
                                && source.pose.pos[1] <= target.pose.pos[1]
                                && self.cart_event(terrain, source, || {
                                    VehicleAction::Cart(target.snapshot())
                                })
                                && self.cart_event(terrain, target, || {
                                    VehicleAction::Cart(source.snapshot())
                                })
                            {
                                target.push_vehicle(source);
                            }
                            continue;
                        }
                        // The first event guards the scan, the second guards
                        // the other cart's push() using its own facing.
                        if self
                            .cart_event(terrain, source, || VehicleAction::Cart(target.snapshot()))
                            && self.cart_event(terrain, target, || {
                                VehicleAction::Cart(source.snapshot())
                            })
                        {
                            target.push_cart(source);
                        }
                    }
                }
            }
            if vehicle_hits[i] == vehicle_limit
                && let Some(entries) = index.get_mut(&center)
            {
                entries.remove(&i);
            }
            if rail {
                self.cart_event(terrain, &vehicles[i], || VehicleAction::Tick(old));
            }
            if let Some(engine) = vehicles[i].engine.as_mut() {
                engine.tick();
            }
        }
        for player in players {
            player.publish();
        }
        Ok(starts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cart(id: i32, pos: [f64; 3], motion: [f64; 3], yaw: f32) -> Boat {
        let mut boat = Boat::new(
            id,
            [id as u8; 16],
            Boat::TNT_CART,
            EntityPose {
                pos,
                motion,
                rotation: [yaw, 0.],
                grounded: true,
            },
        );
        boat.ticks = 1;
        boat
    }

    #[test]
    fn stacked_minecart_collisions_stay_finite_and_bounded() {
        let mut carts: Vec<Boat> = (0..49)
            .map(|i| {
                let pos = match i {
                    2 => [5051.69, 64.0, -13795.52],
                    4 => [5051.5, 64.0, -13795.465],
                    11 => [5051.69, 64.0, -13795.408],
                    _ => [5051.49, 64.0, -13795.3],
                };
                test_cart(i + 1, pos, [-0.05, 0.0, 0.05], -45.0)
            })
            .collect();

        for _tick in 0..500 {
            for i in 0..carts.len() {
                for j in 0..carts.len() {
                    if i == j {
                        continue;
                    }
                    let [source, target] = carts.get_disjoint_mut([i, j]).unwrap();
                    target.push_cart(source);
                }
            }
            for cart in &carts {
                cart.pose
                    .validate()
                    .expect("minecart pose must stay finite");
                for axis in [0, 2] {
                    assert!(
                        cart.pose.motion[axis].abs() <= MAX_CART_PUSH_SPEED,
                        "velocity exceeded bound: {:?}",
                        cart.pose.motion
                    );
                }
            }
        }
    }

    #[test]
    fn snapshot_repairs_non_finite_pose_components() {
        let mut cart = test_cart(1, [f64::NAN, 64., 0.], [f64::INFINITY, 0., 1.], f32::NAN);
        cart.occupant = Some(Box::new((
            2,
            crate::play::HitMob {
                uuid: [2; 16],
                kind: "minecraft:pig",
                pose: cart.pose,
                health: 10.,
            },
        )));
        let snapshot = cart.snapshot();
        assert_eq!(snapshot.pose.pos, [0., 64., 0.]);
        assert_eq!(snapshot.pose.motion, [0., 0., 1.]);
        assert_eq!(snapshot.pose.rotation, [0.; 2]);
        assert_eq!(
            snapshot.occupant.map(|rider| rider.pose),
            Some(snapshot.pose)
        );
    }

    #[test]
    fn ordinary_minecart_push_matches_vanilla_formula() {
        let mut a = test_cart(1, [0.0, 64.0, 0.0], [0.4, 0.0, 0.0], 0.0);
        let mut b = test_cart(2, [0.5, 64.0, 0.0], [0.0, 0.0, 0.0], 0.0);
        let (_, impulse) = radial(a.pose.pos, b.pose.pos).unwrap();
        a.push_cart(&mut b);
        assert!((a.pose.motion[0] - (0.4 * 0.2 + (0.2 - impulse[0]))).abs() < 1e-12);
        assert!((b.pose.motion[0] - (0.2 + impulse[0])).abs() < 1e-12);
        assert_eq!(a.pose.motion[2], 0.0);
        assert_eq!(b.pose.motion[2], 0.0);
    }
}
