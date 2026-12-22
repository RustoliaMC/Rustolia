//! The nonliving resident lists have distinct tick and save paths. Only
//! objects actually entering portals need a handoff record. Until the target
//! owner installs the record, the source remains its sole checkpoint owner.
use super::super::tnt::Primed;
use super::*;
use crate::play::PortalActor;
use crate::registry::CollisionBox;

pub(super) mod driver;
pub(in crate::play) use driver::DriverLanding;

#[derive(Clone, Copy)]
pub(in crate::play::world::mobs) enum Subject<'a> {
    Bullet(&'a Bullet),
    Tnt(&'a Primed),
    Falling(&'a Falling),
    Vehicle(&'a Boat),
    Stand(&'a ArmorStand),
}

#[derive(Clone)]
pub(in crate::play::world::mobs) enum Object {
    Bullet(Bullet),
    Tnt(Primed),
    Falling(Falling),
    Vehicle(Boat),
    VehicleTree(Boat, Arc<Vec<Mob>>),
    Stand(ArmorStand),
}

pub(in crate::play::world::mobs) trait Traveler: Clone {
    fn subject(&self) -> Subject<'_>;
    fn cooldown(&mut self) -> &mut i32;
    fn object(&self) -> Object;
}

macro_rules! traveler {
    ($ty:ident, $kind:ident) => {
        impl Traveler for $ty {
            fn subject(&self) -> Subject<'_> {
                Subject::$kind(self)
            }
            fn cooldown(&mut self) -> &mut i32 {
                &mut self.portal_cooldown
            }
            fn object(&self) -> Object {
                Object::$kind(self.clone())
            }
        }
    };
}
traveler!(Bullet, Bullet);
traveler!(Primed, Tnt);
traveler!(Falling, Falling);
traveler!(Boat, Vehicle);
traveler!(ArmorStand, Stand);

impl Subject<'_> {
    pub(super) fn identity(self) -> (i32, [u8; 16], EntityPose) {
        match self {
            Self::Bullet(v) => (v.id, v.uuid, v.pose),
            Self::Tnt(v) => (v.id, v.uuid, v.pose),
            Self::Falling(v) => (v.id, v.uuid, v.pose),
            Self::Vehicle(v) => (v.id, v.uuid, v.pose),
            Self::Stand(v) => (v.id, v.uuid, v.pose),
        }
    }
    pub(super) fn kind(self) -> &'static str {
        match self {
            Self::Bullet(_) => "minecraft:shulker_bullet",
            Self::Tnt(_) => tnt::ID,
            Self::Falling(_) => "minecraft:falling_block",
            Self::Vehicle(v) => v.kind,
            Self::Stand(_) => armor_stands::ID,
        }
    }
    pub(super) fn bounds(self) -> CollisionBox {
        match self {
            Self::Bullet(v) => v.body(),
            Self::Tnt(v) => v.body(),
            Self::Falling(v) => v.body(),
            Self::Vehicle(v) => v.body(),
            Self::Stand(v) => v.body(),
        }
    }
    pub(super) fn actor(self) -> PortalActor {
        match self {
            Self::Bullet(v) => v.portal_actor(),
            Self::Tnt(v) => PortalActor::Tnt {
                source: v.owner,
                fuse: v.fuse,
                incendiary: false,
                yield_radius: v.radius,
            },
            Self::Falling(v) => PortalActor::Falling {
                state: v.state.clone(),
                start: v.start,
                ticks: v.ticks,
            },
            Self::Vehicle(v) => PortalActor::Vehicle(v.snapshot()),
            Self::Stand(v) => PortalActor::Stand {
                fire: v.fire_ticks,
                appearance: v.appearance,
                equipment: v.equipment.clone(),
            },
        }
    }
    pub(super) fn allowed(self) -> bool {
        match self {
            // Player seats are claimed by the connections in source order.
            Self::Vehicle(boat) => {
                let players = boat.driver_seats().count();
                let mobs = boat.mob_seats().count();
                players == 0
                    || players + mobs <= if boat.is_cart() || boat.chest.is_some() { 1 } else { 2 }
            }
            Self::Stand(stand) => stand.health > 0. && !stand.appearance.marker(),
            _ => true,
        }
    }
}

struct PendingObject {
    value: Arc<Object>,
    driver: Option<driver::Offer>,
    token: Weak<()>,
}

impl PendingObject {
    fn riders(&self) -> std::slice::Iter<'_, Mob> {
        self.value.riders()
    }
}

