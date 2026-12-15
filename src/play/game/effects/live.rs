//! One owner callback per timed effect. Commands defer the approved changes
//! until their receipt is accepted. A consumed dose applies in listed order.
use super::*;
use crate::brewing::Effect;
use crate::consumption::{Consumed, UseEffects};
use crate::effects::{ActiveEffects, Application, Delivery, Details};
use crate::play::EffectCause;
use crate::random::RandomSource;

pub(in crate::play::game) struct Change {
    pub kind: Kind,
    pub new: Option<Details>,
    pub decision: Option<bool>,
}

impl Change {
    pub(in crate::play::game) fn apply(
        self,
        state: &mut ActiveEffects,
    ) -> io::Result<Option<Event>> {
        match self.new {
            Some(next) => state.give_with_override(self.kind, next, self.decision),
            None => Ok(state.remove(self.kind)),
        }
    }
}

impl Player {
    pub(in crate::play::game) fn custom_consume_effects(
        &mut self,
        session: &mut Session<'_>,
        steps: &[crate::consumption::custom::Step],
        cause: EffectCause,
    ) -> io::Result<()> {
        use crate::consumption::custom::Step;
        for step in steps {
            let mut events = Vec::new();
            match step {
                Step::Apply(effects, probability) => {
                    if self.random.next_float() >= *probability {
                        continue;
                    }
                    // ApplyStatusEffectsConsumeEffect adds an instance even
                    // for instantaneous kinds. PotionContents handles its own
                    // instant effects when the drink listener runs.
                    for effect in effects {
                        if let Some(change) = self.allow_effect(
                            session,
                            effect.kind,
                            Some(effect.current()),
                            None,
                            false,
                            cause,
                        )? {
                            events.extend(change.apply(&mut self.life.effects)?);
                        }
                    }
                }
                Step::Remove(_) | Step::Clear => {
                    let clear = matches!(step, Step::Clear);
                    let kinds = if let Step::Remove(kinds) = step {
                        kinds.clone()
                    } else {
                        self.life.effects.iter().map(|e| e.kind).collect()
                    };
                    for kind in kinds {
                        if let Some(change) =
                            self.allow_effect(session, kind, None, None, clear, cause)?
                        {
                            events.extend(change.apply(&mut self.life.effects)?);
                        }
                    }
                }
                Step::Teleport(diameter, directional) => {
                    self.random_consumable_teleport(session, *diameter, *directional)?;
                }
                Step::Sound(name) => {
                    if let Some(id) = session.registry.id("minecraft:sound_event", name) {
                        session.world.effects.sound_at(
                            self.pose.pos.map(|n| n.floor() + 0.5),
                            id,
                            crate::protocol::sound::PLAYERS,
                            1.,
                            1.,
                            None,
                        );
                    }
                }
            }
            self.effect_events(session, events)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn allow_effect(
        &self,
        session: &mut Session<'_>,
        kind: Kind,
        new: Option<Details>,
        source: Option<i32>,
        clear_all: bool,
        cause: EffectCause,
    ) -> io::Result<Option<Change>> {
        let old = self.life.effects.get(kind);
        if new.is_none() && old.is_none() {
            return Ok(None);
        }
        let mut decision = None;
        if session.controls.is_some() {
            let will_override = match (old, new) {
                (_, None) => true,
                (Some(current), Some(next)) => current.would_update(next),
                (None, Some(_)) => false,
            };
            let reply = self.life_event(
                session,
                PlayerControl::EffectChange {
                    kind,
                    old: old.cloned(),
                    new,
                    source: if new.is_some() { source } else { None },
                    clear_all,
                    will_override,
                    cause,
                },
            )?;
            if reply.cancelled {
                return Ok(None);
            }
            if let Some(LifeChange::EffectOverride(value)) = reply.life {
                decision = Some(value);
            }
        }
        Ok(Some(Change {
            kind,
            new,
            decision,
        }))
    }

    pub(super) fn allow_tick(
        &self,
        session: &mut Session<'_>,
        kind: Kind,
        amplifier: u8,
    ) -> io::Result<bool> {
        if session.controls.is_none() {
            return Ok(true);
        }
        let reply = self.life_event(session, PlayerControl::EffectTick { kind, amplifier })?;
        Ok(!reply.cancelled)
    }

    pub(in crate::play::game) fn potion_events(
        &mut self,
        session: &mut Session<'_>,
        effects: &[Effect],
        delivery: Delivery,
        source: Option<i32>,
        cause: EffectCause,
    ) -> io::Result<Vec<Event>> {
        ActiveEffects::apply_with(effects, delivery, |kind, dose| {
            let next = match dose {
                Application::Instant { amplifier, event } => {
                    return Ok(self.allow_tick(session, kind, amplifier)?.then_some(event));
                }
                Application::Timed(details) => details,
            };
            if session.controls.is_none() {
                return self.life.effects.give(kind, next);
            }
            let Some(change) =
                self.allow_effect(session, kind, Some(next), source, false, cause)?
            else {
                return Ok(None);
            };
            change.apply(&mut self.life.effects)
        })
    }

    pub(in crate::play::game) fn consume_effects(
        &mut self,
        session: &mut Session<'_>,
        used: &mut Consumed,
        cause: EffectCause,
    ) -> io::Result<Vec<Event>> {
        let (kinds, clear_all): (Vec<_>, _) = match used.take_effects(&mut self.random) {
            UseEffects::Apply(effects) => {
                return self.potion_events(session, &effects, Delivery::Drink, None, cause);
            }
            UseEffects::Clear if session.controls.is_none() => {
                return Ok(self.life.effects.clear());
            }
            UseEffects::Clear => (self.life.effects.iter().map(|e| e.kind).collect(), true),
            UseEffects::Remove(names) => (
                names.iter().filter_map(|id| Kind::lookup(id)).collect(),
                false,
            ),
        };
        let mut events = Vec::new();
        for kind in kinds {
            if let Some(change) = self.allow_effect(session, kind, None, None, clear_all, cause)? {
                events.extend(change.apply(&mut self.life.effects)?);
            }
        }
        Ok(events)
    }
}
