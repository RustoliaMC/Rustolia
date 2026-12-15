//! The authoritative item is a copy. Only the two slot numbers can change.
use super::{Frame, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::{NameEntityEvents, NameEntityReply, PickEvents, PickTarget};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> PickEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let (sender, frame) = Frame::player(&live, event.player, &event.owner, event.chunk)?;
        let mut data = vec![u8::from(event.include_data)];
        data.extend(event.target_slot.to_be_bytes());
        data.extend(event.source_slot.to_be_bytes());
        rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.item)).ok()?;
        match event.target {
            PickTarget::Block(pos) => {
                if !frame.captures(pos) {
                    return None;
                }
                data.push(0);
                for axis in pos {
                    data.extend(axis.to_be_bytes());
                }
            }
            PickTarget::Mob(id, mob) => {
                data.push(1);
                data.extend(id.to_be_bytes());
                write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            }
            PickTarget::Vehicle(vehicle) => {
                data.push(2);
                super::boats::encode(&mut data, &live, vehicle)?;
            }
            PickTarget::Knot(knot) => {
                if !frame.captures(knot.pos) {
                    return None;
                }
                data.push(6);
                data.extend(knot.entity.to_be_bytes());
                data.extend(knot.uuid);
                for axis in knot.pos {
                    data.extend(axis.to_be_bytes());
                }
            }
            PickTarget::Painting(target) => {
                data.push(8);
                super::decorations::target(&mut data, &live, &target)?;
            }
            PickTarget::Cushion {
                id,
                uuid,
                pose,
                stack,
                passenger,
            } => {
                if !event.owner.owns(pose.chunk()) {
                    return None;
                }
                data.push(7);
                data.extend(passenger.unwrap_or(-1).to_be_bytes());
                super::entity_pose(&mut data, (id, uuid, pose));
                rustolia::menu::write_stack(&mut data, &live.registry, Some(&stack)).ok()?;
            }
            PickTarget::Frame {
                id,
                uuid,
                pose,
                glow,
                pos,
                face,
                rotation,
                item,
            } => {
                if !event.owner.owns(pose.chunk()) || !frame.captures(pos) {
                    return None;
                }
                data.extend([3, u8::from(glow), face, rotation]);
                data.extend(id.to_be_bytes());
                data.extend(uuid);
                for axis in pos {
                    data.extend(axis.to_be_bytes());
                }
                rustolia::menu::write_stack(&mut data, &live.registry, item.as_ref()).ok()?;
            }
            PickTarget::Crystal {
                id,
                uuid,
                pose,
                showing_base,
            } => {
                data.push(4);
                data.extend(id.to_be_bytes());
                data.extend(uuid);
                for axis in pose.pos {
                    data.extend(axis.to_be_bytes());
                }
                data.push(u8::from(showing_base));
            }
            target @ PickTarget::Stand { .. } => {
                data.push(5);
                stand(&mut data, &live, target)?;
            }
        }
        let line = frame.event_reply(&live.players, callback, sender, 195, data)?;
        let (target, source) = line.strip_prefix("pick ")?.split_once(' ')?;
        let target = target.parse().ok()?;
        let source = source.parse().ok()?;
        ((0..9).contains(&target) && (-1..36).contains(&source)).then_some((target, source))
    })
}

pub(super) fn stand(
    data: &mut Vec<u8>,
    live: &super::LiveAccess,
    target: PickTarget,
) -> Option<()> {
    let PickTarget::Stand {
        id,
        uuid,
        pose,
        health,
        fire,
        appearance,
        equipment,
    } = target
    else {
        return None;
    };
    data.extend(id.to_be_bytes());
    write_mob(live, data, uuid, "minecraft:armor_stand", pose, health)?;
    data.extend(fire.to_be_bytes());
    super::stands::write_appearance(data, &appearance);
    for item in equipment.iter() {
        rustolia::menu::write_stack(data, &live.registry, item.as_ref()).ok()?;
    }
    Some(())
}

pub(super) fn name(callback: Dispatch) -> NameEntityEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !live.players.owns_entity(event.player)
            || i32::from(super::dimensions::code(
                live.players.dimension(event.player)?,
            )) != frame.dimension()
        {
            return None;
        }
        let mut data = vec![
            u8::from(event.stand.is_some()),
            u8::from(event.persistent),
            u8::from(event.original.is_some()),
        ];
        for name in std::iter::once(&event.name).chain(event.original.as_ref()) {
            data.extend(u16::try_from(name.len()).ok()?.to_be_bytes());
            data.extend(name.as_bytes());
        }
        match (event.mob, event.stand) {
            (Some(mob), None) if event.owner.owns(mob.pose.chunk()) => {
                data.extend(event.entity.to_be_bytes());
                write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            }
            (None, Some(target)) => {
                if !matches!(&target, PickTarget::Stand { id, pose, .. }
                    if *id == event.entity && event.owner.owns(pose.chunk()))
                {
                    return None;
                }
                stand(&mut data, &live, target)?;
            }
            _ => return None,
        }
        let reply = frame.event_reply(&live.players, callback, event.player, 206, data)?;
        let (flag, value) = reply.split_once(' ')?;
        let persistent = flag.parse().ok()?;
        let name = if value == "clear" {
            None
        } else {
            Some(value.strip_prefix("name ")?.to_owned())
        };
        Some(NameEntityReply { name, persistent })
    })
}
