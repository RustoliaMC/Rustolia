//! Copper golem target validation must not materialize unopened chest loot.
use super::{Frame, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::CopperSortEvents;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> CopperSortEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let mob = event.mob;
            if mob.kind != "minecraft:copper_golem" || !event.owner.owns(mob.pose.chunk()) {
                return None;
            }
            let mut chunks = std::collections::HashMap::new();
            chunks.insert(event.chunk.pos(), event.chunk);
            if let Some(chunk) = event.partner_chunk {
                chunks.entry(chunk.pos()).or_insert(chunk);
            }
            let frame =
                Frame::in_world(&live, live.world_index(&event.owner)?, &event.owner, chunks)?;
            if !frame.captures(event.pos) {
                return None;
            }
            let mut data = vec![u8::from(event.validate)];
            data.extend(event.entity.to_be_bytes());
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            rustolia::menu::write_stack(&mut data, &live.registry, event.held.as_ref()).ok()?;
            if !event.validate {
                let count = if event.partner.is_some() { 54 } else { 27 };
                if event.held.is_none() || event.slots.len() != count {
                    return None;
                }
                data.push(count as u8);
                data.push(u8::from(event.partner.is_some()));
            }
            data.extend(event.pos.into_iter().flat_map(i32::to_be_bytes));
            if !event.validate {
                if let Some(partner) = event.partner {
                    if !frame.captures(partner) {
                        return None;
                    }
                    data.extend(partner.into_iter().flat_map(i32::to_be_bytes));
                }
                for item in &event.slots {
                    rustolia::menu::write_stack(&mut data, &live.registry, item.as_ref()).ok()?;
                }
            }
            frame.event_reply(&live.players, callback, -1, 250, data)
        };
        match attempt().as_deref() {
            Some("default") => None,
            Some("allow") => Some(true),
            _ => Some(false),
        }
    })
}
