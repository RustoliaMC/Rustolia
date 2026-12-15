//! Hanging placement and breakage surround edits to a single held stack.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{ItemFrameAction, ItemFrameEvents};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> ItemFrameEvents {
    Arc::new(move |mut event| {
        let live = live_access()?;
        let (sender, mut frame) =
            Frame::player(&live, event.uuid, &event.owner, event.chunk.clone())?;
        if sender != event.player
            || !frame.captures(event.pos)
            || event.face > 5
            || event.rotation > 7
            || event.hand > 1
            || !event.damage.is_finite()
        {
            return None;
        }
        if let Some(other) = event.support_chunk {
            if other.pos() == event.chunk.pos() {
                return None;
            }
            frame = Frame::in_world(
                &live,
                frame.dimension(),
                &event.owner,
                [(event.chunk.pos(), event.chunk), (other.pos(), other)].into(),
            )?;
        }
        let action = match event.action {
            ItemFrameAction::Place => 0,
            ItemFrameAction::Add => 1,
            ItemFrameAction::Remove => 2,
            ItemFrameAction::Rotate => 3,
            ItemFrameAction::Break => 4,
        };
        let mut data = vec![
            action,
            event.face,
            u8::from(event.glow),
            event.rotation,
            event.hand as u8,
        ];
        data.extend(event.entity.to_be_bytes());
        data.extend(event.frame_uuid);
        for coordinate in event.pos {
            data.extend(coordinate.to_be_bytes());
        }
        data.extend(event.damage.to_be_bytes());
        rustolia::menu::write_stack(&mut data, &live.registry, event.item.as_ref()).ok()?;
        let reply = frame.event_reply(&live.players, callback, sender, 105, data)?;
        if matches!(
            event.action,
            ItemFrameAction::Place | ItemFrameAction::Break
        ) {
            return (reply == "allow").then_some(event.item);
        }
        live.apply_item(&mut event.item, reply.strip_prefix("item ")?.parse().ok()?)?;
        // ItemFrame.setItem always copies a single unit.
        if let Some(stack) = event.item.as_mut() {
            stack.count = 1;
        }
        Some(event.item)
    })
}
