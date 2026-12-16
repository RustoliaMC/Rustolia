//! Canvas portalToAsync runs before detachment and after destination placement.
use super::*;

impl Player {
    pub(in crate::play::game) fn portal_transfer(
        &self,
        session: &mut Session<'_>,
        from: BuiltinDimension,
        to: BuiltinDimension,
        post: bool,
    ) -> io::Result<Option<BuiltinDimension>> {
        self.transfer_portal(session, from, to, post, PortalKind::Nether)
    }

    pub(in crate::play::game) fn end_portal_transfer(
        &self,
        session: &mut Session<'_>,
        from: BuiltinDimension,
        to: BuiltinDimension,
        post: bool,
    ) -> io::Result<Option<BuiltinDimension>> {
        self.transfer_portal(session, from, to, post, PortalKind::End)
    }

    fn transfer_portal(
        &self,
        session: &mut Session<'_>,
        from: BuiltinDimension,
        to: BuiltinDimension,
        post: bool,
        kind: PortalKind,
    ) -> io::Result<Option<BuiltinDimension>> {
        let current = if post { to } else { from };
        let mounted: std::sync::Arc<[_]> = if let Some(worlds) = session.worlds {
            worlds
                .active_levels()
                .map(|level| level.world.dimension())
                .collect()
        } else {
            session.world.levels.clone()
        };
        if session.world.dimension() != current
            || session.slot.dimension() != current
            || !mounted.contains(&from)
            || !mounted.contains(&to)
            || (!post && !self.portal_allowed(session, to))
        {
            return Ok(None);
        }
        let Some(provider) = session.controls.cloned() else {
            return Ok(Some(to));
        };
        let event = match (kind, post) {
            (PortalKind::Nether, false) => PlayerControl::PortalTransfer { from, to, mounted },
            (PortalKind::Nether, true) => PlayerControl::PostPortalTransfer { from, to, mounted },
            (PortalKind::End, false) => PlayerControl::EndPortalTransfer { from, to, mounted },
            (PortalKind::End, true) => PlayerControl::PostEndPortalTransfer { from, to, mounted },
        };
        if session.player_details {
            session.slot.refresh_details(self.details());
        }
        let id = session.slot.id;
        let actor = session.slot.entity_handle();
        let live = session.world.live.clone();
        let reply = session.slot.on_owner(&session.world.live, move || {
            if actor.is_retired() || actor.attached_chunk().is_none_or(|chunk| !live.owns(chunk)) {
                return None;
            }
            Some(provider(id, event))
        })?;
        let Some(reply) = reply else {
            return Ok(None);
        };
        for text in reply.messages {
            session.message(&text)?;
        }
        if post {
            return Ok(Some(to));
        }
        // canvas$ensureCanPortalAsync rechecks the destination and gamerule
        // after listeners, even when the requested world did not change.
        let target = reply.portal_destination.unwrap_or(to);
        Ok((!reply.cancelled
            && session.worlds.map_or_else(
                || session.world.levels.contains(&target),
                |worlds| worlds.get(target).is_some(),
            )
            && self.portal_allowed(session, target))
        .then_some(target))
    }

    fn portal_allowed(&self, session: &Session<'_>, to: BuiltinDimension) -> bool {
        !self.dead()
            && self.life.sleeping.is_none()
            && (to != BuiltinDimension::Nether
                || session
                    .level_time
                    .rules()
                    .allow_entering_nether_using_portals)
    }
}
