//! No sender is attached to a StructuresLocateEvent. Console lookups can
//! originate in a world with no active chunks.
use super::{ChunkPos, Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{StructuresLocateEvent, StructuresLocateEvents, StructuresLocateReply};
use std::sync::Arc;

pub(super) fn structure_spawns(server: &rustolia::play::LocalServer, callback: Dispatch) {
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
