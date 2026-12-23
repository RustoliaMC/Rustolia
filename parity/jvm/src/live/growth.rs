//! StructureGrowEvent and BlockFertilizeEvent share one ordered list of
//! detached states. World reads during either event see the pre-edit chunks.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::ChunkIds;
use rustolia::play::{GrowthEvent, GrowthEvents};
use rustolia::region::ChunkPos;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

type Change = ([i32; 3], BlockState);
pub(crate) const MAX_CHANGES: usize = 2048;
pub(crate) const BLOCK_LIST: &str = "blocks ";
pub(crate) const BLOCK_ENTRY: usize = 28;
pub(crate) const MAX_INPUT: usize = 20 + MAX_CHANGES * 16;
pub(crate) const PACKED: &str = "packed ";

pub(crate) fn packed_limit(input: usize) -> usize {
    PACKED.len() + 7 * (input.saturating_sub(20) / 16)
}

pub(super) fn provider(callback: Dispatch) -> GrowthEvents {
    Arc::new(move |event| dispatch(event, callback))
}

fn feature_code(feature: Option<&str>) -> Option<i32> {
    Some(match feature {
        None => 0,
        Some("minecraft:oak" | "minecraft:oak_bees_005") => 1,
        Some("minecraft:fancy_oak" | "minecraft:fancy_oak_bees_005") => 2,
        Some("minecraft:birch" | "minecraft:birch_bees_005") => 3,
        Some("minecraft:spruce") => 4,
        Some("minecraft:mega_spruce") => 5,
        Some("minecraft:mega_pine") => 6,
        Some("minecraft:acacia") => 7,
        Some("minecraft:dark_oak") => 8,
        Some("minecraft:pale_oak_bonemeal") => 9,
        Some("minecraft:cherry" | "minecraft:cherry_bees_005") => 10,
        Some("minecraft:jungle_tree_no_vine") => 11,
        Some("minecraft:mega_jungle_tree") => 12,
        Some("minecraft:crimson_fungus_planted") => 13,
        Some("minecraft:warped_fungus_planted") => 14,
        Some("minecraft:huge_brown_mushroom") => 15,
        Some("minecraft:huge_red_mushroom") => 16,
        Some("minecraft:azalea_tree") => 17,
        Some("minecraft:red_poplar") => 18,
        Some("minecraft:orange_poplar") => 19,
        Some("minecraft:yellow_poplar") => 20,
        Some("minecraft:mangrove") => 21,
        Some("minecraft:tall_mangrove") => 22,
        _ => return None,
    })
}

fn dispatch(event: GrowthEvent, callback: Dispatch) -> Option<Vec<Change>> {
    let live = live_access()?;
    let len = event.changes.len();
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks.clone(),
    )?;
    if !(1..=MAX_CHANGES).contains(&len) || !frame.captures(event.pos) {
        return None;
    }
    let feature = feature_code(event.feature.as_deref())? | (i32::from(event.dispenser) << 7);
    let sender = match event.player {
        Some(_) if event.dispenser => return None,
        Some(uuid) => {
            let player = live.players.get(uuid)?;
            if player.is_retired() || !event.owner.owns(player.attached_chunk()?) {
                return None;
            }
            i32::try_from(player.id()).ok()?
        }
        None if feature != 0 => -1,
        None => return None,
    };
    let mut input = Vec::with_capacity(20 + len * 16);
    for value in event.pos.into_iter().chain([feature, len as i32]) {
        input.extend(value.to_be_bytes());
    }
    let mut positions = HashSet::with_capacity(len);
    for (pos, state) in &event.changes {
        if !frame.captures(*pos) || !positions.insert(*pos) {
            return None;
        }
        for coordinate in pos {
            input.extend(coordinate.to_be_bytes());
        }
        input.extend(live.registry.block_id(state)?.to_be_bytes());
    }

    let reply = frame.event_reply(&live.players, callback, sender, 34, input)?;
    if reply.starts_with(BLOCK_LIST) {
        return resolve_blocks(event.changes, &reply, MAX_CHANGES, |pos, id, original| {
            captures_block(&event.chunks, pos).then_some(())?;
            edit_state(&live, id, original)
        });
    }
    resolve(event.changes, &reply, |(pos, original), state| {
        let proposed = live.registry.block_id(&original)?;
        Some((pos, live.state_edit(state, proposed, original)?))
    })
}

pub(super) fn captures_block(
    chunks: &HashMap<ChunkPos, Arc<ChunkData>>,
    [x, y, z]: [i32; 3],
) -> bool {
    (-64..320).contains(&y)
        && chunks
            .get(&ChunkPos::new(x >> 4, z >> 4))
            .and_then(|chunk| chunk.block(x, y, z))
            .is_some()
}

pub(super) fn edit_state(
    live: &super::LiveAccess,
    id: u32,
    original: Option<BlockState>,
) -> Option<BlockState> {
    let original = original.unwrap_or_else(|| BlockState::new("minecraft:air"));
    let proposed = live.registry.block_id(&original)?;
    live.state_edit(id, proposed, original)
}

