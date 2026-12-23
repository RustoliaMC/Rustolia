//! PlayerMapFilledEvent observes the full input before consumption and a
//! map already allocated by the native store. None leaves that map intact.
use super::{Frame, LiveAccess, live_access};
use crate::commands::Dispatch;
use rustolia::menu;
use rustolia::play::MapFilledEvents;
use rustolia::player_data::Item;
use rustolia::{level::BuiltinDimension, maps::{InitializeMap, PluginMapCursor, PluginMapRender, RenderMap}};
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

pub(crate) fn map_snapshot(
    live: &LiveAccess,
    id: i32,
    visit: extern "C" fn(i32, i32, i64),
) -> Option<i32> {
    let Some(map) = live.world.map_store()?.get_for_plugin(id).ok()? else {
        return Some(0);
    };
    let mut bytes = map.x.to_be_bytes().to_vec();
    bytes.extend(map.z.to_be_bytes());
    bytes.push(map.scale);
    bytes.push(u8::from(map.tracking) | (u8::from(map.unlimited) << 1) | (u8::from(map.locked) << 2));
    bytes.extend(map.dimension.as_bytes());
    crate::api_bridge::visit_bytes(&bytes, visit)
}

pub(crate) fn map_operation(live: &LiveAccess, op: i32, input: &str) -> Option<i32> {
    let store = live.world.map_store()?;
    let mut words = input.split_ascii_whitespace();
    let id = words.next()?.parse::<i32>().ok()?;
    if op == 11 {
        let enabled = match words.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        (words.next().is_none()).then(|| store.set_plugin_renderer(id, enabled))?;
        return Some(1);
    }
    let center = [words.next()?.parse().ok()?, words.next()?.parse().ok()?];
    let scale = words.next()?.parse::<u8>().ok()?;
    let flags = words.next()?.parse::<u8>().ok()?;
    if scale > 4 || flags > 7 {
        return None;
    }
    let tracking = flags & 1 != 0;
    let unlimited = flags & 2 != 0;
    match op {
        9 => {
            if words.next().is_some() {
                return None;
            }
            let dimension = live.dimension(id)?.dimension_key()?;
            store.create_configured(center, &dimension, scale, tracking, unlimited).ok()
        }
        10 => {
            let dimension = rustolia::data_core::Identifier::parse(words.next()?).ok()?.to_string();
            if words.next().is_some() {
                return None;
            }
            store.edit_metadata(id, |map| {
                [map.x, map.z] = center;
                map.scale = scale;
                map.tracking = tracking;
                map.unlimited = unlimited;
                map.locked = flags & 4 != 0;
                map.dimension = dimension;
            }).ok().map(i32::from)
        }
        _ => None,
    }
}

pub(super) fn initialize(callback: Dispatch) -> InitializeMap {
    Arc::new(move |id, dimension| {
        let Some(live) = live_access() else { return };
        let dimension = (0..3).find(|&index| {
            live.dimension(index).and_then(|world| world.dimension_key()).as_deref() == Some(dimension)
        }).map_or_else(|| super::dimensions::code(live.world.dimension()), |index| index as u8);
        let mut data = vec![2, dimension];
        data.extend(id.to_be_bytes());
        crate::commands::exchange_bytes(callback, -1, 265, data);
    })
}

pub(super) fn render(callback: Dispatch) -> RenderMap {
    Arc::new(move |dimension: BuiltinDimension, player, id, map| {
        let mut input = vec![6, super::dimensions::code(dimension)];
        input.extend(id.to_be_bytes());
        input.extend(&map.colors);
        let mut reply = crate::commands::exchange_bytes(callback, player, 265, input)?;
        let reply = reply.pop()?;
        let mut fields = reply.strip_prefix("map ")?.split_ascii_whitespace();
        let include_native = fields.next()? == "1";
        let colors = crate::commands::decode_hex_bounded(fields.next()?, 128 * 128)?;
        if colors.len() != 128 * 128 {
            return None;
        }
        let mut cursors = Vec::new();
        for _ in 0..fields.next()?.parse::<u16>().ok()?.min(256) {
            let kind = fields.next()?.to_owned();
            let x = fields.next()?.parse().ok()?;
            let y = fields.next()?.parse().ok()?;
            let rotation = fields.next()?.parse::<u8>().ok()? & 15;
            let caption = match fields.next()? {
                "-" => None,
                encoded => {
                    let bytes = crate::commands::decode_hex_bounded(encoded, 4096)?;
                    Some(String::from_utf8(bytes).ok()?)
                }
            };
            cursors.push(PluginMapCursor { kind, x, y, rotation, caption });
        }
        fields.next().is_none().then_some(PluginMapRender { colors, cursors, include_native })
    })
}