type Manifest = Arc<Mutex<HashMap<[u8; 16], PendingObject>>>;

#[derive(Default)]
pub(super) struct Objects(Manifest);

impl Objects {
    pub(super) fn snapshot_riders(&self, groups: &mut Vec<Arc<Vec<Mob>>>) {
        let pending = self.0.lock().unwrap();
        for record in pending.values() {
            if let Object::VehicleTree(_, tree) = record.value.as_ref() {
                groups.push(tree.clone());
            }
        }
    }

    pub(super) fn contains_rider(&self, incoming: impl Fn([u8; 16]) -> bool) -> Option<bool> {
        let pending = self.0.try_lock().ok()?;
        Some(
            pending
                .values()
                .any(|p| p.riders().any(|mob| incoming(mob.uuid))),
        )
    }
}

pub(in crate::play::world) struct Delivery {
    source: Manifest,
    dest: Object,
    token: Weak<()>,
}

impl Object {
    fn vehicle(&self) -> Option<&Boat> {
        match self {
            Self::Vehicle(boat) | Self::VehicleTree(boat, _) => Some(boat),
            _ => None,
        }
    }

    fn riders(&self) -> std::slice::Iter<'_, Mob> {
        match self {
            Self::VehicleTree(_, tree) => tree.iter(),
            _ => [].iter(),
        }
    }

    fn subject(&self) -> Subject<'_> {
        match self {
            Self::Bullet(v) => v.subject(),
            Self::Tnt(v) => v.subject(),
            Self::Falling(v) => v.subject(),
            Self::Vehicle(v) | Self::VehicleTree(v, _) => v.subject(),
            Self::Stand(v) => v.subject(),
        }
    }

    fn restore(&self, id: i32, pose: EntityPose) -> io::Result<Self> {
        Ok(match self {
            Self::Bullet(v) => Self::Bullet(v.in_level(id, pose)),
            Self::Tnt(v) => Self::Tnt(Primed {
                id,
                pose,
                used_portal: true,
                ..*v
            }),
            Self::Falling(v) => {
                let mut next = v.clone();
                next.id = id;
                next.start = [0; 3]; // DATA_START_POS is not in the transfer tag.
                next.landing = Default::default();
                next.precise = false;
                next.pose = pose;
                next.save()?;
                Self::Falling(next)
            }
            Self::Vehicle(v) | Self::VehicleTree(v, _) => {
                let mut vehicle = v.in_level(id, pose);
                if vehicle.is_cart() {
                    vehicle.portal_cooldown = cart_portal_cooldown(vehicle.portal_cooldown);
                }
                Self::Vehicle(vehicle)
            }
            Self::Stand(v) => Self::Stand(v.in_level(id, pose)),
        })
    }
}

