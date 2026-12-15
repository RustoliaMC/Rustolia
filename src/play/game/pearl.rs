//! A thrown ender pearl may hit on another region. Its owner's connection
//! handles the event and transfer before applying the teleport callback.
use super::*;
use crate::protocol::sound;

impl Player {
    pub(super) fn poll_pearls(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.dead() || self.life.sleeping.is_some() {
            while session.slot.pearls.try_recv().is_ok() {}
            return Ok(());
        }
        if self.waiting || !self.client_load.ready() {
            return Ok(());
        }
        let slot = session.slot;
        for hit in slot.pearls.try_iter().take(roster::THROWN_CAPACITY) {
            if session.resolve_world(hit.dimension.id()).is_none() {
                continue;
            }
            let dimension = session.world.dimension();
            let from = self.pose.into();
            let origin = self.pose.pos;
            // ThrownEnderpearl.attemptTeleport unRide(true) occurs even
            // before an async teleport listener can reject the transfer.
            self.stop_ride_for_teleport(session, true)?;
            if self.life.portal_cooldown > 0 {
                self.life.portal_cooldown = portal::PLAYER_DELAY;
            }
            let to = PlayerLocation {
                pos: hit.destination,
                rotation: self.pose.rotation,
            };
            let teleported = if session.world.dimension() == hit.dimension {
                self.controlled_teleport(session, to, TeleportCause::EnderPearl)?
            } else {
                self.controlled_teleport_to(session, hit.dimension, to, TeleportCause::EnderPearl)?
            };
            if !teleported {
                if self.waiting {
                    break;
                }
                continue;
            }

            session
                .world
                .pearl_endermite(self.pose.chunk(), origin, self.pose.rotation)?;
            self.life.state.fall_distance = 0.;
            self.attack.impulse.clear();
            self.hurt_ender_pearl(session, hit.projectile, hit.uuid)?;

            // Canvas captures the requested destination in the completion
            // callback. A listener may have redirected the player elsewhere.
            let sound_id = session
                .registry
                .id("minecraft:sound_event", "minecraft:entity.player.teleport")
                .ok_or_else(|| invalid("missing pearl teleport sound"))?;
            let payload = session
                .world
                .effects
                .teleport_sound(to.pos, sound_id, slot.id);
            let distance_sq: f64 = self
                .pose
                .pos
                .into_iter()
                .zip(to.pos)
                .map(|(a, b)| (a - b).powi(2))
                .sum();
            if distance_sq < 16. * 16. {
                session.conn.send(sound::SOUND, &payload)?;
            }
            self.post_teleport(
                session,
                dimension,
                from,
                self.pose.into(),
                TeleportCause::EnderPearl,
            )?;
            // Submit another transfer only after the client has acknowledged
            // this one, including a refresh that superseded its initial ID.
            break;
        }
        Ok(())
    }
}
