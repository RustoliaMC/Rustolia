//! Folia handles a portal after entity movement. A detached entity remains
//! checkpointable in its source dimension while the loader finds an exit.
//! Only the destination owner can publish it and retire that reservation.
use super::*;
use crate::drops::GroundItem;
use crate::level::BuiltinDimension as Dimension;
use crate::play::checkpoint::Checkpoints;
use crate::play::dimensions::transfer::Queue;
use crate::play::{
    MobPortalAction, MobPortalDecision, MobPortalEvent, MobPortalEvents, PlayerLocation,
};
use crate::portal::{self as geometry, Frame};
use crate::ticket::MAX_TICKET_LEVEL;
use std::sync::OnceLock;

pub(in crate::play::world) use super::store::JavaTree;

const DELAY: u16 = 300;
const CART_DELAY: i32 = 10;
type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;
type Manifest = Arc<Mutex<HashMap<[u8; 16], Pending>>>;

pub(super) fn cart_portal_cooldown(ticks: i32) -> i32 {
    // The shared sampler uses Entity's 300 ticks for an unoccupied vehicle.
    // VehicleEntity uses 10. Preserve the elapsed tick when contact already
    // refreshed and decremented the generic timer.
    if ticks > CART_DELAY {
        (ticks - (i32::from(DELAY) - CART_DELAY)).max(0)
    } else {
        ticks
    }
}

struct Pending {
    // Parents precede their passengers. The checkpoint nests them by ID.
    source: Arc<Vec<Mob>>,
    token: Weak<()>,
    driver: Option<objects::driver::Offer>,
}

// Entity.portalToAsync's TELEPORT_HOLD_TICKET keeps the origin owner
// available during the search without promoting any surrounding columns.
struct Hold {
    live: Weak<TickWorld>,
    key: ChunkPos,
    ticket: u32,
}

impl Hold {
    fn acquire(world: &World, key: ChunkPos) -> Option<Self> {
        let ticket = world.next.fetch_add(1, Ordering::Relaxed);
        world
            .live
            .add_ticket(key, ticket, MAX_TICKET_LEVEL, 0)
            .ok()?
            .then(|| Self {
                live: Arc::downgrade(&world.live),
                key,
                ticket,
            })
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(live) = self.live.upgrade() {
            let _ = live.remove_ticket(self.key, self.ticket, MAX_TICKET_LEVEL);
        }
    }
}

pub(super) struct Routes {
    pub(super) queue: OnceLock<Queue>,
    pending: Manifest,
    flights: flight::Flights,
    objects: objects::Objects,
    block_end: bool,
    block_nether: bool,
    events: Option<MobPortalEvents>,
    settings: crate::config::PortalSettings,
}

#[derive(Clone, Copy)]
struct Entry {
    pos: [i32; 3],
    end: bool,
    from: Dimension,
    to: Dimension,
    origin: PlayerLocation,
    gateway: Option<GatewayHop>,
}

#[derive(Clone, Copy)]
struct GatewayHop {
    target: PlayerLocation,
    exact: bool,
    linked: bool,
}

pub(in crate::play::world) struct Departure {
    hold: Hold,
    pub(in crate::play::world) id: i32,
    pub(in crate::play::world) uuid: [u8; 16],
    riders: [Option<i32>; 2],
    pos: [f64; 3],
    entry: Entry,
    scale_search: bool,
    frame: Option<(Frame, [f64; 3])>,
    source_world: Weak<World>,
}

impl Departure {
    pub(in crate::play::world) fn same_world(&self) -> bool {
        self.entry.from == self.entry.to
    }

    pub(in crate::play::world) fn origin(&self) -> ChunkPos {
        self.hold.key
    }

    pub(in crate::play::world) fn submit(
        self,
        sim: &Simulation,
        action: impl FnOnce(&World, &Arc<Checkpoints>, Self) -> io::Result<()> + Send + 'static,
    ) -> bool {
        sim.portals.queue.get().is_some_and(|q| {
            q.submit(self.entry.to, move |world, checkpoints| {
                action(world, checkpoints, self)
            })
        })
    }
}

