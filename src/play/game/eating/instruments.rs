//! SpyglassItem and InstrumentItem both keep the chosen hand busy. A horn
//! has a separate cooldown which persists after the player releases it.
use super::*;

pub(super) const SPYGLASS: &str = "minecraft:spyglass";
const SPYGLASS_TICKS: u16 = 1200;
const HORN_TICKS: u16 = 140;

pub(super) fn tick(elapsed: &mut u16, current: Option<&Item>, horn: bool) -> UseTick {
    let (id, duration) = if horn {
        (Item::HORN, HORN_TICKS)
    } else {
        (SPYGLASS, SPYGLASS_TICKS)
    };
    if current.is_none_or(|stack| stack.id != id) {
        return UseTick::Cancelled;
    }
    *elapsed += 1;
    if *elapsed == duration {
        UseTick::Complete
    } else {
        UseTick::Using { emit: false }
    }
}

impl Player {
    pub(super) fn spyglass_sound(&self, session: &Session<'_>, key: &str) -> io::Result<()> {
        let sound = session
            .registry
            .id("minecraft:sound_event", key)
            .ok_or_else(|| invalid("missing spyglass sound"))?;
        session.world.effects.sound_at(
            self.pose.pos,
            sound,
            crate::protocol::sound::PLAYERS,
            1.,
            1.,
            Some(session.slot.id),
        );
        Ok(())
    }

    pub(super) fn begin_instrument(
        &mut self,
        session: &mut Session<'_>,
        active: Active,
        slot: usize,
    ) -> io::Result<()> {
        let hand = active.hand();
        let item = self.inventory[slot]
            .clone()
            .ok_or_else(|| invalid("missing use item"))?;
        if let Some(index) = item.horn_variant() {
            let key = format!("minecraft:item.goat_horn.sound.{index}");
            let sound = session
                .registry
                .id("minecraft:sound_event", &key)
                .ok_or_else(|| invalid("missing goat horn sound"))?;
            self.life.active = Some((active, Instant::now()));
            self.use_flags(session, hand, true)?;
            session
                .world
                .effects
                .horn(self.pose.pos, sound, session.slot.id);
            session.world.player_game_event(
                session.slot.id,
                self.pose.pos,
                "minecraft:instrument_play",
            )?;
            // Instrument.useDuration sets the start cooldown independently
            // of UseCooldown.seconds. Only the group comes from that patch.
            let group = crate::consumption::custom::cooldown(&item).and_then(|v| v.group);
            self.begin_cooldown(session, &item, group, i32::from(HORN_TICKS))?;
            self.stats.increment(session, statistics::USED, &item.id, 1);
        } else {
            self.spyglass_sound(session, "minecraft:item.spyglass.use")?;
            self.stats.increment(session, statistics::USED, &item.id, 1);
            self.life.active = Some((active, Instant::now()));
            self.use_flags(session, hand, true)?;
        }
        session.refresh(self)
    }
}
