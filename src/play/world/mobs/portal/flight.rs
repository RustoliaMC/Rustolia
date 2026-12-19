//! Moving projectiles leave the active collision and pickup lists while the
//! loader resolves their destination. Their source is still checkpointed and
//! losing an owner's pearls on death also invalidates pending arrivals.
use super::super::thrown::{Flight, Shots};
use super::*;
use crate::thrown::{Kind as ProjectileKind, Thrown};

type PendingFlights = Arc<Mutex<HashMap<[u8; 16], PendingFlight>>>;

struct PendingFlight {
    flight: Flight,
    token: Weak<()>,
}

#[derive(Default)]
pub(super) struct Flights(PendingFlights);

impl Routes {
    pub(in crate::play::world::mobs) fn pending_tickets(
        &self,
        shooter: [u8; 16],
        owner: i32,
        centers: &mut Vec<pearl_tickets::TicketRequest>,
    ) {
        let pending = self.flights.0.lock().unwrap();
        centers.extend(pending.values().filter_map(|p| {
            (p.flight.shooter == shooter)
                .then(|| p.flight.request(owner, p.flight.shot.pose.chunk()))
                .flatten()
        }));
    }

    pub(in crate::play::world::mobs) fn restore_flights(
        &self,
        shots: &mut Shots,
        chunks: &Chunks,
        live: &TickWorld,
    ) {
        if self.queue.get().is_none() {
            return;
        }
        let mut pending = self.flights.0.lock().unwrap();
        for (_, failed) in pending.extract_if(|_, pending| {
            let pos = pending.flight.shot.pose.chunk();
            pending.token.strong_count() == 0 && chunks.contains_key(&pos) && live.owns(pos)
        }) {
            let pos = failed.flight.shot.pose.chunk();
            Arc::make_mut(shots.entry(pos).or_default()).push(failed.flight);
        }
    }

    pub(in crate::play::world::mobs) fn discard_pearls(&self, shooter: [u8; 16]) {
        self.flights.0.lock().unwrap().retain(|_, pending| {
            pending.flight.shot.kind != ProjectileKind::Pearl || pending.flight.shooter != shooter
        });
    }
}

impl Simulation {
    // The caller holds rewards exclusively. A transfer cannot cross the
    // host checkpoint barrier halfway through the two dimensions' captures.
    pub(in crate::play::world::mobs) fn checkpoint_flights(&self) -> Vec<Arc<Vec<Flight>>> {
        let mut groups: Vec<_> = self.shots.lock().unwrap().values().cloned().collect();
        let pending = self.portals.flights.0.lock().unwrap();
        if !pending.is_empty() {
            let mut group: Vec<_> = pending.values().map(|p| p.flight.clone()).collect();
            group.sort_unstable_by_key(|f| f.shot.id);
            groups.push(Arc::new(group));
        }
        groups
    }

    // Called with the shots lock at source publication, never while running
    // an event. A rejected request cannot leave a ghost visible to trackers.
    pub(in crate::play::world::mobs) fn detach_flight(
        &self,
        request: Departure,
        flight: Flight,
        retry: Option<Box<Flight>>,
        next: &mut HashMap<ChunkPos, Vec<Flight>>,
    ) {
        let uuid = request.uuid;
        let source = self.portals.flights.0.clone();
        let mut pending = self.portals.flights.0.lock().unwrap();
        let token = Arc::new(());
        let token_ref = Arc::downgrade(&token);
        let moving = flight.detached();
        // If an arrow reached a target in the same movement, replay the
        // original sweep with the new cooldown when the transfer fails.
        let fallback = retry.map_or(flight, |f| *f);
        if !pending.contains_key(&uuid)
            && request.submit(self, move |world, checkpoints, departure| {
                world.arrive_flight(checkpoints, departure, source, token, moving)
            })
        {
            pending.insert(
                uuid,
                PendingFlight {
                    flight: fallback,
                    token: token_ref,
                },
            );
        } else {
            next.entry(fallback.shot.pose.chunk())
                .or_default()
                .push(fallback);
        }
    }
}

