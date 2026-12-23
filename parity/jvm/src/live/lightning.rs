use super::{Frame, entity_pose, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::{HitMob, LightningAction, LightningEvents, LightningVehicleAction};
use std::sync::Arc;

pub(super) fn traps(callback: Dispatch) -> rustolia::play::SkeletonTrapEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let horse = event.horse;
            if horse.kind != "minecraft:skeleton_horse"
                || event.chunk.pos() != horse.pose.chunk()
                || event.players.is_empty()
                || event.players.len() > 65535
            {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut data = event.trap_time.to_be_bytes().to_vec();
            data.extend(event.entity.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                horse.uuid,
                horse.kind,
                horse.pose,
                horse.health,
            )?;
            for player in event.players {
                if !live.players.owns_entity(player)
                    || i32::from(super::dimensions::code(live.players.dimension(player)?))
                        != frame.dimension()
                {
                    return None;
                }
                data.extend(player.to_be_bytes());
            }
            frame.event_reply(&live.players, callback, -1, 239, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn provider(callback: Dispatch) -> LightningEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let anchor = match &event.action {
            LightningAction::Command
            | LightningAction::Weather
            | LightningAction::Trap
            | LightningAction::WeatherTrap => event.bolt.2.chunk(),
            LightningAction::Combust(_, target) => target.pose.chunk(),
            LightningAction::Item(item) => item.chunk(),
            LightningAction::PigZap { pig, .. } => pig.pose.chunk(),
            LightningAction::VillagerZap { villager, .. } => villager.pose.chunk(),
            LightningAction::Vehicle { vehicle, .. } => vehicle.pose.chunk(),
            LightningAction::Crystal { pose, .. } => pose.chunk(),
        };
        if anchor != event.chunk.pos() || !event.owner.owns(event.bolt.2.chunk()) {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::new();
        entity_pose(&mut data, event.bolt);
        let mob = |bytes: &mut Vec<u8>, id: i32, actor: HitMob| {
            if !event.owner.owns(actor.pose.chunk()) || id == event.bolt.0 {
                return None;
            }
            bytes.extend(id.to_be_bytes());
            write_mob(
                &live,
                bytes,
                actor.uuid,
                actor.kind,
                actor.pose,
                actor.health,
            )
        };
        let mut reply_prefix = None;
        let action = match event.action {
            LightningAction::Command => {
                data.push(0);
                124
            }
            LightningAction::Weather => {
                data.push(1);
                124
            }
            LightningAction::Trap => {
                data.push(2);
                124
            }
            LightningAction::WeatherTrap => {
                data.push(3);
                124
            }
            LightningAction::Item(item) => {
                super::drops::encode(&mut data, &item, &live.registry)?;
                134
            }
            LightningAction::Combust(id, actor) => {
                mob(&mut data, id, actor)?;
                reply_prefix = Some("combust ");
                125
            }
            LightningAction::PigZap {
                pig_id,
                pig,
                piglin_id,
                piglin,
            }
            | LightningAction::VillagerZap {
                villager_id: pig_id,
                villager: pig,
                witch_id: piglin_id,
                witch: piglin,
            } => {
                if pig_id == piglin_id {
                    return None;
                }
                mob(&mut data, pig_id, pig)?;
                mob(&mut data, piglin_id, piglin)?;
                126
            }
            LightningAction::Vehicle {
                vehicle,
                fire_ticks,
                action,
            } => {
                let (kind, amount) = match action {
                    LightningVehicleAction::Combust => {
                        reply_prefix = Some("combust ");
                        (0, 8.)
                    }
                    LightningVehicleAction::Damage(amount) => {
                        reply_prefix = Some("damage ");
                        (1, amount)
                    }
                    LightningVehicleAction::Destroy(amount) => (2, amount),
                };
                data.push(kind);
                data.extend(amount.to_be_bytes());
                data.extend(fire_ticks.to_be_bytes());
                super::boats::encode(&mut data, &live, *vehicle)?;
                240
            }
            LightningAction::Crystal {
                id,
                uuid,
                pose,
                showing_base,
                damage,
            } => {
                if damage.is_none() {
                    reply_prefix = Some("combust ");
                }
                data.push(if damage.is_some() { 3 } else { 4 });
                data.extend(damage.unwrap_or(8.).to_be_bytes());
                super::crystals::actor(&mut data, id, uuid, pose.pos, showing_base);
                240
            }
        };
        let result = frame.event_reply(&live.players, callback, -1, action, data)?;
        if let Some(prefix) = reply_prefix {
            let value = result.strip_prefix(prefix)?.parse::<f32>().ok()?;
            value.is_finite().then_some(value)
        } else {
            (result == "allow").then_some(0.)
        }
    })
}
