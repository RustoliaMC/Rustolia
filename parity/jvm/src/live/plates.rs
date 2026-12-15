use super::{Frame, animals, drops, live_access};
use crate::commands::{Dispatch, experience};
use rustolia::play::{PlateEntity, PlateEvent, PlateEvents};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> PlateEvents {
    Arc::new(move |event| dispatch(callback, event).as_deref() == Some("allow"))
}

fn dispatch(callback: Dispatch, event: PlateEvent) -> Option<String> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    let mut data = vec![u8::from(event.inside)];
    for axis in event.pos {
        data.extend(axis.to_be_bytes());
    }
    let sender = write_actor(&live, &frame, &event.owner, event.entity, &mut data)?;
    frame.event_reply(&live.players, callback, sender, 145, data)
}

fn write_actor(
    live: &super::LiveAccess,
    frame: &Frame,
    owner: &rustolia::scheduler::TickWorld,
    entity: PlateEntity,
    data: &mut Vec<u8>,
) -> Option<i32> {
    let mut sender = -1;
    match entity {
        PlateEntity::Vehicle(vehicle) if owner.owns(vehicle.pose.chunk()) => {
            data.push(4);
            super::boats::encode(data, live, vehicle)?;
        }
        PlateEntity::Player(id) => {
            if !live.players.owns_entity(id)
                || i32::from(super::dimensions::code(live.players.dimension(id)?))
                    != frame.dimension()
            {
                return None;
            }
            sender = id;
            data.push(0);
        }
        PlateEntity::Mob(id, mob) if owner.owns(mob.pose.chunk()) => {
            data.push(1);
            data.extend(id.to_be_bytes());
            animals::write_mob(live, data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        }
        PlateEntity::Item(item) if owner.owns(item.chunk()) => {
            data.push(2);
            drops::encode(data, &item, &live.registry)?;
        }
        PlateEntity::Orb(orb) if owner.owns(orb.chunk()) => {
            data.push(3);
            data.extend(experience::encode(&orb, 0)?);
        }
        PlateEntity::Arrow(arrow) if owner.owns(arrow.pose.chunk()) => {
            data.push(5);
            data.extend(super::arrows::actor(&arrow)?);
        }
        PlateEntity::Stand(stand) => {
            if !matches!(stand.as_ref(), rustolia::play::PickTarget::Stand { pose, .. }
                if owner.owns(pose.chunk()))
            {
                return None;
            }
            data.push(8);
            super::picking::stand(data, live, *stand)?;
        }
        PlateEntity::Primed(tnt, source) if !tnt.minecart && owner.owns(tnt.pose.chunk()) => {
            data.push(6);
            super::tnt::primed(
                data,
                (tnt.id, tnt.uuid, tnt.pose),
                tnt.fuse,
                tnt.radius,
                false,
                source,
            )?;
        }
        PlateEntity::Falling {
            id,
            uuid,
            pose,
            state,
            start,
            ticks,
        } if owner.owns(pose.chunk()) => {
            data.push(7);
            for value in start {
                data.extend(value.to_be_bytes());
            }
            super::falling(data, id, uuid, pose, state, ticks);
        }
        _ => return None,
    }
    Some(sender)
}

pub(super) fn geyser(callback: Dispatch) -> rustolia::play::GeyserEvents {
    Arc::new(move |event| {
        let notify = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            if !frame.captures(event.pos) || !frame.captures(event.source) {
                return None;
            }
            let mut data = Vec::new();
            for axis in event.pos.into_iter().chain(event.source) {
                data.extend(axis.to_be_bytes());
            }
            let sender = write_actor(&live, &frame, &event.owner, event.entity, &mut data)?;
            frame.event_reply(&live.players, callback, sender, 202, data)
        };
        let _ = notify();
    })
}

pub(super) fn bells(callback: Dispatch) -> rustolia::play::BellEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            if !frame.captures(event.pos) || event.face > 5 {
                return None;
            }
            let mut data = vec![event.face as u8];
            for axis in event.pos {
                data.extend(axis.to_be_bytes());
            }
            let mut sender = -1;
            if let Some((id, uuid)) = event.player {
                if !live.players.owns_entity(id)
                    || i32::try_from(live.players.get(uuid)?.id()).ok()? != id
                    || i32::from(super::dimensions::code(live.players.dimension(id)?))
                        != frame.dimension()
                {
                    return None;
                }
                sender = id;
                data.extend(uuid);
            }
            if let Some((id, mob)) = event.villager {
                if sender != -1
                    || mob.kind != "minecraft:villager"
                    || !event.owner.owns(mob.pose.chunk())
                {
                    return None;
                }
                data.extend(id.to_be_bytes());
                animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            }
            frame.event_reply(&live.players, callback, sender, 159, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn game(callback: Dispatch) -> rustolia::play::GameEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) || !event.name.is_ascii() {
            return None;
        }
        let mut data = vec![u8::from(event.listener), u8::from(event.cancelled)];
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        data.extend(event.radius.to_be_bytes());
        data.push(u8::try_from(event.name.len()).ok()?);
        data.extend(event.name.as_bytes());
        let sender = if let Some(entity) = event.source {
            write_actor(&live, &frame, &event.owner, entity, &mut data)?
        } else {
            data.push(255);
            -1
        };
        let reply = frame.event_reply(&live.players, callback, sender, 171, data)?;
        reply.strip_prefix("radius ")?.parse().ok()
    })
}

pub(super) fn bloom(callback: Dispatch) -> rustolia::play::SculkBloomEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut data = Vec::with_capacity(16);
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        data.extend(event.charge.to_be_bytes());
        let reply = frame.event_reply(&live.players, callback, -1, 172, data)?;
        let charge = reply.strip_prefix("charge ")?.parse().ok()?;
        (0..=1000).contains(&charge).then_some(charge)
    })
}
