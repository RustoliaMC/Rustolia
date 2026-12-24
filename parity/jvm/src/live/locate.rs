//! No sender is attached to a StructuresLocateEvent. Console lookups can
//! originate in a world with no active chunks.
use super::{ChunkPos, Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{StructuresLocateEvent, StructuresLocateEvents, StructuresLocateReply};
use std::sync::Arc;

pub(super) fn structure_events(server: &rustolia::play::LocalServer, callback: Dispatch) {
    for &dimension in server.dimensions() {
        let Some(world) = server.dimension_access(dimension) else {
            continue;
        };
        world.set_structure_spawn_events(Arc::new(move |event| {
            let mut payload = vec![super::dimensions::code(dimension)];
            for value in [event.source.x, event.source.z]
                .into_iter()
                .chain(event.bounds)
            {
                payload.extend(value.to_be_bytes());
            }
            payload.extend(event.structure.bytes());
            crate::commands::exchange_bytes(callback, -1, 267, payload)
                .is_none_or(|reply| reply != ["cancel"])
        }));
        world.set_structure_placement_events(placement_events(
            super::dimensions::code(dimension),
            callback,
        ));
    }
}

pub(super) fn provider(callback: Dispatch) -> StructuresLocateEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let owner = &event.owner;
        let center = ChunkPos::new(event.origin[0] >> 4, event.origin[2] >> 4);
        if !owner.owns(center) && !owner.owns_global() {
            return None;
        }
        let chunks = event
            .chunk
            .into_iter()
            .map(|chunk| (center, chunk))
            .collect();
        let frame = Frame::in_world(&live, live.world_index(owner)?, owner, chunks)?;
        let mut data = Vec::new();
        // Preserve the existing nonnegative /locate payload. Its one's
        // complement signals a search for an unclaimed cartographer start.
        let radius = if event.find_unexplored {
            !event.radius
        } else {
            event.radius
        };
        for value in event.origin.into_iter().chain([radius]) {
            data.extend(value.to_be_bytes());
        }
        data.extend(event.structures.join(" ").bytes());
        let reply = frame.event_reply(&live.players, callback, -1, 117, data)?;
        let mut fields = reply.split(' ');
        match fields.next()? {
            "result" => {
                let structure = StructuresLocateEvent::structure(fields.next()?)?;
                let mut pos = [0; 3];
                for coordinate in &mut pos {
                    *coordinate = fields.next()?.parse().ok()?;
                }
                fields
                    .next()
                    .is_none()
                    .then_some(StructuresLocateReply::Result { structure, pos })
            }
            "search" => {
                let radius = fields.next()?.parse().ok()?;
                let structures = fields
                    .map(StructuresLocateEvent::structure)
                    .collect::<Option<Vec<_>>>()?;
                Some(StructuresLocateReply::Search { structures, radius })
            }
            _ => None,
        }
    })
}

use rustolia::nbt::{self, Compound, Tag};
use rustolia::terrain::structure::{StructureBlockEdit, StructureRegion, StructureTransformer};

fn placement_events(
    dimension: u8,
    callback: Dispatch,
) -> rustolia::terrain::structure::StructurePlacementEvents {
    Arc::new(move |placement| {
        let mut payload = vec![0, dimension, u8::from(placement.command)];
        for value in [placement.chunk.x, placement.chunk.z]
            .into_iter()
            .chain(placement.bounds)
        {
            payload.extend(value.to_be_bytes());
        }
        payload.extend(placement.structure.bytes());
        let reply = crate::commands::exchange_bytes(callback, -1, 280, payload)?;
        let [reply] = reply.as_slice() else {
            return None;
        };
        let (id, flags) = reply.split_once(' ')?;
        Some(Box::new(PlacementBridge {
            callback,
            id: id.parse().ok()?,
            flags: flags.parse().ok()?,
        }))
    })
}

struct PlacementBridge {
    callback: Dispatch,
    id: i32,
    flags: u8,
}

impl PlacementBridge {
    fn exchange(&self, op: u8, data: impl IntoIterator<Item = u8>) -> Option<String> {
        let mut payload = vec![op];
        payload.extend(self.id.to_be_bytes());
        payload.extend(data);
        crate::commands::exchange_bytes(self.callback, -1, 280, payload)?.pop()
    }

