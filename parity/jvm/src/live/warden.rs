use super::{Frame, animals::write_mob, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::WardenAngerEvents;
use std::sync::Arc;

pub(super) fn anger(callback: Dispatch) -> WardenAngerEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if event.chunk.pos() != mob.pose.chunk()
            || mob.kind != "minecraft:warden"
            || event.entity == event.target
        {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::with_capacity(176);
        data.extend(event.old.to_be_bytes());
        data.extend(event.new.to_be_bytes());
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        data.extend(event.target.to_be_bytes());
        if let Some(other) = event.target_mob {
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
        } else if !live.players.owns_entity(event.target)
            || i32::from(dimensions::code(live.players.dimension(event.target)?))
                != frame.dimension()
        {
            return None;
        }
        let line = frame.event_reply(&live.players, callback, -1, 173, data)?;
        line.strip_prefix("anger ")?.parse().ok()
    })
}

// SAFETY: Only primitive values cross this crate's FFM boundary. The failure
// sentinel is distinct from every i32, including signed elapsed tick counts.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_warden(id: i32, op: i32, value: i32) -> i64 {
    use rustolia::player_data::WardenWarning::*;
    std::panic::catch_unwind(|| {
        let request = match op {
            0 => Cooldown(None),
            1 => Since(None),
            2 => Level(None),
            3 => Cooldown(Some(value)),
            4 => Since(Some(value)),
            5 => Level(Some(value)),
            6 => Increase,
            _ => return None,
        };
        live_access()?.players.warden_warning(id, request)
    })
    .ok()
    .flatten()
    .map_or(i64::MIN, i64::from)
}
