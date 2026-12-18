//! BlockPlaceContext for torches, lanterns, ladders, scaffolding and the
//! other blocks whose state depends on what the player is looking at.
use super::*;
use crate::nbt::Tag;
use crate::redstone::offset;
use crate::registry::RegistrySnapshot;

const SIDES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

fn torch(item: &str) -> Option<(&'static str, &'static str)> {
    Some(match item {
        "minecraft:torch" => ("minecraft:torch", "minecraft:wall_torch"),
        "minecraft:soul_torch" => ("minecraft:soul_torch", "minecraft:soul_wall_torch"),
        "minecraft:copper_torch" => ("minecraft:copper_torch", "minecraft:copper_wall_torch"),
        _ => return None,
    })
}

fn glazed(item: &str) -> bool {
    item.starts_with("minecraft:") && item.ends_with("_glazed_terracotta")
}

pub(super) fn handles(item: &str) -> bool {
    torch(item).is_some()
        || glazed(item)
        || world::farming::attached::lantern(item)
        || world::farming::redstone_ore(item)
        || matches!(
            item,
            "minecraft:end_rod"
                | "minecraft:barrier"
                | "minecraft:mangrove_roots"
                | "minecraft:ladder"
                | world::farming::scaffold::ID
                | "minecraft:light"
                | "minecraft:sponge"
                | "minecraft:wet_sponge"
                | world::farming::sniffer::ID
                | "minecraft:dragon_egg"
        )
}

/// A default state with the listed properties replaced. Rejects a state the
/// registry does not know.
fn build(registry: &RegistrySnapshot, name: &str, set: &[(&str, &str)]) -> Option<BlockState> {
    let default = registry.block_state(registry.default_block_state(name)?)?;
    let state = default
        .pairs()
        .fold(BlockState::new(name), |state, (key, value)| {
            let value = set
                .iter()
                .find(|(property, _)| *property == key)
                .map_or(value, |(_, replacement)| *replacement);
            state.with_property(key, value)
        });
    registry.block_id(&state)?;
    Some(state)
}

fn flag(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

/// Direction.orderedByNearest with the clicked face's opposite moved first.
fn looking(face: usize, rotation: [f32; 2]) -> [usize; 6] {
    let primary = face ^ 1;
    let mut order = crate::redstone::placement::nearest(rotation);
    if let Some(at) = order.iter().position(|&side| side == primary) {
        order[..=at].rotate_right(1);
    }
    order
}

fn wet(session: &Session<'_>, pos: [i32; 3]) -> bool {
    let registry = session.registry;
    session
        .view
        .block(pos)
        .and_then(|state| registry.chunk_metadata(&state))
        .and_then(|meta| registry.fluid_state(meta.fluid_state))
        .is_some_and(|fluid| fluid.name == "minecraft:water")
}

/// Sturdy faces and center support faces around `pos`.
fn faces(session: &Session<'_>, pos: [i32; 3]) -> (u8, u8) {
    let registry = session.registry;
    session
        .view
        .block(pos)
        .and_then(|state| registry.chunk_metadata(&state))
        .map_or((0, 0), |meta| {
            (meta.sturdy_faces, meta.center_support_faces)
        })
}

/// The `level` property of a held light block.
fn light_level(item: &Item) -> Option<u8> {
    match item.components().get(Item::BLOCK_STATE) {
        None => Some(15),
        Some(Tag::Compound(fields)) if fields.len() == 1 => {
            let Some(Tag::String(level)) = fields.get("level") else {
                return None;
            };
            level
                .to_string_lossy()
                .parse()
                .ok()
                .filter(|level| *level <= 15)
        }
        _ => None,
    }
}

pub(super) fn placement(
    session: &Session<'_>,
    item: &Item,
    pos: [i32; 3],
    face: usize,
    rotation: [f32; 2],
) -> Option<BlockState> {
    let registry = session.registry;
    let name = item.id.as_str();
    if let Some((standing, wall)) = torch(name) {
        // StandingAndWallBlockItem reuses the redstone torch's search and the
        // same support rules, with different blocks.
        let found =
            crate::redstone::placement::torch(pos, face, rotation, |at| faces(session, at))?;
        let state = if *found.name() == "minecraft:redstone_torch" {
            BlockState::new(standing)
        } else {
            BlockState::new(wall)
                .with_property("facing", found.property("facing")?.to_string_lossy())
        };
        registry.block_id(&state)?;
        return Some(state);
    }
    if world::farming::attached::lantern(name) {
        let water = flag(wet(session, pos));
        for side in looking(face, rotation) {
            if side >= 2 {
                continue;
            }
            let hanging = side == 1;
            let (_, center) = faces(session, offset(pos, side));
            // A hanging lantern needs the underside of the block above it.
            let bit: u8 = if hanging { 1 } else { 1 << 1 };
            if center & bit != 0 {
                return build(
                    registry,
                    name,
                    &[("hanging", flag(hanging)), ("waterlogged", water)],
                );
            }
        }
        return None;
    }
    if glazed(name) {
        let heading = (f64::from(rotation[0]) / 90. + 0.5).floor() as i32 & 3;
        let facing = ["north", "east", "south", "west"][heading as usize];
        return build(registry, name, &[("facing", facing)]);
    }
    match name {
        "minecraft:end_rod" => {
            // EndRodBlock turns around when stacked end to end with a rod.
            let flipped = session
                .view
                .block(offset(pos, face ^ 1))
                .is_some_and(|behind| {
                    *behind.name() == "minecraft:end_rod"
                        && behind.property("facing").is_some_and(|v| *v == SIDES[face])
                });
            build(
                registry,
                name,
                &[("facing", SIDES[if flipped { face ^ 1 } else { face }])],
            )
        }
        "minecraft:barrier" | "minecraft:mangrove_roots" => {
            build(registry, name, &[("waterlogged", flag(wet(session, pos)))])
        }
        "minecraft:ladder" => {
            let water = flag(wet(session, pos));
            for side in looking(face, rotation) {
                if side < 2 {
                    continue;
                }
                let (sturdy, _) = faces(session, offset(pos, side));
                if sturdy & (1 << (side ^ 1)) != 0 {
                    return build(
                        registry,
                        name,
                        &[("facing", SIDES[side ^ 1]), ("waterlogged", water)],
                    );
                }
            }
            None
        }
        world::farming::scaffold::ID => {
            let block = |at| session.view.block(at);
            let distance = world::farming::scaffold::distance(registry, pos, block);
            if distance >= 7 {
                return None;
            }
            let bottom = world::farming::scaffold::bottom(distance, block, pos);
            let state = world::farming::scaffold::state(distance, bottom, wet(session, pos));
            registry.block_id(&state)?;
            Some(state)
        }
        "minecraft:light" => {
            let level = light_level(item)?.to_string();
            build(
                registry,
                name,
                &[
                    ("level", level.as_str()),
                    ("waterlogged", flag(wet(session, pos))),
                ],
            )
        }
        "minecraft:sponge" | "minecraft:wet_sponge" | "minecraft:dragon_egg" => {
            build(registry, name, &[])
        }
        world::farming::sniffer::ID => build(registry, name, &[("hatch", "0")]),
        _ if world::farming::redstone_ore(name) => build(registry, name, &[("lit", "false")]),
        _ => None,
    }
}
