//! EntityInsideBlock, EntityPortalEnter and pre/post Canvas transfer events.
//! The current entity is captured only on its actual region and dimension.
use super::{Frame, animals::write_mob, dimensions::code, live_access};
use crate::commands::{Dispatch, movement};
use rustolia::chunk_wire::ChunkIds;
use rustolia::level::BuiltinDimension;
use rustolia::play::{MobPortalAction, MobPortalDecision, MobPortalEvents, PortalActor};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> MobPortalEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let action = match event.action {
            MobPortalAction::Inside => 0,
            MobPortalAction::Enter => 1,
            MobPortalAction::Transfer => 2,
            MobPortalAction::Post => 3,
        };
        let current = if action == 3 { event.to } else { event.from };
        let key = event.pose.chunk();
        if !event.owner.owns(key) || event.id <= 0 {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if i32::from(code(current)) != frame.dimension() || !frame.captures(event.pos) {
            return None;
        }
        let mut data = vec![
            action,
            u8::from(event.end),
            code(event.from),
            code(event.to),
        ];
        for value in event.pos {
            data.extend(value.to_be_bytes());
        }
        if let Some(to) = event.gateway {
            data[1] = 2;
            if action >= 2 {
                data.extend(movement::positions([event.origin, to]));
            }
        }
        let (sender, route) = match event.actor {
            PortalActor::Mob => {
                if event.health <= 0.0 {
                    return None;
                }
                data.extend(event.id.to_be_bytes());
                write_mob(
                    &live,
                    &mut data,
                    event.uuid,
                    event.kind,
                    event.pose,
                    event.health,
                )?;
                (-1, 185)
            }
            PortalActor::Item(item) => {
                if item.id() != event.id
                    || item.uuid() != event.uuid
                    || item.chunk() != key
                    || item.item().is_none()
                {
                    return None;
                }
                data[0] |= 4;
                super::drops::encode(&mut data, &item, &live.registry)?;
                (-1, 185)
            }
            PortalActor::Orb(orb) => {
                if orb.id() != event.id || orb.uuid() != event.uuid || orb.chunk() != key {
                    return None;
                }
                data[0] |= 8;
                data.extend(crate::commands::experience::encode(&orb, 0)?);
                (-1, 185)
            }
            PortalActor::Bullet {
                shooter,
                target,
                ticks,
                left_owner,
            } => {
                data.push(0);
                super::entity_pose(&mut data, (event.id, event.uuid, event.pose));
                data.extend(shooter);
                data.extend(ticks.to_be_bytes());
                data.push(u8::from(left_owner));
                if let Some(uuid) = target {
                    data.extend(uuid);
                }
                (-1, 197)
            }
            PortalActor::DragonFireball {
                shooter,
                ticks,
                left_owner,
            } => {
                data.push(1);
                super::entity_pose(&mut data, (event.id, event.uuid, event.pose));
                data.extend(shooter);
                data.extend(ticks.to_be_bytes());
                data.push(u8::from(left_owner));
                (-1, 197)
            }
            PortalActor::Vehicle(vehicle) => {
                if vehicle.id != event.id
                    || vehicle.uuid != event.uuid
                    || vehicle.pose != event.pose
                {
                    return None;
                }
                data.push(2);
                super::boats::encode(&mut data, &live, vehicle)?;
                (-1, 197)
            }
            PortalActor::Falling {
                state,
                start,
                ticks,
            } => {
                data.push(3);
                for axis in start {
                    data.extend(axis.to_be_bytes());
                }
                super::falling(
                    &mut data,
                    event.id,
                    event.uuid,
                    event.pose,
                    live.registry.block_id(&state)?,
                    ticks,
                );
                (-1, 197)
            }
            PortalActor::Stand {
                fire,
                appearance,
                equipment,
            } => {
                data.push(4);
                data.extend(event.id.to_be_bytes());
                write_mob(
                    &live,
                    &mut data,
                    event.uuid,
                    event.kind,
                    event.pose,
                    event.health,
                )?;
                data.extend(fire.to_be_bytes());
                super::stands::write_appearance(&mut data, &appearance);
                for item in equipment.iter() {
                    rustolia::menu::write_stack(&mut data, &live.registry, item.as_ref()).ok()?;
                }
                (-1, 197)
            }
            PortalActor::Tnt {
                source,
                fuse,
                incendiary,
                yield_radius,
            } => {
                data.push(5);
                super::tnt::primed(
                    &mut data,
                    (event.id, event.uuid, event.pose),
                    fuse,
                    yield_radius,
                    incendiary,
                    source,
                )?;
                (-1, 197)
            }
            PortalActor::Projectile(impact) => {
                if !Arc::ptr_eq(&event.owner, &impact.owner)
                    || impact.projectile != event.id
                    || impact.uuid != event.uuid
                    || impact.pose != event.pose
                {
                    return None;
                }
                let (shooter, mut actor, tag) = super::environment::projectile(&live, *impact)?;
                actor.extend(data);
                actor.push(tag);
                data = actor;
                (shooter, 192)
            }
        };
        let reply = frame.event_reply(&live.players, callback, sender, route, data)?;
        if action != 2 || reply == "allow" {
            return (reply == "allow").then_some(MobPortalDecision {
                to: event.to,
                destination: None,
            });
        }
        let route = reply.strip_prefix("world ")?;
        let (key, destination) = if event.gateway.is_some() {
            let (key, location) = route.split_once(' ')?;
            (key, Some(movement::read(location)?))
        } else {
            (route, None)
        };
        let to = [
            BuiltinDimension::Overworld,
            BuiltinDimension::Nether,
            BuiltinDimension::End,
        ]
        .into_iter()
        .find(|&dimension| {
            dimension.id() == key && live.dimension(i32::from(code(dimension))).is_some()
        })?;
        Some(MobPortalDecision { to, destination })
    })
}
