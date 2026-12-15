use super::{Frame, entity_pose, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::{HitMob, LightningAction, LightningEvents};
use std::sync::Arc;

pub(super) fn traps(callback: Dispatch) -> rustolia::play::SkeletonTrapEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let horse = event.horse;
            if horse.kind != "minecraft:skeleton_horse"
                || event.chunk.pos() != horse.pose.chunk()
                || event.players.is_empty()
                || event.players.len() > 65535
            {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut data = event.trap_time.to_be_bytes().to_vec();
            data.extend(event.entity.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                horse.uuid,
                horse.kind,
                horse.pose,
                horse.health,
            )?;
            for player in event.players {
                if !live.players.owns_entity(player)
                    || i32::from(super::dimensions::code(live.players.dimension(player)?))
                        != frame.dimension()
                {
                    return None;
                }
                data.extend(player.to_be_bytes());
            }
            frame.event_reply(&live.players, callback, -1, 239, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn provider(callback: Dispatch) -> LightningEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let anchor = match &event.action {
            LightningAction::Command
            | LightningAction::Weather
            | LightningAction::Trap
            | LightningAction::WeatherTrap => event.bolt.2.chunk(),
            LightningAction::Combust(_, target) => target.pose.chunk(),
            LightningAction::Item(item) => item.chunk(),
            LightningAction::PigZap { pig, .. } => pig.pose.chunk(),
        };
        if anchor != event.chunk.pos() || !event.owner.owns(event.bolt.2.chunk()) {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::new();
        entity_pose(&mut data, event.bolt);
        let mob = |bytes: &mut Vec<u8>, id: i32, actor: HitMob| {
            if !event.owner.owns(actor.pose.chunk()) || id == event.bolt.0 {
                return None;
            }
            bytes.extend(id.to_be_bytes());
            write_mob(
                &live,
                bytes,
                actor.uuid,
                actor.kind,
                actor.pose,
                actor.health,
            )
        };
        let action = match event.action {
            LightningAction::Command => {
                data.push(0);
                124
            }
            LightningAction::Weather => {
                data.push(1);
                124
            }
            LightningAction::Trap => {
                data.push(2);
                124
            }
            LightningAction::WeatherTrap => {
                data.push(3);
                124
            }
            LightningAction::Item(item) => {
                super::drops::encode(&mut data, &item, &live.registry)?;
                134
            }
            LightningAction::Combust(id, actor) => {
                mob(&mut data, id, actor)?;
                125
            }
            LightningAction::PigZap {
                pig_id,
                pig,
                piglin_id,
                piglin,
            } => {
                if pig_id == piglin_id {
                    return None;
                }
                mob(&mut data, pig_id, pig)?;
                mob(&mut data, piglin_id, piglin)?;
                126
            }
        };
        let result = frame.event_reply(&live.players, callback, -1, action, data)?;
        if action == 125 {
            let seconds = result.strip_prefix("combust ")?.parse::<f32>().ok()?;
            seconds.is_finite().then_some(seconds)
        } else {
            (result == "allow").then_some(0.)
        }
    })
}