impl Routes {
    pub(super) fn new(settings: &PlaySettings) -> Self {
        Self {
            queue: OnceLock::new(),
            pending: Default::default(),
            flights: Default::default(),
            objects: Default::default(),
            block_end: settings.blacklist_non_player_entities_from_entering_end_portals,
            block_nether: settings.blacklist_non_player_entities_from_entering_nether_portals,
            events: settings.mob_portal_events.clone(),
            settings: settings.portal_settings,
        }
    }

    // Called with the source state lock, in the same snapshot as resident
    // and parked mobs. The server checkpoint guard spans all dimensions.
    pub(super) fn snapshot(&self, groups: &mut Vec<Arc<Vec<Mob>>>) {
        let pending = self.pending.lock().unwrap();
        groups.extend(pending.values().map(|p| p.source.clone()));
        drop(pending);
        self.objects.snapshot_riders(groups);
    }

    pub(super) fn resume(&self, state: &mut State, chunks: &Chunks, live: &TickWorld) {
        if self.queue.get().is_none() {
            return;
        }
        // Keep a view for the lifetime of the normal portal ticket. The
        // center follows the owning region through merges and splits.
        state.portal_arrivals.retain(|key, (ticks, _)| {
            if chunks.contains_key(key) && live.owns(*key) {
                *ticks -= 1;
            }
            *ticks != 0
        });
        self.restore_failed(state, chunks, live);
    }

    fn restore_failed(&self, state: &mut State, chunks: &Chunks, live: &TickWorld) {
        let failed: Vec<_> = self
            .pending
            .lock()
            .unwrap()
            .extract_if(|_, reservation| {
                let pos = reservation.source[0].pose.chunk();
                reservation.token.strong_count() == 0
                && !reservation.driver.as_ref().is_some_and(objects::driver::Offer::waiting)
                // The last rider may have left while this offer was open.
                // Restore the saved mount even if the view has gone. Only
                // loaded groups are selected for the movement pass below.
                && (reservation.driver.is_some() || chunks.contains_key(&pos))
                && live.owns(pos)
            })
            .map(|(_, failed)| failed)
            .collect();
        for reservation in failed {
            for mob in Arc::unwrap_or_clone(reservation.source) {
                state.insert(mob);
            }
        }
    }

    pub(super) fn depart(
        &self,
        state: &mut State,
        departures: Vec<Departure>,
        stage_leads: impl Fn(&[Mob]) -> io::Result<Vec<GroundItem>>,
        drops: &mut Vec<GroundItem>,
    ) {
        let Some(queue) = self.queue.get() else {
            return;
        };
        for request in departures {
            let key = request.hold.key;
            // Use the reconciled occupants after combat, conversions and
            // ride positioning. A stale seat may never detach just one end.
            let Some(group) = state.by_chunk.get(&key) else {
                continue;
            };
            let Some(root) = group.iter().find(|mob| {
                mob.id == request.id
                    && mob.uuid == request.uuid
                    && mob.pose.pos == request.pos
                    && mob.brain.mob_mount.is_none()
                    && mob_seats(mob) == request.riders
                    && transferable(mob)
            }) else {
                continue;
            };
            let mut tree = Vec::new();
            if !collect_mob_tree(root, group, &mut tree, None) {
                continue;
            }
            let detached: HashSet<_> = tree.iter().map(|mob| mob.id).collect();
            let mut reservations = self.pending.lock().unwrap();
            let uuid = request.uuid;
            if reservations.contains_key(&uuid) {
                continue;
            }
            let driver = tree[0].passenger().is_some();
            let mut leads = Vec::new();
            if !driver {
                let Ok(staged) = stage_leads(&tree) else {
                    continue;
                };
                leads = staged;
                for mob in &mut tree {
                    mob.leash = None;
                }
            }
            let token = Arc::new(());
            let source = Arc::new(tree);
            if driver {
                let driver = objects::driver::Offer::new(
                    request,
                    source[0].portal_player_seats().map(|(_, seat)| seat),
                );
                reservations.insert(
                    uuid,
                    Pending {
                        source,
                        token: Weak::new(),
                        driver: Some(driver),
                    },
                );
            } else {
                reservations.insert(
                    uuid,
                    Pending {
                        source: source.clone(),
                        token: Arc::downgrade(&token),
                        driver: None,
                    },
                );
                let manifest = self.pending.clone();
                if !queue.submit(request.entry.to, move |world, checkpoints| {
                    world.arrive_mob(checkpoints, manifest, token, source, request)
                }) {
                    reservations.remove(&uuid);
                    continue;
                }
            }
            let group = state.by_chunk.get_mut(&key).unwrap();
            Arc::make_mut(group).retain(|mob| !detached.contains(&mob.id));
            if group.is_empty() {
                state.by_chunk.remove(&key);
            }
            drops.extend(leads);
        }
    }
}

