//! Paper's hopper event sees the staged inventories, including a temporary
//! transfer count. Block reads still use the owner's captured chunks.
use super::{Frame, event_mask, live_access};
use crate::commands::Dispatch;
use rustolia::chunk_wire::ChunkIds;
use rustolia::hopper::InventorySelection;
use rustolia::menu;
use rustolia::play::{
    InventoryMoveEvent, InventoryMoveEvents, InventoryMoveReply, InventoryPickupEvent,
    InventoryPickupEvents, InventoryPrepareEvents, InventorySearchEvents, MoveInventory,
};
use rustolia::region::ChunkPos;
use rustolia::registry::RegistrySnapshot;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> InventoryMoveEvents {
    Arc::new(move |event| {
        if !event_mask::enabled(event_mask::BIT_HOPPER_MOVE) {
            return InventoryMoveReply::Allow;
        }
        dispatch(event, callback).unwrap_or(InventoryMoveReply::Cancel)
    })
}

pub(super) fn prepare_provider(callback: Dispatch) -> InventoryPrepareEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            let mut input = vec![u8::from(event.push)];
            encode_inventory(&mut input, &frame, &live, &event.source)?;
            encode_inventory(&mut input, &frame, &live, &event.destination)?;
            frame
                .event_reply(&live.players, callback, -1, 189, input)?
                .parse::<u64>()
                .ok()
        };
        // A malformed mask cannot authorize a transfer.
        attempt().unwrap_or(u64::MAX)
    })
}

pub(super) fn search_provider(callback: Dispatch) -> InventorySearchEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            let mut input = vec![u8::from(event.destination)];
            for pos in [event.hopper, event.search] {
                if !frame.captures(pos) {
                    return None;
                }
                for coordinate in pos {
                    input.extend(coordinate.to_be_bytes());
                }
            }
            input.push(u8::from(event.inventory.is_some()));
            if let Some(inventory) = &event.inventory {
                encode_inventory(&mut input, &frame, &live, inventory)?;
            }
            frame.event_reply(&live.players, callback, -1, 190, input)
        };
        attempt()
            .as_deref()
            .and_then(search_selection)
            .unwrap_or(InventorySelection::Empty)
    })
}

fn search_selection(reply: &str) -> Option<InventorySelection> {
    let mut fields = reply.split(':');
    let selection = match fields.next()? {
        "original" => InventorySelection::Original,
        "empty" => InventorySelection::Empty,
        "block" => InventorySelection::Block([
            fields.next()?.parse().ok()?,
            fields.next()?.parse().ok()?,
            fields.next()?.parse().ok()?,
        ]),
        "vehicle" => InventorySelection::Vehicle {
            id: fields.next()?.parse().ok()?,
            uuid: rustolia::server_services::players::parse_uuid(fields.next()?)?,
        },
        _ => return None,
    };
    fields.next().is_none().then_some(selection)
}

