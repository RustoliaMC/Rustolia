//! Villager event snapshots run on the owning region before the edit commits.
use super::{Frame, LiveAccess, animals::write_mob, live_access};
use crate::commands::Dispatch;
use rustolia::play::HitMob;
use std::sync::Arc;

const MAX_TRADE_BYTES: usize = 256 * 1024;

fn identifier(data: &mut Vec<u8>, name: &str) -> Option<()> {
    if !name.starts_with("minecraft:") || !name.is_ascii() {
        return None;
    }
    data.push(name.len().try_into().ok()?);
    data.extend(name.as_bytes());
    Some(())
}

fn villager(
    live: &LiveAccess,
    id: i32,
    mob: HitMob,
    biome: &str,
    profession: &str,
    level: i32,
) -> Option<Vec<u8>> {
    if !matches!(
        mob.kind,
        "minecraft:villager" | "minecraft:wandering_trader"
    ) || !(1..=5).contains(&level)
        || id <= 0
    {
        return None;
    }
    let mut data = vec![level as u8];
    identifier(&mut data, biome)?;
    identifier(&mut data, profession)?;
    data.extend(id.to_be_bytes());
    write_mob(live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    Some(data)
}

pub(super) fn career(callback: Dispatch) -> rustolia::play::CareerEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if event.mob.kind != "minecraft:villager" || event.chunk.pos() != event.mob.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = villager(
            &live,
            event.entity,
            event.mob,
            event.biome,
            event.profession,
            event.level,
        )?;
        data.push(match event.kind {
            "EMPLOYED" => 0,
            "LOSING_JOB" => 1,
            _ => return None,
        });
        identifier(&mut data, event.next)?;
        let reply = frame.event_reply(&live.players, callback, -1, 153, data)?;
        let next = reply.strip_prefix("profession ")?;
        let path = next.strip_prefix("minecraft:")?;
        (!path.is_empty() && path.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'))
            .then(|| next.to_owned())
    })
}

pub(super) fn trade(callback: Dispatch) -> rustolia::play::TradeEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if event.chunk.pos() != event.mob.pose.chunk()
            || (event.mob.kind == "minecraft:wandering_trader") != event.wandering.is_some()
            || event.action > 3
            || (event.action == 2) != event.selection.is_some()
            || (event.action == 3 && (event.player != -1 || event.wandering.is_some()))
        {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if event.player != -1 {
            if !live.players.owns_entity(event.player)
                || i32::from(super::dimensions::code(
                    live.players.dimension(event.player)?,
                )) != frame.dimension()
            {
                return None;
            }
        } else if !matches!(event.action, 0 | 3) {
            return None;
        }
        let mut data = villager(
            &live,
            event.entity,
            event.mob,
            event.biome,
            event.profession,
            event.level,
        )?;
        let offer = event.offer;
        if let Some((delay, target)) = event.wandering {
            // The high bit distinguishes a trader's extended header from a villager level.
            data[0] |= 0x80;
            let mut extra = delay.to_be_bytes().to_vec();
            extra.push(u8::from(target.is_some()));
            if let Some(target) = target {
                for axis in target {
                    extra.extend(axis.to_be_bytes());
                }
            }
            data.splice(1..1, extra);
        }
        data.insert(0, event.action);
        for value in [
            offer.uses,
            offer.max_uses,
            offer.xp,
            offer.demand,
            offer.special,
        ] {
            data.extend(value.to_be_bytes());
        }
        data.extend(offer.multiplier.to_be_bytes());
        data.push(u8::from(offer.reward_exp) | (u8::from(offer.ignore_discounts) << 1));
        for item in [Some(&offer.buy), offer.buy_b.as_ref(), Some(&offer.sell)] {
            rustolia::menu::write_stack(&mut data, &live.registry, item).ok()?;
        }
        if let Some((requested, previous, slots)) = event.selection {
            data.extend(requested.to_be_bytes());
            data.extend(previous.to_be_bytes());
            for item in &slots {
                rustolia::menu::write_stack(&mut data, &live.registry, item.as_ref()).ok()?;
            }
        }
        if data.len() > MAX_TRADE_BYTES {
            return None;
        }
        let decision = frame.event_reply(&live.players, callback, event.player, 154, data)?;
        let flags = match decision.as_str() {
            "trade 0" => 0,
            "trade 1" => 1,
            "trade 2" => 2,
            "trade 3" => 3,
            _ => return None,
        };
        Some(rustolia::play::TradeReply {
            increase_uses: flags & 1 != 0,
            reward_exp: flags & 2 != 0,
        })
    })
}

pub(super) fn items(callback: Dispatch) -> rustolia::play::VillagerItemEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            if event.remaining < 0
                || frame.chunk(event.item.chunk()).is_none()
                || frame.chunk(event.mob.pose.chunk()).is_none()
            {
                return None;
            }
            let mut data = if event.drop && event.mob.health <= 0. {
                let mut data = vec![255];
                data.extend(event.entity.to_be_bytes());
                let mob = event.mob;
                write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
                data
            } else if matches!(
                event.mob.kind,
                "minecraft:allay"
                    | "minecraft:piglin"
                    | "minecraft:piglin_brute"
                    | "minecraft:fox"
                    | "minecraft:panda"
                    | "minecraft:armadillo"
                    | "minecraft:dolphin"
                    | "minecraft:goat"
                    | "minecraft:sheep"
                    | "minecraft:snow_golem"
                    | "minecraft:bogged"
            ) {
                // A villager header always starts with its positive level.
                let mut data = vec![0];
                rustolia::menu::write_stack(&mut data, &live.registry, event.held.as_deref())
                    .ok()?;
                data.extend(event.entity.to_be_bytes());
                let mob = event.mob;
                write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
                data
            } else {
                villager(
                    &live,
                    event.entity,
                    event.mob,
                    event.biome,
                    event.profession,
                    event.level,
                )?
            };
            data.push(u8::from(event.drop));
            data.extend(event.remaining.to_be_bytes());
            super::drops::encode(&mut data, &event.item, &live.registry)?;
            frame.event_reply(&live.players, callback, -1, 157, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn barter(callback: Dispatch) -> rustolia::play::PiglinBarterEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if mob.kind != "minecraft:piglin" || mob.pose.chunk() != event.chunk.pos() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::new();
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.input)).ok()?;
        data.extend(u16::try_from(event.outcome.len()).ok()?.to_be_bytes());
        for item in &event.outcome {
            rustolia::menu::write_stack(&mut data, &live.registry, Some(item)).ok()?;
        }
        let reply = frame.event_reply(&live.players, callback, -1, 209, data)?;
        super::trial::item_edits(&live, event.outcome, &reply, 256)
    })
}
