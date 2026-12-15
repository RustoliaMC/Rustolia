use super::{Frame, LiveAccess, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{CompostEvents, FlowerPotEvents};
use std::sync::Arc;

fn player(live: &LiveAccess, frame: &Frame, id: i32) -> bool {
    live.players.owns_entity(id)
        && live
            .players
            .dimension(id)
            .map(dimensions::code)
            .map(i32::from)
            == Some(frame.dimension())
}

pub(super) fn compost(callback: Dispatch) -> CompostEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut input = Vec::new();
        for value in event.pos {
            input.extend(value.to_be_bytes());
        }
        input.extend(event.layers.to_be_bytes());
        let sender = match event.actor {
            None => {
                input.push(0);
                -1
            }
            Some((id, None)) if player(&live, &frame, id) => {
                input.push(1);
                id
            }
            Some((id, Some(mob)))
                if mob.kind == "minecraft:villager" && event.owner.owns(mob.pose.chunk()) =>
            {
                input.push(2);
                input.extend(id.to_be_bytes());
                super::animals::write_mob(
                    &live, &mut input, mob.uuid, mob.kind, mob.pose, mob.health,
                )?;
                -1
            }
            _ => return None,
        };
        rustolia::menu::write_stack(&mut input, &live.registry, Some(&event.item)).ok()?;
        let response = frame.event_reply(&live.players, callback, sender, 183, input)?;
        response.strip_prefix("layers ")?.parse().ok()
    })
}

pub(super) fn pot(callback: Dispatch) -> FlowerPotEvents {
    Arc::new(move |event| {
        let Some(live) = live_access() else {
            return false;
        };
        let Some(frame) = Frame::local(&live, &event.owner, event.chunk) else {
            return false;
        };
        if !frame.captures(event.pos) || !player(&live, &frame, event.player) {
            return false;
        }
        let mut input = Vec::new();
        for value in event.pos {
            input.extend(value.to_be_bytes());
        }
        input.push(u8::from(event.placing));
        if rustolia::menu::write_stack(&mut input, &live.registry, Some(&event.stack)).is_err() {
            return false;
        }
        frame
            .event_reply(&live.players, callback, event.player, 184, input)
            .as_deref()
            == Some("allow")
    })
}

pub(super) fn harvest(callback: Dispatch) -> rustolia::play::HarvestEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let (sender, frame) = Frame::player(&live, event.player, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) || event.hand > 1 {
            return None;
        }
        let mut input = Vec::new();
        for value in event.pos {
            input.extend(value.to_be_bytes());
        }
        input.push(event.hand as u8);
        input.push(u8::try_from(event.drops.len()).ok()?);
        for item in &event.drops {
            rustolia::menu::write_stack(&mut input, &live.registry, Some(item)).ok()?;
        }
        let response = frame.event_reply(&live.players, callback, sender, 219, input)?;
        super::trial::item_edits(&live, event.drops, &response, 256)
    })
}
