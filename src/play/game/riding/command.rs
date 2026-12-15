use super::*;
use crate::commands::{data::Candidate, view::RideResult};

impl Player {
    pub(in crate::play::game) fn command_ride(
        &mut self,
        session: &mut Session<'_>,
        vehicle: Option<Candidate>,
    ) -> io::Result<RideResult> {
        if let Some(current) = self.ride.as_ref() {
            let kind = match &current.vehicle {
                Vehicle::Animal(kind) => kind.id(),
                Vehicle::Boat(boat) => boat.kind,
                Vehicle::Cushion => world::Cushion::KIND,
            };
            if vehicle.is_some() {
                return Ok(RideResult::Already(kind));
            }
            // stopRiding can be vetoed. The command still acknowledges the
            // previous vehicle, the same as RideCommand's void stopRiding.
            self.stop_ride_for_teleport(session, false)?;
            return Ok(RideResult::Dismounted(kind));
        }
        let Some(vehicle) = vehicle else {
            return Ok(RideResult::NotRiding);
        };
        if self.dead()
            || self.waiting
            || self.sleeping_pos().is_some()
            || !self.client_load.ready()
            || self.abilities.mode == GameMode::Spectator
        {
            return Ok(RideResult::Failed);
        }
        let seat = Ride::seat(session, vehicle.id);
        if vehicle.kind == world::Cushion::KIND {
            let key = EntityPose {
                pos: vehicle.pos,
                ..Default::default()
            }
            .chunk();
            if session
                .world
                .cushion(key, vehicle.id)
                .is_none_or(|c| c.uuid != vehicle.uuid)
            {
                return Ok(RideResult::Missing);
            }
            if !self.sit_cushion(session, vehicle.id, vehicle.pos, 4.)? {
                return Ok(RideResult::Failed);
            }
        } else {
            let (mount, pose) =
                match session
                    .world
                    .command_board(session.view.center, &seat, vehicle)?
                {
                    Err(result) => return Ok(result),
                    Ok(world::Parked::Animal(mob)) => (Vehicle::Animal(mob.kind), mob.pose),
                    Ok(world::Parked::Boat(boat, _)) => {
                        (Vehicle::Boat(Box::new((*boat).clone())), boat.pose)
                    }
                };
            self.attach(session, seat, mount, pose);
        }
        self.motion.stance = crate::play::roster::Stance::Standing;
        session.refresh(self)?;
        self.confirm_pose(session.world);
        Ok(RideResult::Mounted)
    }
}
