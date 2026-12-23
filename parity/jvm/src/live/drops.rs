//! Item callbacks share the bounded owner exchange. BlockDropItemEvent
//! retains the old block snapshot while Java sees the edited block.
use super::{FRAME, Frame, ScopedFrame, live_access};
use crate::commands::{Dispatch, exchange_bytes};
use rustolia::chunk_wire::ChunkIds;
use rustolia::drops::{GroundItem, PickupEdits};
use rustolia::play::{BlockDropEvents, BlockDropReply, BlockEvent, ControlReply};
use rustolia::region::ChunkPos;
use rustolia::registry::RegistrySnapshot;
use std::sync::Arc;

pub(super) fn damage(callback: Dispatch) -> rustolia::play::GroundDamageEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !event.damage.is_finite() || !event.owner.owns(event.item.chunk()) {
            return None;
        }
        let cause = match (event.action, event.cause, event.pos) {
            (0, "minecraft:on_fire", None) => 0,
            (0..=2, "minecraft:in_fire", Some(_)) => 1,
            (0..=1, "minecraft:lava", Some(_)) => 2,
            (0..=1, "minecraft:cactus", Some(_)) => 3,
            (3, "minecraft:generic", None) => 4,
            (1, "minecraft:water_cauldron" | "minecraft:powder_snow_cauldron", Some(_)) => 5,
            _ => return None,
        };
        let mut data = vec![event.action, cause];
        data.extend(event.damage.to_be_bytes());
        data.extend(event.item.fire_ticks().to_be_bytes());
        if let Some(pos) = event.pos {
            if !frame.captures(pos) {
                return None;
            }
            for axis in pos {
                data.extend(axis.to_be_bytes());
            }
        } else if frame.chunk(event.item.chunk()).is_none() {
            return None;
        }
        encode(&mut data, &event.item, &live.registry)?;
        if let Some(drop) = &event.drop {
            if event.action != 3 || !event.owner.owns(drop.chunk()) || event.item.id() == drop.id()
            {
                return None;
            }
            encode(&mut data, drop, &live.registry)?;
        } else if event.action == 3 {
            return None;
        }
        let line = frame.event_reply(&live.players, callback, -1, 211, data)?;
        if event.action != 2 {
            return (line == "allow").then_some(event.damage);
        }
        let seconds: f32 = line.strip_prefix("ignite ")?.parse().ok()?;
        seconds.is_finite().then_some(seconds)
    })
}

pub(super) fn provider(callback: Dispatch) -> BlockDropEvents {
    Arc::new(move |event, drops| dispatch(event, drops, callback).unwrap_or(BlockDropReply::Cancel))
}