pub(super) fn resolve_blocks<T: Clone>(
    original: Vec<([i32; 3], T)>,
    reply: &str,
    limit: usize,
    edit: impl Fn([i32; 3], u32, Option<T>) -> Option<T>,
) -> Option<Vec<([i32; 3], T)>> {
    let hex = reply.strip_prefix(BLOCK_LIST)?;
    let (entries, remainder) = hex.as_bytes().as_chunks::<BLOCK_ENTRY>();
    if entries.len() > limit || !remainder.is_empty() {
        return None;
    }
    let originals: HashMap<_, _> = original.into_iter().collect();
    let read = |digits: &[u8]| {
        digits.iter().all(u8::is_ascii_hexdigit).then_some(())?;
        u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    };
    entries
        .iter()
        .map(|entry| {
            let pos = [
                read(&entry[..8])? as i32,
                i32::from(read(&entry[8..12])? as i16),
                read(&entry[12..20])? as i32,
            ];
            let state = edit(pos, read(&entry[20..])?, originals.get(&pos).cloned())?;
            Some((pos, state))
        })
        .collect()
}

fn decimal(text: &str) -> Option<u32> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn resolve<T>(changes: Vec<T>, reply: &str, edit: impl Fn(T, u32) -> Option<T>) -> Option<Vec<T>> {
    match reply {
        "allow" => return Some(changes),
        "cancel" => return None,
        _ => {}
    }
    // Each retained index consumes exactly one original coordinate. A
    // repeated, out-of-range or malformed entry invalidates the whole reply.
    let count = changes.len();
    let mut source: Vec<_> = changes.into_iter().map(Some).collect();
    let mut result = Vec::with_capacity(count);
    let mut retain = |index: usize, state| {
        result.push(edit(source.get_mut(index)?.take()?, state)?);
        Some(())
    };
    if let Some(hex) = reply.strip_prefix(PACKED) {
        let (entries, remainder) = hex.as_bytes().as_chunks::<7>();
        if entries.is_empty() || entries.len() > count || !remainder.is_empty() {
            return None;
        }
        for bytes in entries {
            if !bytes.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let word = u32::from_str_radix(std::str::from_utf8(bytes).ok()?, 16).ok()?;
            retain((word >> 16) as usize, word & 0xffff)?;
        }
    } else {
        let mut words = reply.split(' ');
        if words.next()? != "edit" {
            return None;
        }
        for word in words {
            let (index, state) = word.split_once(':')?;
            retain(decimal(index)? as usize, decimal(state)?)?;
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{exchange_bytes, rustolia_command_write};
    use std::fmt::Write;

    #[test]
    fn packed_growth_preserves_order_and_rejects_bad_edits() {
        extern "C" fn dispatch(_: i32, _: i32, _: i32) -> i32 {
            let mut reply = PACKED.to_owned();
            for index in (0..MAX_CHANGES).rev() {
                write!(reply, "{index:03x}{:04x}", index + 1).unwrap();
            }
            for bytes in reply.as_bytes().chunks(8) {
                let mut word = [0; 8];
                word[..bytes.len()].copy_from_slice(bytes);
                if rustolia_command_write(i64::from_be_bytes(word), bytes.len() as i32) != 0 {
                    return -1;
                }
            }
            // A second line after the large decision would turn it into a player message.
            i32::from(rustolia_command_write(0, 0) == 0 && rustolia_command_write(0, 0) != 0)
        }
        let run = |kind, len| exchange_bytes(dispatch, 1, kind, vec![0; len]);
        assert!(run(35, 32).is_none());
        assert!(run(34, MAX_INPUT - 16).is_none());
        let reply = run(34, MAX_INPUT).unwrap().pop().unwrap();
        assert_eq!(reply.len(), packed_limit(MAX_INPUT));
        let decode = |text: &str| {
            let source = (0..MAX_CHANGES).map(|i| (i, 0)).collect();
            resolve(source, text, |(i, _), state| Some((i, state)))
        };
        let result = decode(&reply).unwrap();
        assert!(
            result
                .iter()
                .copied()
                .eq((0..MAX_CHANGES).rev().map(|i| (i, i as u32 + 1)))
        );
        assert_eq!(
            decode("packed 7ff12340000005"),
            decode("edit 2047:4660 0:5")
        );
        for bad in [
            "packed ",
            "packed 001000",
            "packed 8000000",
            "packed 00+0105",
            "packed 0000zzz",
            "packed 00000010000002",
            "edit 1:2 1:3",
        ] {
            assert!(decode(bad).is_none(), "{bad}");
        }
    }
}

#[cfg(test)]
#[test]
fn coordinate_block_replies_preserve_order_and_validate_additions_and_replacements() {
    fn entry([x, y, z]: [i32; 3], state: u32) -> String {
        format!(
            "{:08x}{:04x}{:08x}{state:08x}",
            x as u32, y as u16, z as u32
        )
    }

    let original = [8, 64, 3];
    let removed = [10, 65, 3];
    let added = [-17, -32, -1];
    let decode = |reply: &str| {
        resolve_blocks(
            vec![(original, 4), (removed, 5)],
            reply,
            3,
            |pos, id, old| match (pos, old, id) {
                (pos, None, 6) if pos == added => Some(id),
                (pos, Some(4), 7) if pos == original => Some(id),
                _ => None,
            },
        )
    };
    let add = entry(added, 6);
    let edit = entry(original, 7);
    assert_eq!(
        decode(&format!("blocks {add}{edit}")),
        Some(vec![(added, 6), (original, 7)])
    );
    assert_eq!(decode("blocks "), Some(Vec::new()));
    assert_eq!(decode("cancel"), None);
    assert_eq!(
        decode(&format!("blocks {edit}{edit}")),
        Some(vec![(original, 7), (original, 7)])
    );
    assert_eq!(decode(&format!("blocks {edit}0")), None);
    assert_eq!(decode(&format!("blocks {}", entry([11, 64, 3], 6))), None);
    assert_eq!(decode(&format!("blocks {}", entry(added, u32::MAX))), None);
}
