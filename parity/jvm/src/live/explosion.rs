//! Explosion callbacks can return indices or a replacement list of world coordinates.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::BlockExplodeEvents;
use std::collections::HashSet;
use std::sync::Arc;

pub(super) const MAX_BLOCKS: usize = 2048;
pub(crate) const MAX_INPUT: usize = 20 + MAX_BLOCKS * 12;
// TNT and fireball lists are bounded by resident terrain and the signed
// length field in the bridge. Leave room for the largest actor header.
pub(crate) const MAX_ENTITY_BLOCKS: usize = (i32::MAX as usize - 256 - 7) / 12;
pub(crate) const MAX_ENTITY_INPUT: usize = 256 + MAX_ENTITY_BLOCKS * 12;

// A coordinate reply has a five-byte tag, eight yield digits, and three
// signed 32-bit axes per entry. Allow one extra bounded batch of additions.
pub(crate) fn reply_limit(input: usize) -> usize {
    (input / 12 + MAX_BLOCKS)
        .saturating_mul(24)
        .saturating_add(13)
        .min(i32::MAX as usize)
}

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
    if reply == "allow" {
        return Some((original, chance));
    }
    let (kind, data) = reply.split_once(' ')?;
    let (bits, entries) = data.split_at_checked(8)?;
    if !data.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let chance = f32::from_bits(u32::from_str_radix(bits, 16).ok()?);
    let (width, limit) = match kind {
        "edit" => (if count > MAX_BLOCKS { 8 } else { 3 }, count),
        "list" => (24, count + MAX_BLOCKS),
        _ => return None,
    };
    if !(0.0..=1.0).contains(&chance)
        || entries.len() / width > limit
        || !entries.len().is_multiple_of(width)
    {
        return None;
    }
    let mut blocks = Vec::with_capacity(entries.len() / width);
    let mut unique = HashSet::with_capacity(blocks.capacity());
    for raw in entries.as_bytes().chunks_exact(width) {
        let raw = std::str::from_utf8(raw).ok()?;
        let pos = if kind == "list" {
            let axis = |s| u32::from_str_radix(s, 16).ok().map(|v| v as i32);
            [axis(&raw[..8])?, axis(&raw[8..16])?, axis(&raw[16..])?]
        } else {
            *original.get(usize::from_str_radix(raw, 16).ok()?)?
        };
        if !unique.insert(pos) {
            return None;
        }
        blocks.push(pos);
    }
    Some((blocks, chance))
}

#[test]
fn large_entity_explosion_edits_preserve_order_and_yield() {
    let blocks: Vec<_> = (0..9000).map(|x| [x, 60, 0]).collect();
    let edit = format!("edit {:08x}{:08x}{:08x}", 0.25f32.to_bits(), 8999, 2048);
    assert_eq!(
        decision(edit, blocks.clone(), 1.),
        Some((vec![blocks[8999], blocks[2048]], 0.25))
    );
    let duplicate = format!("edit {:08x}{:08x}{:08x}", 0.25f32.to_bits(), 8999, 8999);
    assert!(decision(duplicate, blocks, 1.).is_none());
}

#[test]
fn large_entity_explosion_callback_preserves_a_full_reordered_list() {
    const COUNT: usize = 22_000;
    extern "C" fn reorder(id: i32, action: i32, len: i32) -> i32 {
        use crate::commands::rustolia_command_write;
        use std::fmt::Write;
        if (id, action, len) != (-1, 231, (256 + 12 * COUNT) as i32) {
            return 0;
        }
        let mut edit = format!("edit {:08x}", 0.25f32.to_bits());
        for index in (0..COUNT).rev() {
            write!(edit, "{index:08x}").unwrap();
        }
        for bytes in edit.as_bytes().chunks(8) {
            let mut word = [0; 8];
            word[..bytes.len()].copy_from_slice(bytes);
            if rustolia_command_write(i64::from_be_bytes(word), bytes.len() as i32) != 0 {
                return 0;
            }
        }
        i32::from(rustolia_command_write(0, 0) == 0)
    }

    let input = vec![0; 256 + 12 * COUNT];
    let mut reply = crate::commands::exchange_bytes(reorder, -1, 231, input).unwrap();
    let blocks: Vec<_> = (0..COUNT as i32).map(|x| [x, 60, 0]).collect();
    let expected = blocks.iter().rev().copied().collect();
    assert_eq!(
        decision(reply.pop().unwrap(), blocks, 1.),
        Some((expected, 0.25))
    );
}

#[test]
fn coordinate_reply_replaces_and_extends_the_blast_in_listener_order() {
    let original = vec![[1, 64, 2], [3, 64, 4]];
    let added = "ffffffef00000041fffffffe";
    let kept = "000000030000004000000004";
    let extra = "00000008ffffffff00000001";
    let edit = format!("list 3e800000{added}{kept}{extra}");
    assert_eq!(
        decision(edit, original.clone(), 1.),
        Some((vec![[-17, 65, -2], [3, 64, 4], [8, -1, 1]], 0.25))
    );
    assert_eq!(
        decision(format!("list 3f800000{added}"), vec![], 0.),
        Some((vec![[-17, 65, -2]], 1.))
    );
    for invalid in [
        format!("list 3f800000{added}{added}"),
        format!("list 3f800000{added}0"),
        format!("list 7fc00000{added}"),
        format!("list 3f800000{added}{}", "x".repeat(24)),
    ] {
        assert!(decision(invalid, original.clone(), 1.).is_none());
    }
}

#[test]
fn block_explosion_bridge_accepts_coordinate_replies_larger_than_the_input() {
    extern "C" fn expand(_: i32, _: i32, _: i32) -> i32 {
        use crate::commands::rustolia_command_write;
        use std::fmt::Write;
        let mut edit = String::from("list 3f000000");
        for x in 0..MAX_BLOCKS {
            write!(edit, "{x:08x}0000004000000000").unwrap();
        }
        for bytes in edit.as_bytes().chunks(8) {
            let mut word = [0; 8];
            word[..bytes.len()].copy_from_slice(bytes);
            if rustolia_command_write(i64::from_be_bytes(word), bytes.len() as i32) != 0 {
                return 0;
            }
        }
        i32::from(rustolia_command_write(0, 0) == 0)
    }

    let mut reply = crate::commands::exchange_bytes(expand, -1, 84, vec![0; 20]).unwrap();
    let (blocks, chance) = decision(reply.pop().unwrap(), vec![], 1.).unwrap();
    assert_eq!(blocks.len(), MAX_BLOCKS);
    assert_eq!(blocks[MAX_BLOCKS - 1], [2047, 64, 0]);
    assert_eq!(chance, 0.5);
}