#[test]
fn minecart_portal_handoff_keeps_cargo_and_uses_vehicle_cooldown() -> io::Result<()> {
    use crate::player_data::Item;

    let origin = EntityPose {
        pos: [8.5, 64., 12.5],
        rotation: [0., 0.],
        motion: [0., 0., 0.2],
        ..Default::default()
    };
    let mut cart = Boat::new(5, [7; 16], Boat::CHEST_CART, origin);
    Arc::make_mut(cart.chest.as_mut().unwrap())[0] = Some(Item::new("minecraft:stick", 3)?);
    *cart.cooldown() = DELAY.into();
    assert!(cart.subject().allowed());
    assert_eq!(cart.subject().kind(), Boat::CHEST_CART);
    assert_eq!(cart.subject().identity(), (5, [7; 16], origin));

    let handoff = cart.object();
    // The Nether route supplies a frame-relative exit and the End route
    // supplies the obsidian platform pose to this same restore path.
    for exit in [
        EntityPose {
            pos: [1.5, 72., 2.5],
            rotation: [90., 0.],
            motion: [-0.2, 0., 0.],
            ..origin
        },
        EntityPose {
            pos: [100.5, 50., 0.5],
            rotation: [90., 0.],
            motion: [-0.2, 0., 0.],
            ..origin
        },
    ] {
        let Object::Vehicle(arrived) = handoff.restore(9, exit)? else {
            panic!("minecart must arrive in the vehicle list");
        };
        assert_eq!(arrived.subject().identity(), (9, cart.uuid, exit));
        assert_eq!(arrived.kind, cart.kind);
        assert_eq!(arrived.portal_cooldown, 10);
        assert_eq!(arrived.chest, cart.chest);
        assert!(arrived.driver_seats().next().is_none());
        assert!(arrived.occupant.is_none());
    }
    assert_eq!(cart.portal_cooldown, i32::from(DELAY));
    assert_eq!(cart_portal_cooldown(i32::from(DELAY) - 1), 9);
    Ok(())
}

#[test]
fn mob_only_boat_accepts_two_live_seats() -> io::Result<()> {
    let pose = EntityPose::default();
    let mut boat = Boat::new(1, [1; 16], "minecraft:oak_boat", pose);
    let mut first = Mob::new(2, Kind::Cow, pose, false)?;
    let mut rear = Mob::new(3, Kind::Villager, pose, false)?;
    boat.link_java_rider(&mut first, 0);
    boat.link_java_rider(&mut rear, 1);
    assert!(boat.subject().allowed());
    assert_eq!(
        boat.mob_seats().map(|(id, _)| *id).collect::<Vec<_>>(),
        [2, 3]
    );
    assert_eq!(first.brain.cart, Some(1));
    assert_eq!(rear.brain.cart, Some(1));
    Ok(())
}

impl Routes {
    /// An expired token makes the source eligible for owner restoration
    /// immediately. Pending entries also participate in shutdown snapshots.
    pub(in crate::play::world::mobs) fn return_teleport(
        &self,
        entity: plugin_entities::TransferEntity,
    ) {
        use plugin_entities::TransferEntity;
        let (uuid, object) = match entity {
            TransferEntity::Mob(mob) => {
                self.pending.lock().unwrap().insert(
                    mob.uuid,
                    Pending {
                        source: Arc::new(vec![*mob]),
                        token: Weak::new(),
                        driver: None,
                    },
                );
                return;
            }
            TransferEntity::Boat(boat) => (boat.uuid, Object::Vehicle(*boat)),
            TransferEntity::Stand(stand) => (stand.uuid, Object::Stand(*stand)),
        };
        self.objects.0.lock().unwrap().insert(
            uuid,
            PendingObject {
                value: Arc::new(object),
                driver: None,
                token: Weak::new(),
            },
        );
    }

    pub(in crate::play::world::mobs) fn checkpoint_objects(
        &self,
        mut out: store::ResidentGroups,
    ) -> store::ResidentGroups {
        let pending = self.objects.0.lock().unwrap();
        for record in pending.values() {
            match record.value.as_ref() {
                Object::Bullet(v) => out.bullets.push(v.clone()),
                Object::Tnt(v) => out.tnt.push(*v),
                Object::Falling(v) => out.falls.push(Arc::new(vec![v.clone()])),
                Object::Vehicle(v) | Object::VehicleTree(v, _) => out.boats.push(v.clone()),
                Object::Stand(v) => out.stands.push(v.clone()),
            }
        }
        out
    }
}

impl Simulation {
    // All callers hold rewards and the publication lock of the source
    // list. Removing an actor on success and retaining the original on
    // failure cannot race either a checkpoint or a later owner attempt.
    pub(in crate::play::world::mobs) fn detach_object<T: Traveler>(
        &self,
        request: Departure,
        group: &mut Vec<T>,
    ) {
        self.detach(request, group, |_| true);
    }