pub(in crate::play::world) struct Landing {
    source: PendingFlights,
    token: Weak<()>,
    flight: Flight,
}

impl World {
    fn arrive_flight(
        &self,
        checkpoints: &Arc<Checkpoints>,
        departure: Departure,
        source: PendingFlights,
        token: Arc<()>,
        original: Flight,
    ) -> io::Result<()> {
        let Some(sim) = self.mobs.get().filter(|_| !self.staged_copy()) else {
            return Ok(());
        };
        // A same-world gateway moves the existing projectile. Changing
        // worlds recreates it without references to old entity IDs.
        let mut flight = if departure.same_world() {
            original
        } else {
            let (shot, shooter) =
                Thrown::load(sim.allocate()?, &original.shot.save(original.shooter)?)?;
            Flight::new(shot, shooter)
        };
        let shot = &mut flight.shot;
        if !shot.kind.supports(&shot.item, sim.potions.as_deref()) {
            return Ok(());
        }
        let Some((pose, ready)) = self.entity_portal_destination(
            &sim.registry,
            shot.pose,
            [shot.kind.size() as f32; 2],
            &departure,
        )?
        else {
            return Ok(());
        };
        if !game::allowed(pose.pos) {
            return Ok(());
        }
        if departure.entry.gateway.is_some() {
            shot.arrive_gateway(pose);
        } else {
            shot.pose = pose;
        }
        shot.owner = 0;
        shot.in_water = false;
        shot.portal_cooldown = DELAY;
        let request = Arrival::Projectile(Box::new(Landing {
            source,
            token: Arc::downgrade(&token),
            flight,
        }));
        self.place_entity(checkpoints, &departure, &ready, pose, request)
    }
}

impl Landing {
    pub(super) fn survivor(&self, sim: &Simulation) -> Option<Flight> {
        let shot = &self.flight.shot;
        sim.shots
            .lock()
            .unwrap()
            .get(&shot.pose.chunk())?
            .iter()
            .find(|f| f.shot.id == shot.id && f.shot.uuid == shot.uuid)
            .cloned()
    }

    pub(super) fn publish(&self, sim: &Simulation, checkpoints: &Checkpoints) -> Option<bool> {
        let _token = self.token.upgrade()?;
        let mut flight = self.flight.clone();
        let uuid = flight.shot.uuid;
        let shooter = flight.shooter;
        flight.shot.owner = if flight.shot.kind == ProjectileKind::Pearl {
            // ThrownEnderpearl finds its player in any dimension. Login
            // changes are resolved again by UUID at each subsequent step.
            sim.players
                .pearl_owners()
                .get(&shooter)
                .copied()
                .unwrap_or(0)
        } else if flight.shot.kind == ProjectileKind::DragonFireball {
            sim.dragon
                .upgrade()
                .and_then(|runtime| runtime.active_dragon())
                .filter(|dragon| dragon.uuid == shooter)
                .map_or(0, |dragon| dragon.id)
        } else if flight.shot.mob_owned() {
            let Ok(state) = sim.state.try_lock() else {
                return Some(false);
            };
            state
                .by_chunk
                .values()
                .flat_map(|g| g.iter())
                .find(|m| m.uuid == shooter && m.health > 0.)
                .map_or(0, |m| m.id)
        } else {
            sim.players
                .shot_owners()
                .get(&shooter)
                .copied()
                .unwrap_or(0)
        };
        let Ok(mut shots) = sim.shots.try_lock() else {
            return Some(false);
        };
        if shots
            .values()
            .any(|g| g.iter().any(|f| f.shot.uuid == uuid))
        {
            return None;
        }
        if !Arc::ptr_eq(&self.source, &sim.portals.flights.0) {
            let Ok(pending) = sim.portals.flights.0.try_lock() else {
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
            Arc::make_mut(shots.entry(flight.shot.pose.chunk()).or_default()).push(flight);
            source.remove(&uuid);
        }))
    }
}
