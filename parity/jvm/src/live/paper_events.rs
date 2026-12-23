use super::{Frame, ScopedFrame, live_access};
use crate::commands::{Dispatch, exchange_bytes, menu_exchange};
use rustolia::play::{DragonFlame, FailMove, FailMoveDecision, LootGenerate, PaperEvents};
use rustolia::player_data::Item;
use std::sync::Arc;

const SUPPLEMENTAL: i32 = 265;
const PAPER_DATA: i32 = 274;

pub(super) fn provider(callback: Dispatch) -> PaperEvents {
    PaperEvents {
        fail_move: Some(Arc::new(move |event| fail_move(callback, event))),
        conduct: Some(Arc::new(move |id, original| conduct(callback, id, original))),
        dragon_flame: Some(Arc::new(move |event| flame(callback, event) != Some(false))),
        loot_generate: Some(Arc::new(move |event, items| {
            match loot(callback, event, &items) {
                Some(LootReply::Cancel) => None,
                Some(LootReply::Edit(edited)) => Some(edited),
                None => Some(items),
            }
        })),
    }
}

fn fail_move(callback: Dispatch, event: FailMove) -> Option<FailMoveDecision> {
    let mut input = vec![
        7,
        super::dimensions::code(event.player.world),
        event.reason as u8,
        u8::from(event.log_warning),
    ];
    for location in [event.from, event.to] {
        for axis in location.pos {
            input.extend(axis.to_be_bytes());
        }
        for angle in location.rotation {
            input.extend(angle.to_be_bytes());
        }
    }
    let mut reply = exchange_bytes(callback, event.player.id, SUPPLEMENTAL, input)?;
    let decision = match reply.pop()?.as_str() {
        "allow" => return None, // No listeners.
        "accept" => FailMoveDecision {
            allowed: true,
            log_warning: false,
        },
        "reject" => FailMoveDecision {
            allowed: false,
            log_warning: false,
        },
        "warn" => FailMoveDecision {
            allowed: false,
            log_warning: true,
        },
        _ => return None,
    };
    if !reply.is_empty()
        && let Some(live) = live_access()
    {
        live.players.plugin_messages(event.player.id, reply);
    }
    Some(decision)
}

fn conduct(callback: Dispatch, id: i32, original: Option<String>) -> Option<String> {
    let mut input = vec![0, u8::from(original.is_some())];
    if let Some(text) = &original {
        input.extend(text.as_bytes());
    }
    let reply = menu_exchange(callback, id, PAPER_DATA, input);
    match reply.as_deref() {
        Some([1]) => None,
        Some([2, text @ ..]) => String::from_utf8(text.to_vec()).ok().or(original),
        _ => original,
    }
}

fn flame(callback: Dispatch, event: DragonFlame) -> Option<bool> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    let mut input = vec![8, u8::try_from(frame.dimension()).ok()?];
    input.extend(event.dragon_id.to_be_bytes());
    input.extend(event.cloud_id.to_be_bytes());
    input.extend(event.cloud_uuid);
    for axis in event.cloud_pos {
        input.extend(axis.to_be_bytes());
    }
    super::animals::write_mob(
        &live,
        &mut input,
        event.dragon_uuid,
        "minecraft:ender_dragon",
        event.dragon_pose,
        event.dragon_health,
    )?;
    let reply = frame.event_reply(&live.players, callback, -1, SUPPLEMENTAL, input)?;
    Some(reply != "cancel")
}

enum LootReply {
    Cancel,
    Edit(Vec<Item>),
}

fn loot(callback: Dispatch, event: LootGenerate<'_>, items: &[Item]) -> Option<LootReply> {
    let live = live_access()?;
    let frame = Frame::local(&live, event.owner, Arc::new((*event.chunk).clone()))?;
    if !frame.captures(event.pos) {
        return None;
    }
    let mut input = vec![1, u8::try_from(frame.dimension()).ok()?];
    for axis in event.pos {
        input.extend(axis.to_be_bytes());
    }
    let (source, luck) = event.source.unwrap_or((-1, 0.));
    input.extend(source.to_be_bytes());
    input.extend(luck.to_be_bytes());
    input.extend(u16::try_from(event.table.len()).ok()?.to_be_bytes());
    input.extend(event.table.as_bytes());
    let definition = event
        .definition
        .map(|value| value.to_string())
        .unwrap_or_default();
    input.extend(u32::try_from(definition.len()).ok()?.to_be_bytes());
    input.extend(definition.as_bytes());
    input.extend(u16::try_from(items.len()).ok()?.to_be_bytes());
    for item in items {
        rustolia::menu::write_stack(&mut input, &live.registry, Some(item)).ok()?;
    }
    let reply = {
        super::FRAME.set(Some(frame));
        let _frame = ScopedFrame;
        menu_exchange(callback, -1, PAPER_DATA, input)?
    };
    match reply.as_slice() {
        [1] => Some(LootReply::Cancel),
        [2, hi, lo, slots @ ..] => {
            let count = usize::from(u16::from_be_bytes([*hi, *lo]));
            let items = rustolia::menu::read_plugin_stacks(slots, count, &live.registry).ok()?;
            Some(LootReply::Edit(items.into_iter().flatten().collect()))
        }
        _ => None,
    }
}
