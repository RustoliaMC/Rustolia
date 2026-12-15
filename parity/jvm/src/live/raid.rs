use super::{Frame, animals, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{RaidAction, RaidEvent, RaidEvents, RaidStatus};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> RaidEvents {
    Arc::new(move |event| dispatch(callback, event).as_deref() == Some("allow"))
}

fn dispatch(callback: Dispatch, event: RaidEvent) -> Option<String> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    if !frame.captures(event.center) || !event.health.is_finite() {
        return None;
    }
    let mut data = Vec::new();
    data.extend(event.id.to_be_bytes());
    for axis in event.center {
        data.extend(axis.to_be_bytes());
    }
    data.push(u8::from(event.started));
    data.extend(event.active_ticks.to_be_bytes());
    data.extend(event.omen.to_be_bytes());
    data.extend(event.groups.to_be_bytes());
    data.extend(event.waves.to_be_bytes());
    data.extend(event.health.to_be_bytes());
    data.push(match event.status {
        RaidStatus::Ongoing => 0,
        RaidStatus::Victory => 1,
        RaidStatus::Loss => 2,
        RaidStatus::Stopped => 3,
    });
    data.push(u8::from(event.active));
    data.extend(event.progress.to_be_bytes());
    data.extend(event.remaining.to_be_bytes());
    data.extend(u16::try_from(event.viewers.len()).ok()?.to_be_bytes());
    for viewer in event.viewers {
        data.extend(viewer.to_be_bytes());
    }
    data.extend(u16::try_from(event.heroes.len()).ok()?.to_be_bytes());
    for hero in event.heroes {
        data.extend(hero);
    }
    let mut sender = -1;
    match event.action {
        RaidAction::Trigger(player) => {
            if !live.players.owns_entity(player)
                || i32::from(dimensions::code(live.players.dimension(player)?)) != frame.dimension()
            {
                return None;
            }
            sender = player;
            data.push(0);
        }
        RaidAction::Finish(winners) => {
            data.push(1);
            data.extend(u16::try_from(winners.len()).ok()?.to_be_bytes());
            for id in winners {
                data.extend(id.to_be_bytes());
            }
        }
        RaidAction::Stop(reason) => {
            data.push(2);
            data.push(match reason {
                "PEACE" => 0,
                "TIMEOUT" => 1,
                "FINISHED" => 2,
                "UNSPAWNABLE" => 3,
                "NOT_IN_VILLAGE" => 4,
                _ => return None,
            });
        }
        RaidAction::SpawnWave { leader, members } => {
            data.push(3);
            data.extend(leader.to_be_bytes());
            data.extend(u16::try_from(members.len()).ok()?.to_be_bytes());
            for id in members {
                data.extend(id.to_be_bytes());
            }
        }
    }
    data.extend(u16::try_from(event.raiders.len()).ok()?.to_be_bytes());
    for (id, mob, wave, leader) in event.raiders {
        if !event.owner.owns(mob.pose.chunk()) {
            return None;
        }
        data.extend(wave.to_be_bytes());
        data.push(u8::from(leader));
        data.extend(id.to_be_bytes());
        animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    frame.event_reply(&live.players, callback, sender, 169, data)
}