fn mob_seats(mob: &Mob) -> [Option<i32>; 2] {
    [mob.mob_passenger(), mob.camel.rear_mob]
}

fn collect_mob_tree(mob: &Mob, group: &[Mob], tree: &mut Vec<Mob>, cart: Option<i32>) -> bool {
    if !transferable_with_cart(mob, cart)
        || tree
            .iter()
            .any(|node| node.id == mob.id || node.uuid == mob.uuid)
    {
        return false;
    }
    tree.push(mob.clone());
    mob_seats(mob).into_iter().flatten().all(|id| {
        group
            .iter()
            .find(|node| node.id == id && node.brain.mob_mount == Some(mob.id))
            .is_some_and(|rider| collect_mob_tree(rider, group, tree, None))
    })
}

#[test]
fn mob_portal_relinks_both_seats_and_a_nested_leashed_villager() -> io::Result<()> {
    let mut camel = Mob::new(1, Kind::Camel, EntityPose::default(), false)?;
    let mut front = Mob::new(2, Kind::Cow, EntityPose::default(), false)?;
    let mut rear = Mob::new(3, Kind::Chicken, EntityPose::default(), false)?;
    let mut villager = Mob::new(4, Kind::Villager, EntityPose::default(), false)?;
    villager.villager.home = Some([1, 2, 3]);
    villager.leash = Some(crate::mobs::Leash::new(front.uuid, Some(front.id)));
    camel.link_java_rider(&mut front, 0);
    camel.link_java_rider(&mut rear, 1);
    rear.link_java_rider(&mut villager, 0);

    let root = camel.clone();
    let residents = [camel, front, rear, villager];
    let mut source = Vec::new();
    assert!(!collect_mob_tree(&root, &residents[..3], &mut source, None));
    source.clear();
    assert!(collect_mob_tree(&root, &residents, &mut source, None));
    assert_eq!(
        source.iter().map(|mob| mob.id).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );

    let mut destination = source.clone();
    for mob in &mut destination {
        mob.id += 10;
    }
    destination[0].pose.pos = [8., 64., 8.];
    restore_mob_seats(&source, &mut destination);
    assert_eq!(mob_seats(&destination[0]), [Some(12), Some(13)]);
    assert_eq!(destination[1].brain.mob_mount, Some(11));
    assert_eq!(destination[2].brain.mob_mount, Some(11));
    assert_eq!(destination[2].mob_passenger(), Some(14));
    assert_eq!(destination[3].brain.mob_mount, Some(13));
    assert_eq!(destination[3].pose.chunk(), destination[0].pose.chunk());
    Ok(())
}

