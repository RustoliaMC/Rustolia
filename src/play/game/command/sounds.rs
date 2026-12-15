//! Commands share a single sound seed across all listeners. The receiver
//! computes range using its own current position on the live connection.
use super::{Player, Session, mailbox, team};
use crate::commands::{SoundAction, SoundSource};
use crate::level::BuiltinDimension;
use crate::protocol::sound;
use std::{io, sync::Arc};
use team::{Arg, Reply, string, translated};

pub(in crate::play) struct Request {
    action: SoundAction,
    dimension: BuiltinDimension,
    seed: i64,
}

pub(in crate::play) fn request(
    action: SoundAction,
    dimension: BuiltinDimension,
) -> mailbox::Action {
    let seed = if matches!(action, SoundAction::Play { .. }) {
        getrandom::u64().unwrap_or_default() as i64
    } else {
        0
    };
    mailbox::Action::Sound(Arc::new(Request {
        action,
        dimension,
        seed,
    }))
}

pub(in crate::play) fn too_far() -> Reply {
    team::failure("The sound is too far away to be heard")
}

fn text(s: &str) -> Arg {
    Arg(string(s), s.into())
}

fn played(name: &str, target: Arg, multiple: bool) -> Reply {
    let (key, template) = if multiple {
        (
            "commands.playsound.success.multiple",
            "Played sound %s to %s players",
        )
    } else {
        ("commands.playsound.success.single", "Played sound %s to %s")
    };
    translated(key, template, [text(name), target])
}

fn stopped(name: Option<&str>, source: Option<SoundSource>) -> Reply {
    match (source, name) {
        (Some(s), Some(name)) => translated(
            "commands.stopsound.success.source.sound",
            "Stopped sound '%s' on source '%s'",
            [text(name), text(s.name())],
        ),
        (Some(s), None) => translated(
            "commands.stopsound.success.source.any",
            "Stopped all '%s' sounds",
            [text(s.name())],
        ),
        (None, Some(name)) => translated(
            "commands.stopsound.success.sourceless.sound",
            "Stopped sound '%s'",
            [text(name)],
        ),
        (None, None) => translated(
            "commands.stopsound.success.sourceless.any",
            "Stopped all sounds",
            [],
        ),
    }
}

pub(super) struct Tracker {
    request: Arc<Request>,
    count: usize,
    first: Option<Reply>,
}

impl Tracker {
    pub(super) fn new(request: Arc<Request>) -> Self {
        Self {
            request,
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
        } else if self.first.is_none() {
            self.first = Some(reply);
        }
    }

    pub(super) fn finish(self) -> Reply {
        if self.count > 1
            && let SoundAction::Play { name, .. } = &self.request.action
        {
            return played(name, team::count(self.count), true);
        }
        self.first.unwrap_or_else(mailbox::missing_player)
    }
}

impl Request {
    fn send(&self, session: &mut Session<'_>, listener: [f64; 3]) -> io::Result<Reply> {
        match &self.action {
            SoundAction::Stop { name, source } => {
                session.conn.send(
                    sound::STOP_SOUND,
                    &sound::stop(name.as_deref(), source.map(SoundSource::id)),
                )?;
                Ok(stopped(name.as_deref(), *source))
            }
            SoundAction::Play {
                name,
                source,
                position,
                volume,
                pitch,
                minimum,
            } => {
                if self.dimension != session.world.dimension() {
                    return Ok(too_far());
                }
                let delta: [f64; 3] = std::array::from_fn(|i| position[i] - listener[i]);
                let d2 = delta.into_iter().map(|v| v * v).sum::<f64>();
                let range = volume.max(1.) * 16.;
                let (at, gain) = if d2 > f64::from(range * range) {
                    if *minimum <= 0. {
                        return Ok(too_far());
                    }
                    let distance = d2.sqrt();
                    (
                        std::array::from_fn(|i| listener[i] + delta[i] / distance * 2.),
                        *minimum,
                    )
                } else {
                    (*position, *volume)
                };
                session.conn.send(
                    sound::SOUND,
                    &sound::direct(name, source.id(), at, gain, *pitch, self.seed),
                )?;
                let who = &session.slot.name;
                Ok(played(
                    name,
                    team::member(who, true, session.time.teams().by_member(who)),
                    false,
                ))
            }
        }
    }
}

impl Player {
    pub(super) fn apply_sound(
        &mut self,
        session: &mut Session<'_>,
        request: Arc<Request>,
        receipt: Option<mailbox::Receipt>,
    ) -> io::Result<()> {
        let at = session.view.center;
        let entity = session.slot.entity_handle();
        let attached = session.slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || ())
        })?;
        if receipt.as_ref().is_some_and(|r| !r.pending()) {
            return Ok(());
        }
        let reply = if attached.is_none() {
            mailbox::missing_player()
        } else {
            request.send(session, self.pose.pos)?
        };
        if let Some(receipt) = receipt {
            receipt.accept(reply, || {});
            Ok(())
        } else {
            session.command_reply(reply)
        }
    }
}
