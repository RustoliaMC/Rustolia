//! Canvas schedules one owner edit per selected entity. The command tracker
//! counts only targets with a visible change, even if a weaker instance
//! becomes part of a hidden chain or replenishes absorption.
use super::{Player, Session, mailbox::Receipt, team};
use crate::commands::EffectAction;
use crate::effects::{Details, Kind};
use crate::nbt::Tag;
use crate::play::{EffectCause, game::effects::Change};
use std::io;
use team::{Arg, Reply, failure};

fn name(action: &EffectAction) -> Option<&str> {
    match action {
        EffectAction::Clear(id) => id.as_deref(),
        EffectAction::Give { effect, .. } => Some(effect),
    }
}

fn display(id: &str) -> Arg {
    let key = id.strip_prefix("minecraft:").unwrap_or(id);
    let label = match key {
        "unluck" => "Bad Luck".into(),
        "dolphins_grace" => "Dolphin's Grace".into(),
        _ => key
            .split('_')
            .map(|word| {
                let mut text = word.to_string();
                if !matches!(word, "of" | "the")
                    && let Some(initial) = text.get_mut(..1)
                {
                    initial.make_ascii_uppercase();
                }
                text
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    Arg(
        Tag::Compound(team::translation(
            &format!("effect.minecraft.{key}"),
            vec![],
        )),
        label,
    )
}

fn unchanged(action: &EffectAction) -> Reply {
    failure(match action {
        EffectAction::Clear(None) => "Target has no effects to remove",
        EffectAction::Clear(Some(_)) => "Target doesn't have the requested effect",
        EffectAction::Give { .. } => {
            "Unable to apply this effect (target is either immune to effects, or has something stronger)"
        }
    })
}

pub(super) fn success(action: &EffectAction, target: Arg, multiple: bool) -> Reply {
    let (key, pattern, args) = match action {
        EffectAction::Clear(None) => (
            "clear.everything",
            "Removed every effect from %s",
            vec![target],
        ),
        EffectAction::Clear(Some(id)) => (
            "clear.specific",
            "Removed effect %s from %s",
            vec![display(id), target],
        ),
        EffectAction::Give { effect, .. } => (
            "give",
            "Applied effect %s to %s",
            vec![display(effect), target],
        ),
    };
    let (suffix, noun) = if multiple {
        ("multiple", " targets")
    } else {
        ("single", "")
    };
    let mut result = team::translated(
        &format!("commands.effect.{key}.success.{suffix}"),
        &format!("{pattern}{noun}"),
        args,
    );
    // The translation uses only two arguments in en_us. EffectCommands
    // sends duration/20 as a third argument, even for an infinite effect.
    if let Some(kind) = name(action).and_then(Kind::lookup)
        && let Some(duration) = action.duration_ticks(kind.instantaneous())
        && let Tag::Compound(fields) = &mut result.component
        && let Some(Tag::List(with)) = fields.get_mut("with")
    {
        with.push(Tag::Int(duration / 20));
    }
    result
}

pub(super) struct Tracker {
    action: EffectAction,
    count: i32,
    first: Option<Reply>,
}

impl Tracker {
    pub(super) fn new(action: EffectAction) -> Self {
        Self {
            action,
            count: 0,
            first: None,
        }
    }

    pub(super) fn track(&mut self, reply: Reply) {
        if !reply.failed {
            self.count += 1;
            if self.count == 1 {
                self.first = Some(reply);
            }
        }
    }

    pub(super) fn finish(self) -> Reply {
        match self.count {
            0 => unchanged(&self.action),
            1 => self.first.expect("one successful recipient"),
            n => success(&self.action, Arg(Tag::Int(n), n.to_string()), true),
        }
    }
}

impl Player {
    fn changes_for_command(
        &self,
        session: &mut Session<'_>,
        action: &EffectAction,
        source: Option<i32>,
    ) -> io::Result<Vec<Change>> {
        let changes: Vec<_> = match name(action) {
            None => self
                .life
                .effects
                .iter()
                .map(|effect| (effect.kind, None))
                .collect(),
            Some(id) => {
                let Some(kind) = Kind::lookup(id) else {
                    return Ok(Vec::new());
                };
                let next = match action {
                    EffectAction::Give {
                        amplifier,
                        hide_particles,
                        ..
                    } => Some(Details {
                        duration: action
                            .duration_ticks(kind.instantaneous())
                            .expect("give duration"),
                        amplifier: *amplifier,
                        ambient: false,
                        visible: !*hide_particles,
                        icon: !*hide_particles,
                    }),
                    EffectAction::Clear(_) => None,
                };
                vec![(kind, next)]
            }
        };
        let mut accepted = Vec::with_capacity(changes.len());
        for (kind, new) in changes {
            if let Some(change) = self.allow_effect(
                session,
                kind,
                new,
                source,
                matches!(action, EffectAction::Clear(None)),
                EffectCause::Command,
            )? {
                accepted.push(change);
            }
        }
        Ok(accepted)
    }

    pub(super) fn apply_effect_command(
        &mut self,
        session: &mut Session<'_>,
        action: EffectAction,
        source: Option<i32>,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        let slot = session.slot;
        let entity = slot.entity_handle();
        let at = session.view.center;
        let changes = self.changes_for_command(session, &action, source)?;
        let mut state = self.life.effects.clone();
        let staged = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || {
                let mut events = Vec::new();
                for change in changes {
                    events.extend(change.apply(&mut state)?);
                }
                Ok::<_, io::Error>((state, events))
            })
        })?;
        let mut commit = None;
        let reply = match staged {
            None => failure("No entity was found"),
            Some(Err(_)) => unchanged(&action),
            Some(Ok((state, events))) => {
                let updated = !events.is_empty();
                commit = Some((state, events));
                if updated {
                    let player =
                        team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
                    success(&action, player, false)
                } else {
                    unchanged(&action)
                }
            }
        };
        // Keep the new chain private until the initiating login accepts.
        // This includes silent updates with no outbound effect packet.
        if let Some(receipt) = receipt {
            if !receipt.accept(reply, || {}) {
                return Ok(());
            }
        } else {
            session.command_reply(reply)?;
        }
        if let Some((state, events)) = commit {
            self.life.effects = state;
            self.effect_events(session, events)?;
            session.publish(self);
        }
        Ok(())
    }
}