#[test]
fn camel_portal_accepts_a_player_and_a_mob_in_distinct_seats() -> io::Result<()> {
    use crate::mobs::Seat;
    let mut camel = Mob::new(4, Kind::Camel, EntityPose::default(), true)?;
    let mut villager = Mob::new(5, Kind::Villager, EntityPose::default(), true)?;
    let player = Arc::new(Seat::new(4, 6, [6; 16]));
    camel.brain.rider = Arc::downgrade(&player);
    camel.link_java_rider(&mut villager, 1);
    let mut tree = Vec::new();
    assert!(collect_mob_tree(&camel, &[villager.clone()], &mut tree, None));
    assert_eq!(tree.len(), 2);
    assert_eq!(tree[0].rider_ids(), [Some(6), Some(5), None, None]);
    assert_eq!(tree[1].brain.mob_mount, Some(4));

    // Rear-player placement must also retain a front mob.
    camel.brain.rider = Weak::new();
    camel.camel.rear_mob = None;
    camel.camel.rear = Arc::downgrade(&player);
    camel.link_java_rider(&mut villager, 0);
    camel.promote_rider();
    assert!(transferable(&camel));
    assert_eq!(camel.portal_player_seats().next().unwrap().0, 1);
    assert_eq!(camel.rider_ids(), [Some(5), Some(6), None, None]);
    Ok(())
}

fn transferable(mob: &Mob) -> bool {
    transferable_with_cart(mob, None)
}

fn transferable_with_cart(mob: &Mob, cart: Option<i32>) -> bool {
    mob.kind != Kind::Wither
        && mob.health > 0.
        && mob.brain.cart == cart
        && (mob.passenger().is_none() && !mob.brain.controlled
            || cart.is_none()
                && mob.brain.mob_mount.is_none()
                && (mob.kind.camel()
                    && mob.portal_player_seats().all(|(seat, _)| mob_seats(mob)[seat].is_none())
                    || mob_seats(mob) == [None; 2] && mob.sole_rider().is_some()))
        && mob.villager.ai.sleeping.is_none()
        && mob.villager.trades.customer.strong_count() == 0
}

