//! The pinned RaidCommand sends literal, non-broadcast command feedback.
use super::*;
use crate::commands::{RaidCommand, RaidResult};

const CAPTAIN: &str = "Spawned a raid captain";
const NO_CAPTAIN: &str = "Pillager failed to spawn";

pub(super) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    action: RaidCommand,
) -> io::Result<()> {
    use RaidResult::*;
    let send = |session: &mut Session<'_>, text: &str| {
        session.command_reply(team::Reply::plain(text.to_owned()))
    };
    // The success line precedes even the failure to construct a pillager.
    if action == RaidCommand::SpawnLeader {
        send(session, CAPTAIN)?;
    }
    let omen = player.life.effects.level(crate::effects::Kind::RaidOmen);
    let result = session.world.raid_command(
        Some((&session.view, session.slot, omen)),
        player.pose.pos,
        action,
    )?;
    let error = match result {
        Started => return send(session, "Created a raid in your local village"),
        Stopped => return send(session, "Stopped raid"),
        Status {
            groups,
            omen,
            mobs,
            health,
            total,
        } => {
            send(session, "Found a started raid!")?;
            return send(
                session,
                &format!(
                    "Num groups spawned: {groups} Raid omen level: {omen} Num mobs: {mobs} Raid health: {health:?} / {total:?}"
                ),
            );
        }
        Changed(before) => {
            let RaidCommand::SetOmen(level) = action else {
                unreachable!()
            };
            return send(
                session,
                &format!("Changed village's raid omen level from {before} to {level}"),
            );
        }
        Already => "Raid already started close by",
        Vetoed | Failed => {
            if matches!(result, Vetoed)
                && let Some(removed) = player.life.effects.remove(crate::effects::Kind::RaidOmen)
            {
                player.life.raid_omen_position = None;
                player.effect_events(session, vec![removed])?;
            }
            "Failed to create a raid in your local village"
        }
        Missing => match action {
            RaidCommand::Stop => "No raid here",
            RaidCommand::Check => "Found no started raids",
            _ => "No raid found here",
        },
        TooHigh(max) => {
            return session.command_reply(team::failure(format!(
                "Sorry, the max raid omen level you can set is {max}"
            )));
        }
        NoCaptain => NO_CAPTAIN,
        Silent | Captain => return Ok(()),
    };
    session.command_reply(team::failure(error))
}

pub(in crate::play) fn console(
    world: &World,
    pos: [f64; 3],
    action: RaidCommand,
) -> io::Result<String> {
    match world.raid_command(None, pos, action)? {
        RaidResult::Captain => Ok(CAPTAIN.into()),
        RaidResult::NoCaptain => Err(io::Error::other(format!("{CAPTAIN}\n{NO_CAPTAIN}"))),
        RaidResult::Silent => Ok(String::new()),
        _ => unreachable!(),
    }
}
