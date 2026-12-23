//! Only return identities that this region still owns. A previous target
//! may have despawned or moved away before the forget notification.
use super::{Frame, LiveAccess, dimensions, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::{HitMob, TargetEvents, TargetReason};
use std::sync::Arc;

fn player(live: &LiveAccess, dimension: i32, id: i32) -> bool {
    live.players.owns_entity(id)
        && live
            .players
            .dimension(id)
            .map(dimensions::code)
            .map(i32::from)
            == Some(dimension)
}

fn traits(data: &mut Vec<u8>, creaking: Option<(Option<[i32; 3]>, bool)>) {
    if let Some((home, active)) = creaking {
        data.push(1 | (u8::from(active) << 1) | (u8::from(home.is_some()) << 2));
        if let Some(pos) = home {
            data.extend(pos.into_iter().flat_map(i32::to_be_bytes));
        }
    } else {
        data.push(0);
    }
}

pub(super) fn provider(callback: Dispatch) -> TargetEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if event.source.pose.chunk() != event.chunk.pos() || event.source_id <= 0 {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let dimension = frame.dimension();
        let mut data = vec![match event.reason {
            TargetReason::ClosestPlayer => 0,
            TargetReason::ClosestEntity => 1,
            TargetReason::TargetAttackedEntity => 2,
            TargetReason::TargetDied => 3,
            TargetReason::TargetInvalid => 4,
            TargetReason::ForgotTarget => 5,
            TargetReason::TargetAttackedNearbyEntity => 6,
            TargetReason::DefendVillage => 7,
            TargetReason::TargetAttackedOwner => 8,
            TargetReason::OwnerAttackedTarget => 9,
            TargetReason::Tempt => 10,
            TargetReason::Reinforcement => 11,
        }];
        let mut mob_ids = [None; 2];
        let targets = [
            (event.previous, event.previous_mob),
            (event.proposed, event.target_mob),
        ];
        for (index, (id, mob)) in targets.into_iter().enumerate() {
            if index == 1
                && let Some(item) = &event.target_item
            {
                if id != Some(item.id()) || item.is_removed() || !event.owner.owns(item.chunk()) {
                    return None;
                }
                data.push(3);
                super::drops::encode(&mut data, item, &live.registry)?;
                continue;
            }
            match (id, mob) {
                (
                    Some(id),
                    Some(HitMob {
                        uuid,
                        kind,
                        pose,
                        health,
                    }),
                ) if id > 0 && event.owner.owns(pose.chunk()) && health > 0.0 => {
                    data.push(2);
                    traits(&mut data, event.creaking[index + 1]);
                    data.extend(id.to_be_bytes());
                    write_mob(&live, &mut data, uuid, kind, pose, health)?;
                    mob_ids[index] = Some(id);
                }
                (Some(id), None) if player(&live, dimension, id) => {
                    data.push(1);
                    data.extend(id.to_be_bytes());
                }
                (None, None) => data.push(0),
                _ if index == 0 => data.push(0),
                _ => return None,
            }
        }
        let source = event.source;
        traits(&mut data, event.creaking[0]);
        data.extend(event.source_id.to_be_bytes());
        write_mob(
            &live,
            &mut data,
            source.uuid,
            source.kind,
            source.pose,
            source.health,
        )?;
        let reply = frame.event_reply(&live.players, callback, -1, 193, data)?;
        if reply == "clear" {
            return Some(None);
        }
        let id = reply.strip_prefix("target ")?.parse().ok()?;
        if event.target_item.is_some() {
            return (id > 0 && id != event.source_id).then_some(Some(id));
        }
        (id != event.source_id
            && (mob_ids.contains(&Some(id))
                || player(&live, dimension, id)
                || live.dimension(dimension)?.plugin_mob_ai(id).is_some()))
        .then_some(Some(id))
    })
}

pub(super) fn pathfind(callback: Dispatch) -> rustolia::play::PathfindEvents {
    Arc::new(move |event| {
        let dispatch = || {
            let live = live_access()?;
            let dimension = live.world_index(&event.owner)?;
            let frame = Frame::in_world(&live, dimension, &event.owner, event.chunks)?;
            let mut data = Vec::new();
            data.extend(event.pos.into_iter().flat_map(i32::to_be_bytes));
            data.extend(event.target.unwrap_or(-1).to_be_bytes());
            data.extend(event.entity.to_be_bytes());
            let source = event.source;
            write_mob(&live, &mut data, source.uuid, source.kind, source.pose, source.health)?;
            frame.event_reply(&live.players, callback, -1, 275, data)
        };
        dispatch().as_deref() == Some("allow")
    })
}
