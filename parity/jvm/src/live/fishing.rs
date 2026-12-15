//! A cast, bite or retrieval stays on the hook owner's mounted world.
use super::{Frame, drops, entity_pose, live_access};
use crate::commands::Dispatch;
use rustolia::play::{FishingAction, FishingEvents};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> FishingEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if !event.owner.owns(event.pose.chunk()) {
            return None;
        }
        let (id, frame) = Frame::player(&live, event.player, &event.owner, event.chunk)?;
        let mut data = Vec::with_capacity(87);
        entity_pose(&mut data, (event.id, event.uuid, event.pose));
        data.push(match event.hand {
            Some(0) => 0,
            Some(1) => 1,
            None => 2,
            _ => return None,
        });
        data.push(u8::from(event.open_water) | (u8::from(event.bobbing) << 1));
        data.extend(event.wait.to_be_bytes());
        data.extend(event.approach.to_be_bytes());
        let base = if matches!(
            &event.action,
            FishingAction::HitItem(_) | FishingAction::HitPlayer(_) | FishingAction::HitMob(..)
        ) {
            11
        } else {
            8
        };
        match event.action {
            FishingAction::Fishing => data.push(0),
            FishingAction::Launch => data.push(1),
            FishingAction::Lured => data.push(2),
            FishingAction::Bite => data.push(3),
            FishingAction::FailedAttempt => data.push(4),
            FishingAction::CaughtFish { item, xp } => {
                data.push(5);
                data.extend(xp.to_be_bytes());
                drops::encode(&mut data, &item, &live.registry)?;
            }
            FishingAction::InGround => data.push(6),
            FishingAction::ReelIn => data.push(7),
            FishingAction::HitItem(item) | FishingAction::CaughtItem(item) => {
                data.push(base);
                drops::encode(&mut data, &item, &live.registry)?;
            }
            FishingAction::HitPlayer(target) | FishingAction::CaughtPlayer(target) => {
                if !live.players.owns_entity(target)
                    || live.players.dimension(target)? != live.players.dimension(id)?
                {
                    return None;
                }
                data.push(base + 1);
                data.extend(target.to_be_bytes());
            }
            FishingAction::HitMob(target, mob) | FishingAction::CaughtMob(target, mob) => {
                if !event.owner.owns(mob.pose.chunk()) {
                    return None;
                }
                data.push(base + 2);
                data.extend(target.to_be_bytes());
                super::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            }
        }
        let result = frame.event_reply(&live.players, callback, id, 137, data)?;
        result.strip_prefix("allow ")?.parse().ok()
    })
}