    pub(in crate::play::world::mobs) fn detach_vehicle(
        &self,
        request: Departure,
        group: &mut Vec<Boat>,
        chunks: &Chunks,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) {
        // Entity.portalToAsync calls preChangeDimension on every member
        // of the detached tree, after the portal veto. Release only leads
        // owned by travelers. Other animals/boats still hold their own
        // links and follow the normal HOLDER_GONE path on their next tick.
        let mut staged = Vec::new();
        let accepted = self.detach(request, group, |value| {
            let (boat, tree) = match value {
                Object::Vehicle(boat) => (boat, None),
                Object::VehicleTree(boat, tree) => (boat, Some(Arc::make_mut(tree))),
                _ => return false,
            };
            let mut release = |pos| {
                let Ok(item) = crate::player_data::Item::new("minecraft:lead", 1) else {
                    return false;
                };
                let Ok(items) = ground.prepare(chunks, ground::Source::Mob(pos), vec![item]) else {
                    return false;
                };
                staged.extend(items);
                true
            };
            // The connection can still fail to claim or land this tree.
            // Keep the original links in its rollback snapshot.
            if boat.driver_seats().next().is_some() {
                return true;
            }
            if boat.leash.take().is_some() && !release(boat.pose.pos) {
                return false;
            }
            if let Some(tree) = tree {
                for mob in tree {
                    if mob.leash.take().is_some() && !release(mob.pose.pos) {
                        return false;
                    }
                }
            }
            true
        });
        if accepted {
            drops.extend(staged);
        }
    }

    fn detach<T: Traveler>(
        &self,
        request: Departure,
        group: &mut Vec<T>,
        prepare: impl FnOnce(&mut Object) -> bool,
    ) -> bool {
        let Some(index) = group.iter().position(|v| {
            let current = v.subject();
            let (id, uuid, pose) = current.identity();
            id == request.id && uuid == request.uuid && pose.pos == request.pos && current.allowed()
        }) else {
            return false;
        };
        let uuid = request.uuid;
        let mut riders = None;
        let mut value = group[index].object();
        if let Subject::Vehicle(cart) = group[index].subject()
            && cart.mob_seats().next().is_some()
        {
            // Source publication already holds the vehicle list.
            let Ok(state) = self.state.try_lock() else {
                return false;
            };
            let Some(live) = self.owner.upgrade() else {
                return false;
            };
            let mut tree = Vec::new();
            for (id, actor) in cart.mob_seats() {
                let key = actor.pose.chunk();
                if !live.owns(key) {
                    return false;
                }
                let Some(group) = state.by_chunk.get(&key) else {
                    return false;
                };
                let Some(mob) = group.iter().find(|mob| {
                    mob.id == *id
                        && mob.uuid == actor.uuid
                        && mob.pose == actor.pose
                        && mob.brain.mob_mount.is_none()
                }) else {
                    return false;
                };
                if !collect_mob_tree(mob, group, &mut tree, Some(cart.id)) {
                    return false;
                }
            }
            value = Object::VehicleTree(cart.clone(), Arc::new(tree));
            riders = Some(state);
        }
        if !prepare(&mut value) {
            return false;
        }
        let source = self.portals.objects.0.clone();
        let mut manifest = self.portals.objects.0.lock().unwrap();
        if manifest.contains_key(&uuid) {
            return false;
        }
        let detached: Vec<_> = value
            .riders()
            .map(|mob| (mob.pose.chunk(), mob.id))
            .collect();
        let value = Arc::new(value);
        if let Some(boat) = value.vehicle()
            && boat.driver_seats().next().is_some()
        {
            if !boat.subject().allowed() || boat.must_eject() {
                return false;
            }
            let driver = driver::Offer::new(request, boat.driver_seats());
            manifest.insert(
                uuid,
                PendingObject {
                    value,
                    driver: Some(driver),
                    token: Weak::new(),
                },
            );
        } else {
            let token = Arc::new(());
            manifest.insert(
                uuid,
                PendingObject {
                    value: value.clone(),
                    driver: None,
                    token: Arc::downgrade(&token),
                },
            );
            if !request.submit(self, move |world, checkpoints, departure| {
                world.arrive_object(checkpoints, departure, source, token, value)
            }) {
                manifest.remove(&uuid);
                return false;
            }
        }
        if let Some(mut state) = riders {
            for (key, id) in detached {
                let occupants = state.by_chunk.get_mut(&key).unwrap();
                Arc::make_mut(occupants).retain(|mob| mob.id != id);
                if occupants.is_empty() {
                    state.by_chunk.remove(&key);
                }
            }
        }
        group.remove(index);
        true
    }

