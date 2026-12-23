//! Crossing on a shared mount. Only the riding connection can
//! pause, move and resume its dispatcher or install a replacement seat.
use super::*;

impl Player {
    pub(in crate::play::game) fn arriving_ride(&self, world: &World) -> bool {
        self.ride.as_ref().and_then(|ride| ride.arrival) == Some((world.dimension(), self.teleport))
    }

    pub(in crate::play::game) fn seat_after_transfer(
        &mut self,
        session: &Session<'_>,
        landing: &world::DriverLanding,
    ) {
        let (vehicle, pose) = match &landing.mount {
            world::Parked::Boat(b, _) => (Vehicle::Boat(Box::new(b.as_ref().clone())), b.pose),
            world::Parked::Animal(m) => (Vehicle::Animal(m.kind), m.pose),
        };
        self.attach(session, landing.seat.clone(), vehicle, pose);
        self.pose = landing.rider;
        if landing.resets_cooldown() {
            self.life.portal_cooldown = crate::play::game::portal::PLAYER_DELAY;
        }
        // The respawn and client-loaded interval does not dismount the
        // new seat. A later unrelated teleport still invalidates it.
        if let Some(ride) = &mut self.ride {
            ride.arrival = Some((session.world.dimension(), self.teleport));
        }
    }

    pub(in crate::play::game) fn poll_driver_portal(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<bool> {
        let Some(ride) = &self.ride else {
            return Ok(false);
        };
        if self.waiting
            || self.dead()
            || !self.client_load.ready()
            || self.motion.shift
            || self.abilities.mode == GameMode::Spectator
            || self.sleeping_pos().is_some()
        {
            return Ok(false);
        }
        let offer = match &ride.vehicle {
            Vehicle::Boat(boat) => session.world.claim_vehicle(boat.uuid, &ride.seat),
            Vehicle::Animal(_) => session.world.claim_animal(&ride.seat),
            Vehicle::Cushion | Vehicle::Player => None,
        };
        let Some(trip) = offer else {
            return Ok(false);
        };
        let from = session.world.dimension();
        let to = trip.destination();
        let Some(world) = session.resolve_world(to.id()) else {
            return Ok(false);
        };
        let entered_at = self.pose.pos;
        self.cancel_use(session)?;
        self.close_for_transfer(session)?;
        session.world.save_chunks()?;
        let detached = session.slot.detach_for_respawn(&session.world.live)?;
        let Some(landing) = trip.prepare(world, self.pose)? else {
            return Ok(false);
        };
        self.place_traveler(
            session,
            detached,
            world,
            (landing.rider, [0.; 3]),
            Some(&landing),
            |player, session| {
                if from == BuiltinDimension::Overworld && to == BuiltinDimension::Nether {
                    player.remember_nether(entered_at);
                }
                landing.finish(session.world)
            },
        )
    }
}
