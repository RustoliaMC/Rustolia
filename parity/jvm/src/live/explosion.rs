//! Only previously selected nonair cells can survive the owner's blast callback.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::BlockExplodeEvents;
use std::collections::HashSet;
use std::sync::Arc;

pub(super) const MAX_BLOCKS: usize = 2048;
pub(crate) const MAX_INPUT: usize = 20 + MAX_BLOCKS * 12;

pub(super) fn provider(callback: Dispatch) -> BlockExplodeEvents {
    Arc::new(move |event| {
        let count = event.blocks.len();
        if count > MAX_BLOCKS {
            return None;
        }
        let live = live_access()?;
        let world = i32::from(super::dimensions::code(event.dimension));
        let frame = Frame::in_world(&live, world, &event.owner, event.chunks)?;
        let mut input = Vec::with_capacity(20 + 12 * count);
        input.extend(
            ((world << 2) | (i32::from(event.origin_removed) << 1) | i32::from(event.decay))
                .to_be_bytes(),
        );
        input.extend(event.prior.to_be_bytes());
        if !frame.captures(event.pos) {
            return None;
        }
        for coord in event.pos {
            input.extend(coord.to_be_bytes());
        }
        let mut unique = HashSet::with_capacity(count);
        for pos in event.blocks.iter().copied() {
            if !frame.captures(pos) || !unique.insert(pos) {
                return None;
            }
            for coord in pos {
                input.extend(coord.to_be_bytes());
            }
        }
        let reply = frame.event_reply(&live.players, callback, -1, 84, input)?;
        decision(reply, event.blocks, if event.decay { 0.2 } else { 1.0 })
    })
}

pub(super) fn decision(
    reply: String,
    original: Vec<[i32; 3]>,
    chance: f32,
) -> Option<(Vec<[i32; 3]>, f32)> {
    let count = original.len();
    let mut unique = HashSet::with_capacity(count);
    if reply == "allow" {
        return Some((original, chance));
    }
    let (bits, indices) = reply.strip_prefix("edit ")?.split_at_checked(8)?;
    let chance = f32::from_bits(u32::from_str_radix(bits, 16).ok()?);
    if !(0.0..=1.0).contains(&chance)
        || indices.len() > 3 * count
        || !indices.len().is_multiple_of(3)
        || !indices.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    let mut blocks = Vec::with_capacity(indices.len() / 3);
    for raw in indices.as_bytes().as_chunks::<3>().0 {
        let index = usize::from_str_radix(std::str::from_utf8(raw).ok()?, 16).ok()?;
        let pos = *original.get(index)?;
        if !unique.insert(pos) {
            return None;
        }
        blocks.push(pos);
    }
    Some((blocks, chance))
}
