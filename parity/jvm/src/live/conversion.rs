//! Owner-local EntityTransformEvent and CreatureSpawnEvent for mob conversions.
use super::{Frame, live_access};
use crate::commands::Dispatch;
use rustolia::play::{ConversionEvent, ConversionEvents, ConversionReason, ConversionStage};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> ConversionEvents {
    Arc::new(move |event| dispatch(event, callback).as_deref() == Some("allow"))
}

fn dispatch(event: ConversionEvent, callback: Dispatch) -> Option<String> {
    let live = live_access()?;
    let center = event.original.pose.chunk();
    if event.chunk.pos() != center || event.converted.pose != event.original.pose {
        return None;
    }
    let pair = match event.reason {
        ConversionReason::PiglinZombified => match event.original.kind {
            "minecraft:piglin" | "minecraft:piglin_brute" => {
                (event.original.kind, "minecraft:zombified_piglin")
            }
            "minecraft:hoglin" => ("minecraft:hoglin", "minecraft:zoglin"),
            _ => return None,
        },
        ConversionReason::Metamorphosis => ("minecraft:tadpole", "minecraft:frog"),
        ConversionReason::Frozen => ("minecraft:skeleton", "minecraft:stray"),
        ConversionReason::Drowned if event.original.kind == "minecraft:zombie" => {
            ("minecraft:zombie", "minecraft:drowned")
        }
        ConversionReason::Drowned => ("minecraft:husk", "minecraft:zombie"),
        ConversionReason::Cured => ("minecraft:zombie_villager", "minecraft:villager"),
        ConversionReason::Lightning => ("minecraft:villager", "minecraft:witch"),
        ConversionReason::Infection => ("minecraft:villager", "minecraft:zombie_villager"),
    };
    if (event.original.kind, event.converted.kind) != pair {
        return None;
    }
    let action = match event.stage {
        ConversionStage::Transform => 72,
        ConversionStage::Spawn => 73,
    };
    let mut data = Vec::with_capacity(168);
    for (id, mob) in [
        (event.original_id, event.original),
        (event.converted_id, event.converted),
    ] {
        data.extend(id.to_be_bytes());
        super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    Frame::local(&live, &event.owner, event.chunk)?.event_reply(
        &live.players,
        callback,
        -1,
        action,
        data,
    )
}
