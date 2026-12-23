use super::{Frame, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{AnvilDamageEvents, GrindstoneEvent, GrindstoneEvents};
use std::sync::Arc;

pub(crate) fn write_menu(
    data: &mut Vec<u8>,
    registry: &rustolia::registry::RegistrySnapshot,
    top: &[Option<rustolia::player_data::Item>],
    inventory: &rustolia::menu::Inventory,
    cursor: Option<&rustolia::player_data::Item>,
    selected: usize,
) -> Option<()> {
    for item in top.iter().chain(inventory) {
        rustolia::menu::write_stack(data, registry, item.as_ref()).ok()?;
    }
    rustolia::menu::write_stack(data, registry, cursor).ok()?;
    data.push(u8::try_from(selected).ok()?);
    Some(())
}

pub(crate) fn menu_edits(
    registry: &rustolia::registry::RegistrySnapshot,
    text: &str,
) -> Option<rustolia::menu::EventMenuEdits> {
    let mut edits = rustolia::menu::EventMenuEdits::default();
    let mut seen = [false; rustolia::menu::EVENT_PLAYER_SLOT + 41];
    for field in text.split_ascii_whitespace() {
        let (slot, payload) = field.split_once('=')?;
        if slot == "title" {
            let title = String::from_utf8(crate::commands::decode_hex_bounded(payload, 256 * 1024)?).ok()?;
            if title.encode_utf16().count() > 4096 || edits.title.replace(title).is_some() {
                return None;
            }
            continue;
        }
        let raw = slot.parse::<i32>().ok()?;
        let bytes = crate::commands::decode_hex_bounded(payload, 256 * 1024)?;
        let mut items = rustolia::menu::read_plugin_stacks(&bytes, 1, registry).ok()?;
        let item = items.pop()?;
        if raw == -1 {
            if edits.cursor.replace(item).is_some() {
                return None;
            }
        } else {
            let index = usize::try_from(raw).ok()?;
            if (90..rustolia::menu::EVENT_PLAYER_SLOT).contains(&index) {
                return None;
            }
            if std::mem::replace(seen.get_mut(index)?, true) {
                return None;
            }
            edits.slots.push((index, item));
        }
    }
    Some(edits)
}

pub(super) fn anvil(callback: Dispatch) -> AnvilDamageEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos)
            || !live.players.owns_entity(event.player)
            || i32::from(dimensions::code(live.players.dimension(event.player)?))
                != frame.dimension()
        {
            return None;
        }
        let mut data = Vec::new();
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        data.push(event.proposed);
        data.extend(event.repair_items.to_be_bytes());
        data.extend(event.cost.to_be_bytes());
        data.extend(event.maximum_cost.to_be_bytes());
        data.push(u8::from(event.bypass_levels));
        if let Some(name) = event.name {
            data.extend(i32::try_from(name.len()).ok()?.to_be_bytes());
            data.extend(name.into_bytes());
        } else {
            data.extend((-1_i32).to_be_bytes());
        }
        write_menu(
            &mut data, &live.registry, &event.slots, &event.inventory,
            event.cursor.as_ref(), event.selected,
        )?;
        let reply = frame.event_reply(&live.players, callback, event.player, 187, data)?;
        let mut fields = reply.strip_prefix("damage ")?.splitn(6, ' ');
        let damage = match fields.next()? {
            "-1" => None,
            value => Some(value.parse::<u8>().ok().filter(|&value| value <= 3)?),
        };
        let value = |text: &str| {
            if text == "-" { Some(None) } else { text.parse::<i32>().ok().map(Some) }
        };
        let repair_items = value(fields.next()?)?;
        let cost = value(fields.next()?)?;
        let maximum_cost = value(fields.next()?)?;
        if maximum_cost.is_some_and(|value| value < 0) {
            return None;
        }
        let bypass_levels = match fields.next()? {
            "-" => None,
            "0" => Some(false),
            "1" => Some(true),
            _ => return None,
        };
        Some(rustolia::menu::AnvilDamageReply {
            damage, repair_items, cost, maximum_cost, bypass_levels,
            menu: menu_edits(&live.registry, fields.next().unwrap_or(""))?,
        })
    })
}

pub(super) fn grindstone(callback: Dispatch) -> GrindstoneEvents {
    Arc::new(move |event| {
        let original = event.xp;
        experience(callback, event).unwrap_or(original)
    })
}

fn experience(callback: Dispatch, event: GrindstoneEvent) -> Option<i32> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    if !frame.captures(event.pos) {
        return None;
    }
    let mut data = Vec::with_capacity(16);
    for axis in event.pos {
        data.extend(axis.to_be_bytes());
    }
    data.extend(event.xp.to_be_bytes());
    let reply = frame.event_reply(&live.players, callback, -1, 188, data)?;
    reply.strip_prefix("xp ")?.parse().ok()
}
