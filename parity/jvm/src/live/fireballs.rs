//! Owner snapshots for small fireball and wind-charge damage.
use super::{Frame, live_access, write_mob};
use crate::commands::Dispatch;
use rustolia::play::{FireballHit, SmallFireballEvents};
use std::sync::Arc;

pub(super) fn launches(callback: Dispatch) -> SmallFireballEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            if !event.owner.owns(event.projectile.pose.chunk()) {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            frame.event_reply(&live.players, callback, -1, 112, actor(&event.projectile)?)
        };
        super::arrows::launch_reply(&attempt()?, event.projectile.pose.motion)
    })
}

pub(super) fn prime(callback: Dispatch) -> rustolia::play::FireballPrimeEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        event.projectile.power?;
        if event.chunk.pos() != event.projectile.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let data = actor(&event.projectile)?;
        let reply = frame.event_reply(&live.players, callback, -1, 231, data)?;
        let (radius, fire) = reply.strip_prefix("prime ")?.split_once(' ')?;
        let radius = radius.parse::<f32>().ok()?;
        (radius.is_finite() && radius >= 0.).then_some((radius, fire.parse().ok()?))
    })
}

pub(crate) fn wind(shot: &rustolia::play::WindContact) -> Option<Vec<u8>> {
    let mut data = Vec::with_capacity(181);
    super::entity_pose(&mut data, (shot.id, shot.uuid, shot.pose));
    data.extend(shot.owner.to_be_bytes());
    data.extend(shot.shooter);
    data.push(
        u8::from(shot.breeze)
            | (u8::from(shot.left_shooter) << 1)
            | (u8::from(shot.shooter_mob.is_some()) << 2),
    );
    data.extend(shot.ticks.to_be_bytes());
    if let Some(mob) = &shot.shooter_mob {
        if !shot.breeze || mob.uuid != shot.shooter || mob.kind != "minecraft:breeze" {
            return None;
        }
        let live = live_access()?;
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    Some(data)
}

pub(crate) fn actor(shot: &FireballHit) -> Option<Vec<u8>> {
    let mut data = Vec::with_capacity(181);
    data.extend(shot.id.to_be_bytes());
    data.extend(shot.uuid);
    for v in shot.pose.pos.into_iter().chain(shot.pose.motion) {
        data.extend(v.to_be_bytes());
    }
    for a in shot.pose.rotation {
        data.extend(a.to_be_bytes());
    }
    data.extend(shot.owner.to_be_bytes());
    data.extend(shot.shooter);
    data.push(
        u8::from(shot.incendiary)
            | (u8::from(shot.left_shooter) << 1)
            | (u8::from(shot.shooter_mob.is_some()) << 2)
            | (u8::from(shot.power.is_some()) << 3)
            | (u8::from(shot.explosion) << 4)
            | (u8::from(shot.wither.is_some()) << 5)
            | (u8::from(shot.wither == Some(true)) << 6)
            | (u8::from(shot.spawn) << 7),
    );
    // A negative age marks an extended snapshot with a fractional Bukkit yield.
    let ticks = if shot.yield_override.is_some() {
        !shot.ticks
    } else {
        shot.ticks
    };
    data.extend(ticks.to_be_bytes());
    if let Some(radius) = shot.yield_override {
        data.extend(radius.to_be_bytes());
    }
    if let Some(power) = shot.power {
        data.push(power as u8);
    }
    if let Some(mob) = &shot.shooter_mob {
        let kind = if shot.spawn || shot.wither.is_some() {
            "minecraft:wither"
        } else if shot.power.is_some() {
            "minecraft:ghast"
        } else {
            "minecraft:blaze"
        };
        if mob.uuid != shot.shooter || mob.kind != kind {
            return None;
        }
        let live = live_access()?;
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    Some(data)
}
