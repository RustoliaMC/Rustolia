use super::super::{targets, time::Time};
use super::*;
use crate::commands::{GameMode, PlayerSelector};
use crate::nbt::Tag;
use crate::play::dimensions::Worlds;
use team::{Arg, translated, translation};

#[derive(Clone, Copy)]
pub(in crate::play) struct Change {
    id: i32,
    uuid: [u8; 16],
    mode: GameMode,
    notify: bool,
}

fn label(mode: GameMode) -> Arg {
    let mode_id = format!("gameMode.{}", format!("{mode:?}").to_ascii_lowercase());
    Arg(
        Tag::Compound(translation(&mode_id, vec![])),
        format!("{mode:?} Mode"),
    )
}

pub(in crate::play) fn set_default(
    world: &World,
    roster: &Roster,
    time: &Time,
    mode: GameMode,
) -> Reply {
    if world.live.on_tick_owner() {
        return failure("Cannot wait for a global command on a tick owner");
    }
    let current = world.default_mode.clone();
    let forced = world.force_mode;
    let players = if forced {
        roster.command_recipients(None)
    } else {
        Vec::new()
    };
    time.on_global(world, move |_| {
        *current.lock().unwrap() = mode;
        let mut count = 0;
        for player in &players {
            if player.try_send(Request::EnforceMode(mode)).is_ok() {
                count += 1;
            }
        }
        let mut reply = translated(
            "commands.defaultgamemode.success",
            "The default game mode is now %s",
            [label(mode)],
        );
        reply.value = count;
        Ok(reply)
    })
    .unwrap_or_else(|e| failure(e.to_string()))
}

impl Change {
    pub(super) fn apply(self, player: &mut Player, session: &mut Session<'_>) -> io::Result<Reply> {
        if session.slot.id != self.id || session.slot.profile_id != self.uuid {
            return Ok(missing_player());
        }
        if let Some(reply) = player.apply_game_mode(self.mode, session, GameModeCause::Command)? {
            return Ok(reply);
        }
        if self.notify {
            session.system_message(
                translated(
                    "gameMode.changed",
                    "Your game mode has been updated to %s",
                    [label(self.mode)],
                )
                .component,
            )?;
        }
        Ok(translated(
            "commands.gamemode.success.other",
            "Set %s's game mode to %s",
            [
                team::member(&session.slot.name, true, None),
                label(self.mode),
            ],
        ))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep independent operation inputs explicit in the existing interface"
)]
fn recipients(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    origin: [f64; 3],
    selector: PlayerSelector,
    mode: GameMode,
    notify: bool,
) -> Vec<(String, Change)> {
    targets::select(worlds, world, roster, sender, origin, &selector.0)
        .into_iter()
        .filter_map(|t| {
            Some((
                t.player?,
                Change {
                    id: t.actor.id,
                    uuid: t.actor.uuid,
                    mode,
                    notify,
                },
            ))
        })
        .collect()
}

pub(in crate::play::game) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    mode: GameMode,
    targets: PlayerSelector,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.command_reply(missing_player());
    };
    if session.command_replies.len() >= CAPACITY {
        return session.command_reply(failure("Too many pending player commands"));
    }
    let roster = &session.slot.roster;
    let recipients = recipients(
        worlds,
        session.world,
        roster,
        Some(session.slot.id),
        player.pose.pos,
        targets,
        mode,
        session.level_time.rules().send_command_feedback,
    );
    if recipients.is_empty() {
        return session.command_reply(missing_player());
    }
    let until = Instant::now() + TIMEOUT;
    let mut queue = VecDeque::new();
    let mut own = false;
    for (name, change) in recipients {
        if session.slot.id == change.id {
            own = true;
            continue;
        }
        match roster
            .command_target(&name)
            .ok_or_else(missing_player)
            .and_then(|sender| enqueue(&sender, Action::Mode(change), until))
        {
            Ok(p) => queue.push_back(p),
            Err(reply) => session.command_reply(reply)?,
        }
    }
    if !queue.is_empty() {
        session.command_replies.push_back(queue.into());
    }
    if own {
        player.change_mode(mode, session, false)?;
    }
    Ok(())
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    origin: [f64; 3],
    mode: GameMode,
    targets: PlayerSelector,
    notify: bool,
) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Cannot wait on tick owner",
        ));
    }
    let targets = recipients(worlds, world, roster, None, origin, targets, mode, notify);
    if targets.is_empty() {
        return missing_player().console();
    }
    let until = Instant::now() + TIMEOUT;
    let pending = targets
        .into_iter()
        .map(|(name, change)| {
            roster
                .command_target(&name)
                .ok_or_else(missing_player)
                .and_then(|sender| enqueue(&sender, Action::Mode(change), until))
        })
        .collect::<Vec<_>>();
    let mut lines = Vec::new();
    for reply in pending {
        let reply = reply.map_or_else(|e| e, Pending::wait);
        if !reply.silent() {
            lines.push(reply.console()?);
        }
    }
    Ok(lines.join("\n"))
}

pub(in crate::play::game) fn own(mode: GameMode) -> Reply {
    translated(
        "commands.gamemode.success.self",
        "Set own game mode to %s",
        [label(mode)],
    )
}