pub(super) fn dispense(callback: Dispatch) -> rustolia::play::DispenseEvents {
    use rustolia::play::{DispenseAction, DispenseReply};
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let at = match &event.action {
                DispenseAction::CanBuild { pos, .. } | DispenseAction::PreSpawn { pos, .. } => *pos,
                _ => event.pos,
            };
            if !frame.captures(at)
                || !event
                    .owner
                    .owns(ChunkPos::new(event.pos[0] >> 4, event.pos[2] >> 4))
            {
                return None;
            }
            let mut data = Vec::new();
            for coord in at {
                data.extend(coord.to_be_bytes());
            }
            let filled_bucket = |item: &rustolia::player_data::Item| {
                matches!(
                    item.id.as_str(),
                    "minecraft:water_bucket"
                        | "minecraft:lava_bucket"
                        | "minecraft:powder_snow_bucket"
                )
            };
            let mut target = None;
            let mut place = false;
            let mut launch = None;
            let mut equip = false;
            let proposal = match event.action {
                DispenseAction::Failed => {
                    data.push(0);
                    None
                }
                DispenseAction::Pre { slot, item } if slot < 9 => {
                    data.extend([1, slot as u8]);
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    None
                }
                DispenseAction::CanBuild {
                    pos,
                    state,
                    buildable,
                } => {
                    let distance = pos
                        .into_iter()
                        .zip(event.pos)
                        .map(|(a, b)| u64::from(a.abs_diff(b)))
                        .sum::<u64>();
                    if distance != 1 {
                        return None;
                    }
                    data.extend([4, u8::from(buildable)]);
                    data.extend(live.registry.block_id(&state)?.to_be_bytes());
                    None
                }
                DispenseAction::Target { item, pos } if item.count == 1 => {
                    if !event.owner.owns(ChunkPos::new(pos[0] >> 4, pos[2] >> 4)) {
                        return None;
                    }
                    data.push(3);
                    for v in pos {
                        data.extend(v.to_be_bytes());
                    }
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    target = Some(pos);
                    Some(item)
                }
                DispenseAction::Equip { item, target } if item.count == 1 => {
                    data.push(9);
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    match target {
                        rustolia::play::PlateEntity::Player(id)
                            if live.players.owns_entity(id)
                                && i32::from(super::dimensions::code(
                                    live.players.dimension(id)?,
                                )) == frame.dimension() =>
                        {
                            data.push(0);
                            data.extend(id.to_be_bytes());
                        }
                        rustolia::play::PlateEntity::Mob(id, mob)
                            if event.owner.owns(mob.pose.chunk()) =>
                        {
                            data.push(1);
                            data.extend(id.to_be_bytes());
                            super::write_mob(
                                &live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health,
                            )?;
                        }
                        _ => return None,
                    }
                    equip = true;
                    Some(item)
                }
                DispenseAction::EquipStand { item, stand } if item.count == 1 => {
                    if !matches!(&*stand, rustolia::play::PickTarget::Stand { pose, .. }
                        if event.owner.owns(pose.chunk()))
                    {
                        return None;
                    }
                    data.push(9);
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    data.push(2);
                    super::picking::stand(&mut data, &live, *stand)?;
                    equip = true;
                    Some(item)
                }
                DispenseAction::PreSpawn { pos, kind } => {
                    let distance = pos
                        .into_iter()
                        .zip(event.pos)
                        .map(|(a, b)| u64::from(a.abs_diff(b)))
                        .sum::<u64>();
                    if distance != 1 {
                        return None;
                    }
                    data.push(7);
                    data.extend(
                        live.registry
                            .id("minecraft:entity_type", kind)?
                            .to_be_bytes(),
                    );
                    None
                }
                DispenseAction::ArmorStand {
                    entity,
                    uuid,
                    pose,
                    appearance,
                    name,
                } => {
                    if entity <= 0 || !event.owner.owns(pose.chunk()) || !appearance.valid() {
                        return None;
                    }
                    data.push(8);
                    super::entity_pose(&mut data, (entity, uuid, pose));
                    super::stands::write_appearance(&mut data, &appearance);
                    if let Some(name) = name {
                        data.extend(u16::try_from(name.len()).ok()?.to_be_bytes());
                        data.extend(name.as_bytes());
                    }
                    None
                }
                DispenseAction::Launch {
                    item,
                    entity,
                    uuid,
                    pose,
                } if item.count == 1 => {
                    if entity <= 0 || !event.owner.owns(pose.chunk()) {
                        return None;
                    }
                    launch = Some(pose.motion);
                    data.push(6);
                    super::entity_pose(&mut data, (entity, uuid, pose));
                    // Reuse the automated launch snapshot. New shots have
                    // age zero, no hatch count and no entity shooter.
                    data.extend([0; 6]);
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    if item.id == "minecraft:wind_charge" {
                        data.push(0);
                    }
                    None
                }
                DispenseAction::PlaceVehicle { item, position } if item.count == 1 => {
                    data.push(5);
                    for axis in position {
                        data.extend(axis.to_be_bytes());
                    }
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    place = true;
                    Some(item)
                }
                DispenseAction::Dispense { item, velocity } if item.count == 1 => {
                    data.push(2);
                    for v in velocity {
                        data.extend(v.to_be_bytes());
                    }
                    menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
                    Some(item)
                }
                _ => return None,
            };
            let reply = frame.event_reply(&live.players, callback, -1, 139, data)?;
            if let Some(motion) = launch {
                return super::arrows::launch_reply(&reply, motion).map(DispenseReply::Launch);
            }
            if reply == "allow" {
                return Some(DispenseReply::Allow);
            }
            if equip {
                let item = equipment_reply(&reply, proposal?, |value| live.item_change(value))?;
                return Some(DispenseReply::Replace {
                    item,
                    velocity: [0.; 3],
                });
            }
            if place
                || target.is_some() && proposal.as_ref().is_some_and(|i| i.id == "minecraft:tnt")
            {
                let mut fields = reply.strip_prefix("place ")?.split_ascii_whitespace();
                let mut velocity = [0.0_f64; 3];
                for value in &mut velocity {
                    *value = fields.next()?.parse().ok()?;
                    if !value.is_finite() {
                        return None;
                    }
                }
                return fields.next().is_none().then_some(DispenseReply::Replace {
                    item: proposal?,
                    velocity,
                });
            }
            if let Some(pos) = target {
                let mut item = Some(proposal.filter(filled_bucket)?);
                live.apply_item(&mut item, reply.strip_prefix("target ")?.parse().ok()?)?;
                let item = item.filter(|item| item.count == 1 && filled_bucket(item))?;
                return Some(DispenseReply::Replace {
                    item,
                    velocity: pos.map(f64::from),
                });
            }
            let mut fields = reply.strip_prefix("dispense ")?.split(' ');
            let mut item = Some(proposal?);
            live.apply_item(&mut item, fields.next()?.parse().ok()?)?;
            let item = item.filter(|i| i.count == 1)?;
            let mut velocity = [0f64; 3];
            for v in &mut velocity {
                *v = fields.next()?.parse().ok()?;
                if !v.is_finite() || v.abs() > 16. {
                    return None;
                }
            }
            fields
                .next()
                .is_none()
                .then_some(DispenseReply::Replace { item, velocity })
        };
        attempt().unwrap_or(DispenseReply::Cancel)
    })
}

