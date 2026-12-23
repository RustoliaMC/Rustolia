//! End crystal placement and damage occur on the active player's owner.
//! The blast subsequently runs without an attached entity or sender.
use super::{Frame, dimensions, explosion, live_access};
use crate::commands::Dispatch;
use rustolia::play::{CrystalPlaceEvents, CrystalPrimeEvents, EntityExplodeEvents};
use rustolia::region::ChunkPos;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) fn actor(input: &mut Vec<u8>, id: i32, uuid: [u8; 16], center: [f64; 3], base: bool) {
    input.extend(id.to_be_bytes());
    input.extend(uuid);
    for axis in center {
        input.extend(axis.to_be_bytes());
    }
    input.push(u8::from(base));
}

fn owner(center: [f64; 3]) -> ChunkPos {
    ChunkPos::new(
        (center[0].floor() as i32) >> 4,
        (center[2].floor() as i32) >> 4,
    )
}

pub(super) fn place(callback: Dispatch) -> CrystalPlaceEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let (id, frame) = Frame::player(&live, event.player, &event.owner, event.chunk)?;
            if !frame.captures(event.pos) || event.hand > 1 || event.face > 5 {
                return None;
            }
            let mut input = Vec::with_capacity(59);
            actor(&mut input, event.entity, event.uuid, event.center, false);
            input.extend([event.hand as u8, event.face as u8]);
            for axis in event.pos {
                input.extend(axis.to_be_bytes());
            }
            frame.event_reply(&live.players, callback, id, 88, input)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn prime(callback: Dispatch) -> CrystalPrimeEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let key = owner(event.center);
        if !event.owner.owns(key) {
            return None;
        }
        let frame = Frame::in_world(
            &live,
            i32::from(dimensions::code(event.dimension)),
            &event.owner,
            [(key, event.chunk)].into(),
        )?;
        let mut input = Vec::with_capacity(49);
        actor(
            &mut input,
            event.entity,
            event.uuid,
            event.center,
            event.showing_base,
        );
        let (sender, action) = if let Some((id, damage)) = event.direct_hit {
            if !live.players.owns_entity(id) || live.players.dimension(id)? != event.dimension {
                return None;
            }
            input.extend(damage.to_be_bytes());
            (id, 86)
        } else {
            (-1, 214)
        };
        let reply = frame.event_reply(&live.players, callback, sender, action, input)?;
        let (radius, fire) = reply.split_once(' ')?;
        Some((radius.parse().ok()?, fire.parse().ok()?))
    })
}

pub(super) fn explode(callback: Dispatch) -> EntityExplodeEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let limit = if event.fireball.is_some() || event.tnt.is_some() {
            explosion::MAX_ENTITY_BLOCKS
        } else {
            explosion::MAX_BLOCKS
        };
        if event.blocks.len() > limit || !event.owner.owns(owner(event.center)) {
            return None;
        }
        let frame = Frame::in_world(
            &live,
            i32::from(dimensions::code(event.dimension)),
            &event.owner,
            event.chunks,
        )?;
        let mut input = Vec::with_capacity(84 + 12 * event.blocks.len());
        let (action, chance) = if let Some(shot) = event.fireball {
            if !shot.explosion
                || shot.power.is_none()
                || shot.id != event.entity
                || shot.uuid != event.uuid
                || shot.pose.pos != event.center
                || !event.radius.is_finite()
                || event.radius < 0.
            {
                return None;
            }
            input.extend(super::fireballs::actor(&shot)?);
            input.push(u8::from(event.decay));
            let chance = if event.decay && event.radius > 1. {
                event.radius.recip()
            } else {
                1.
            };
            input.extend(chance.to_be_bytes());
            (231, chance)
        } else if let Some(source) = event.tnt {
            if event.creeper.is_some()
                || event.dragon.is_some()
                || source.id != event.entity
                || source.uuid != event.uuid
                || !event.radius.is_finite()
                || event.radius < 0.
                || !event.owner.owns(source.pose.chunk())
            {
                return None;
            }
            input.push(9);
            super::tnt::actor(&mut input, source)?;
            for axis in event.center {
                input.extend(axis.to_be_bytes());
            }
            let chance = if event.decay && event.radius > 1. {
                event.radius.recip()
            } else {
                1.
            };
            input.push(u8::from(event.decay));
            input.extend(chance.to_be_bytes());
            (204, chance)
        } else if let Some((pose, health, powered, radius)) = event.creeper {
            if event.dragon.is_some()
                || pose.pos != event.center
                || !radius.is_finite()
                || radius <= 0.
            {
                return None;
            }
            super::creepers::actor(
                &mut input,
                event.entity,
                event.uuid,
                pose,
                health,
                powered,
                false,
            );
            input.extend(radius.to_be_bytes());
            input.push(u8::from(event.decay));
            (121, if event.decay { radius.recip() } else { 1. })
        } else if let Some((pose, health)) = event.dragon {
            if event.dimension != rustolia::level::BuiltinDimension::End
                || event.blocks.is_empty()
                || event.center != pose.pos
                || !health.is_finite()
                || health < 0.
            {
                return None;
            }
            input.extend(event.entity.to_be_bytes());
            super::write_mob(
                &live,
                &mut input,
                event.uuid,
                "minecraft:ender_dragon",
                pose,
                health,
            )?;
            (99, 0.)
        } else {
            actor(
                &mut input,
                event.entity,
                event.uuid,
                event.center,
                event.showing_base,
            );
            if event.plugin_source {
                input[44] = 2;
            }
            input.push(u8::from(event.decay));
            let chance = if event.decay && event.radius > 1. {
                event.radius.recip()
            } else {
                1.0
            };
            input.extend(chance.to_be_bytes());
            (87, chance)
        };
        let mut seen = HashSet::with_capacity(event.blocks.len());
        for &pos in &event.blocks {
            if !frame.captures(pos) || !seen.insert(pos) {
                return None;
            }
            for axis in pos {
                input.extend(axis.to_be_bytes());
            }
        }
        let reply = frame.event_reply(&live.players, callback, -1, action, input)?;
        explosion::decision(reply, event.blocks, chance)
    })
}
