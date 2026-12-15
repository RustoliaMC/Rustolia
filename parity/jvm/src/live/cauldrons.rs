//! The event's block retains its old contents. Only the detached proposed
//! state is mutable until the owner validates and commits the exchange.
use super::{FRAME, Frame, ScopedFrame, live_access};
use crate::commands::{Dispatch, exchange_bytes};
use rustolia::chunk_wire::ChunkIds;
use rustolia::fluids::containers::Reason;
use rustolia::play::{CauldronEvents, CauldronSource};
use rustolia::region::ChunkPos;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> CauldronEvents {
    Arc::new(move |event, reason| {
        let live = live_access()?;
        let [x, _, z] = event.pos;
        let chunk = ChunkPos::new(x >> 4, z >> 4);
        if event.chunk.pos() != chunk
            || !event.owner.owns(chunk)
            || FRAME.with_borrow(Option::is_some)
        {
            return None;
        }
        let proposal = live.registry.block_id(&event.new)?;
        let mut input = Vec::with_capacity(17);
        for coord in event.pos {
            input.extend(coord.to_be_bytes());
        }
        input.extend(proposal.to_be_bytes());
        input.push(match reason {
            Reason::BucketFill => 0,
            Reason::BucketEmpty => 1,
            Reason::BottleFill => 2,
            Reason::BottleEmpty => 3,
            Reason::ArmorWash => 4,
            Reason::ShulkerWash => 5,
            Reason::NaturalFill => 6,
            Reason::Extinguish => 7,
            Reason::BannerWash => 8,
        });
        // Only player exchanges have a command sender. A mob carries its
        // identity separately so it cannot alias an online player's handle.
        let sender = match event.source {
            CauldronSource::Natural if reason == Reason::NaturalFill => -1,
            CauldronSource::Player(uuid) if reason != Reason::NaturalFill => {
                let player = live.players.get(uuid)?;
                if !event.owner.owns(player.chunk()) {
                    return None;
                }
                i32::try_from(player.id()).ok()?
            }
            CauldronSource::Item(item) if reason == Reason::Extinguish => {
                if !event.owner.owns(item.chunk()) {
                    return None;
                }
                input.extend((-1_i32).to_be_bytes());
                input.extend(item.fire_ticks().to_be_bytes());
                super::drops::encode(&mut input, &item, &live.registry)?;
                -1
            }
            CauldronSource::Vehicle(vehicle, fire) if reason == Reason::Extinguish => {
                if !event.owner.owns(vehicle.pose.chunk()) || fire <= 0 {
                    return None;
                }
                input.extend((-2_i32).to_be_bytes());
                input.extend(i32::from(fire).to_be_bytes());
                super::boats::encode(&mut input, &live, *vehicle)?;
                -1
            }
            CauldronSource::Mob {
                id,
                uuid,
                kind,
                pos,
            } if reason == Reason::Extinguish => {
                let chunk = ChunkPos::new(pos[0].floor() as i32 >> 4, pos[2].floor() as i32 >> 4);
                if !event.owner.owns(chunk) {
                    return None;
                }
                input.extend(id.to_be_bytes());
                input.extend(uuid);
                input.extend(
                    live.registry
                        .id("minecraft:entity_type", kind)?
                        .to_be_bytes(),
                );
                for coordinate in pos {
                    input.extend(coordinate.to_be_bytes());
                }
                -1
            }
            _ => return None,
        };
        FRAME.set(Some(Frame::local(&live, &event.owner, event.chunk)?));
        let _frame = ScopedFrame;
        let reply = exchange_bytes(callback, sender, 31, input)?.pop()?;
        live.state_reply(&reply, proposal, event.new)
    })
}