    pub(in crate::play::world::mobs) fn restore_objects(&self, chunks: &Chunks, live: &TickWorld) {
        if self.portals.queue.get().is_none() || self.portals.objects.0.lock().unwrap().is_empty() {
            return;
        }
        let _publication = self.rewards.read().unwrap();
        let failed: Vec<_> = self
            .portals
            .objects
            .0
            .lock()
            .unwrap()
            .extract_if(|_, p| {
                let key = p.value.subject().identity().2.chunk();
                if p.token.strong_count() != 0
                    || p.driver.as_ref().is_some_and(driver::Offer::waiting)
                    || (p.driver.is_none() && !chunks.contains_key(&key))
                    || !live.owns(key)
                {
                    return false;
                }
                if p.riders().any(|mob| !live.owns(mob.pose.chunk())) {
                    return false;
                }
                if p.driver.is_some() {
                    // A rider must see either the pending record or a
                    // resident. Never wait here on the reverse lock order.
                    let mut state = if p.riders().len() != 0 {
                        let Ok(state) = self.state.try_lock() else {
                            return false;
                        };
                        Some(state)
                    } else {
                        None
                    };
                    let Ok(mut boats) = self.boats.try_lock() else {
                        return false;
                    };
                    let Some(boat) = p.value.vehicle() else {
                        return false;
                    };
                    if let Some(state) = &mut state {
                        for mob in p.riders() {
                            state.insert(mob.clone());
                        }
                    }
                    boats.entry(key).or_default().push(boat.clone());
                }
                true
            })
            .map(|(_, p)| p)
            .collect();
        for record in failed {
            if record.driver.is_some() {
                continue;
            }
            let value = Arc::unwrap_or_clone(record.value);
            let key = value.subject().identity().2.chunk();
            match value {
                Object::Bullet(v) => self.bullets.lock().unwrap().entry(key).or_default().push(v),
                Object::Tnt(v) => self.tnt.lock().unwrap().entry(key).or_default().push(v),
                Object::Stand(v) => self.stands.lock().unwrap().entry(key).or_default().push(v),
                Object::Vehicle(v) => self.boats.lock().unwrap().entry(key).or_default().push(v),
                Object::VehicleTree(boat, tree) => {
                    let mut state = self.state.lock().unwrap();
                    let mut boats = self.boats.lock().unwrap();
                    for rider in Arc::unwrap_or_clone(tree) {
                        state.insert(rider);
                    }
                    boats.entry(key).or_default().push(boat);
                }
                Object::Falling(v) => {
                    Arc::make_mut(self.falls.lock().unwrap().entry(key).or_default()).push(v)
                }
            }
        }
    }
}

impl World {
    fn arrive_object(
        &self,
        checkpoints: &Arc<Checkpoints>,
        departure: Departure,
        source: Manifest,
        token: Arc<()>,
        value: Arc<Object>,
        ) -> io::Result<()> {
        let Some(sim) = self.mobs.get().filter(|_| !self.staged_copy()) else {
            return Ok(());
        };
        let body = value.subject().bounds();
        let size = [
            (body.max[0] - body.min[0]) as f32,
            (body.max[1] - body.min[1]) as f32,
        ];
        let Some((pose, ready)) = self.entity_portal_destination(
            &sim.registry,
            value.subject().identity().2,
            size,
            &departure,
        )?
        else {
            return Ok(());
        };
        if !game::allowed(pose.pos) {
            return Ok(());
        }
        let id = if departure.entry.from == sim.dimension {
            departure.id
        } else {
            sim.allocate()?
        };
        let mut dest = value.restore(id, pose)?;
        if let Object::VehicleTree(source_cart, originals) = value.as_ref()
            && let Object::Vehicle(cart) = &mut dest
        {
            let tree = restore_vehicle_riders(sim, &departure, source_cart, originals, cart)?;
            dest = Object::VehicleTree(cart.clone(), Arc::new(tree));
        }
        let request = Arrival::Object(Box::new(Delivery {
            source,
            dest,
            token: Arc::downgrade(&token),
        }));
        self.place_entity(checkpoints, &departure, &ready, pose, request)
    }
}

