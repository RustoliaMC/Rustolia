use super::{Frame, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::effects::{Details, Kind};
use rustolia::play::{BeaconAction, BeaconEvents};
use std::sync::Arc;

fn effect(live: &super::LiveAccess, kind: Option<Kind>) -> Option<i32> {
    match kind {
        None => Some(-1),
        Some(kind) => i32::try_from(live.registry.id("minecraft:mob_effect", kind.name())?).ok(),
    }
}

pub(super) fn encode_snapshot(
    live: &super::LiveAccess,
    input: &mut Vec<u8>,
    beacon: &rustolia::chunk::Beacon,
) -> Option<()> {
    input.extend(beacon.levels.to_be_bytes());
    input.extend(effect(live, beacon.primary)?.to_be_bytes());
    input.extend(effect(live, beacon.secondary)?.to_be_bytes());
    input.extend(beacon.range.to_be_bytes());
    Some(())
}

pub(super) fn provider(callback: Dispatch) -> BeaconEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let [x, _, z] = event.pos;
        if event.chunk.pos() != super::ChunkPos::new(x >> 4, z >> 4) {
            return None;
        }
        let beacon = event.chunk.beacon(event.pos).ok()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let actor = match (event.action, event.player) {
            (BeaconAction::Active(_), None) => -1,
            (BeaconAction::Change { .. } | BeaconAction::Effect { .. }, Some(id))
                if live.players.owns_entity(id)
                    && i32::from(dimensions::code(live.players.dimension(id)?))
                        == frame.dimension() =>
            {
                id
            }
            _ => return None,
        };
        let mut input = Vec::with_capacity(44);
        for axis in event.pos {
            input.extend(axis.to_be_bytes());
        }
        encode_snapshot(&live, &mut input, &beacon)?;
        match event.action {
            BeaconAction::Active(active) => input.push(u8::from(active)),
            BeaconAction::Change {
                primary,
                secondary,
                consume,
            } => {
                input.push(2);
                input.extend(effect(&live, primary)?.to_be_bytes());
                input.extend(effect(&live, secondary)?.to_be_bytes());
                input.push(u8::from(consume));
            }
            BeaconAction::Effect {
                primary,
                kind,
                details,
            } => {
                input.push(3);
                input.push(u8::from(primary));
                input.extend(effect(&live, Some(kind))?.to_be_bytes());
                input.extend(details.duration.to_be_bytes());
                input.push(details.amplifier);
                input.push(
                    u8::from(details.ambient)
                        | u8::from(details.visible) << 1
                        | u8::from(details.icon) << 2,
                );
            }
        }
        let reply = frame.event_reply(&live.players, callback, actor, 182, input)?;
        let mut fields = reply.split(' ');
        let mut kind = || -> Option<Option<Kind>> {
            let value = fields.next()?;
            if value == "-" {
                return Some(None);
            }
            Some(Some(Kind::lookup(value)?))
        };
        let result = match event.action {
            BeaconAction::Active(_) => return (reply == "allow").then_some(event.action),
            BeaconAction::Change { .. } => BeaconAction::Change {
                primary: kind()?,
                secondary: kind()?,
                consume: fields.next()?.parse().ok()?,
            },
            BeaconAction::Effect { primary, .. } => {
                let kind = kind()??;
                let duration = fields.next()?.parse().ok()?;
                let amplifier = fields.next()?.parse().ok()?;
                let flags = fields.next()?.parse::<u8>().ok()?;
                if duration < -1 || flags > 7 {
                    return None;
                }
                BeaconAction::Effect {
                    primary,
                    kind,
                    details: Details {
                        duration,
                        amplifier,
                        ambient: flags & 1 != 0,
                        visible: flags & 2 != 0,
                        icon: flags & 4 != 0,
                    },
                }
            }
        };
        fields.next().is_none().then_some(result)
    })
}
