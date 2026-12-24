//! Finish a contact after the life tick and before ticking any more
//! trackers. No region worker waits for another region's chunk loads.
use super::*;
use crate::level::BuiltinDimension::{End, Nether, Overworld};

impl Player {
    pub(in crate::play::game) fn poll_portal(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<bool> {
        if let Some((dimension, target, exact)) = self.life.pending_gateway.take() {
            return self.redirect_gateway(session, dimension, target, exact);
        }
        let end = self.life.pending_end.take();
        let nether = self.life.pending_portal.take();
        let Some(entry) = end.or(nether) else {
            return Ok(false);
        };
        // Entity.canUsePortal(false) does not admit a passenger. Do not
        // detach the player for End credits or transfer a rider on its own.
        if self.dead() || self.waiting || self.life.sleeping.is_some() || self.ride.is_some() {
            return Ok(false);
        }
        let from = session.world.dimension();
        if end.is_some() && session.world.builtin_dimension() == Some(End) {
            self.cancel_use(session)?;
            self.close_for_transfer(session)?;
            let detached = session.slot.detach_for_respawn(&session.world.live)?;
            if let Some(detached) = self.show_end_credits(session, detached)? {
                self.finish_respawn(session, detached, true)?;
            }
            return Ok(true);
        }
        let approved = if end.is_some() {
            self.end_portal_transfer(session, from, End, false)?
        } else {
            let other = if session.world.builtin_dimension() == Some(Nether) { Overworld } else { Nether };
            self.portal_transfer(session, from, other, false)?
        };
        let Some(to) = approved else {
            return Ok(false);
        };
        let Some(destination) = session.resolve_world(to.id()) else {
            return Ok(false);
        };
        let exit = if end.is_some() {
            destination::Exit::end(self, destination)?
        } else {
            self.portal_destination(session, destination, entry)?
        };
        // Keep the source dispatcher running until destination I/O and
        // publication have finished and there is a landing to attach to.
        let Some(exit) = exit else {
            return Ok(false);
        };
        self.cancel_use(session)?;
        self.close_for_transfer(session)?;
        session.world.save_chunks()?;
        let detached = session.slot.detach_for_respawn(&session.world.live)?;
        let entered_at = self.pose.pos;
        self.complete_travel(
            session,
            detached,
            destination,
            exit.pose,
            exit.velocity,
            |player, session| {
                if from == Overworld && to == Nether {
                    player.remember_nether(entered_at);
                }
                // The asynchronous transition callback runs before the post-event.
                // SOUND_PORTAL_TRAVEL uses BlockPos.ZERO, data 0 and global=false.
                let mut sound = [0u8; 17];
                sound[..4].copy_from_slice(&1032_i32.to_be_bytes());
                session.conn.send(47, &sound)?;
                session.world.retain_portal(player.pose.chunk())?;
                if end.is_some() {
                    player.end_portal_transfer(session, from, to, true)?;
                } else {
                    player.portal_transfer(session, from, to, true)?;
                }
                Ok(())
            },
        )
    }

    /// Install and announce one prepared destination. Portal-specific
    /// tickets, sounds and callbacks run only for a portal transition.
    pub(in crate::play::game) fn complete_travel<'a>(
        &mut self,
        session: &mut Session<'a>,
        detached: crate::entity::DetachedEntity,
        destination: &'a World,
        pose: Pose,
        velocity: [f64; 3],
        after: impl FnOnce(&mut Player, &mut Session<'a>) -> io::Result<()>,
    ) -> io::Result<bool> {
        self.place_traveler(
            session,
            detached,
            destination,
            (pose, velocity),
            None,
            after,
        )
    }

    pub(in crate::play::game) fn place_traveler<'a>(
        &mut self,
        session: &mut Session<'a>,
        detached: crate::entity::DetachedEntity,
        destination: &'a World,
        (pose, velocity): (Pose, [f64; 3]),
        driver: Option<&world::DriverLanding>,
        after: impl FnOnce(&mut Player, &mut Session<'a>) -> io::Result<()>,
    ) -> io::Result<bool> {
        let from = session.world.dimension_key();
        let changes_world = from != destination.dimension_key();
        let (view, chunks) = destination.watch_player(session.slot, pose.chunk(), None)?;
        if !session.place_party(
            &detached,
            destination,
            pose,
            view,
            driver.map(|d| (d, self.pose)),
        )? {
            return Ok(false);
        }
        self.pose = pose;
        self.attack.moved([0.; 3], velocity);
        self.life.portal = None;
        self.life.pending_portal = None;
        self.life.pending_end = None;
        self.life.pending_gateway = None;
        self.life.portal_path.clear();
        self.life.tick = None;
        if changes_world {
            self.motion.shift = false;
            self.life.changing_dimension = true;
            self.client_load = Default::default();
        }
        self.begin_teleport(self.pose.pos);
        if let Some(landing) = driver {
            self.seat_after_transfer(session, landing);
        }
        self.confirm_pose(session.world);
        session.publish(self);
        drop(detached);
        if changes_world {
            let mut fields = spawn_info(self, session.world, session.registry)?;
            if session.transfer_screen {
                // The Canvas portal round-trip probe expects a loading-screen
                // Respawn followed by the destination placement Respawn.
                fields.push(3); // KEEP_ALL_DATA while the loading screen opens
                session.conn.send(84, &fields)?;
                fields.pop();
            }
            fields.push(1); // KEEP_ATTRIBUTE_MODIFIERS for the destination placement
            session.conn.send(84, &fields)?;
            session.send_pre_add(self.experience)?;
            self.send_active_effects(session)?;
            session.send_level_info()?;
            session.resend_permissions()?;
        }
        session.send_view_settings()?;
        session.conn.send(
            73,
            &position_with_motion(self.teleport, self.pose, velocity),
        )?;
        if changes_world {
            self.sync_contents(session)?;
            self.refresh_self_data(session)?;
            session.conn.send(107, &[self.selected as u8])?;
            session.send_rules_after_respawn()?;
            session.conn.send(65, &self.abilities.packet())?;
            self.life.sent = None;
            self.sync_health(session)?;
            self.advance_dimension(session, from, false)?;
        }
        after(self, session)?;
        session.relight(&chunks)?;
        Ok(true)
    }

    pub(in crate::play::game) fn send_active_effects(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        for effect in self.life.effects.iter() {
            session.conn.send(
                crate::effects::UPDATE_MOB_EFFECT,
                &effect.packet(session.slot.id, session.registry, false)?,
            )?;
        }
        self.send_post_effects(session)
    }

    pub(in crate::play::game) fn send_post_effects(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        session.conn.send(83, &self.post_effects.packet())?;
        self.post_effects.dirty = false;
        Ok(())
    }
}
