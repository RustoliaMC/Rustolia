//! A gateway starts as a same-world teleport. A listener can redirect it
//! to a mounted dimension without triggering credits or a second event.
use super::*;
use crate::play::world::gateway::Gateway;

impl Player {
    pub(in crate::play::game) fn tick_gateway(
        &mut self,
        session: &mut Session<'_>,
        entry: Gateway,
    ) -> io::Result<()> {
        if self.life.portal_cooldown > 0 {
            self.life.portal_cooldown = PLAYER_DELAY;
            life::process_portal_cooldown(&mut self.life.portal_cooldown);
            return Ok(());
        }
        self.life.portal = None;
        if self.dead() || self.waiting || self.life.sleeping.is_some() || self.ride.is_some() {
            return Ok(());
        }
        self.life.portal_cooldown = PLAYER_DELAY;
        let Some((exit, exact)) = entry.exit else {
            // Folia starts the exit search and returns false. Completing
            // the search links the blocks, never teleports this attempt.
            if session.world.dimension() == BuiltinDimension::End && !session.world.staged_copy() {
                if let Some(mounted) = session.worlds.and_then(|w| w.get(BuiltinDimension::End)) {
                    mounted.world.queue_gateway(entry.from, &session.view)?;
                } else {
                    session.world.link_gateway(entry.from)?;
                }
            }
            return Ok(());
        };

        let to = PlayerLocation {
            pos: exit.map(|v| f64::from(v) + 0.5),
            rotation: self.pose.rotation,
        };
        if !allowed(to.pos) {
            return Ok(());
        }
        let origin = session.world.dimension();
        let from = self.pose.into();
        let response = session.control(PlayerControl::Teleport {
            from,
            to,
            cause: TeleportCause::EndGateway,
        })?;
        let target = response.destination.unwrap_or(to);
        if response.cancelled
            || !allowed(target.pos)
            || !target.rotation.into_iter().all(f32::is_finite)
        {
            return Ok(());
        }
        if let Some(to) = response.portal_destination.filter(|&to| to != origin) {
            // Defer detachment until the caller can refresh all per-world
            // handles before servicing the next gameplay operation.
            self.life.pending_gateway = Some((to, target, exact));
            return Ok(());
        }
        let block = target.pos.map(|n| n.floor() as i32);
        let Some((_tickets, landing)) = session.world.gateway_landing(block, exact)? else {
            return Ok(());
        };
        let adjusted = landing.map(|n| f64::from(n) + 0.5);
        if !exact && !allowed(adjusted) {
            return Ok(());
        }
        let velocity = self.attack.known_movement();
        if !self.place_teleport_with_motion(session, target, velocity)? {
            return Ok(());
        }
        // teleportRegionThreading places the player before its completion
        // callback. Only the last teleport ID can release the movement wait.
        if !exact {
            self.begin_teleport(adjusted);
            session.conn.send(
                73,
                &position_with_motion(self.teleport, self.pose, velocity),
            )?;
        }
        self.attack.moved([0.; 3], velocity);
        session.world.retain_portal(self.pose.chunk())?;
        self.post_teleport(session, origin, from, target, TeleportCause::EndGateway)
    }

    pub(super) fn redirect_gateway(
        &mut self,
        session: &mut Session<'_>,
        to: BuiltinDimension,
        target: PlayerLocation,
        exact: bool,
    ) -> io::Result<bool> {
        if self.dead() || self.waiting || self.sleeping_pos().is_some() || self.ride.is_some() {
            return Ok(false);
        }
        let Some(destination) = session.resolve_world(to.id()) else {
            return Ok(false);
        };
        let origin = session.world.dimension();
        let from = self.pose.into();
        let velocity = self.attack.known_movement();
        // The pinned completion captures portalWorld for the height scan.
        let adjusted = if exact {
            None
        } else {
            let block = target.pos.map(|n| n.floor() as i32);
            let Some((_tickets, landing)) = session.world.gateway_landing(block, false)? else {
                return Ok(false);
            };
            let pos = landing.map(|n| f64::from(n) + 0.5);
            if !allowed(pos) {
                return Ok(false);
            }
            Some(pos)
        };
        self.cancel_use(session)?;
        self.close_for_transfer(session)?;
        session.world.save_chunks()?;
        let detached = session.slot.detach_for_respawn(&session.world.live)?;
        let pose = Pose {
            pos: target.pos,
            rotation: target.rotation,
            ..self.pose
        };
        if !self.complete_travel(
            session,
            detached,
            destination,
            pose,
            velocity,
            |_, _| Ok(()),
        )? {
            return Ok(false);
        }
        if let Some(adjusted) = adjusted {
            self.begin_teleport(adjusted);
            session.conn.send(
                73,
                &position_with_motion(self.teleport, self.pose, velocity),
            )?;
            session.recenter(self.pose.chunk())?;
            self.confirm_pose(session.world);
            session.publish(self);
        }
        session.world.retain_portal(self.pose.chunk())?;
        self.post_teleport(session, origin, from, target, TeleportCause::EndGateway)?;
        Ok(true)
    }
}