fn equipment_reply(
    reply: &str,
    mut proposed: rustolia::player_data::Item,
    decode: impl FnOnce(&str) -> Option<Option<Option<rustolia::player_data::Item>>>,
) -> Option<rustolia::player_data::Item> {
    match decode(reply.strip_prefix("equip ")?)?? {
        Some(item) => Some(item),
        None => {
            // An accepted empty stack chains to a no-op default dispense.
            proposed.count = 0;
            Some(proposed)
        }
    }
}

pub(super) fn pickup_provider(callback: Dispatch) -> InventoryPickupEvents {
    Arc::new(move |event| {
        if !event_mask::enabled(event_mask::BIT_HOPPER_PICKUP) {
            return true;
        }
        pickup(event, callback).is_some_and(|reply| reply == "allow")
    })
}

fn pickup(event: InventoryPickupEvent, callback: Dispatch) -> Option<String> {
    let live = live_access()?;
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks,
    )?;
    frame.chunk(event.item.chunk())?;
    if event.item.is_removed()
        || event.inventory.slots.len() != 5
        || event.inventory.partner.is_some()
    {
        return None;
    }
    let mut input = Vec::new();
    encode_inventory(&mut input, &frame, &live, &event.inventory)?;
    super::drops::encode(&mut input, &event.item, &live.registry)?;
    frame.event_reply(&live.players, callback, -1, 43, input)
}

pub(super) fn encode_inventory(
    input: &mut Vec<u8>,
    frame: &Frame,
    live: &super::LiveAccess,
    inventory: &MoveInventory,
) -> Option<()> {
    let registry = &live.registry;
    if inventory.slots.len() > 54 {
        return None;
    }
    if inventory.slots.is_empty() {
        let [x, y, z] = inventory.pos;
        let chunk = frame.chunk(ChunkPos::new(x >> 4, z >> 4))?;
        let state = chunk.block(x, y, z)?;
        if *state.name() != "minecraft:composter" || *state.property("level")? != "7" {
            return None;
        }
    }
    input.push(inventory.slots.len() as u8);
    if let Some(boat) = &inventory.vehicle {
        let capacity = if boat.kind == "minecraft:hopper_minecart" {
            5
        } else {
            27
        };
        if inventory.slots.len() != capacity
            || inventory.partner.is_some()
            || boat.passengers.len() > 1
            || boat.pose.pos.map(|v| v.floor() as i32) != inventory.pos
            || !frame.captures(inventory.pos)
        {
            return None;
        }
        // Discriminator 2 carries the moving inventory at this position.
        input.extend([2, boat.passengers.len() as u8]);
        input.extend(boat.id.to_be_bytes());
        super::write_mob(live, input, boat.uuid, boat.kind, boat.pose, 0.)?;
        for id in &boat.passengers {
            input.extend(id.to_be_bytes());
        }
        return encode_slots(input, registry, &inventory.slots);
    }
    input.push(u8::from(inventory.partner.is_some()));
    for pos in std::iter::once(inventory.pos).chain(inventory.partner) {
        if !frame.captures(pos) {
            return None;
        }
        for axis in pos {
            input.extend(axis.to_be_bytes());
        }
    }
    if inventory.slots.len() == 1 {
        let [x, y, z] = inventory.pos;
        let chunk = frame.chunk(ChunkPos::new(x >> 4, z >> 4))?;
        if *chunk.block(x, y, z)?.name() == "minecraft:composter" {
            return encode_slots(input, registry, &inventory.slots);
        }
        if *chunk.block(x, y, z)?.name() == "minecraft:jukebox" {
            let playing = chunk.jukebox_playing(inventory.pos, registry).ok()?;
            input.push(u8::from(playing));
            return encode_slots(input, registry, &inventory.slots);
        }
        let pot = chunk.pot(inventory.pos, registry).ok()?;
        // The move listener sees the staged slot, even when it differs
        // from the still-published block entity.
        return encode_pot(input, registry, &pot, &inventory.slots[0]);
    }
    if inventory.slots.len() == 6 {
        let [x, y, z] = inventory.pos;
        let chunk = frame.chunk(ChunkPos::new(x >> 4, z >> 4))?;
        let shelf = chunk.shelf(x, y, z, registry).ok()?;
        // The candidate inventory can be staged. The last accessed slot
        // still belongs to the snapshot before this move.
        return encode_shelf(input, registry, &inventory.slots, shelf.last);
    }
    if inventory.slots.len() == 9 {
        let [x, y, z] = inventory.pos;
        let chunk = frame.chunk(ChunkPos::new(x >> 4, z >> 4))?;
        if *chunk.block(x, y, z)?.name() == "minecraft:crafter" {
            let crafter = chunk.crafter(inventory.pos, registry).ok()?;
            return encode_crafter(input, registry, &crafter, &inventory.slots);
        }
    }
    encode_slots(input, registry, &inventory.slots)
}