fn restore_vehicle_riders(
    sim: &Simulation,
    departure: &Departure,
    source: &Boat,
    originals: &[Mob],
    boat: &mut Boat,
) -> io::Result<Vec<Mob>> {
    let mut tree = Vec::with_capacity(originals.len());
    for original in originals {
        let mut rider = restore_mob(sim, original, departure)?;
        rotate_passenger(
            sim, departure, &mut rider, source.pose.rotation[0], boat.pose.rotation[0],
        );
        tree.push(rider);
    }
    place_vehicle_riders(source, originals, boat, &mut tree);
    Ok(tree)
}

fn place_vehicle_riders(source: &Boat, originals: &[Mob], boat: &mut Boat, tree: &mut [Mob]) {
    let pose = boat.pose;
    let paired = source.mob_seats().count() == 2;
    let (sin, cos) = crate::physics::sin_cos_degrees(pose.rotation[0] - source.pose.rotation[0]);
    let (sin, cos) = (f64::from(sin), f64::from(cos));
    for (original, rider) in originals.iter().zip(tree.iter_mut()) {
        if let Some(seat) = source.mob_seats().position(|(id, _)| *id == original.id) {
            if paired {
                let [x, y, z] = original.pose.pos;
                let [old_x, old_y, old_z] = source.pose.pos;
                let (dx, dz) = (x - old_x, z - old_z);
                rider.pose.pos = [
                    pose.pos[0] + dx * cos - dz * sin,
                    pose.pos[1] + y - old_y,
                    pose.pos[2] + dx * sin + dz * cos,
                ];
                rider.pose.motion = [0.; 3];
                rider.pose.grounded = false;
                rider.fall_distance = 0.;
                boat.link_java_rider(rider, seat);
            } else {
                boat.seat_mob(rider);
            }
        }
    }
    restore_mob_seats(originals, tree);
    if source.driver_seats().next().is_some() {
        let vehicle = Some((boat.uuid, boat.id));
        restore_rider_leashes(originals, tree, vehicle);
        boat.leash = transferred_leash(source.leash, tree, vehicle);
    }
}

#[test]
fn player_boat_handoff_relinks_nested_riders_and_internal_leashes() -> io::Result<()> {
    use crate::mobs::{Leash, Seat};

    let mut boat = Boat::new(1, [1; 16], "minecraft:oak_boat", EntityPose::default());
    let driver = Arc::new(Seat::new(1, 10, [10; 16]));
    boat.attach_transferred(&[driver.clone()]);
    let mut camel = Mob::new(2, Kind::Camel, EntityPose::default(), true)?;
    let mut chicken = Mob::new(3, Kind::Chicken, EntityPose::default(), true)?;
    camel.link_java_rider(&mut chicken, 0);
    boat.seat_mob(&mut camel);
    camel.leash = Some(Leash::new(boat.uuid, Some(boat.id)));
    chicken.leash = Some(Leash::new(camel.uuid, Some(camel.id)));

    let mut original = Vec::new();
    assert!(boat.subject().allowed());
    assert!(collect_mob_tree(
        &camel, &[camel.clone(), chicken.clone()], &mut original, Some(boat.id),
    ));
    assert_eq!(original.len(), 2);
    let mut destination = boat.in_level(11, EntityPose { pos: [80., 65., 80.], ..boat.pose });
    let destination_driver = Arc::new(Seat::new(11, 10, [10; 16]));
    destination.attach_transferred(&[destination_driver.clone()]);
    let mut restored = vec![
        Mob::load_resident(12, &camel.save_resident())?,
        Mob::load_resident(13, &chicken.save_resident())?,
    ];
    place_vehicle_riders(&boat, &original, &mut destination, &mut restored);

    assert!(boat.driver(&driver));
    assert!(destination.driver(&destination_driver));
    assert_eq!(destination.passengers(), [10, 12]);
    assert_eq!(restored[0].uuid, camel.uuid);
    assert_eq!(restored[0].brain.cart, Some(11));
    assert_eq!(restored[0].mob_passenger(), Some(13));
    assert_eq!(restored[0].leash.unwrap().holder, Some(11));
    assert_eq!(restored[1].uuid, chicken.uuid);
    assert_eq!(restored[1].brain.mob_mount, Some(12));
    assert_eq!(restored[1].leash.unwrap().holder, Some(12));
    assert_eq!(original[0].brain.cart, Some(1));
    assert_eq!(original[0].leash.unwrap().holder, Some(1));
    assert_eq!(original[1].brain.mob_mount, Some(2));
    assert_eq!(original[1].leash.unwrap().holder, Some(2));
    Ok(())
}

