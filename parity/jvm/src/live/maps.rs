//! PlayerMapFilledEvent observes the full input before consumption and a
//! map already allocated by the native store. None leaves that map intact.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::menu;
use rustolia::play::MapFilledEvents;
use rustolia::player_data::Item;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> MapFilledEvents {
    Arc::new(move |uuid, original, created| {
        let live = live_access()?;
        let owner = live.world.scheduler();
        let player = live.players.get(uuid)?;
        if player.is_retired() || !owner.owns(player.attached_chunk()?) {
            return None;
        }
        let id = i32::try_from(player.id()).ok()?;
        let frame = Frame::multiple(&live, &owner, Default::default())?;
        let mut input = Vec::new();
        for stack in [&original, &created] {
            menu::write_stack(&mut input, &live.registry, Some(stack)).ok()?;
        }
        let reply = frame.event_reply(&live.players, callback, id, 36, input)?;
        let (count, encoded) = reply.strip_prefix("map ")?.split_once(' ')?;
        let (pairs, remainder) = encoded.as_bytes().as_chunks::<2>();
        if !count.bytes().all(|b| b.is_ascii_digit()) || !remainder.is_empty() {
            return None;
        }
        let mut item = Item::new("filled_map", count.parse().ok()?).ok()?;
        let patch = pairs
            .iter()
            .map(|&[hi, lo]| {
                Some(((hi as char).to_digit(16)? * 16 + (lo as char).to_digit(16)?) as u8)
            })
            .collect::<Option<Vec<_>>>()?;
        if !menu::read_patch(&patch, &live.registry, &mut item).ok()?
            || item.map_id()? != created.map_id()?
        {
            return None;
        }
        Some(item)
    })
}
