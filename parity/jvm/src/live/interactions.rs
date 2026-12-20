//! The held item and the clicked block have separate Bukkit use decisions.
use super::{Frame, hoppers, live_access};
use crate::commands::Dispatch;
use rustolia::chunk_wire::ChunkIds;
use rustolia::menu;
use rustolia::play::{BlockInteractEvent, BlockInteractEvents, BlockUse};
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> BlockInteractEvents {
    Arc::new(move |event| dispatch(event, callback).unwrap_or(BlockUse::DENY))
}

/// Component-bearing placement needs the exact pre-use stack. Keep the
/// same tentative world view and actor ownership as the fixed callback.
pub(super) fn placement(event: rustolia::play::BlockEvent, callback: Dispatch) -> Option<bool> {
    let live = live_access()?;
    let place = event.place?;
    let [ax, _, az] = place.against;
    let (sender, mut frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
    if place.hand > 1
        || !frame.captures(event.pos)
        || !event
            .owner
            .owns(rustolia::region::ChunkPos::new(ax >> 4, az >> 4))
    {
        return None;
    }
    let mut input = Vec::new();
    for axis in event.pos.into_iter().chain(place.against) {
        input.extend(axis.to_be_bytes());
    }
    input.extend(live.registry.block_id(&event.old)?.to_be_bytes());
    input.push(place.hand as u8);
    menu::write_stack(&mut input, &live.registry, Some(&place.item)).ok()?;
    if input.len() > 256 * 1024 {
        return None;
    }
    let preview = i32::try_from(live.registry.block_id(&event.new)?).ok()?;
    frame.preview.push((event.pos, preview));
    Some(frame.event_reply(&live.players, callback, sender, 223, input)? == "allow")
}

fn dispatch(event: BlockInteractEvent, callback: Dispatch) -> Option<BlockUse> {
    let live = live_access()?;
    let (sender, frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk.clone())?;
    let click = event.click;
    let bottle = click
        .item
        .as_ref()
        .is_some_and(|item| item.id == "minecraft:glass_bottle");
    let air = bottle && click.face == rustolia::play::BlockClick::AIR_FACE;
    if !frame.captures(click.pos)
        || sender != event.entity_id
        || click.usable && (click.item.is_none() || air)
        || click.item_only && !click.usable
        || click.hand > 1
        || click.face > 5 && !air
        || !click.hit.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let mut input = Vec::new();
    for axis in click.pos {
        input.extend(axis.to_be_bytes());
    }
    input.push(click.face as u8);
    input.push(click.hand as u8);
    input.push(
        u8::from(click.spectator || click.item_only)
            | (u8::from(click.on_cooldown) << 1)
            | (u8::from(click.usable) << 2),
    );
    for value in click.hit {
        input.extend(value.to_be_bytes());
    }
    menu::write_stack(&mut input, &live.registry, click.item.as_ref()).ok()?;
    let [x, y, z] = click.pos;
    let block = event.chunk.block(x, y, z)?;
    if !air && *block.name() == rustolia::chunk::SHELF {
        let shelf = event.chunk.shelf(x, y, z, &live.registry).ok()?;
        hoppers::encode_shelf(&mut input, &live.registry, &shelf.slots, shelf.last)?;
    } else if !air && rustolia::chunk::WoodenShelf::named(&block.name().to_string_lossy()) {
        let shelf = event.chunk.wooden_shelf(click.pos, &live.registry).ok()?;
        hoppers::encode_slots(&mut input, &live.registry, &shelf.slots)?;
    } else if !air && *block.name() == "minecraft:decorated_pot" {
        let pot = event.chunk.pot(click.pos, &live.registry).ok()?;
        hoppers::encode_pot(&mut input, &live.registry, &pot, &pot.item)?;
    } else if !air && *block.name() == "minecraft:crafter" {
        let crafter = event.chunk.crafter(click.pos, &live.registry).ok()?;
        hoppers::encode_crafter(&mut input, &live.registry, &crafter, &crafter.slots)?;
    } else if !air
        && matches!(
            &*block.name().to_string_lossy(),
            "minecraft:campfire" | "minecraft:soul_campfire"
        )
    {
        super::campfires::snapshot(&live, &mut input, &event.chunk, click.pos)?;
    } else if !air && *block.name() == "minecraft:beacon" {
        let beacon = event.chunk.beacon(click.pos).ok()?;
        super::beacons::encode_snapshot(&live, &mut input, &beacon)?;
    } else if !bottle
        && !click.usable
        && click
            .item
            .as_ref()
            .filter(|item| item.count > 0)
            .and_then(|item| {
                live.registry
                    .placement_state(live.registry.id("minecraft:item", &item.id)?)
            })
            .is_none()
        && !(matches!(
            block.name().to_string_lossy().as_ref(),
            "minecraft:rail"
                | "minecraft:activator_rail"
                | "minecraft:powered_rail"
                | "minecraft:detector_rail"
        ) && click
            .item
            .as_ref()
            .is_some_and(|item| super::boats::cart(&item.id)))
        && *block.name() != "minecraft:respawn_anchor"
        && *block.name() != "minecraft:end_portal_frame"
        && *block.name() != "minecraft:pumpkin"
        && *block.name() != "minecraft:tnt"
        && *block.name() != "minecraft:bell"
        && !block.name().to_string_lossy().ends_with("_bed")
        && *block.name() != "minecraft:note_block"
        && *block.name() != "minecraft:potent_sulfur"
        && *block.name() != "minecraft:daylight_detector"
        && *block.name() != "minecraft:jukebox"
        && *block.name() != "minecraft:composter"
        && *block.name() != "minecraft:sweet_berry_bush"
        && *block.name() != "minecraft:cave_vines"
        && *block.name() != "minecraft:cave_vines_plant"
        && *block.name() != "minecraft:cake"
        && *block.name() != "minecraft:candle"
        && !block.name().to_string_lossy().ends_with("_candle")
        && !block.name().to_string_lossy().ends_with("candle_cake")
        && *block.name() != "minecraft:flower_pot"
        && !block
            .name()
            .to_string_lossy()
            .starts_with("minecraft:potted_")
        && !((*block.name() == "minecraft:suspicious_sand"
            || *block.name() == "minecraft:suspicious_gravel")
            && click
                .item
                .as_ref()
                .is_some_and(|item| item.id == "minecraft:brush"))
        && !click.item.as_ref().is_some_and(|item| {
            item.id.ends_with("_cushion")
                || matches!(
                    item.id.as_str(),
                    "minecraft:painting" | "minecraft:item_frame" | "minecraft:glow_item_frame"
                )
        })
        && *block.name() != "minecraft:vault"
        && *block.name() != "minecraft:beehive"
        && !block
            .name()
            .to_string_lossy()
            .ends_with("copper_golem_statue")
        && *block.name() != "minecraft:bee_nest"
        && !(block.name().to_string_lossy().ends_with("_banner")
            && click
                .item
                .as_ref()
                .is_some_and(|item| item.id.starts_with("minecraft:") && item.id.ends_with("_map")))
        && !click
            .item
            .as_ref()
            .is_some_and(|item| item.id.ends_with("_boat") || item.id.ends_with("_raft"))
        && !((*block.name() == "minecraft:obsidian" || *block.name() == "minecraft:bedrock")
            && click
                .item
                .as_ref()
                .is_some_and(|item| item.id == "minecraft:end_crystal"))
    {
        return None;
    }
    let reply = frame.event_reply(&live.players, callback, event.entity_id, 49, input)?;
    Some(match reply.as_str() {
        "allow" => BlockUse::default(),
        "block" => BlockUse {
            deny_block: true,
            deny_item: false,
        },
        "item" => BlockUse {
            deny_block: false,
            deny_item: true,
        },
        _ => BlockUse::DENY,
    })
}

pub(super) fn shear(callback: Dispatch) -> rustolia::play::ShearBlockEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let (sender, frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) || event.hand > 1 || event.drops.len() != 1 {
            return None;
        }
        let mut input = Vec::new();
        for axis in event.pos {
            input.extend(axis.to_be_bytes());
        }
        input.push(event.hand as u8);
        menu::write_stack(&mut input, &live.registry, Some(&event.tool)).ok()?;
        menu::write_stack(&mut input, &live.registry, event.drops.first()).ok()?;
        let line = frame.event_reply(&live.players, callback, sender, 149, input)?;
        let mut parts = line.split(' ');
        if parts.next()? != "drops" {
            return None;
        }
        let mut drops = Vec::new();
        for part in parts {
            if drops.len() >= 64 {
                return None;
            }
            let mut stack = None;
            live.apply_item(&mut stack, part.parse().ok()?)?;
            drops.push(stack?);
        }
        Some(drops)
    })
}
