use super::*;
use crate::mobs::Seat;

pub(in crate::play::world::mobs) struct Hook {
    callback: RideEvents,
    owner: Arc<TickWorld>,
    uuid: [u8; 16],
    player: i32,
    rider: Option<crate::play::HitMob>,
}

impl Hook {
    pub(in crate::play::world::mobs) fn new(world: &World, seat: &Seat) -> Option<Self> {
        Some(Self {
            callback: world.ride_events.clone()?,
            owner: world.live.clone(),
            uuid: seat.uuid,
            player: seat.player,
            rider: None,
        })
    }

    pub(in crate::play::world::mobs) fn from_sim(sim: &Simulation, seat: &Seat) -> Option<Self> {
        Some(Self {
            callback: sim.ride_events.clone()?,
            owner: sim.owner.upgrade()?,
            uuid: seat.uuid,
            player: seat.player,
            rider: None,
        })
    }

    pub(in crate::play::world::mobs) fn for_mob(sim: &Simulation, mob: &Mob) -> Option<Self> {
        Some(Self {
            callback: sim.ride_events.clone()?,
            owner: sim.owner.upgrade()?,
            uuid: mob.uuid,
            player: mob.id,
            rider: Some(crate::play::HitMob {
                kind: mob.kind.id(),
                uuid: mob.uuid,
                pose: mob.pose,
                health: mob.health,
            }),
        })
    }

    pub(in crate::play::world::mobs) fn fire(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        mount: bool,
        cancellable: bool,
    ) -> bool {
        let vehicle = mob.kind.horse_family()
            || mob.kind.nautilus()
            || matches!(mob.kind, Kind::Pig | Kind::Strider | Kind::HappyGhast);
        self.dispatch(
            chunks,
            mount,
            cancellable,
            vehicle,
            mob.pose,
            |action, chunk| RideEvent {
                action,
                rider: self.rider.clone(),
                cancellable,
                uuid: self.uuid,
                entity_id: self.player,
                animal_id: mob.id,
                animal_uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
                saddled: mob.saddle.is_some(),
                baby: mob.baby(),
                occupant: None,
                passengers: mob.rider_ids().into_iter().flatten().collect(),
                chunk,
                owner: self.owner.clone(),
            },
        )
    }

    pub(in crate::play::world::mobs) fn boat(
        &self,
        chunks: &Chunks,
        boat: &Boat,
        mount: bool,
        cancellable: bool,
    ) -> bool {
        self.dispatch(
            chunks,
            mount,
            cancellable,
            true,
            boat.pose,
            |action, chunk| self.boat_event(boat, action, cancellable, chunk),
        )
    }

    pub(in crate::play::world::mobs) fn create_boat(
        &self,
        boat: &Boat,
        chunk: Arc<ChunkData>,
    ) -> bool {
        (self.callback)(self.boat_event(boat, RideAction::Create, true, chunk))
    }

    fn boat_event(
        &self,
        boat: &Boat,
        action: RideAction,
        cancellable: bool,
        chunk: Arc<ChunkData>,
    ) -> RideEvent {
        RideEvent {
            action,
            rider: self.rider.clone(),
            cancellable,
            uuid: self.uuid,
            entity_id: self.player,
            animal_id: boat.id,
            animal_uuid: boat.uuid,
            kind: boat.kind,
            pose: boat.pose,
            health: 0.,
            saddled: false,
            baby: false,
            passengers: boat.passengers(),
            occupant: boat.occupant.as_deref().map(|(_, actor)| actor.clone()),
            chunk,
            owner: self.owner.clone(),
        }
    }

    fn dispatch(
        &self,
        chunks: &Chunks,
        mount: bool,
        cancellable: bool,
        vehicle: bool,
        pose: EntityPose,
        build: impl Fn(RideAction, Arc<ChunkData>) -> RideEvent,
    ) -> bool {
        let pos = pose.chunk();
        let Some(entry) = chunks.get(&pos).filter(|_| self.owner.owns(pos)) else {
            return !cancellable;
        };
        let chunk = entry.chunk.read().unwrap().clone();
        let actions = if mount {
            [RideAction::Enter, RideAction::Mount]
        } else {
            [RideAction::Exit, RideAction::Dismount]
        };
        // Neither the chunk read lock nor the mob snapshot lock crosses a
        // callback. Forced departure still notifies both listeners.
        for action in actions.into_iter().skip(usize::from(!vehicle)) {
            let allow = (self.callback)(build(action, chunk.clone()));
            if !allow && cancellable {
                return false;
            }
        }
        true
    }
}

impl World {
    pub(in crate::play) fn leave_animal(
        &self,
        center: ChunkPos,
        seat: &Arc<Seat>,
        cancellable: bool,
    ) -> io::Result<bool> {
        let hook = Hook::new(self, seat);
        let player = seat.player;
        let simulation = self.mobs.clone();
        let rider = Arc::downgrade(seat);
        let entity = seat.entity;
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return true;
            };
            let mob = {
                let state = sim.state.lock().unwrap();
                grid(center)
                    .filter_map(|pos| state.by_chunk.get(&pos))
                    .flat_map(|group| group.iter())
                    .find(|mob| {
                        mob.id == entity
                            && (mob.brain.rider.ptr_eq(&rider)
                                || mob.camel.rear.ptr_eq(&rider)
                                || mob
                                    .brain
                                    .ghast
                                    .extra
                                    .iter()
                                    .any(|row| row.iter().any(|s| s.ptr_eq(&rider))))
                    })
                    .cloned()
            };
            let Some(mob) = mob else { return true };
            if hook.is_some_and(|event| {
                !event.fire(chunks, &mob, false, cancellable && mob.health > 0.)
            }) {
                return false;
            }
            sim.vehicle_event(chunks, mob.pose.pos, "minecraft:entity_dismount", player);
            true
        })
    }
}
