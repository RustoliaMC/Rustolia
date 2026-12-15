//! Synchronous owner callback for player bucket actions. Both blocks retain
//! their pre-action states while the plugin decides what should happen.
use super::{FRAME, Frame, ScopedFrame, live_access};
use rustolia::play::{BucketEvent, BucketEvents, BucketReply};
use rustolia::player_data::Item;
use rustolia::region::ChunkPos;
use std::sync::Arc;

pub type Dispatch = extern "C" fn(
    player: i32,
    x: i32,
    y: i32,
    z: i32,
    clicked_x: i32,
    clicked_y: i32,
    clicked_z: i32,
    face: i32,
    hand_flags: i32,
    bucket: i32,
    result: i32,
) -> i64;

pub(super) fn provider(callback: Dispatch) -> BucketEvents {
    Arc::new(move |event| dispatch(event, callback).unwrap_or(BucketReply::Cancel))
}

fn dispatch(event: BucketEvent, callback: Dispatch) -> Option<BucketReply> {
    let live = live_access()?;
    let [x, y, z] = event.pos;
    let [ax, ay, az] = event.clicked;
    let pos = ChunkPos::new(x >> 4, z >> 4);
    let milking = event.pos == event.clicked
        && event.item.id == "minecraft:bucket"
        && event.result.id == "minecraft:milk_bucket";
    let face = match event.face {
        0..=5 => event.face as i32,
        BucketEvent::SELF_FACE if milking => -1,
        _ => return None,
    };
    if event.chunk.pos() != pos
        || !event.owner.owns(pos)
        || !event.owner.owns(ChunkPos::new(ax >> 4, az >> 4))
        || event.hand > 1
        // PlayerBucketEmptyEvent receives only the held Material. Fish
        // variants and copied bucket NBT stay on the native held stack.
        || event.item.has_components() && !matches!(event.item.id.as_str(),
            "minecraft:cod_bucket" | "minecraft:salmon_bucket"
            | "minecraft:pufferfish_bucket" | "minecraft:tropical_fish_bucket" | "minecraft:axolotl_bucket" | "minecraft:tadpole_bucket")
        || event.result.has_components()
        || event.result.count != 1
        || FRAME.with_borrow(Option::is_some)
    {
        return None;
    }
    let id = |item: &Item| i32::try_from(live.registry.id("minecraft:item", &item.id)?).ok();
    let (bucket, result) = (id(&event.item)?, id(&event.result)?);
    let (sender, frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
    FRAME.set(Some(frame));
    let _frame = ScopedFrame;
    // Keep the existing upcall width. Bit zero selects the hand and bit
    // one carries CraftEventFactory's initial cancellation.
    let hand_flags = event.hand as i32 | (i32::from(event.initially_cancelled) << 1);
    let value = callback(
        sender, x, y, z, ax, ay, az, face, hand_flags, bucket, result,
    );
    if value == 0 {
        return Some(BucketReply::Allow);
    }
    let mut replacement = None;
    live.apply_item(&mut replacement, value)?;
    Some(BucketReply::Replace(replacement))
}

pub(super) fn fish(callback: crate::commands::Dispatch) -> rustolia::play::FishBucketEvents {
    Arc::new(move |event| capture(event, callback).unwrap_or(BucketReply::Cancel))
}

fn capture(
    event: rustolia::play::FishBucketEvent,
    callback: crate::commands::Dispatch,
) -> Option<BucketReply> {
    let live = live_access()?;
    let mob = event.mob;
    if event.chunk.pos() != mob.pose.chunk()
        || event.hand > 1
        || event.result.count != 1
        || event.item.id != "minecraft:water_bucket"
        || !live.players.owns_entity(event.player)
    {
        return None;
    }
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    if i32::from(super::dimensions::code(
        live.players.dimension(event.player)?,
    )) != frame.dimension()
    {
        return None;
    }
    let mut data = vec![event.hand as u8, event.salmon, event.puff];
    data.extend(event.tropical.to_be_bytes());
    data.push(u8::from(event.from_bucket));
    data.push(if mob.kind == "minecraft:axolotl" {
        event.axolotl
    } else {
        u8::MAX
    });
    data.extend(event.age.to_be_bytes());
    data.push(u8::from(event.age_locked));
    let name = event.name.as_deref().unwrap_or_default().as_bytes();
    data.extend(u16::try_from(name.len()).ok()?.to_be_bytes());
    data.extend(name);
    data.extend(event.entity.to_be_bytes());
    super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    for item in [&event.item, &event.result] {
        rustolia::menu::write_stack(&mut data, &live.registry, Some(item)).ok()?;
    }
    let reply = frame.event_reply(&live.players, callback, event.player, 179, data)?;
    let token = reply.strip_prefix("bucket ")?.parse().ok()?;
    if token == 0 {
        return Some(BucketReply::Allow);
    }
    let mut replacement = None;
    live.apply_item(&mut replacement, token)?;
    Some(BucketReply::Replace(replacement))
}

pub(super) fn puffer(callback: crate::commands::Dispatch) -> rustolia::play::PufferStateEvents {
    Arc::new(move |event| {
        let Some(live) = live_access() else {
            return false;
        };
        let mob = event.mob;
        if event.chunk.pos() != mob.pose.chunk() || mob.kind != "minecraft:pufferfish" {
            return false;
        }
        let Some(frame) = Frame::local(&live, &event.owner, event.chunk) else {
            return false;
        };
        let mut data = vec![event.puff, event.next];
        data.extend(event.entity.to_be_bytes());
        if super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)
            .is_none()
        {
            return false;
        }
        frame
            .event_reply(&live.players, callback, -1, 180, data)
            .as_deref()
            == Some("allow")
    })
}