    fn apply_edits<'a>(region: &StructureRegion<'_>, reply: &'a str) -> &'a str {
        let Some((result, edits)) = reply.split_once('|') else {
            return reply;
        };
        let Some(bytes) = crate::commands::decode_hex_bounded(edits, 128 * 1024) else {
            return result;
        };
        if let Ok(Tag::Compound(mut tag)) = nbt::read_network(&bytes, nbt::Limits::default())
            && let Some(Tag::List(writes)) = tag.remove("blocks")
        {
            for write in writes {
                if let Tag::Compound(mut write) = write
                    && let Some(Tag::IntArray(pos)) = write.remove("pos")
                    && let Ok(pos) = pos.try_into()
                    && let Some(Tag::Int(state)) = write.remove("state")
                    && let Ok(state) = u32::try_from(state)
                {
                    let data = match write.remove("data") {
                        Some(Tag::Compound(data)) => Some(data),
                        _ => None,
                    };
                    region.set_block(StructureBlockEdit { pos, state, data });
                }
            }
        }
        result
    }
}

impl Drop for PlacementBridge {
    fn drop(&mut self) {
        self.exchange(3, []);
    }
}

impl StructureTransformer for PlacementBridge {
    fn block(&mut self, region: &StructureRegion<'_>, pos: [i32; 3], state: u32) -> u32 {
        self.block_with_data(region, pos, state, &mut None)
    }

    fn block_with_data(
        &mut self,
        region: &StructureRegion<'_>,
        pos: [i32; 3],
        state: u32,
        data: &mut Option<Compound>,
    ) -> u32 {
        if self.flags & 1 == 0 {
            return state;
        }
        let bytes = pos
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .chain(state.to_be_bytes());
        let tag = data
            .as_ref()
            .and_then(|tag| nbt::write_network(&Tag::Compound(tag.clone())).ok());
        let Some(reply) = region.with_bridge(|| self.exchange(1, bytes.chain(tag.into_iter().flatten()))) else {
            return state;
        };
        let reply = Self::apply_edits(region, &reply);
        let (raw, edit) = reply.split_once(' ').unwrap_or((reply, ""));
        let Ok(raw) = raw.parse() else { return state };
        if edit == "-" {
            *data = None;
        } else if let Some(bytes) = crate::commands::decode_hex_bounded(edit, 128 * 1024)
            && let Ok(Tag::Compound(replacement)) = nbt::read_network(&bytes, nbt::Limits::default())
        {
            *data = Some(replacement);
        }
        raw
    }

    fn entity(&mut self, region: &StructureRegion<'_>, entity: &mut Compound) -> bool {
        if self.flags & 2 == 0 {
            return true;
        }
        let Ok(bytes) = nbt::write_network(&Tag::Compound(entity.clone())) else {
            return true;
        };
        let Some(reply) = region.with_bridge(|| self.exchange(2, bytes)) else {
            return true;
        };
        let reply = Self::apply_edits(region, &reply);
        if reply == "cancel" {
            return false;
        }
        if let Some(bytes) = crate::commands::decode_hex_bounded(reply, 256 * 1024)
            && let Ok(Tag::Compound(replacement)) =
                nbt::read_network(&bytes, nbt::Limits::default())
        {
            *entity = replacement;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{rustolia_command_read, rustolia_command_write};
    use rustolia::terrain::structure::StructurePlacement;

    thread_local! {
        static CALLS: std::cell::RefCell<Vec<Vec<u8>>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    extern "C" fn exchange(_: i32, action: i32, length: i32) -> i32 {
        if action != 280 {
            return 0;
        }
        let mut bytes = Vec::new();
        for offset in (0..length).step_by(8) {
            bytes.extend(rustolia_command_read(offset).to_be_bytes());
        }
        bytes.truncate(length as usize);
        let open = bytes.first() == Some(&0);
        CALLS.with_borrow_mut(|calls| calls.push(bytes));
        if open {
            rustolia_command_write(i64::from_be_bytes(*b"17 3\0\0\0\0"), 4);
        }
        rustolia_command_write(0, 0);
        1
    }

    #[test]
    fn structure_placement_bridge_uses_destination_clip_and_releases_transformers() {
        let hook = placement_events(2, exchange);
        let chunk = ChunkPos::new(-1, 4);
        let bounds = [-16, 1, 64, -1, 255, 79];
        let bridge = hook(StructurePlacement {
            structure: "minecraft:fortress",
            start: ChunkPos::new(-3, 7),
            chunk,
            bounds,
            command: false,
        })
        .unwrap();
        drop(bridge);
        let mut expected = vec![0, 2, 0];
        for value in [chunk.x, chunk.z].into_iter().chain(bounds) {
            expected.extend(value.to_be_bytes());
        }
        expected.extend_from_slice(b"minecraft:fortress");
        CALLS.with_borrow_mut(|calls| {
            assert_eq!(std::mem::take(calls), [expected, vec![3, 0, 0, 0, 17]]);
        });
    }
}
