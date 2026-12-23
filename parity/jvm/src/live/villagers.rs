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

pub(crate) fn write_offer(
    data: &mut Vec<u8>,
    registry: &rustolia::registry::RegistrySnapshot,
    offer: &rustolia::trading::Offer,
) -> Option<()> {
    for value in [offer.uses, offer.max_uses, offer.xp, offer.demand, offer.special] {
        data.extend(value.to_be_bytes());
    }
    data.extend(offer.multiplier.to_be_bytes());
    data.push(u8::from(offer.reward_exp) | (u8::from(offer.ignore_discounts) << 1));
    for item in [Some(&offer.buy), offer.buy_b.as_ref(), Some(&offer.sell)] {
        rustolia::menu::write_stack(data, registry, item).ok()?;
    }
    Some(())
}

fn read_offer(
    word: &str,
    registry: &rustolia::registry::RegistrySnapshot,
) -> Option<rustolia::trading::Offer> {
    let data = crate::commands::decode_hex_bounded(word, MAX_TRADE_BYTES)?;
    decode_offer(&data, registry)
}

pub(crate) fn decode_offer(
    data: &[u8],
    registry: &rustolia::registry::RegistrySnapshot,
) -> Option<rustolia::trading::Offer> {
    let (header, stacks) = data.split_at_checked(25)?;
    let mut fields = header[..24].chunks_exact(4);
    let mut next = || Some(i32::from_be_bytes(fields.next()?.try_into().ok()?));
    let uses = next()?;
    let max_uses = next()?;
    let xp = next()?;
    let demand = next()?;
    let special = next()?;
    let multiplier = f32::from_bits(next()? as u32);
    let flags = header[24];
    if flags > 3 {
        return None;
    }
    let [buy, buy_b, sell]: [_; 3] = rustolia::menu::read_plugin_stacks(stacks, 3, registry).ok()?.try_into().ok()?;
    Some(rustolia::trading::Offer {
        buy: buy?, buy_b, sell: sell?, uses, max_uses, xp, demand, special, multiplier,
        reward_exp: flags & 1 != 0, ignore_discounts: flags & 2 != 0,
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
        write_offer(&mut data, &live.registry, &event.offer)?;
        if let Some(selection) = event.selection {
            data.extend(selection.requested.to_be_bytes());
            data.extend(selection.previous.to_be_bytes());
            let active = selection.active.map_or(-1, |active| active as i32);
            data.extend(active.to_be_bytes());
            data.push(u8::try_from(selection.offers.len()).ok()?);
            for offer in selection.offers.iter() {
                write_offer(&mut data, &live.registry, offer)?;
            }
            super::repairs::write_menu(
                &mut data, &live.registry, &selection.top, &selection.inventory,
                selection.cursor.as_ref(), selection.selected,
            )?;
        }
        if data.len() > MAX_TRADE_BYTES {
            return None;
        }
        let decision = frame.event_reply(&live.players, callback, event.player, 154, data)?;
        trade_reply(&decision, event.action, &live.registry)
    })
}

fn trade_reply(
    decision: &str,
    action: u8,
    registry: &rustolia::registry::RegistrySnapshot,
) -> Option<rustolia::play::TradeReply> {
    let (decision, offers) = decision.split_once('|').map_or((decision, None), |(decision, offers)| {
        (decision, Some(offers))
    });
    let decision = decision.strip_prefix("trade ")?;
    let (flags, edits) = decision.split_once(' ').unwrap_or((decision, ""));
    let flags = flags.parse::<u8>().ok()?;
    let (recipe, offers) = match action {
        0 | 1 if edits.is_empty() && flags & !11 == 0 && (action == 1 || flags & 8 == 0) => {
            (Some((read_offer(offers?, registry)?, flags & 8 != 0)), None)
        }
        2 if flags <= 4 => (None, offers),
        3 if flags <= 3 && edits.is_empty() && offers.is_none() => (None, None),
        _ => return None,
    };
    let offers = offers.map(|offers| {
        offers.split_ascii_whitespace().map(|word| read_offer(word, registry)).collect::<Option<Vec<_>>>()
    });
    Some(rustolia::play::TradeReply {
        increase_uses: flags & 1 != 0,
        reward_exp: flags & 2 != 0,
        selection_cancelled: flags == 4,
        recipe,
        menu: super::repairs::menu_edits(registry, edits)?,
        offers: match offers { Some(offers) => Some(offers?), None => None },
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

#[test]
fn acquire_and_purchase_decode_the_final_recipe_independently_of_flags() -> std::io::Result<()> {
    fn put_varint(output: &mut Vec<u8>, mut value: u32) {
        while value >= 128 {
            output.push((value as u8) | 128);
            value >>= 7;
        }
        output.push(value as u8);
    }
    let registry = rustolia::registry::RegistrySnapshot::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rustolia::registry::VANILLA_SNAPSHOT),
    )?;
    let mut data = Vec::new();
    for value in [3i32, 11, 17, 2, -4] {
        data.extend(value.to_be_bytes());
    }
    data.extend(0.5f32.to_be_bytes());
    data.push(2);
    for (name, count) in [("minecraft:emerald", 4), ("minecraft:gold_ingot", 1), ("minecraft:apple", 3)] {
        let mut item = vec![count];
        put_varint(&mut item, registry.id("minecraft:item", name).unwrap());
        item.extend([0, 0]);
        put_varint(&mut data, item.len().try_into().unwrap());
        data.extend(item);
    }
    let hex = data.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let acquisition = trade_reply(&format!("trade 3|{hex}"), 0, &registry).unwrap();
    let purchase = trade_reply(&format!("trade 9|{hex}"), 1, &registry).unwrap();
    assert!(purchase.increase_uses && !purchase.reward_exp);
    let (offer, replacement) = purchase.recipe.unwrap();
    assert!(replacement);
    assert_eq!(acquisition.recipe, Some((offer.clone(), false)));
    assert_eq!((offer.uses, offer.max_uses, offer.xp, offer.demand, offer.special), (3, 11, 17, 2, -4));
    assert_eq!((offer.buy.count, offer.buy_b.as_ref().unwrap().id.as_str(), offer.sell.count), (4, "minecraft:gold_ingot", 3));
    assert!(offer.ignore_discounts && !offer.reward_exp);
    assert!(trade_reply("cancel", 0, &registry).is_none());
    assert!(trade_reply("cancel", 1, &registry).is_none());
    Ok(())
}
