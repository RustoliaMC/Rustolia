//! Read-only boat snapshots on the owner of the interaction.
use super::{Frame, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::BoatPlaceEvents;
use std::sync::Arc;

pub(super) fn cart(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:minecart"
            | "minecraft:chest_minecart"
            | "minecraft:hopper_minecart"
            | "minecraft:furnace_minecart"
            | "minecraft:tnt_minecart"
    )
}

pub(super) fn place(callback: Dispatch) -> BoatPlaceEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let (id, frame) = Frame::player(&live, event.player, &event.owner, event.chunk)?;
            if !frame.captures(event.pos)
                || !event.owner.owns(event.pose.chunk())
                || event.hand > 1
                || event.face > 5
                || event.face < 2 && !cart(event.kind)
            {
                return None;
            }
            let mut data = vec![event.hand as u8, event.face as u8];
            data.extend(event.entity.to_be_bytes());
            write_mob(&live, &mut data, event.uuid, event.kind, event.pose, 0.)?;
            for axis in event.pos {
                data.extend(axis.to_be_bytes());
            }
            frame.event_reply(&live.players, callback, id, 97, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

fn rider(
    data: &mut Vec<u8>,
    live: &super::LiveAccess,
    id: i32,
    mob: rustolia::play::HitMob,
) -> Option<()> {
    data.extend(id.to_be_bytes());
    write_mob(live, data, mob.uuid, mob.kind, mob.pose, mob.health)
}

pub(super) fn passengers(
    data: &mut Vec<u8>,
    live: &super::LiveAccess,
    ids: Vec<i32>,
    occupant: Option<rustolia::play::HitMob>,
) -> Option<()> {
    if let Some(mob) = occupant {
        let (&id, players) = ids.split_last()?;
        if players.len() > 1 {
            return None;
        }
        for player in players {
            data.extend(player.to_be_bytes());
        }
        rider(data, live, id, mob)?;
    } else {
        for id in ids {
            data.extend(id.to_be_bytes());
        }
    }
    Some(())
}

pub(super) fn encode(
    data: &mut Vec<u8>,
    live: &super::LiveAccess,
    vehicle: rustolia::play::VehicleSnapshot,
) -> Option<()> {
    if vehicle.passengers.len() > 2 {
        return None;
    }
    data.push(if vehicle.occupant.is_some() {
        0x80 | (vehicle.passengers.len().checked_sub(1)? as u8)
    } else {
        vehicle.passengers.len() as u8
    });
    data.extend(vehicle.id.to_be_bytes());
    write_mob(live, data, vehicle.uuid, vehicle.kind, vehicle.pose, 0.)?;
    passengers(data, live, vehicle.passengers, vehicle.occupant)
}

pub(super) fn vehicles(callback: Dispatch) -> rustolia::play::VehicleEvents {
    Arc::new(move |event| {
        let attempt = || {
            use rustolia::play::VehicleAction;
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            let mut data = Vec::new();
            encode(&mut data, &live, event.vehicle)?;
            let mut sender = -1;
            match event.action {
                VehicleAction::Tick(old) => {
                    data.push(0);
                    for axis in old.pos {
                        data.extend(axis.to_be_bytes());
                    }
                    for angle in old.rotation {
                        data.extend(angle.to_be_bytes());
                    }
                }
                VehicleAction::LilyPad(pos) => {
                    data.push(4);
                    for axis in pos {
                        data.extend(axis.to_be_bytes());
                    }
                }
                VehicleAction::BubbleColumn(pos) => {
                    data.push(5);
                    for axis in pos {
                        data.extend(axis.to_be_bytes());
                    }
                }
                VehicleAction::Cart(other) => {
                    data.push(1);
                    encode(&mut data, &live, other)?;
                }
                VehicleAction::Mob {
                    id,
                    mob,
                    action,
                    forced,
                } => {
                    use rustolia::play::RideAction;
                    data.push(3);
                    data.push(match action {
                        None => 0,
                        Some(RideAction::Enter) => 1,
                        Some(RideAction::Mount) => 2,
                        Some(RideAction::Exit) => 3,
                        Some(RideAction::Dismount) => 4,
                        Some(RideAction::Create) => return None,
                    });
                    data.push(u8::from(forced));
                    rider(&mut data, &live, id, mob)?;
                }
                VehicleAction::Player(id) => {
                    if !live.players.owns_entity(id)
                        || i32::from(super::dimensions::code(live.players.dimension(id)?))
                            != frame.dimension()
                    {
                        return None;
                    }
                    data.push(2);
                    sender = id;
                }
            }
            frame.event_reply(&live.players, callback, sender, 151, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn damage(callback: Dispatch) -> rustolia::play::BoatDamageEvents {
    Arc::new(move |event| {
        if event.attacker <= 0 && !event.pre && event.blast.is_none() && event.hazard.is_none() {
            // The direct-damage bridge requires a player sender. An
            // ownerless projectile can still be vetoed by ProjectileHitEvent.
            return Some(event.damage);
        }
        let live = live_access()?;
        if event.chunk.pos() != event.pose.chunk()
            || !event.damage.is_finite()
            || event.passengers.len() > 2
        {
            return None;
        }
        let frame = if let Some((_, _, block, _)) = &event.hazard
            && block.pos() != event.chunk.pos()
        {
            Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                [
                    (block.pos(), block.clone()),
                    (event.chunk.pos(), event.chunk),
                ]
                .into(),
            )?
        } else {
            Frame::local(&live, &event.owner, event.chunk)?
        };
        let reply = if event.blast.is_some() || event.hazard.is_some() {
            use rustolia::play::{BoatHazard, TntCause};
            if event.pre {
                return None;
            }
            let mut input = vec![u8::from(event.destroy)];
            input.extend(event.damage.to_be_bytes());
            if let Some((_, _, _, fire)) = &event.hazard {
                input[0] |= 0x80;
                input.extend(fire.to_be_bytes());
            }
            encode(
                &mut input,
                &live,
                rustolia::play::VehicleSnapshot {
                    id: event.entity,
                    uuid: event.uuid,
                    kind: event.kind,
                    pose: event.pose,
                    passengers: event.passengers,
                    occupant: event.occupant,
                },
            )?;
            if let Some((cause, pos, _, _)) = event.hazard {
                let id: i32 = match cause {
                    BoatHazard::OnFire => -6,
                    BoatHazard::Fire => -7,
                    BoatHazard::Lava => -8,
                    BoatHazard::Cactus => -9,
                    BoatHazard::Inside => -10,
                    BoatHazard::Combust => -11,
                };
                input.extend(id.to_be_bytes());
                if cause != BoatHazard::OnFire {
                    if !frame.captures(pos) {
                        return None;
                    }
                    for axis in pos {
                        input.extend(axis.to_be_bytes());
                    }
                }
                let line = frame.event_reply(&live.players, callback, -1, 215, input)?;
                return if cause == BoatHazard::Inside || event.destroy {
                    (line == "allow").then_some(event.damage)
                } else {
                    let prefix = if cause == BoatHazard::Combust {
                        "ignite "
                    } else {
                        "damage "
                    };
                    line.strip_prefix(prefix)?
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                };
            }
            let blast = event.blast?;
            // LifeEvents.explosionIn shares these actor encodings with
            // player damage. Pillars have no direct entity or prior state.
            match blast.source {
                TntCause::Block(pos) => {
                    if let Some(state) = blast.prior {
                        input.extend((-4i32).to_be_bytes());
                        for axis in pos {
                            input.extend(axis.to_be_bytes());
                        }
                        input.extend(state.to_be_bytes());
                    } else {
                        input.extend((-3i32).to_be_bytes());
                    }
                }
                TntCause::Tnt(source) => {
                    input.extend((-5i32).to_be_bytes());
                    input.push(u8::from(blast.attributed));
                    super::tnt::actor(&mut input, source)?;
                }
                TntCause::Creeper(mob) => {
                    input.extend((-2i32).to_be_bytes());
                    super::creepers::actor(
                        &mut input,
                        mob.id,
                        mob.uuid,
                        mob.pose,
                        mob.health,
                        mob.powered,
                        false,
                    );
                }
                TntCause::Fireball(shot) => {
                    input.extend((-20i32).to_be_bytes());
                    input.extend(super::fireballs::actor(&shot)?);
                }
                TntCause::Crystal((id, uuid, center, base)) => {
                    input.extend(
                        (if event.attacker > 0 {
                            event.attacker
                        } else {
                            -1
                        })
                        .to_be_bytes(),
                    );
                    super::crystals::actor(&mut input, id, uuid, center, base);
                }
            }
            frame.event_reply(&live.players, callback, -1, 215, input)?
        } else {
            if !live.players.owns_entity(event.attacker)
                || i32::from(super::dimensions::code(
                    live.players.dimension(event.attacker)?,
                )) != frame.dimension()
            {
                return None;
            }
            let mut input = vec![u8::from(event.pre), u8::from(event.destroy)];
            input.extend(event.entity.to_be_bytes());
            write_mob(&live, &mut input, event.uuid, event.kind, event.pose, 0.)?;
            input.extend(event.damage.to_be_bytes());
            passengers(&mut input, &live, event.passengers, event.occupant)?;
            frame.event_reply(&live.players, callback, event.attacker, 98, input)?
        };
        match (event.pre, event.destroy, reply.as_str()) {
            (true, false, "allow") => Some(1.),
            (true, false, "keep") => Some(0.),
            (false, true, "allow") => Some(event.damage),
            (false, false, line) => line
                .strip_prefix("damage ")?
                .parse::<f32>()
                .ok()
                .filter(|amount| amount.is_finite()),
            _ => None,
        }
    })
}
