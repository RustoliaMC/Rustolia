//! BlockPlaceContext for torches, lanterns, ladders, scaffolding and the
//! other blocks whose state depends on what the player is looking at.
use super::*;
use crate::nbt::Tag;
use crate::play::world::farming::attached;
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

fn special(name: &str) -> bool {
    attached::carpet(name)
        || attached::amethyst(name)
        || redstone::mushroom(name)
        || name.starts_with("minecraft:") && name.ends_with("copper_grate")
        || matches!(
            name,
            "minecraft:heavy_core"
                | "minecraft:dirt_path"
                | crate::chunk::brush::SAND
                | crate::chunk::brush::GRAVEL
        )
}

fn special_state(
    registry: &RegistrySnapshot,
    name: &str,
    face: usize,
    water: bool,
    neighbor: impl Fn(usize) -> Option<BlockState>,
) -> Option<BlockState> {
    if attached::carpet(name) {
        if registry.chunk_metadata(&neighbor(0)?)?.is_air {
            return None;
        }
        return build(registry, name, &[]);
    }
    if attached::amethyst(name) {
        let facing = *SIDES.get(face)?;
        if registry.chunk_metadata(&neighbor(face ^ 1)?)?.sturdy_faces & (1 << face) == 0 {
            return None;
        }
        return build(
            registry,
            name,
            &[("facing", facing), ("waterlogged", flag(water))],
        );
    }
    if redstone::mushroom(name) {
        let state = redstone::mushroom_shape(name, |side| {
            neighbor(side).is_some_and(|other| *other.name() == name)
        });
        registry.block_id(&state)?;
        return Some(state);
    }
    match name {
        crate::chunk::brush::SAND | crate::chunk::brush::GRAVEL => {
            build(registry, name, &[("dusted", "0")])
        }
        "minecraft:dirt_path" => {
            let covered = neighbor(1).is_some_and(|above| {
                !above.name().to_string_lossy().ends_with("_fence_gate")
                    && registry
                        .chunk_metadata(&above)
                        .is_some_and(|meta| meta.legacy_solid)
            });
            build(registry, if covered { "minecraft:dirt" } else { name }, &[])
        }
        _ => build(registry, name, &[("waterlogged", flag(water))]),
    }
}

