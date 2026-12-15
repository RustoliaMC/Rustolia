use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{PistonEvent, PistonEvents};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> PistonEvents {
    Arc::new(move |event| dispatch(event, callback).as_deref() == Some("allow"))
}

fn dispatch(event: PistonEvent, callback: Dispatch) -> Option<String> {
    if event.direction > 5 || event.blocks.len() > 24 {
        return None;
    }
    let live = live_access()?;
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks,
    )?;
    let mut bytes = vec![u8::from(event.extending), event.direction as u8];
    for pos in std::iter::once(event.pos).chain(event.blocks) {
        if !frame.captures(pos) {
            return None;
        }
        for axis in pos {
            bytes.extend(axis.to_be_bytes());
        }
    }
    frame.event_reply(&live.players, callback, -1, 152, bytes)
}

pub(super) fn breaking(callback: Dispatch) -> rustolia::play::PistonBreakEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::in_world(
            &live,
            live.world_index(&event.owner)?,
            &event.owner,
            event.chunks,
        )?;
        let mut bytes = Vec::new();
        for pos in [event.pos, event.piston] {
            if !frame.captures(pos) {
                return None;
            }
            for value in pos {
                bytes.extend(value.to_be_bytes());
            }
        }
        bytes.extend(event.experience.to_be_bytes());
        bytes.extend(u16::try_from(event.drops.len()).ok()?.to_be_bytes());
        for item in &event.drops {
            rustolia::menu::write_stack(&mut bytes, &live.registry, Some(item)).ok()?;
        }
        let reply = frame.event_reply(&live.players, callback, -1, 230, bytes)?;
        let (xp, items) = reply.split_once(' ')?;
        let approved = super::trial::item_edits(&live, event.drops, items, 256)?;
        Some((approved, xp.parse().ok()?))
    })
}
