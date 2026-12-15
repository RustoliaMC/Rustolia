//! Burn and ignite are vetoes. Spread and fade expose a detached proposal
//! while reads of both the source and target still see their old states.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::chunk_wire::ChunkIds;
use rustolia::play::{FireAction, FireEvent, FireEvents, FireReply};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> FireEvents {
    Arc::new(move |event| dispatch(event, callback).unwrap_or(FireReply::Cancel))
}

fn dispatch(event: FireEvent, callback: Dispatch) -> Option<FireReply> {
    let live = live_access()?;
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks,
    )?;
    if !frame.captures(event.source) || !frame.captures(event.pos) {
        return None;
    }
    let (kind, proposal, sender) = match event.action {
        FireAction::Burn => (0_i32, None, -1),
        FireAction::Ignite => (1, None, -1),
        FireAction::Lava => (6, None, -1),
        FireAction::Explosion => (7, None, -1),
        FireAction::Dispenser => (8, None, -1),
        FireAction::Lightning(bolt) => {
            if !event.owner.owns(bolt.2.chunk()) {
                return None;
            }
            let mut data = Vec::with_capacity(88);
            super::entity_pose(&mut data, bolt);
            for value in event.pos {
                data.extend(value.to_be_bytes());
            }
            let reply = frame.event_reply(&live.players, callback, -1, 127, data)?;
            return (reply == "allow").then_some(FireReply::Allow);
        }
        FireAction::Projectile(shot) => {
            if !Arc::ptr_eq(&event.owner, &shot.owner)
                || !event.owner.owns(shot.pose.chunk())
                || !matches!(&shot.hit, rustolia::play::PotionHit::Block(pos, _) if *pos == event.pos)
            {
                return None;
            }
            let (sender, mut data, tag) = super::environment::projectile(&live, *shot)?;
            for value in event.pos {
                data.extend(value.to_be_bytes());
            }
            data.push(tag);
            let reply = frame.event_reply(&live.players, callback, sender, 226, data)?;
            return (reply == "allow").then_some(FireReply::Allow);
        }
        FireAction::SmallFireball(shot) => {
            if !shot.incendiary || !event.owner.owns(shot.pose.chunk()) {
                return None;
            }
            let mut data = super::fireballs::actor(&shot)?;
            for value in event.pos {
                data.extend(value.to_be_bytes());
            }
            let reply = frame.event_reply(&live.players, callback, -1, 115, data)?;
            return (reply == "allow").then_some(FireReply::Allow);
        }
        FireAction::Crystal {
            id,
            uuid,
            center,
            showing_base,
        } => {
            if event.pos != event.source || center.map(|v| v.floor() as i32) != event.pos {
                return None;
            }
            let mut data = Vec::with_capacity(45);
            super::crystals::actor(&mut data, id, uuid, center, showing_base);
            let reply = frame.event_reply(&live.players, callback, -1, 95, data)?;
            return (reply == "allow").then_some(FireReply::Allow);
        }
        FireAction::Spread(state) => (2, Some(state), -1),
        FireAction::Fade(state) => (3, Some(state), -1),
        FireAction::Grow(state) => (9, Some(state), -1),
        FireAction::Player { uuid, charge } => {
            let player = live.players.get(uuid)?;
            if player.is_retired() || !event.owner.owns(player.attached_chunk()?) {
                return None;
            }
            let id = i32::try_from(player.id()).ok()?;
            (if charge { 5 } else { 4 }, None, id)
        }
    };
    let proposed = match &proposal {
        Some(state) => live.registry.block_id(state)?,
        None => u32::MAX, // FireEvents.java reads a signed -1.
    };
    let mut input = Vec::with_capacity(32);
    input.extend(kind.to_be_bytes());
    for value in event.source.into_iter().chain(event.pos) {
        input.extend(value.to_be_bytes());
    }
    input.extend(proposed.to_be_bytes());
    let reply = frame.event_reply(&live.players, callback, sender, 35, input)?;
    let Some(original) = proposal else {
        return (reply == "allow").then_some(FireReply::Allow);
    };
    let id = reply.strip_prefix("state ")?;
    if !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let next = id.parse::<u32>().ok()?;
    if next == proposed {
        return Some(FireReply::Allow);
    }
    live.state_edit(next, proposed, original)
        .map(FireReply::Replace)
}
