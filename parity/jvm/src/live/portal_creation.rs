//! PortalShape and PortalForcer both dispatch PortalCreateEvent. The
//! destination owner has no entity reference in Canvas's asynchronous path.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::chunk_wire::ChunkIds;
use rustolia::play::{GrowthChange, PortalCreateEvent, PortalCreateEvents, PortalCreateReason};
use std::collections::HashSet;
use std::sync::Arc;

// A 21x21 interior plus the four rim strips (no corners).
pub(crate) const MAX_BLOCKS: usize = 21 * 21 + 4 * 21;
pub(crate) const MAX_INPUT: usize = 8 + 16 * MAX_BLOCKS;

pub(super) fn provider(callback: Dispatch) -> PortalCreateEvents {
    Arc::new(move |event| dispatch(event, callback))
}

fn dispatch(event: PortalCreateEvent, callback: Dispatch) -> Option<Vec<GrowthChange>> {
    use PortalCreateReason::{Fire, NetherPair};
    let count = event.blocks.len();
    if !(16..=MAX_BLOCKS).contains(&count) {
        return None;
    }
    let live = live_access()?;
    let dimension = i32::from(super::dimensions::code(event.dimension));
    let frame = Frame::in_world(&live, dimension, &event.owner, event.chunks.clone())?;
    let (reason, sender) = match (event.reason, event.player) {
        (Fire, Some(uuid)) => {
            let player = live.players.get(uuid)?;
            let id = i32::try_from(player.id()).ok()?;
            if player.is_retired()
                || live.players.dimension(id)? != event.dimension
                || !live.players.owns_entity(id)
            {
                return None;
            }
            (0_i32, id)
        }
        (Fire, None) => (0, -1),
        (NetherPair, None) if matches!(count, 20 | 36) => (1, -1),
        _ => return None,
    };
    let mut data = Vec::with_capacity(8 + 16 * count);
    data.extend(((dimension << 8) | reason).to_be_bytes());
    data.extend((count as i32).to_be_bytes());
    let mut positions = HashSet::with_capacity(count);
    for &(pos, ref state) in &event.blocks {
        if !frame.captures(pos) || !positions.insert(pos) {
            return None;
        }
        for coordinate in pos {
            data.extend(coordinate.to_be_bytes());
        }
        data.extend(live.registry.block_id(state)?.to_be_bytes());
    }
    let reply = frame.event_reply(&live.players, callback, sender, 78, data)?;
    match event.reason {
        Fire => (reply == "allow").then_some(event.blocks),
        NetherPair => {
            super::growth::resolve_blocks(event.blocks, &reply, MAX_BLOCKS, |pos, id, original| {
                super::growth::captures_block(&event.chunks, pos).then_some(())?;
                super::growth::edit_state(&live, id, original)
            })
        }
    }
}
