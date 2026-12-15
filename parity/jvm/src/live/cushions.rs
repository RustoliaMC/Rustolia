//! BlockAttachedEntity callbacks capture the existing passenger on exit.
//! The player actor is absent for support loss, obstruction and fire.
use super::{Frame, dimensions, entity_pose, live_access};
use crate::commands::Dispatch;
use rustolia::play::CushionEvents;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> CushionEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            if !event.owner.owns(event.pose.chunk())
                || !frame.captures(event.clicked)
                || event.action > 6
                || event.face > 5
                || event.hand > 1
                || (event.action < 4) != (event.player > 0)
            {
                return None;
            }
            if event.player > 0
                && (!live.players.owns_entity(event.player)
                    || i32::from(dimensions::code(live.players.dimension(event.player)?))
                        != frame.dimension())
            {
                return None;
            }
            let mut data = vec![
                event.action,
                event.face,
                event.hand,
                u8::from(event.cancellable),
            ];
            data.extend(event.passenger.unwrap_or(-1).to_be_bytes());
            for axis in event.clicked {
                data.extend(axis.to_be_bytes());
            }
            entity_pose(&mut data, (event.entity, event.uuid, event.pose));
            rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.stack)).ok()?;
            frame.event_reply(&live.players, callback, event.player, 194, data)
        };
        attempt().as_deref() == Some("allow")
    })
}