#[test]
fn tracked_mobs_can_transfer_and_keep_source_membership_until_commit() -> io::Result<()> {
    use crate::mobs::RaidMember;

    let dir = tempfile::tempdir()?;
    let (world, executor, _, _) =
        farming::dispense::tests::world(dir.path(), PlaySettings::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let mobs = world.mobs.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let pose = EntityPose {
            pos: [40.5, 75., 40.5],
            ..Default::default()
        };
        let mut raider = Mob::new(1, Kind::Pillager, pose, false)?;
        let raid = RaidMember {
            id: 7,
            wave: 1,
            leader: true,
        };
        raider.brain.raid = Some(raid);
        let mut trial = Mob::new(2, Kind::Zombie, pose, true)?;
        trial.from_spawner = true;
        trial.trial_spawned = true;
        assert!(transferable(&raider));
        assert!(transferable(&trial));
        let source = Arc::new(vec![raider, trial]);
        let uuid = source[0].uuid;
        let departure = Departure {
            hold: Hold {
                live: Weak::new(),
                key: CENTER,
                ticket: 0,
            },
            id: source[0].id,
            uuid,
            riders: [None; 2],
            pos: pose.pos,
            entry: Entry {
                pos: [40, 75, 40],
                end: false,
                from: Dimension::Nether,
                to: sim.dimension,
                origin: PlayerLocation {
                    pos: pose.pos,
                    rotation: pose.rotation,
                },
                gateway: None,
            },
            scale_search: false,
            frame: None,
            source_world: Weak::new(),
        };
        let routes = Routes::new(&PlaySettings::default());
        let reserve = || {
            let token = Arc::new(());
            routes.pending.lock().unwrap().insert(
                uuid,
                Pending {
                    source: source.clone(),
                    token: Arc::downgrade(&token),
                    driver: None,
                },
            );
            token
        };
        let token = reserve();
        let party = Party {
            tree: source
                .iter()
                .map(|mob| restore_mob(sim, mob, &departure))
                .collect::<io::Result<_>>()?,
            source: routes.pending.clone(),
            token: Arc::downgrade(&token),
        };
        let checkpoints = Checkpoints::default();
        {
            let _paused = checkpoints.pause_transfers();
            assert_eq!(party.publish(sim, &checkpoints), Some(false));
            let mut tracked = Vec::new();
            routes.snapshot(&mut tracked);
            assert_eq!(tracked[0][0].brain.raid.unwrap().id, 7);
            assert!(tracked[0][1].from_spawner && tracked[0][1].trial_spawned);
        }
        drop(token);
        assert_eq!(party.publish(sim, &checkpoints), None);
        let mut rolled_back = State::default();
        routes.restore_failed(&mut rolled_back, chunks, &sim.owner.upgrade().unwrap());
        assert!(routes.pending.lock().unwrap().is_empty());
        let returned = &rolled_back.by_chunk[&CENTER];
        assert!(
            returned
                .iter()
                .any(|mob| mob.brain.raid.is_some_and(|member| {
                    member.id == raid.id && member.wave == raid.wave && member.leader
                }))
        );
        assert!(
            returned
                .iter()
                .any(|mob| mob.trial_spawned && mob.from_spawner)
        );

        let token = reserve();
        let party = Party {
            token: Arc::downgrade(&token),
            ..party
        };
        assert_eq!(party.publish(sim, &checkpoints), Some(true));
        assert!(routes.pending.lock().unwrap().is_empty());
        let state = sim.state.lock().unwrap();
        let arrived = &state.by_chunk[&CENTER];
        let raider = arrived.iter().find(|mob| mob.uuid == uuid).unwrap();
        assert!(raider.brain.raid.is_none());
        let trial = arrived
            .iter()
            .find(|mob| mob.uuid == source[1].uuid)
            .unwrap();
        assert!(trial.trial_spawned);
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

fn restore_mob(sim: &Simulation, original: &Mob, departure: &Departure) -> io::Result<Mob> {
    original.pose.validate()?;
    if departure.entry.from == sim.dimension {
        let mut same = original.clone();
        same.portal_cooldown = DELAY.into();
        same.leash = None;
        return Ok(same);
    }
    let mut mob = Mob::load_resident(sim.allocate()?, &original.save_resident())?;
    // Raid IDs belong to the source dimension. The original stays enrolled
    // there until the destination consumes its reservation.
    mob.brain.raid = None;
    mob.baby_speed = sim.baby_zombie_movement_modifier;
    mob.leash = None;
    mob.villager.home = None;
    mob.villager.job = None;
    mob.villager.potential_job = None;
    mob.villager.meeting = None;
    mob.villager.set_dimension(sim.dimension)?;
    mob.portal_cooldown = DELAY.into();
    Ok(mob)
}

fn rotate_passenger(
    sim: &Simulation,
    departure: &Departure,
    rider: &mut Mob,
    old_yaw: f32,
    new_yaw: f32,
) {
    if let Some(gateway) = departure.entry.gateway {
        rider.pose.rotation = gateway.target.rotation;
    } else if departure.entry.end {
        if sim.dimension == Dimension::End {
            rider.pose.rotation[0] = 90.;
        }
    } else {
        let delta = if new_yaw == old_yaw { 0. } else { 90. };
        rider.pose.rotation =
            geometry::exit_motion(rider.pose.motion, rider.pose.rotation, delta).1;
    }
    rider.brain.head_yaw = rider.pose.rotation[0];
    rider.brain.last_head_yaw = rider.brain.head_yaw;
}

fn transferred_leash(
    original: Option<crate::mobs::Leash>,
    tree: &[Mob],
    vehicle: Option<([u8; 16], i32)>,
) -> Option<crate::mobs::Leash> {
    let link = original?;
    let holder = tree.iter().find(|mob| mob.uuid == link.uuid).map(|mob| mob.id)
        .or_else(|| vehicle.filter(|(uuid, _)| *uuid == link.uuid).map(|(_, id)| id));
    // Runtime IDs and fence positions belong to the source world. An
    // external holder is resolved by UUID or released by the leash tick.
    Some(crate::mobs::Leash::new(link.uuid, holder))
}

fn restore_rider_leashes(
    source: &[Mob],
    tree: &mut [Mob],
    vehicle: Option<([u8; 16], i32)>,
) {
    for index in 0..tree.len() {
        let leash = transferred_leash(source[index].leash, tree, vehicle);
        tree[index].leash = leash;
    }
}

impl Simulation {
    pub(in crate::play::world) fn above_ceiling(&self, y: f64) -> bool {
        self.portals
            .settings
            .ceiling(self.dimension)
            .is_some_and(|max| y >= f64::from(max))
    }

    pub(in crate::play::world) fn outside_world(&self, y: f64) -> bool {
        y < f64::from(self.dimension.build_range().start - 64) || self.above_ceiling(y)
    }
}

fn restore_mob_seats(source: &[Mob], tree: &mut [Mob]) {
    for (parent, original) in source.iter().enumerate() {
        let (parents, children) = tree.split_at_mut(parent + 1);
        let mount = &mut parents[parent];
        mount.set_mob_passenger(None);
        mount.camel.rear_mob = None;
        for (seat, id) in mob_seats(original).into_iter().enumerate() {
            if let Some(id) = id
                && let Some(child) = source[parent + 1..].iter().position(|mob| mob.id == id)
            {
                let rider = &mut children[child];
                mount.link_java_rider(rider, seat);
                rider.ride_jockey(mount);
            }
        }
    }
}

mod contact;
mod flight;
mod objects;
use contact::Actor;
pub(in crate::play) use objects::DriverLanding;

pub(in crate::play::world) enum Arrival {
    Living(Party),
    Ground(Box<ground::portal::GroundArrival>),
    Projectile(Box<flight::Landing>),
    Object(Box<objects::Delivery>),
}

pub(in crate::play::world) struct Party {
    tree: Vec<Mob>,
    source: Manifest,
    token: Weak<()>,
}

impl Party {
    // A timed-out owner request may run after its worker has given up.
    // Both the live token and the source reservation must still match.
    fn publish(&self, sim: &Simulation, checkpoints: &Checkpoints) -> Option<bool> {
        let _token = self.token.upgrade()?;
        let Ok(mut state) = sim.state.try_lock() else {
            return Some(false);
        };
        let live = sim.owner.upgrade()?;
        if self
            .tree
            .iter()
            .any(|mob| !live.owns(mob.pose.chunk()) || !game::allowed(mob.pose.pos))
        {
            return None;
        }
        let uuid = self.tree[0].uuid;
        let incoming = |id| self.tree.iter().any(|mob| mob.uuid == id);
        match sim.portals.objects.contains_rider(incoming) {
            None => return Some(false),
            Some(true) => return None,
            Some(false) => {}
        }
        // A listener can direct a portal back to its origin. In that
        // case both sides use the same reservation map.
        if !Arc::ptr_eq(&self.source, &sim.portals.pending) {
            let Ok(pending) = sim.portals.pending.try_lock() else {
                return Some(false);
            };
            if pending
                .values()
                .any(|p| p.source.iter().any(|mob| incoming(mob.uuid)))
            {
                return None;
            }
        }
        if state
            .by_chunk
            .values()
            .any(|group| group.iter().any(|mob| incoming(mob.uuid)))
            || state
                .parked
                .values()
                .any(|mount| self.tree.iter().any(|m| mount.contains(m.uuid)))
        {
            return None;
        }
        let Ok(mut source) = self.source.try_lock() else {
            return Some(false);
        };
        if !source.get(&uuid)?.token.ptr_eq(&self.token) {
            return None;
        }
        Some(checkpoints.try_transfer(|| {
            for mob in &self.tree {
                state.insert(mob.clone());
            }
            source.remove(&uuid);
        }))
    }
}

impl World {
    pub(in crate::play) fn bind_projectile_gateways(self: &Arc<Self>) {
        if let Some(sim) = self.mobs.get() {
            if self.in_place_java()
                && let Some(ground) = self.ground.get()
                && let Err(error) = ground.activate_java_entities(sim)
            {
                eprintln!("could not activate mounted Java entities: {error}");
            }
            if !self.staged_copy() {
                let _ = sim.gateway_world.set(Arc::downgrade(self));
            }
        }
    }

    pub(in crate::play) fn bind_mob_portals(&self, queue: Queue) {
        if let Some(sim) = self.mobs.get()
            && !self.staged_copy()
        {
            let _ = sim.portals.queue.set(queue);
        }
    }

    pub(in crate::play::world) fn entity_portal_destination(
        &self,
        registry: &RegistrySnapshot,
        pose: EntityPose,
        size: [f32; 2],
        departure: &Departure,
    ) -> io::Result<Option<(EntityPose, PortalSnapshot)>> {
        if let Some(hop) = departure.entry.gateway {
            let mut next = EntityPose {
                pos: hop.target.pos,
                rotation: hop.target.rotation,
                ..pose
            };
            if !hop.exact {
                // TheEndGatewayBlockEntity's completion callback captures
                // portalWorld even when an event redirects the destination.
                let Some(portal_world) = departure.source_world.upgrade() else {
                    return Ok(None);
                };
                let block = next.pos.map(|v| v.floor() as i32);
                let Some((ready, landing)) = portal_world.gateway_landing(block, false)? else {
                    return Ok(None);
                };
                next.pos = landing.map(|n| f64::from(n) + 0.5);
                if std::ptr::eq(portal_world.as_ref(), self) {
                    return Ok(Some((next, ready)));
                }
            }
            let block = next.pos.map(|v| v.floor() as i32);
            return Ok(self
                .gateway_landing(block, true)?
                .map(|(ready, _)| (next, ready)));
        }
        if !departure.entry.end {
            return self.nether_exit(
                registry,
                departure.entry.from,
                departure.frame,
                pose,
                size,
                departure.scale_search,
            );
        }
        if self.dimension() != Dimension::End {
            return Ok(self
                .redirected_end_spawn()?
                .map(|(snapshot, pos)| (EntityPose { pos, ..pose }, snapshot)));
        }
        // Entity.findOrCreatePortalAsync subtracts one Y only for players.
        let Some(snapshot) = self.prepare_end_spawn()? else {
            return Ok(None);
        };
        let (motion, _) = geometry::exit_motion(pose.motion, pose.rotation, 90. - pose.rotation[0]);
        Ok(Some((
            EntityPose {
                pos: [100.5, 50., 0.5],
                rotation: [90., pose.rotation[1]],
                motion,
                ..pose
            },
            snapshot,
        )))
    }

    fn arrive_mob(
        &self,
        checkpoints: &Arc<Checkpoints>,
        manifest: Manifest,
        token: Arc<()>,
        source: Arc<Vec<Mob>>,
        departure: Departure,
    ) -> io::Result<()> {
        let Some(sim) = self.mobs.get() else {
            return Ok(());
        };
        // Restore the durable state, including the UUID, with a fresh
        // destination-local ID. Do not carry transient target or rider IDs.
        let mut tree = Vec::with_capacity(source.len());
        for original in source.iter() {
            tree.push(restore_mob(sim, original, &departure)?);
        }
        let Some((pose, ready)) = self.entity_portal_destination(
            &sim.registry,
            source[0].pose,
            source[0].dimensions().map(|v| v as f32),
            &departure,
        )?
        else {
            return Ok(());
        };
        if !game::allowed(pose.pos) {
            return Ok(());
        }
        // Entity.transform is applied to each node with its own rotation.
        // The destination then uses positionRider to restore seat offsets.
        tree[0].pose = pose;
        for rider in &mut tree[1..] {
            rotate_passenger(
                sim,
                &departure,
                rider,
                source[0].pose.rotation[0],
                pose.rotation[0],
            );
        }
        restore_mob_seats(&source, &mut tree);
        for mob in &mut tree {
            mob.brain.head_yaw = mob.pose.rotation[0];
            mob.brain.last_head_yaw = mob.brain.head_yaw;
        }
        let arrival = Arrival::Living(Party {
            tree,
            source: manifest,
            token: Arc::downgrade(&token),
        });
        self.place_entity(checkpoints, &departure, &ready, pose, arrival)
    }

    pub(in crate::play::world) fn place_entity(
        &self,
        checkpoints: &Arc<Checkpoints>,
        departure: &Departure,
        ready: &PortalSnapshot,
        pose: EntityPose,
        request: Arrival,
    ) -> io::Result<()> {
        let center = pose.chunk();
        let window = self.open_window(center, None, Some(ready))?;
        let entry = Entry {
            pos: pose.pos.map(|n| n.floor() as i32),
            origin: PlayerLocation {
                rotation: pose.rotation,
                ..departure.entry.origin
            },
            ..departure.entry
        };
        let request = Arc::new(request);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let mobs = self.mobs.clone();
            let live = self.live.clone();
            let ground = self.ground.clone();
            let lease = window.subscribers.clone();
            let checkpoints = checkpoints.clone();
            let request = request.clone();
            let published = self.call(center, move |chunks| -> io::Result<Option<bool>> {
                let (Some(sim), Some(cell)) = (mobs.get(), chunks.get(&center)) else {
                    return Ok(None);
                };
                if !live.owns(center)
                    || !cell.editable
                    || cell.copied
                    || ground.get().is_some_and(|g| !g.writable_entities(center))
                {
                    return Ok(None);
                }
                if cell.writing.strong_count() != 0 {
                    return Ok(Some(false));
                }
                let Some(destination) = sim.gateway_world.get().and_then(Weak::upgrade) else {
                    return Ok(None);
                };
                let published = {
                    let Ok(_rewards) = sim.rewards.try_read() else {
                        return Ok(Some(false));
                    };
                    match request.as_ref() {
                        Arrival::Living(party) => party.publish(sim, &checkpoints),
                        Arrival::Ground(drop) => {
                            drop.publish(&destination, chunks, &checkpoints)?
                        }
                        Arrival::Projectile(landing) => landing.publish(sim, &checkpoints),
                        Arrival::Object(object) => object.publish(sim, &checkpoints),
                    }
                };
                if published != Some(true) {
                    return Ok(published);
                }
                sim.state
                    .lock()
                    .unwrap()
                    .portal_arrivals
                    .insert(center, (DELAY, lease));
                destination.retain_portal(center)?;
                if sim.portals.events.is_some() {
                    let chunk = cell.chunk.read().unwrap().clone();
                    let item;
                    let flight;
                    let actor = match request.as_ref() {
                        Arrival::Living(party) => Some(Actor::Mob(&party.tree[0])),
                        Arrival::Object(object) => Some(object.actor()),
                        Arrival::Projectile(landing) => {
                            flight = landing.survivor(sim);
                            flight
                                .as_ref()
                                .map(|f| Actor::Projectile(&f.shot, f.shooter, chunks, &[]))
                        }
                        Arrival::Ground(drop) => {
                            item = drop.survivor(&destination);
                            item.as_ref().map(|entry| match entry {
                                ground::portal::Resident::Item(item) => Actor::Item(item),
                                ground::portal::Resident::Orb(orb) => Actor::Orb(orb),
                            })
                        }
                    };
                    if let Some(actor) = actor {
                        let _ = sim.portal_event(actor, entry, MobPortalAction::Post, &chunk);
                    }
                }
                Ok(published)
            })??;
            match published {
                Some(false) if Instant::now() < until => {}
                _ => return Ok(()),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
