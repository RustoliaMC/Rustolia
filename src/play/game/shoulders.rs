//! Keep the complete sitting entity compound on the profile. The client
//! only receives the optional variant; occupied opaque slots are retained.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::player_data::PlayerData;
use crate::random::RandomSource;

#[derive(Default)]
pub(super) struct Shoulders {
    slots: [Option<Tag>; 2],
    sat_at: i64,
    last_tick: Option<i64>,
}

fn parrot(tag: &Option<Tag>) -> Option<&Compound> {
    match tag {
        Some(Tag::Compound(fields)) if matches!(fields.get("id"), Some(Tag::String(name)) if *name=="minecraft:parrot") => {
            Some(fields)
        }
        _ => None,
    }
}

impl Shoulders {
    pub(super) fn load(data: &PlayerData) -> Self {
        let slots = ["ShoulderEntityLeft", "ShoulderEntityRight"].map(|key| {
            data.as_nbt()
                .get(key)
                .filter(|tag| !matches!(tag,Tag::Compound(fields) if fields.is_empty()))
                .cloned()
        });
        Self {
            slots,
            ..Default::default()
        }
    }
    pub(super) fn save(&self, data: &mut PlayerData) {
        data.set_shoulders(self.slots.each_ref().map(Option::as_ref));
    }
    pub(super) fn variants(&self) -> [u8; 2] {
        self.slots.each_ref().map(|slot| match parrot(slot) {
            None => 0,
            Some(fields) => match fields.get("Variant") {
                Some(&Tag::Int(n @ 0..=4)) => n as u8 + 1,
                _ => 1,
            },
        })
    }
}

impl Player {
    fn sync_shoulders(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        // Publish just the two optional fields without changing the state of
        // independently synchronized active-use, effect and movement flags.
        let mut next = self.life.metadata;
        next.shoulders = self.shoulders.variants();
        self.life
            .metadata
            .sync(session.conn, session.slot.id, next)?;
        session.publish(self);
        Ok(())
    }

    pub(super) fn release_shoulders(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.shoulders.sat_at.saturating_add(20) >= session.level_time.game_time() {
            return Ok(());
        }
        let mut changed = false;
        for slot in &mut self.shoulders.slots {
            if let Some(record) = parrot(slot)
                && session.world.release_parrot(
                    &session.view,
                    session.slot,
                    self.pose.pos,
                    record,
                )?
            {
                *slot = None;
                changed = true;
            }
        }
        if changed {
            self.sync_shoulders(session)?;
        }
        Ok(())
    }

    pub(super) fn poll_shoulders(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let tick = session.slot.tick();
        if self.shoulders.last_tick == Some(tick)
            || self.waiting
            || self.dead()
            || !self.client_load.ready()
        {
            return Ok(());
        }
        self.shoulders.last_tick = Some(tick);
        let body = self.geometry().body(self.pose.pos);
        let mut occupied = false;
        for record in self.shoulders.slots.iter().filter_map(parrot) {
            occupied = true;
            if !matches!(record.get("Silent"), Some(Tag::Byte(1)))
                && self.random.next_bounded(200) == 0
            {
                session.world.shoulder_voice(
                    self.pose.pos,
                    body,
                    session.view.center,
                    &mut self.random,
                )?;
            }
        }
        let may_land = self.abilities.mode != GameMode::Spectator
            && !self.abilities.flying
            && self.pose.grounded
            && self.ride.is_none()
            && self.shoulders.slots.iter().any(Option::is_none);
        let candidate = if may_land {
            session.world.nearby_parrot(session.slot.profile_id, body)
        } else {
            None
        };
        if !occupied && candidate.is_none() {
            return Ok(());
        }
        let contact = hazards::Contact::at(session, self, false)?;
        if occupied
            && !session.world.parrots_stay()
            && (self.life.state.fall_distance > 0.5
                || contact.water
                || self.abilities.flying
                || self.sleeping_pos().is_some()
                || contact.powder)
        {
            return self.release_shoulders(session);
        }
        if let Some(key) = candidate
            && !contact.water
            && !contact.powder
            && let Some(index) = self.shoulders.slots.iter().position(Option::is_none)
            && let Some(record) =
                session
                    .world
                    .perch_parrot(&session.view, session.slot, key, body)?
        {
            self.shoulders.slots[index] = Some(record);
            self.shoulders.sat_at = session.level_time.game_time();
            self.sync_shoulders(session)?;
        }
        Ok(())
    }
}
