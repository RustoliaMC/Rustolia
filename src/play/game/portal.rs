//! Nether and End contact callbacks precede post-tick Entity.handlePortal.
//! Only Nether portals accumulate a delay in PortalProcessor.
use super::*;

#[cfg(test)]
mod comparison;
mod destination;
mod gateway;
mod movements;
pub(super) use movements::Movements;
#[cfg(test)]
mod roundtrip;
mod transfer;
mod travel;

pub(super) const PLAYER_DELAY: i32 = 10;

#[derive(Clone, Copy)]
enum PortalKind {
    Nether,
    End,
}

pub(super) struct Processor {
    entry: [i32; 3],
    time: i32,
}

impl Processor {
    fn tick(
        active: &mut Option<Self>,
        contact: Option<[i32; 3]>,
        allowed: bool,
        delay: impl FnOnce() -> i32,
    ) -> Option<[i32; 3]> {
        let Some(entry) = contact else {
            let p = active.as_mut()?;
            p.time = p.time.wrapping_sub(4).max(0);
            if p.time == 0 {
                *active = None;
            }
            return None;
        };
        let p = active.get_or_insert(Self { entry, time: 0 });
        p.entry = entry;
        if allowed {
            // PortalProcessor compares the old value before incrementing.
            let elapsed = p.time;
            p.time = elapsed.wrapping_add(1);
            if elapsed >= delay().max(0) {
                return Some(p.entry);
            }
        }
        if p.time <= 0 {
            *active = None;
        }
        None
    }
}

impl Player {
    pub(super) fn portal_entry(
        &self,
        session: &mut Session<'_>,
        cells: Vec<([i32; 3], world::gateway::PortalBlock)>,
    ) -> io::Result<Option<world::gateway::PortalEntry>> {
        if cells.is_empty() {
            return Ok(None);
        }
        if session.controls.is_some() && session.player_details {
            session.slot.refresh_details(self.details());
        }
        let eligible = !self.dead() && self.ride.is_none() && self.life.sleeping.is_none();
        let (entry, messages) = session.world.portal_contact(
            session.slot,
            session.view.center,
            cells,
            eligible,
            session.controls.cloned(),
        )?;
        for message in messages {
            session.message(&message)?;
        }
        Ok(entry)
    }

    pub(super) fn tick_portal(&mut self, session: &Session<'_>, mut contact: Option<[i32; 3]>) {
        // setAsInsidePortal refreshes an existing cooldown instead of
        // recording a contact. handlePortal then decrements it on this tick.
        if contact.is_some() && self.life.portal_cooldown > 0 {
            self.life.portal_cooldown = PLAYER_DELAY;
            contact = None;
        }
        life::process_portal_cooldown(&mut self.life.portal_cooldown);
        if contact.is_none() && self.life.portal.is_none() {
            return;
        }
        let allowed = !self.dead() && self.life.sleeping.is_none() && self.ride.is_none();
        if let Some(entry) = Processor::tick(&mut self.life.portal, contact, allowed, || {
            let rules = session.level_time.rules();
            if self.abilities.mode.may_fly() {
                rules.players_nether_portal_creative_delay
            } else {
                rules.players_nether_portal_default_delay
            }
        }) {
            // Folia uses portalAsync, bypassing the synchronous Paper
            // EntityPortalReadyEvent path. A missing destination returns
            // before Canvas EntityPortalAsyncEvent, after this timer reset.
            self.life.portal_cooldown = PLAYER_DELAY;
            self.life.pending_portal = Some(entry);
        }
    }
}