fn dispatch(event: BlockEvent, drops: &[GroundItem], callback: Dispatch) -> Option<BlockDropReply> {
    let live = live_access()?;
    let [x, _, z] = event.pos;
    let chunk = ChunkPos::new(x >> 4, z >> 4);
    if event.chunk.pos() != chunk || !event.owner.owns(chunk) || FRAME.with_borrow(Option::is_some)
    {
        return None;
    }
    let mut input = Vec::new();
    for coord in event.pos {
        input.extend(coord.to_be_bytes());
    }
    input.extend(live.registry.block_id(&event.old)?.to_be_bytes());
    input.extend(u16::try_from(drops.len()).ok()?.to_be_bytes());
    for entity in drops {
        encode(&mut input, entity, &live.registry)?;
    }
    let next = i32::try_from(live.registry.block_id(&event.new)?).ok()?;
    let (id, mut frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
    frame.preview.push((event.pos, next));
    FRAME.set(Some(frame));
    let _frame = ScopedFrame;
    let response = exchange_bytes(callback, id, 24, input)?.pop()?;
    if response == "keep" {
        return Some(BlockDropReply::Keep);
    }
    let mut changes = response.strip_prefix("drops ")?.split(' ');
    let mut result = Vec::with_capacity(drops.len());
    for entity in drops {
        let mut stack = entity.item().cloned();
        live.apply_item(&mut stack, changes.next()?.parse().ok()?)?;
        result.push((stack, pickup_edits(changes.next()?)?));
    }
    changes
        .next()
        .is_none()
        .then_some(BlockDropReply::Edit(result))
}

pub(super) fn encode(
    input: &mut Vec<u8>,
    entity: &GroundItem,
    registry: &RegistrySnapshot,
) -> Option<()> {
    input.extend(entity.id().to_be_bytes());
    input.extend(entity.uuid());
    for coord in entity.pos().into_iter().chain(entity.motion()) {
        input.extend(coord.to_be_bytes());
    }
    input.extend(entity.pickup_delay().to_be_bytes());
    input.push(u8::from(entity.target().is_some()) | (u8::from(!entity.can_mob_pickup()) << 1));
    if let Some(owner) = entity.target() {
        input.extend(owner);
    }
    input.push(u8::from(entity.thrower().is_some()));
    if let Some(thrower) = entity.thrower() {
        input.extend(thrower);
    }
    rustolia::menu::write_stack(input, registry, entity.item()).ok()
}

pub(crate) fn item_event(
    callback: Dispatch,
    id: i32,
    item: &GroundItem,
    remaining: Option<u8>,
) -> ControlReply {
    dispatch_item(
        callback,
        id,
        item,
        remaining,
        if remaining.is_some() { 25 } else { 26 },
    )
}

pub(crate) fn entity_drop(callback: Dispatch, id: i32, item: &GroundItem) -> ControlReply {
    dispatch_item(callback, id, item, None, 252)
}

fn dispatch_item(
    callback: Dispatch,
    id: i32,
    item: &GroundItem,
    remaining: Option<u8>,
    action: i32,
) -> ControlReply {
    let mut reply = ControlReply {
        cancelled: true,
        ..Default::default()
    };
    let Some(live) = live_access() else {
        return reply;
    };
    let accept = if remaining.is_some() {
        "pickup"
    } else {
        "drop"
    };
    let Some(dimension) = item.event_dimension() else {
        return reply;
    };
    let mut input = Vec::from(remaining.as_slice());
    input.push(super::dimensions::code(dimension));
    if encode(&mut input, item, &live.registry).is_none() {
        return reply;
    }
    reply.messages = exchange_bytes(callback, id, action, input).unwrap_or_default();
    let Some(result) = reply.messages.pop() else {
        return reply;
    };
    let mut fields = result.split(' ');
    let [Some(decision), Some(fly), Some(stack), Some(edits), None] =
        std::array::from_fn(|_| fields.next())
    else {
        return reply;
    };
    let (Ok(fly), Ok(change)) = (fly.parse(), stack.parse()) else {
        return reply;
    };
    if (decision != accept && decision != "cancel")
        || change == 1
        || live.apply_item(&mut reply.ground_item, change).is_none()
    {
        return reply;
    }
    let Some(edits) = pickup_edits(edits) else {
        return reply;
    };
    reply.ground_pickup = edits;
    reply.cancelled = decision != accept;
    reply.fly_at_player = remaining.map(|_| fly);
    reply
}


fn pickup_edits(edits: &str) -> Option<PickupEdits> {
    fn optional<T>(field: &str, parse: impl FnOnce(&str) -> Option<T>) -> Option<Option<T>> {
        if field == "-" {
            Some(None)
        } else {
            parse(field).map(Some)
        }
    }
    fn identity(field: &str) -> Option<Option<[u8; 16]>> {
        if field == "null" {
            return Some(None);
        }
        let mut parts = field.split('-');
        let mut hex = String::with_capacity(32);
        for size in [8, 4, 4, 4, 12] {
            let part = parts.next()?;
            if part.len() != size || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            hex.push_str(part);
        }
        if parts.next().is_some() {
            return None;
        }
        Some(Some(u128::from_str_radix(&hex, 16).ok()?.to_be_bytes()))
    }
    let mut fields = edits.split(':');
    let [Some(delay), Some(owner), Some(thrower), Some(mobs), None] =
        std::array::from_fn(|_| fields.next())
    else {
        return None;
    };
    Some(PickupEdits {
        delay: optional(delay, |n| n.parse().ok())?,
        owner: optional(owner, identity)?,
        thrower: optional(thrower, identity)?,
        mobs: optional(mobs, |b| b.parse().ok())?,
    })
}

#[test]
fn item_pickup_reply_distinguishes_cleared_uuid_and_unedited_fields() {
    let edits = pickup_edits("32767:null:01020304-0506-0708-090a-0b0c0d0e0f10:false").unwrap();
    assert_eq!(edits.delay, Some(i16::MAX));
    assert_eq!(edits.owner, Some(None));
    assert_eq!(edits.thrower, Some(Some(std::array::from_fn(|i| i as u8 + 1))));
    assert_eq!(edits.mobs, Some(false));
    assert_eq!(pickup_edits("-:-:-:-"), Some(PickupEdits::default()));
    assert!(pickup_edits("32768:-:-:-").is_none());
    assert!(pickup_edits("-:garbage:-:-").is_none());
}
