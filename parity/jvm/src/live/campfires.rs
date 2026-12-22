//! Campfire slots belong to the captured block entity. Start notifications
//! can edit only cook time. A cancelled cook leaves the finished slot intact.
use super::{Frame, LiveAccess, hoppers, live_access};
use crate::commands::Dispatch;
use rustolia::chunk::ChunkData;
use rustolia::play::{CampfireEvents, CampfireReply};
use std::sync::Arc;

pub(super) fn snapshot(
    live: &LiveAccess,
    data: &mut Vec<u8>,
    chunk: &ChunkData,
    pos: [i32; 3],
) -> Option<()> {
    let fire = chunk.campfire(pos, &live.registry).ok()?;
    for i in 0..4 {
        data.extend(fire.progress[i].to_be_bytes());
        data.extend(fire.total[i].to_be_bytes());
        data.push(u8::from(fire.stopped[i]));
    }
    hoppers::encode_slots(data, &live.registry, &fire.slots)
}

pub(super) fn provider(callback: Dispatch) -> CampfireEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk.clone())?;
            if !frame.captures(event.pos) || event.slot >= 4 {
                return None;
            }
            let mut data = Vec::new();
            for axis in event.pos {
                data.extend(axis.to_be_bytes());
            }
            data.push(event.slot as u8);
            data.push(u8::from(event.start));
            let recipe = match event.recipe {
                Some(key) => live.registry.id("minecraft:recipe", &key)?,
                None if !event.start => u32::MAX,
                None => return None,
            };
            data.extend(recipe.to_be_bytes());
            snapshot(&live, &mut data, &event.chunk, event.pos)?;
            rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.source)).ok()?;
            rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.result)).ok()?;
            let line = frame.event_reply(&live.players, callback, -1, 221, data)?;
            if event.start {
                Some(CampfireReply {
                    ticks: line.strip_prefix("ticks ")?.parse().ok()?,
                    result: Some(event.result.clone()),
                })
            } else {
                let replacement = live.item_change(line.strip_prefix("result ")?)?;
                Some(CampfireReply {
                    ticks: event.ticks,
                    result: replacement.unwrap_or_else(|| Some(event.result.clone())),
                })
            }
        };
        let reply = attempt();
        if event.start && reply.is_none() {
            Some(CampfireReply {
                ticks: event.ticks,
                result: Some(event.result),
            })
        } else {
            reply
        }
    })
}
