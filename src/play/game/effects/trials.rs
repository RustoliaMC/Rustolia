use super::*;
use crate::effects::Details;
use crate::play::EffectCause;

impl Player {
    pub(super) fn trial_omen(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let bad = self.life.effects.level(Kind::BadOmen);
        let trial = self.life.effects.get(Kind::TrialOmen).is_some();
        if !session.slot.effects.sync_omen(trial, bad > 0) {
            return Ok(());
        }
        for (kind, details) in [
            (Kind::BadOmen, None),
            (
                Kind::TrialOmen,
                Some(Details {
                    duration: 18_000 * bad,
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                }),
            ),
        ] {
            if let Some(change) =
                self.allow_effect(session, kind, details, None, false, EffectCause::Unknown)?
                && let Some(event) = change.apply(&mut self.life.effects)?
            {
                self.effect_events(session, vec![event])?;
            }
        }
        Ok(())
    }
}