impl Delivery {
    pub(super) fn actor(&self) -> Actor<'_> {
        Actor::Object(self.dest.subject())
    }

    pub(super) fn publish(&self, sim: &Simulation, checkpoints: &Checkpoints) -> Option<bool> {
        let _live = self.token.upgrade()?;
        let (_, uuid, pose) = self.dest.subject().identity();
        let key = pose.chunk();
        let mut residents = None;
        let riders = || self.dest.riders();
        if riders().next().is_some() {
            let live = sim.owner.upgrade()?;
            if riders()
                .any(|rider| !live.owns(rider.pose.chunk()) || !game::allowed(rider.pose.pos))
            {
                return None;
            }
            let Ok(state) = sim.state.try_lock() else {
                return Some(false);
            };
            let Ok(away) = sim.portals.pending.try_lock() else {
                return Some(false);
            };
            let incoming = |id| riders().any(|rider| rider.uuid == id);
            if state
                .by_chunk
                .values()
                .any(|g| g.iter().any(|m| incoming(m.uuid)))
                || state
                    .parked
                    .values()
                    .any(|m| riders().any(|rider| m.contains(rider.uuid)) || m.uuid() == uuid)
                || away
                    .values()
                    .any(|p| p.source.iter().any(|m| incoming(m.uuid)))
            {
                return None;
            }
            if !Arc::ptr_eq(&self.source, &sim.portals.objects.0) {
                match sim.portals.objects.contains_rider(incoming) {
                    None => return Some(false),
                    Some(true) => return None,
                    Some(false) => {}
                }
            }
            residents = Some(state);
        }
        macro_rules! place {
            ($list:ident,$v:ident,$push:expr) => {{
                let Ok(mut list) = sim.$list.try_lock() else {
                    return Some(false);
                };
                if list.values().any(|g| g.iter().any(|o| o.uuid == uuid)) {
                    return None;
                }
                if !Arc::ptr_eq(&self.source, &sim.portals.objects.0) {
                    let Ok(pending) = sim.portals.objects.0.try_lock() else {
                        return Some(false);
                    };
                    if pending.contains_key(&uuid) {
                        return None;
                    }
                }
                let Ok(mut source) = self.source.try_lock() else {
                    return Some(false);
                };
                if !source.get(&uuid)?.token.ptr_eq(&self.token) {
                    return None;
                }
                Some(checkpoints.try_transfer(|| {
                    ($push)(list.entry(key).or_default(), $v.clone());
                    if let Some(state) = &mut residents {
                        for mob in riders() {
                            state.insert(mob.clone());
                        }
                    }
                    source.remove(&uuid);
                }))
            }};
        }
        match &self.dest {
            Object::Bullet(v) => place!(bullets, v, Vec::push),
            Object::Tnt(v) => place!(tnt, v, Vec::push),
            Object::Stand(v) => place!(stands, v, Vec::push),
            Object::Vehicle(v) | Object::VehicleTree(v, _) => place!(boats, v, Vec::push),
            Object::Falling(v) => place!(falls, v, |g: &mut Arc<Vec<Falling>>, v| Arc::make_mut(g)
                .push(v)),
        }
    }
}
