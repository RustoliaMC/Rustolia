use super::{Frame, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{AnvilDamageEvents, GrindstoneEvent, GrindstoneEvents};
use std::sync::Arc;

pub(super) fn anvil(callback: Dispatch) -> AnvilDamageEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos)
            || !live.players.owns_entity(event.player)
            || i32::from(dimensions::code(live.players.dimension(event.player)?))
                != frame.dimension()
        {
            return None;
        }
        let mut data = Vec::new();
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        data.push(event.proposed);
        data.extend(event.repair_items.to_be_bytes());
        if let Some(name) = event.name {
            data.extend(i32::try_from(name.len()).ok()?.to_be_bytes());
            data.extend(name.into_bytes());
        } else {
            data.extend((-1_i32).to_be_bytes());
        }
        for item in &event.slots {
            rustolia::menu::write_stack(&mut data, &live.registry, item.as_ref()).ok()?;
        }
        let reply = frame.event_reply(&live.players, callback, event.player, 187, data)?;
        let state = reply.strip_prefix("damage ")?.parse().ok()?;
        (state <= 3).then_some(state)
    })
}

pub(super) fn grindstone(callback: Dispatch) -> GrindstoneEvents {
    Arc::new(move |event| {
        let original = event.xp;
        experience(callback, event).unwrap_or(original)
    })
}

fn experience(callback: Dispatch, event: GrindstoneEvent) -> Option<i32> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    if !frame.captures(event.pos) {
        return None;
    }
    let mut data = Vec::with_capacity(16);
    for axis in event.pos {
        data.extend(axis.to_be_bytes());
    }
    data.extend(event.xp.to_be_bytes());
    let reply = frame.event_reply(&live.players, callback, -1, 188, data)?;
    reply.strip_prefix("xp ")?.parse().ok()
}
