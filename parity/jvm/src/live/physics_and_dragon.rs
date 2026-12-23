use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{BlockPhysicsEvents, DragonFireballEvents};
use std::sync::Arc;

const ACTION: i32 = 257;

pub(super) fn block_physics(callback: Dispatch) -> BlockPhysicsEvents {
    Arc::new(move |event| {
        let reply = (|| {
            let live = live_access()?;
            let dimension = live.world_index(&event.owner)?;
            let frame = Frame::in_world(&live, dimension, &event.owner, event.chunks)?;
            if !frame.captures(event.pos) {
                return None;
            }
            let mut data = vec![25, u8::try_from(dimension).ok()?];
            for coordinate in event.pos {
                data.extend(coordinate.to_be_bytes());
            }
            data.extend(event.state.to_be_bytes());
            data.extend(0i32.to_be_bytes());
            for coordinate in event.source {
                data.extend(coordinate.to_be_bytes());
            }
            frame.event_reply(&live.players, callback, -1, ACTION, data)
        })();
        reply.as_deref() != Some("cancel")
    })
}

pub(super) fn dragon_fireball(callback: Dispatch) -> DragonFireballEvents {
    Arc::new(move |event| {
        let reply = (|| {
            let live = live_access()?;
            let dimension = live.world_index(&event.owner)?;
            let frame = Frame::in_world(&live, dimension, &event.owner, event.chunks)?;
            let pos = event.fireball_pose.pos.map(|coord| coord.floor() as i32);
            if !frame.captures(pos) {
                return None;
            }
            let mut data = vec![29, u8::try_from(dimension).ok()?];
            for coordinate in pos {
                data.extend(coordinate.to_be_bytes());
            }
            data.extend(event.fireball_id.to_be_bytes());
            data.extend(event.dragon_id.to_be_bytes());
            data.extend(event.fireball_uuid);
            for value in event
                .fireball_pose
                .pos
                .into_iter()
                .chain(event.fireball_pose.motion)
            {
                data.extend(value.to_be_bytes());
            }
            for angle in event.fireball_pose.rotation {
                data.extend(angle.to_be_bytes());
            }
            super::animals::write_mob(
                &live,
                &mut data,
                event.dragon_uuid,
                "minecraft:ender_dragon",
                event.dragon_pose,
                event.dragon_health,
            )?;
            frame.event_reply(&live.players, callback, -1, ACTION, data)
        })();
        reply.as_deref() != Some("cancel")
    })
}