pub(super) fn handles(item: &str) -> bool {
    special(item)
        || torch(item).is_some()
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

/// Resolve the cell before testing survival, collision or waterlogging.
/// A failed placement in the clicked cell must not retry its neighbor.
pub(super) fn target(
    session: &Session<'_>,
    against: [i32; 3],
    adjacent: [i32; 3],
    item: &str,
    secondary: bool,
) -> Option<([i32; 3], BlockState)> {
    for pos in [against, adjacent] {
        let old = session.view.block(pos)?;
        let stack = !secondary
            && item == world::farming::turtle::EGGS
            && *old.name() == item
            && world::farming::turtle::count(&old) < 4;
        if stack || can_replace_block(session.registry, &old, item) {
            return Some((pos, old));
        }
    }
    None
}

pub(super) fn wet(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    registry
        .chunk_metadata(state)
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
    replace_clicked: bool,
    wet: bool,
) -> Option<BlockState> {
    let registry = session.registry;
    let name = item.id.as_str();
    if special(name) {
        return special_state(registry, name, face, wet, |side| {
            session.view.block(offset(pos, side))
        });
    }
    let order = signs::order((!replace_clicked).then_some(face), rotation)?;
    if let Some((standing, wall)) = torch(name) {
        // StandingAndWallBlockItem reuses the redstone torch's search and the
        // same support rules, with different blocks.
        let found = crate::redstone::placement::torch(pos, order[0] ^ 1, rotation, |at| {
            faces(session, at)
        })?;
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
        let water = flag(wet);
        for side in order {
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
            build(registry, name, &[("waterlogged", flag(wet))])
        }
        "minecraft:ladder" => {
            let water = flag(wet);
            for side in order {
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
            let state = world::farming::scaffold::state(distance, bottom, wet);
            registry.block_id(&state)?;
            Some(state)
        }
        "minecraft:light" => {
            let level = light_level(item)?.to_string();
            build(
                registry,
                name,
                &[("level", level.as_str()), ("waterlogged", flag(wet))],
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

#[test]
fn mushroom_faces_and_carpet_support_without_snapshot() {
    let stem = "minecraft:mushroom_stem";
    let cap = "minecraft:red_mushroom_block";
    let carpet = "minecraft:white_carpet";
    let r = crate::registry::terrain_registry(&[stem, cap, carpet]);
    let state = special_state(&r, stem, 1, false, |d| {
        Some(BlockState::new(if d % 2 == 0 { stem } else { cap }))
    })
    .unwrap();
    for (side, key) in SIDES.into_iter().enumerate() {
        assert_eq!(*state.property(key).unwrap(), flag(side % 2 == 1));
    }
    assert!(
        special_state(&r, carpet, 1, false, |_| Some(BlockState::new(
            "minecraft:air"
        )))
        .is_none()
    );
    assert!(special_state(&r, carpet, 1, false, |_| Some(BlockState::new(stem))).is_some());
    assert!(!attached::carpet("minecraft:pale_moss_carpet"));
    assert!(!attached::carpet("minecraft:moss_carpet"));
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn special_placement_states_and_support() -> io::Result<()> {
    let r = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let stone = BlockState::new("minecraft:stone");
    let air = BlockState::new("minecraft:air");
    let names = r.entries("minecraft:block").unwrap();
    let carpets: Vec<_> = names.iter().filter(|s| attached::carpet(s)).collect();
    assert_eq!(carpets.len(), 16);
    for name in carpets {
        assert!(handles(name));
        assert!(special_state(&r, name, 1, false, |_| Some(air.clone())).is_none());
        assert_eq!(
            special_state(&r, name, 1, false, |_| Some(stone.clone())),
            Some(BlockState::new(name.as_str()))
        );
    }
    let wet_blocks: Vec<_> = names
        .iter()
        .filter(|s| s.ends_with("copper_grate") || s.as_str() == "minecraft:heavy_core")
        .collect();
    assert_eq!(wet_blocks.len(), 9);
    for name in wet_blocks {
        assert!(handles(name));
        for water in [false, true] {
            let state = special_state(&r, name, 1, water, |_| None).unwrap();
            assert_eq!(*state.property("waterlogged").unwrap(), flag(water));
        }
    }
    for name in [
        "minecraft:small_amethyst_bud",
        "minecraft:medium_amethyst_bud",
        "minecraft:large_amethyst_bud",
        "minecraft:amethyst_cluster",
    ] {
        assert!(handles(name));
        for (face, facing) in SIDES.into_iter().enumerate() {
            assert!(special_state(&r, name, face, false, |_| Some(air.clone())).is_none());
            for water in [false, true] {
                let state = special_state(&r, name, face, water, |side| {
                    (side == (face ^ 1)).then(|| stone.clone())
                })
                .unwrap();
                assert_eq!(*state.property("waterlogged").unwrap(), flag(water));
                assert_eq!(*state.property("facing").unwrap(), facing);
            }
        }
    }
    for name in [crate::chunk::brush::SAND, crate::chunk::brush::GRAVEL] {
        assert!(handles(name));
        let state = special_state(&r, name, 1, false, |_| None).unwrap();
        assert_eq!(*state.property("dusted").unwrap(), "0");
    }
    let path = "minecraft:dirt_path";
    assert!(handles(path));
    for (above, expected) in [
        ("minecraft:air", path),
        ("minecraft:oak_fence_gate", path),
        ("minecraft:stone", "minecraft:dirt"),
    ] {
        assert_eq!(
            special_state(&r, path, 1, false, |d| (d == 1)
                .then(|| BlockState::new(above))),
            Some(BlockState::new(expected))
        );
    }
    for name in [
        "minecraft:red_mushroom_block",
        "minecraft:brown_mushroom_block",
        "minecraft:mushroom_stem",
    ] {
        assert!(handles(name));
        for hidden in 0..6 {
            let state = special_state(&r, name, 1, false, |side| {
                Some(if side == hidden {
                    BlockState::new(name)
                } else {
                    stone.clone()
                })
            })
            .unwrap();
            for (side, key) in SIDES.into_iter().enumerate() {
                assert_eq!(*state.property(key).unwrap(), flag(hidden != side));
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn replaceable_registry_states() -> io::Result<()> {
    let r = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    for name in [
        "water",
        "lava",
        "light",
        "short_grass",
        "tall_grass",
        "fern",
        "large_fern",
        "dead_bush",
        "seagrass",
        "tall_seagrass",
        "fire",
        "soul_fire",
        "bubble_column",
        "vine",
        "glow_lichen",
        "sculk_vein",
    ] {
        let old = BlockState::new(format!("minecraft:{name}"));
        assert_eq!(
            r.chunk_metadata(&old).unwrap().replaceable,
            name != "sculk_vein",
            "{name}"
        );
        for item in [
            "minecraft:stone",
            "minecraft:oak_stairs",
            "minecraft:oak_sign",
            "minecraft:lantern",
        ] {
            assert!(can_replace_block(&r, &old, item), "{name} -> {item}");
        }
    }
    for layers in 1..=8 {
        let snow = BlockState::new("minecraft:snow").with_property("layers", layers.to_string());
        assert_eq!(can_replace_block(&r, &snow, "minecraft:dirt"), layers == 1);
    }
    for old in [
        "minecraft:chest",
        "minecraft:stone",
        "minecraft:nether_portal",
    ] {
        assert!(!can_replace_block(
            &r,
            &BlockState::new(old),
            "minecraft:dirt"
        ));
    }
    Ok(())
}
