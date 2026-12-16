use super::*;
use crate::commands::view::Swing;
use crate::play::game::attack_animation;

impl Player {
    pub(in crate::play::game) fn held_swing(&self, offhand: bool) -> Swing {
        let slot = if offhand { 40 } else { self.selected };
        Swing {
            offhand,
            ..self.inventory[slot]
                .as_ref()
                .map_or(Swing::DEFAULT, attack_animation)
        }
    }

    pub(in crate::play::game) fn swing_interaction(
        &mut self,
        session: &mut Session<'_>,
        offhand: bool,
        predicted: bool,
    ) -> io::Result<()> {
        self.swing_animation(
            session,
            Swing {
                offhand,
                ..Swing::DEFAULT
            },
            predicted,
            true,
        )
    }

    pub(in crate::play::game) fn swing_animation(
        &mut self,
        session: &mut Session<'_>,
        animation: Swing,
        predicted: bool,
        reset_attack: bool,
    ) -> io::Result<()> {
        // SwingState allows another start on the same tick. The previous
        // swing stores its duration, even if the effects have changed since.
        let tick = session.slot.tick();
        if self.attack.last_swing.is_some_and(|(start, duration)| {
            (1..=i64::from(duration / 2)).contains(&tick.saturating_sub(start))
        }) {
            return Ok(());
        }
        self.attack.last_swing = Some((tick, self.life.effects.swing_duration(animation.duration)));
        if reset_attack {
            self.attack.since = Some(tick);
        }

        // ClientboundSwingAnimationPacket uses VarInts for all four fields.
        let data = animation.body(session.slot.id);
        if !session
            .world
            .visual_settings()
            .dont_track_players_in_entity_tracking
        {
            session.slot.entity_event(session.view.center, 123, &data);
        }
        if !predicted {
            session.conn.send(123, &data)?;
        }
        Ok(())
    }
}
