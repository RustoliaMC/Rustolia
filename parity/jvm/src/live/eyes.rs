//! Eye insertion captures the frame first, then the changed interior.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::chunk_wire::ChunkIds;
use rustolia::play::{BlockMultiPlaceEvent, BlockMultiPlaceEvents};
use rustolia::region::ChunkPos;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> BlockMultiPlaceEvents {
    Arc::new(move |event| dispatch(event, callback).as_deref() == Some("allow"))
}

fn dispatch(event: BlockMultiPlaceEvent, callback: Dispatch) -> Option<String> {
    let live = live_access()?;
    let player = live.players.get(event.uuid)?;
    let sender = i32::try_from(player.id()).ok()?;
    let world = i32::from(super::dimensions::code(live.players.dimension(sender)?));
    let mut frame = Frame::in_world(&live, world, &event.owner, event.chunks)?;
    if !live.players.owns_entity(sender)
        || !(2..=10).contains(&event.blocks.len())
        || event.place.item.id != "minecraft:ender_eye"
        || event.place.hand > 1
        || event.blocks.first()?.0 != event.place.against
    {
        return None;
    }
    let mut input = vec![event.place.hand as u8, event.blocks.len() as u8];
    for (pos, old, new) in event.blocks {
        let [x, y, z] = pos;
        if frame.chunk(ChunkPos::new(x >> 4, z >> 4))?.block(x, y, z)? != &old
            || frame.preview.iter().any(|&(at, _)| at == pos)
        {
            return None;
        }
        for coord in pos {
            input.extend(coord.to_be_bytes());
        }
        input.extend(live.registry.block_id(&old)?.to_be_bytes());
        frame
            .preview
            .push((pos, i32::try_from(live.registry.block_id(&new)?).ok()?));
    }
    rustolia::menu::write_stack(&mut input, &live.registry, Some(&event.place.item)).ok()?;
    frame.event_reply(&live.players, callback, sender, 85, input)
}