pub(super) fn encode_crafter(
    input: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    crafter: &rustolia::chunk::Crafter,
    slots: &[Option<rustolia::player_data::Item>],
) -> Option<()> {
    let mut mask = u16::from(crafter.triggered) << 9;
    for (index, disabled) in crafter.disabled.iter().enumerate() {
        mask |= u16::from(*disabled) << index;
    }
    input.extend(mask.to_be_bytes());
    input.extend(crafter.ticks.to_be_bytes());
    encode_slots(input, registry, slots)
}

pub(super) fn encode_pot(
    input: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    pot: &rustolia::chunk::Pot,
    item: &Option<rustolia::player_data::Item>,
) -> Option<()> {
    for side in &pot.sides {
        let material = side
            .as_ref()
            .map_or("minecraft:brick", |item| item.id.as_str());
        input.extend(registry.id("minecraft:item", material)?.to_be_bytes());
    }
    encode_slots(input, registry, std::slice::from_ref(item))
}

pub(super) fn encode_shelf(
    input: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    slots: &[Option<rustolia::player_data::Item>],
    last: i32,
) -> Option<()> {
    if slots.len() != 6 || !(-1..=5).contains(&last) {
        return None;
    }
    input.extend(last.to_be_bytes());
    encode_slots(input, registry, slots)
}

pub(super) fn encode_slots(
    input: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    slots: &[Option<rustolia::player_data::Item>],
) -> Option<()> {
    for stack in slots {
        menu::write_stack(input, registry, stack.as_ref()).ok()?;
        if input.len() > 256 * 1024 {
            return None;
        }
    }
    Some(())
}

fn dispatch(event: InventoryMoveEvent, callback: Dispatch) -> Option<InventoryMoveReply> {
    let live = live_access()?;
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks,
    )?;
    let [x, y, z] = event.source.pos;
    let crafting = event.push
        && event.source.vehicle.is_none()
        && event.source.slots.len() == 9
        && *frame
            .chunk(ChunkPos::new(x >> 4, z >> 4))?
            .block(x, y, z)?
            .name()
            == "minecraft:crafter";
    if crafting {
        // The output and its remainders do not occupy an input slot.
        if event.slot != 0 || event.item.count == 0 {
            return None;
        }
    } else {
        let source = event.source.slots.get(event.slot)?.as_ref()?;
        // DropperBlock passes a copy of one item while retaining the
        // original stack in the slot.
        let dropper = event.push && event.source.slots.len() == 9;
        if event.item.count == 0
            || event.item.count > source.count
            || source.id != event.item.id
            || source.components() != event.item.components()
            || dropper && event.item.count != 1
            || !dropper && source.count != event.item.count
        {
            return None;
        }
    }
    let mut input = vec![u8::from(event.push), u8::try_from(event.slot).ok()?];
    for inventory in [&event.source, &event.destination] {
        encode_inventory(&mut input, &frame, &live, inventory)?;
    }
    if crafting {
        menu::write_stack(&mut input, &live.registry, Some(&event.item)).ok()?;
        if input.len() > 256 * 1024 {
            return None;
        }
    }
    let reply = frame.event_reply(&live.players, callback, -1, 39, input)?;
    move_reply(&reply, crafting, |encoded| {
        live.item_change(encoded).flatten()
    })
}

