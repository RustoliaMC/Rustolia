//! Resolve XP against the attached player's current state. Remote commands
//! must still have a live sender before we publish XP or play a sound.
use super::{Player, Session, mailbox::Receipt, team};
use crate::commands::{ExperienceAction, ExperienceUnit};
use crate::nbt::Tag;
use crate::protocol::sound;
use std::io;

impl Player {
    pub(super) fn apply_experience(
        &mut self,
        session: &mut Session<'_>,
        action: ExperienceAction,
        unit: ExperienceUnit,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        let slot = session.slot;
        let entity = slot.entity_handle();
        let at = session.view.center;
        let old = self.experience;
        let mut next = old;
        let result = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || {
                next.command(action, unit).map(|outcome| (next, outcome))
            })
        })?;
        let mut update = None;
        let reply = match result {
            None => team::failure("No player was found"),
            Some(Err(_)) => team::failure("Cannot save the resulting experience"),
            Some(Ok((_, None))) => team::failure(
                "Cannot set experience points above the maximum points for the player's current level",
            ),
            Some(Ok((next, Some(outcome)))) => {
                self.experience = next;
                update = Some(outcome);
                let player =
                    team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
                let number = |v: i32| team::Arg(Tag::Int(v), v.to_string());
                let what = match unit {
                    ExperienceUnit::Points => "points",
                    ExperienceUnit::Levels => "levels",
                };
                match action {
                    ExperienceAction::Query => team::translated(
                        &format!("commands.experience.query.{what}"),
                        &format!("%s has %s experience {what}"),
                        [player, number(outcome.result)],
                    ),
                    ExperienceAction::Add(amount) => team::translated(
                        &format!("commands.experience.add.{what}.success.single"),
                        &format!("Gave %s experience {what} to %s"),
                        [number(amount), player],
                    ),
                    ExperienceAction::Set(amount) => team::translated(
                        &format!("commands.experience.set.{what}.success.single"),
                        &format!("Set %s experience {what} on %s"),
                        [number(amount), player],
                    ),
                }
            }
        };
        if let Some(receipt) = receipt {
            if !receipt.accept(reply, || self.experience = old) {
                return Ok(());
            }
        } else {
            session.command_reply(reply)?;
        }
        if let Some(outcome) = update.filter(|o| o.sync) {
            session.publish(self);
            if let Some(level) = outcome.level_up {
                self.level_up_sound(session, level)?;
            }
            session
                .conn
                .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        }
        Ok(())
    }

    // Player.giveExperienceLevels applies one shared cooldown to all
    // qualifying level changes, including those from a single large award.
    pub(in crate::play::game) fn level_up_sound(
        &mut self,
        session: &mut Session<'_>,
        level: i32,
    ) -> io::Result<()> {
        if (self.life.last_level_up as f32) < self.life.age as f32 - 100.
            && let Some(id) = session
                .registry
                .id("minecraft:sound_event", "minecraft:entity.player.levelup")
        {
            let mut seed = [0; 8];
            getrandom::fill(&mut seed).map_err(io::Error::other)?;
            let volume = level.min(30) as f32 / 30. * 0.75;
            let packet = sound::packet(
                id,
                sound::PLAYERS,
                self.pose.pos,
                volume,
                1.,
                i64::from_le_bytes(seed),
            );
            session.entity_event(sound::SOUND, &packet)?;
            self.life.last_level_up = self.life.age;
        }
        Ok(())
    }
}
