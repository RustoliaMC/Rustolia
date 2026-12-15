use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::auxiliary::EntityPose;
use std::sync::Arc;

pub(crate) fn actor(
    data: &mut Vec<u8>,
    id: i32,
    uuid: [u8; 16],
    pose: EntityPose,
    health: f32,
    powered: bool,
    ignited: bool,
) {
    super::entity_pose(data, (id, uuid, pose));
    data.extend(health.to_be_bytes());
    data.push(u8::from(powered) | (u8::from(ignited) << 1));
}

pub(super) fn change(callback: Dispatch) -> rustolia::play::CreeperEvents {
    use rustolia::play::CreeperAction;
    Arc::new(move |event| {
        let live = live_access()?;
        if event.pose.chunk() != event.chunk.pos() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::with_capacity(157);
        actor(
            &mut data,
            event.id,
            event.uuid,
            event.pose,
            event.health,
            event.powered,
            event.ignited,
        );
        let action = match event.action {
            CreeperAction::Ignite if event.bolt.is_none() && !event.ignited => {
                if event.player > 0
                    && (!live.players.owns_entity(event.player)
                        || i32::from(super::dimensions::code(
                            live.players.dimension(event.player)?,
                        )) != frame.dimension())
                {
                    return None;
                }
                122
            }
            CreeperAction::Power if event.player <= 0 => {
                let bolt = event.bolt?;
                if !event.owner.owns(bolt.2.chunk()) || bolt.0 == event.id {
                    return None;
                }
                super::entity_pose(&mut data, bolt);
                123
            }
            _ => return None,
        };
        frame
            .event_reply(&live.players, callback, -1, action, data)?
            .parse()
            .ok()
    })
}

pub(super) fn prime(callback: Dispatch) -> rustolia::play::CreeperPrimeEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if event.pose.chunk() != event.chunk.pos() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::with_capacity(85);
        actor(
            &mut data,
            event.id,
            event.uuid,
            event.pose,
            event.health,
            event.powered,
            false,
        );
        data.extend(event.radius.to_be_bytes());
        let reply = frame.event_reply(&live.players, callback, -1, 120, data)?;
        let (radius, fire) = reply.strip_prefix("prime ")?.split_once(' ')?;
        let radius = radius.parse::<f32>().ok()?;
        (radius.is_finite() && radius >= 0.).then_some((radius, fire.parse().ok()?))
    })
}
