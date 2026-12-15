//! Mob bow use and the direct arrow actor captured by each impact owner.
use super::{Frame, entity_pose, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::{ArrowEvents, ArrowSource};
use std::sync::Arc;

pub(super) fn launches(callback: Dispatch) -> ArrowEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let shot = &event.arrow;
        if shot.player || shot.shooter_mob.is_none() || !event.owner.owns(shot.pose.chunk()) {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let line = frame.event_reply(&live.players, callback, -1, 130, actor(shot)?)?;
        let mut values = line.strip_prefix("velocity ")?.split(' ');
        let mut motion = [0f64; 3];
        for speed in &mut motion {
            *speed = values.next()?.parse().ok()?;
            if !speed.is_finite() || speed.abs() > 16. {
                return None;
            }
        }
        values.next().is_none().then_some(motion)
    })
}

pub(super) fn pickup(callback: Dispatch) -> rustolia::play::ArrowPickupEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let shot = &event.arrow;
        if !shot.embedded
            || shot.pickup != 1
            || shot.shake != 0
            || !live.players.owns_entity(event.actor)
            || shot.pose.chunk() != event.chunk.pos()
        {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if frame.dimension()
            != i32::from(super::dimensions::code(
                live.players.dimension(event.actor)?,
            ))
        {
            return None;
        }
        let mut data = actor(shot)?;
        super::drops::encode(&mut data, &event.dropped, &live.registry)?;
        let result = frame.event_reply(&live.players, callback, event.actor, 138, data)?;
        let mut item = event.dropped.item().cloned();
        live.apply_item(&mut item, result.strip_prefix("pickup ")?.parse().ok()?)?;
        item
    })
}

pub(crate) fn ammo(data: &mut Vec<u8>, item: &str, potion: Option<u32>, pickup: u8) -> Option<()> {
    if pickup > 2 {
        return None;
    }
    data.push(pickup);
    data.push(match item {
        "minecraft:arrow" => 0,
        "minecraft:tipped_arrow" => 1,
        "minecraft:spectral_arrow" => 2,
        _ => return None,
    });
    data.extend(potion.unwrap_or(u32::MAX).to_be_bytes());
    Some(())
}

pub(crate) fn actor(shot: &ArrowSource) -> Option<Vec<u8>> {
    let live = live_access()?;
    let mut data = Vec::with_capacity(195);
    entity_pose(&mut data, (shot.id, shot.uuid, shot.pose));
    data.extend(shot.owner.to_be_bytes());
    data.extend(shot.shooter);
    data.extend(shot.ticks.to_be_bytes());
    data.push(
        // The two coating bits distinguish plain, Stray, Bogged and Parched.
        u8::from(shot.stray || shot.parched)
            | (u8::from(shot.shooter_mob.is_some()) << 1)
            | (u8::from(shot.player) << 2)
            | (u8::from(shot.burning) << 3)
            | (u8::from(shot.critical) << 4)
            | (u8::from(shot.left_shooter) << 5)
            | (u8::from(shot.embedded) << 6)
            | (u8::from(shot.bogged || shot.parched) << 7),
    );
    data.extend(shot.base_damage.to_be_bytes());
    let potion = match shot.ammo.base_potion() {
        Some(key) => Some(live.registry.id("minecraft:potion", &key)?),
        None => None,
    };
    let trident = shot.ammo.id == "minecraft:trident";
    if trident && shot.player {
        if shot.ammo.count != 1
            || shot.pillager
            || shot.stray
            || shot.bogged
            || shot.parched
            || shot.critical
            || shot.pickup > 2
            || shot.shooter_mob.is_some()
        {
            return None;
        }
        data.extend([shot.pickup, 5]);
        data.extend(u32::MAX.to_be_bytes());
        rustolia::menu::write_stack(&mut data, &live.registry, Some(&shot.ammo)).ok()?;
    } else if trident {
        if shot.ammo.count != 1
            || shot.ammo.has_components()
            || shot.pillager
            || shot.stray
            || shot.bogged
            || shot.parched
            || shot.critical
            || shot.pickup != 0
        {
            return None;
        }
        data.extend([0, 4]);
        data.extend(u32::MAX.to_be_bytes());
    } else if shot.pillager {
        if shot.player
            || shot.stray
            || shot.bogged
            || shot.parched
            || shot.ammo.id != "minecraft:arrow"
            || potion.is_some()
            || shot.pickup != 0
        {
            return None;
        }
        // Ammo kind 3 is an ordinary arrow shot by a mob crossbow.
        data.extend([shot.pickup, 3]);
        data.extend(u32::MAX.to_be_bytes());
    } else {
        ammo(&mut data, &shot.ammo.id, potion, shot.pickup)?;
    }
    if let Some(mob) = &shot.shooter_mob {
        let expected = if trident {
            "minecraft:drowned"
        } else if shot.pillager {
            match mob.kind {
                "minecraft:pillager" | "minecraft:piglin" => mob.kind,
                _ => return None,
            }
        } else if shot.parched {
            "minecraft:parched"
        } else if shot.bogged {
            "minecraft:bogged"
        } else if shot.stray {
            "minecraft:stray"
        } else {
            "minecraft:skeleton"
        };
        if shot.player || mob.uuid != shot.shooter || mob.kind != expected {
            return None;
        }
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    Some(data)
}
