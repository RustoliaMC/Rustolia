use super::{Frame, hoppers, live_access};
use crate::commands::Dispatch;
use rustolia::play::CrafterEvents;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> CrafterEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut input = Vec::new();
        for axis in event.pos {
            input.extend(axis.to_be_bytes());
        }
        let recipe = live.registry.id("minecraft:recipe", &event.recipe)?;
        input.extend(recipe.to_be_bytes());
        hoppers::encode_crafter(
            &mut input,
            &live.registry,
            &event.crafter,
            &event.crafter.slots,
        )?;
        rustolia::menu::write_stack(&mut input, &live.registry, Some(&event.result)).ok()?;
        let reply = frame.event_reply(&live.players, callback, -1, 186, input)?;
        let mut output = Some(event.result);
        live.apply_item(&mut output, reply.strip_prefix("result ")?.parse().ok()?)?;
        output
    })
}
