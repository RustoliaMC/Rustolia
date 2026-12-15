//! EndPortalBlock is immediate. Leaving the End uses the player's alive
//! respawn path and may pause the detached entity until PERFORM_RESPAWN.
use super::*;
use crate::entity::DetachedEntity;

#[derive(Default)]
pub(in crate::play::game) struct Credits {
    pub(in crate::play::game) seen: bool,
    show: bool,
    held: Option<DetachedEntity>,
}

impl Credits {
    pub(in crate::play::game) fn new(seen: bool) -> Self {
        Self {
            seen,
            ..Self::default()
        }
    }
}

/// EndPortalBlock.getEntityInsideCollisionShape is a full-width column.
pub(in crate::play::game) fn intersects(min: f64, max: f64, y: i32) -> bool {
    max > f64::from(y) + 6. / 16. && min < f64::from(y) + 12. / 16.
}

impl Player {
    pub(in crate::play::game) fn tick_end(
        &mut self,
        session: &mut Session<'_>,
        entry: [i32; 3],
    ) -> io::Result<()> {
        if self.life.pending_end.is_some() || self.watching_credits() {
            return Ok(());
        }
        if self.life.portal_cooldown > 0 {
            self.life.portal_cooldown = portal::PLAYER_DELAY;
            process_portal_cooldown(&mut self.life.portal_cooldown);
            return Ok(());
        }
        self.life.portal = None;
        if self.dead() || self.life.sleeping.is_some() {
            return Ok(());
        }
        self.life.portal_cooldown = portal::PLAYER_DELAY;
        if session.world.dimension() == BuiltinDimension::End {
            // PlayerViewEndCreditsEvent runs while the player still belongs
            // to the End owner. A listener can also show the credits again.
            let show = !self.life.end_credits.seen && !session.world.disable_end_credits;
            let reply = session.control(PlayerControl::ViewEndCredits { show })?;
            self.life.end_credits.show = reply.show_credits.unwrap_or(show);
        }
        self.life.pending_end = Some(entry);
        Ok(())
    }

    pub(in crate::play::game) fn show_end_credits(
        &mut self,
        session: &mut Session<'_>,
        detached: DetachedEntity,
    ) -> io::Result<Option<DetachedEntity>> {
        let credits = &mut self.life.end_credits;
        if !std::mem::take(&mut credits.show) {
            return Ok(Some(detached));
        }
        session.conn.send(39, &[4, 0, 0, 0, 0])?; // WIN_GAME, 0.0f
        credits.seen = true;
        credits.held = Some(detached);
        Ok(None)
    }

    pub(in crate::play::game) fn watching_credits(&self) -> bool {
        self.life.end_credits.held.is_some()
    }

    pub(in crate::play::game) fn exit_credits(&mut self) -> Option<DetachedEntity> {
        self.life.end_credits.held.take()
    }
}

#[test]
fn only_the_inside_shape_of_the_end_portal_counts() {
    assert!(!intersects(63., 64.375, 64));
    assert!(intersects(63., 64.3751, 64));
    assert!(intersects(64.7499, 66., 64));
    assert!(!intersects(64.75, 66., 64));
}
