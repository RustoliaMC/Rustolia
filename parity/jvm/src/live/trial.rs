//! Trial chamber candidates and vault transitions are approved before publication.
use super::{Frame, animals, live_access};
use crate::commands::Dispatch;
use rustolia::play::{TrialSpawnEvents, VaultEvents};
use std::sync::Arc;

pub(super) fn spawn(callback: Dispatch) -> TrialSpawnEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let mob = event.mob;
            if !event.chunks.contains_key(&mob.pose.chunk()) {
                return None;
            }
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            if !frame.captures(event.pos) {
                return None;
            }
            let mut data = Vec::with_capacity(96);
            for axis in event.pos {
                data.extend(axis.to_be_bytes());
            }
            data.extend(event.entity.to_be_bytes());
            animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 161, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn vault(callback: Dispatch) -> VaultEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut data = vec![event.action];
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        let mut sender = -1;
        if let Some(id) = event.player {
            if !live.players.owns_entity(id)
                || i32::from(super::dimensions::code(live.players.dimension(id)?))
                    != frame.dimension()
            {
                return None;
            }
            sender = id;
        }
        match event.action {
            0 if event.from < 4 && event.to < 4 && event.items.is_empty() => {
                data.extend([event.from, event.to]);
            }
            1 | 2 => {
                if event.action == 1 {
                    if !event.loot_table.is_ascii() {
                        return None;
                    }
                    data.push(event.loot_table.len().try_into().ok()?);
                    data.extend(event.loot_table.as_bytes());
                    let world = live.dimension(frame.dimension())?;
                    let definition = world.plugin_loot_table_definition(&event.loot_table)
                        .map(|definition| definition.to_string())
                        .unwrap_or_default();
                    if definition.len() > 256 * 1024 - data.len() - 6 {
                        return None;
                    }
                    data.extend((definition.len() as u32).to_be_bytes());
                    data.extend(definition.as_bytes());
                } else if event.items.len() > 1 || event.player.is_some() {
                    return None;
                }
                data.extend(u16::try_from(event.items.len()).ok()?.to_be_bytes());
                for item in &event.items {
                    rustolia::menu::write_stack(&mut data, &live.registry, Some(item)).ok()?;
                }
            }
            _ => return None,
        }
        let reply = frame.event_reply(&live.players, callback, sender, 162, data)?;
        if event.action == 0 {
            return (reply == "allow").then_some(event.items);
        }
        item_edits(
            &live,
            event.items,
            &reply,
            if event.action == 2 { 1 } else { 256 },
        )
    })
}

pub(super) fn item_edits(
    live: &super::LiveAccess,
    items: Vec<rustolia::player_data::Item>,
    reply: &str,
    limit: usize,
) -> Option<Vec<rustolia::player_data::Item>> {
    if reply == "allow" {
        return Some(items);
    }
    let mut words = reply.split_ascii_whitespace();
    if words.next()? != "items" {
        return None;
    }
    let mut approved = Vec::new();
    for word in words {
        if approved.len() >= limit {
            return None;
        }
        if let Some(index) = word.strip_prefix('#') {
            let index = index.parse::<usize>().ok()?;
            approved.push(items.get(index)?.clone());
        } else {
            let mut stack = None;
            live.apply_item(&mut stack, word.parse().ok()?)?;
            approved.push(stack?);
        }
    }
    Some(approved)
}
