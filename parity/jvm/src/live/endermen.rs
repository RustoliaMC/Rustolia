use super::{Frame, live_access, write_mob};
use crate::commands::Dispatch;
use std::sync::Arc;

pub(super) fn attacks(callback: Dispatch) -> rustolia::play::EndermanAttackPlayerEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            if event.pose.chunk() != event.chunk.pos() {
                return None;
            }
            let (player, frame) =
                Frame::player(&live, event.player_uuid, &event.owner, event.chunk)?;
            if player != event.player {
                return None;
            }
            let mut data = vec![u8::from(event.default_cancelled)];
            data.extend(event.id.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                event.uuid,
                "minecraft:enderman",
                event.pose,
                event.health,
            )?;
            frame.event_reply(&live.players, callback, player, 110, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn escapes(callback: Dispatch) -> rustolia::play::EndermanEscapeEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            if event.pose.chunk() != event.chunk.pos() {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let reason = match event.reason {
                "RUNAWAY" => 0,
                "INDIRECT" => 1,
                "CRITICAL_HIT" => 2,
                "STARE" => 3,
                "DROWN" => 4,
                _ => return None,
            };
            let mut data = vec![reason];
            data.extend(event.id.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                event.uuid,
                "minecraft:enderman",
                event.pose,
                event.health,
            )?;
            frame.event_reply(&live.players, callback, -1, 111, data)
        };
        attempt().as_deref() == Some("allow")
    })
}
