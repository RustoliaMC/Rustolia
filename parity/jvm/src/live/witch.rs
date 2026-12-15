use super::{Frame, LiveAccess, animals::write_mob, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{HitMob, WitchAction, WitchEvents};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> WitchEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if mob.kind != "minecraft:witch" || event.chunk.pos() != mob.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = vec![match event.action {
            WitchAction::Ready => 0,
            WitchAction::Consume => 1,
            WitchAction::Throw => 2,
        }];
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        let mut item = event.potion;
        rustolia::menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
        if let Some((id, target)) = event.target {
            data.extend(id.to_be_bytes());
            if let Some(other) = target {
                if !event.owner.owns(other.pose.chunk()) {
                    return None;
                }
                write_mob(
                    &live,
                    &mut data,
                    other.uuid,
                    other.kind,
                    other.pose,
                    other.health,
                )?;
            } else if !live.players.owns_entity(id)
                || i32::from(dimensions::code(live.players.dimension(id)?)) != frame.dimension()
            {
                return None;
            }
        }
        let reply = frame.event_reply(&live.players, callback, -1, 174, data)?;
        if reply == "allow" {
            return Some(item);
        }
        let potion = reply.strip_prefix("potion ")?.parse().ok()?;
        item.set_potion(
            live.registry.name("minecraft:potion", potion)?,
            &live.registry,
        )
        .ok()?;
        Some(item)
    })
}

/// Bit 2 in the impact header denotes a live ranged mob immediately following
/// the owner UUID. A retired shooter retains the normal UUID-only encoding.
pub(super) fn shooter(
    live: &LiveAccess,
    data: &mut Vec<u8>,
    owner: Option<[u8; 16]>,
    (id, mob): (i32, HitMob),
) -> Option<()> {
    if id <= 0
        || !matches!(
            mob.kind,
            "minecraft:witch"
                | "minecraft:snow_golem"
                | "minecraft:llama"
                | "minecraft:trader_llama"
        )
        || owner != Some(mob.uuid)
    {
        return None;
    }
    let flags = data.len().checked_sub(17)?;
    data[flags] |= 4;
    if matches!(mob.kind, "minecraft:llama" | "minecraft:trader_llama") {
        data[flags] |= 8;
    }
    data.extend(id.to_be_bytes());
    write_mob(live, data, mob.uuid, mob.kind, mob.pose, mob.health)
}
