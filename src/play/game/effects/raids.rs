//! BadOmenMobEffect records the precise entry position. RaidOmenMobEffect
//! later consumes that position even when the player has left the village.
use super::*;
use crate::effects::Details;
use crate::play::EffectCause;

impl Player {
    pub(super) fn village_omen(&mut self, session: &mut Session<'_>) -> io::Result<bool> {
        if self.abilities.mode == GameMode::Spectator {
            return Ok(false);
        }
        let Some(bad) = self.life.effects.get(Kind::BadOmen) else {
            return Ok(false);
        };
        let amplifier = bad.current().amplifier;
        let pos = self.pose.pos.map(|x| x.floor() as i32);
        if !session
            .world
            .village_omen(&session.view, session.slot, pos)?
        {
            return Ok(false);
        }
        let details = Details {
            duration: 600,
            amplifier,
            ambient: false,
            visible: true,
            icon: true,
        };
        // An effect added by a running effect starts ticking on the next
        // tick. The caller iterates the keys captured before this conversion.
        let change = self.allow_effect(
            session,
            Kind::RaidOmen,
            Some(details),
            None,
            false,
            EffectCause::Unknown,
        )?;
        self.life.raid_omen_position = Some(pos);
        if let Some(removed) = self.life.effects.remove(Kind::BadOmen) {
            self.send_effect_events(session, vec![removed], true)?;
        }
        if let Some(change) = change
            && let Some(event) = change.apply(&mut self.life.effects)?
        {
            self.effect_events(session, vec![event])?;
        }
        Ok(true)
    }

    pub(super) fn start_raid(&mut self, session: &mut Session<'_>) -> io::Result<bool> {
        let Some(origin) = self.life.raid_omen_position else {
            return Ok(false);
        };
        let level = self.life.effects.level(Kind::RaidOmen);
        if !self.consume_raid_omen() {
            return Ok(false);
        }
        if let Err(e) = session
            .world
            .trigger_raid(&session.view, session.slot, origin, level)
        {
            // A timed-out owner cannot commit, so the saved player may
            // retry this last effect tick after reconnecting.
            self.life.raid_omen_position = Some(origin);
            return Err(e);
        }
        Ok(true)
    }

    pub(super) fn hero_effect(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some(amplifier) = session.slot.effects.take_hero() else {
            return Ok(());
        };
        let details = Details {
            duration: 48_000,
            amplifier,
            ambient: false,
            visible: false,
            icon: true,
        };
        if let Some(change) = self.allow_effect(
            session,
            Kind::HeroOfTheVillage,
            Some(details),
            None,
            false,
            EffectCause::Unknown,
        )? && let Some(event) = change.apply(&mut self.life.effects)?
        {
            self.effect_events(session, vec![event])?;
        }
        Ok(())
    }
}