fn move_reply(
    reply: &str,
    crafting: bool,
    mut stack: impl FnMut(&str) -> Option<Option<rustolia::player_data::Item>>,
) -> Option<InventoryMoveReply> {
    let mut fields = reply.split(' ');
    let result = match fields.next()? {
        "skip" => InventoryMoveReply::SkipRemaining,
        "allow" => InventoryMoveReply::Allow,
        "replace" => match fields.next()? {
            "1" if !crafting => InventoryMoveReply::Empty,
            "0" => return None,
            encoded => InventoryMoveReply::Replace(stack(encoded)??),
        },
        "eject" if crafting => InventoryMoveReply::Mirror {
            source: stack(fields.next()?)??,
            replacement: None,
            cancelled: true,
        },
        "mirror" if !crafting => {
            let source = stack(fields.next()?)??;
            let encoded = fields.next()?;
            let replacement = match encoded {
                "0" | "1" => None,
                encoded => Some(stack(encoded)??),
            };
            let cancelled = fields.next()?.parse::<bool>().ok()?;
            if cancelled && encoded != "0" {
                return None;
            }
            if encoded == "1" {
                InventoryMoveReply::MirrorEmpty(source)
            } else {
                InventoryMoveReply::Mirror {
                    source,
                    replacement,
                    cancelled,
                }
            }
        }
        _ => return None,
    };
    fields.next().is_none().then_some(result)
}

#[test]
fn hopper_search_reply_distinguishes_replacement_and_empty() {
    assert_eq!(search_selection("original"), Some(InventorySelection::Original));
    assert_eq!(search_selection("empty"), Some(InventorySelection::Empty));
    assert_eq!(search_selection("block:-3:70:24"), Some(InventorySelection::Block([-3, 70, 24])));
    assert_eq!(
        search_selection("vehicle:28:01010101-0101-0101-0101-010101010101"),
        Some(InventorySelection::Vehicle { id: 28, uuid: [1; 16] }),
    );
    assert_eq!(search_selection("block:1:2:3:4"), None);
    assert_eq!(search_selection("vehicle:28:invalid"), None);
}

#[test]
fn move_and_armor_replies_keep_component_stacks_and_edited_amounts() -> std::io::Result<()> {
    use rustolia::nbt::Tag;
    use rustolia::player_data::Item;

    fn put_varint(output: &mut Vec<u8>, mut value: usize) {
        while value >= 128 {
            output.push((value as u8) | 128);
            value >>= 7;
        }
        output.push(value as u8);
    }

    let registry = RegistrySnapshot::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rustolia::registry::VANILLA_SNAPSHOT),
    )?;
    let custom = Tag::Compound(
        [("route", Tag::String("vault".into()))]
            .into_iter()
            .collect(),
    );
    let data = rustolia::nbt::write_network(&custom).map_err(std::io::Error::other)?;
    let mut body = vec![4];
    put_varint(
        &mut body,
        registry.id("minecraft:item", "minecraft:diamond").unwrap() as usize,
    );
    body.extend([1, 0]);
    put_varint(
        &mut body,
        registry
            .id("minecraft:data_component_type", "minecraft:custom_data")
            .unwrap() as usize,
    );
    put_varint(&mut body, data.len());
    body.extend(data);
    let mut payload = Vec::new();
    put_varint(&mut payload, body.len());
    payload.extend(body);
    let hex: String = payload
        .into_iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let token = format!("stack:{hex}");
    let stack =
        |encoded: &str| super::decode_event_stack(encoded.strip_prefix("stack:")?, &registry);
    let Some(InventoryMoveReply::Replace(edited)) =
        move_reply(&format!("replace {token}"), false, stack)
    else {
        panic!("expected the hopper replacement");
    };
    assert_eq!((edited.id.as_str(), edited.count), ("minecraft:diamond", 4));
    assert_eq!(
        edited.components().get("minecraft:custom_data"),
        Some(&custom)
    );
    assert_eq!(
        move_reply(&format!("mirror {token} 1 false"), false, stack),
        Some(InventoryMoveReply::MirrorEmpty(edited.clone()))
    );
    assert_eq!(
        move_reply(&format!("replace {token} extra"), false, stack),
        None
    );
    let proposed = Item::new("iron_helmet", 1)?;
    assert_eq!(
        equipment_reply(&format!("equip {token}"), proposed.clone(), |encoded| {
            stack(encoded).map(Some)
        }),
        Some(edited)
    );
    assert_eq!(
        equipment_reply("cancel", proposed, |_| unreachable!()),
        None
    );
    Ok(())
}
