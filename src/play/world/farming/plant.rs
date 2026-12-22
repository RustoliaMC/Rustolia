//! BlockPlaceContext and the pinned supports_* tags for hand-planted crops.
use super::*;
use crate::redstone::offset;

pub(super) fn needs_support(state: &BlockState) -> bool {
    let name = state.name().to_string_lossy();
    matches!(
        name.as_str(),
        "minecraft:fire"
            | "minecraft:soul_fire"
            | "minecraft:farmland"
            | soil::DIRT_PATH
            | "minecraft:snow"
            | "minecraft:wheat"
            | "minecraft:carrots"
            | "minecraft:potatoes"
            | "minecraft:beetroots"
            | "minecraft:torchflower_crop"
            | garden::pitcher::ID
            | "minecraft:torchflower"
            | "minecraft:melon_stem"
            | "minecraft:pumpkin_stem"
            | "minecraft:attached_melon_stem"
            | "minecraft:attached_pumpkin_stem"
            | "minecraft:sweet_berry_bush"
            | "minecraft:nether_wart"
            | "minecraft:sugar_cane"
            | "minecraft:cactus"
            | "minecraft:cactus_flower"
            | "minecraft:cocoa"
    ) || saplings::is_sapling(&name)
        || cake::block(&name)
        || nether::vegetation(&name)
        || aquatic::plant(&name)
        || attached::applies(&name)
        || (name != garden::hanging::ID && garden::sound(&name).is_some())
}

pub(super) fn plant(
    patch: &mut Patch<'_>,
    against: [i32; 3],
    state: &BlockState,
    face: usize,
    item: &Item,
) -> io::Result<Option<[i32; 3]>> {
    if face >= 6
        || (!leaf_name(&item.id)
            && !saplings::is_sapling(&item.id)
            && !nether::vegetation(&item.id)
            && vines::item(&item.id).is_none()
            && !matches!(
                item.id.as_str(),
                "minecraft:wheat_seeds"
                    | "minecraft:melon_seeds"
                    | "minecraft:pumpkin_seeds"
                    | "minecraft:sweet_berries"
                    | "minecraft:beetroot_seeds"
                    | "minecraft:carrot"
                    | "minecraft:potato"
                    | "minecraft:torchflower_seeds"
                    | "minecraft:pitcher_pod"
                    | "minecraft:nether_wart"
                    | "minecraft:sugar_cane"
                    | aquatic::GRASS
                    | bamboo::STALK
                    | chorus::FLOWER
                    | chorus::PLANT
                    | "minecraft:cactus"
                    | "minecraft:cactus_flower"
                    | "minecraft:farmland"
                    | "minecraft:snow"
            ))
        || crate::menu::metadata(patch.registry, item).is_err()
    {
        return Ok(None);
    }
    if item.id == "minecraft:snow" {
        return snow::plant(patch, against, state, face);
    }
    let registry = patch.registry;
    let Some(default) = registry
        .id("minecraft:item", &item.id)
        .and_then(|id| registry.placement_state(id))
        .and_then(|id| registry.block_state(id))
    else {
        return Ok(None);
    };
    // A replaceable clicked block fixes the target even if survival fails.
    let can_replace =
        |s: &BlockState| can_replace_block(registry, s, &item.id) && *s.name() != item.id.as_str();
    let pos = if can_replace(state) {
        against
    } else {
        let next = offset(against, face);
        if !patch.block(next).is_some_and(|s| can_replace(&s)) {
            return Ok(None);
        }
        next
    };
    let placed = if item.id == aquatic::GRASS {
        if !patch
            .block(pos)
            .is_some_and(|s| aquatic::full_water(registry, &s))
        {
            return Ok(None);
        }
        BlockState::new(aquatic::GRASS)
    } else if let Some(vine) = vines::item(&item.id) {
        let Some(placed) = vine.placement(patch, pos)? else {
            return Ok(None);
        };
        placed
    } else if matches!(item.id.as_str(), chorus::FLOWER | chorus::PLANT) {
        let Some(placed) = chorus::placement(patch, pos, item.id == chorus::PLANT) else {
            return Ok(None);
        };
        placed
    } else if item.id == bamboo::STALK {
        let Some(bamboo) = bamboo_placement(patch, pos) else {
            return Ok(None);
        };
        bamboo
    } else if item.id == "minecraft:farmland" {
        let Some(soil) = soil::placement(patch, pos) else {
            return Ok(None);
        };
        soil
    } else {
        let state = default
            .pairs()
            .fold(BlockState::new(default.name.as_str()), |s, (k, v)| {
                s.with_property(k, v)
            });
        if leaves::is_leaf(&state) {
            let Some(placed) = leaves::placement(patch, pos, &state) else {
                return Ok(None);
            };
            placed
        } else {
            state
        }
    };
    let stalk = *placed.name() == bamboo::STALK;
    if !check(patch, pos, &placed, false)? || !patch.set(pos, placed)? {
        return Ok(None);
    }
    if stalk {
        bamboo::support::propagate(patch, pos)?;
    }
    Ok(Some(pos))
}

pub(super) fn supports_bamboo(below: &BlockState) -> bool {
    let name = below.name().to_string_lossy();
    sand(&name)
        || substrate_overworld(&name)
        || matches!(
            name.as_str(),
            bamboo::STALK | bamboo::SAPLING | "minecraft:gravel" | "minecraft:suspicious_gravel"
        )
}

// BambooStalkBlock chooses the state at the resolved target, including
// side clicks that fill the gap between soil and an existing stalk.
pub(super) fn bamboo_placement(patch: &Patch<'_>, pos: Pos) -> Option<BlockState> {
    if patch.registry.chunk_metadata(&patch.block(pos)?)?.has_fluid {
        return None;
    }
    let below = patch.block(offset(pos, 0))?;
    if !supports_bamboo(&below) {
        return None;
    }
    let age = if *below.name() == bamboo::SAPLING {
        0
    } else if *below.name() == bamboo::STALK {
        bamboo::age(&below)
    } else if let Some(above) = patch.block(offset(pos, 1))
        && *above.name() == bamboo::STALK
    {
        bamboo::age(&above)
    } else {
        return Some(BlockState::new(bamboo::SAPLING));
    };
    Some(bamboo::stalk(age, "none", 0))
}

/// BlockPlaceContext checks the clicked cell first. Item-specific stacking
/// (snow layers, candles, slabs and additional faces) is handled separately.
pub(in crate::play) fn can_replace_block(
    registry: &RegistrySnapshot,
    state: &BlockState,
    held: &str,
) -> bool {
    registry
        .block_id(state)
        .is_some_and(|id| can_replace_id(registry, id, held))
}

pub(in crate::play::world) fn can_replace_id(
    registry: &RegistrySnapshot,
    id: u32,
    held: &str,
) -> bool {
    let (Some(meta), Some(state)) = (registry.block_metadata(id), registry.block_state(id)) else {
        return false;
    };
    if meta.has_block_entity {
        return false;
    }
    match state.name.as_str() {
        "minecraft:snow" => state.pairs().any(|p| p == ("layers", "1")),
        scaffold::ID => held == scaffold::ID,
        "minecraft:light" => held != "minecraft:light",
        // MultifaceBlock overrides the base flag for sculk veins.
        "minecraft:sculk_vein" => true,
        _ => meta.is_air || meta.replaceable,
    }
}

pub(super) fn replaceable(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    can_replace_block(registry, state, "")
}

pub(super) fn survives(
    patch: &mut Patch<'_>,
    pos: [i32; 3],
    state: &BlockState,
) -> io::Result<bool> {
    // Never break an existing plant merely because an adjacent region isn't
    // available. New placements, above, need positive proof of support.
    check(patch, pos, state, true)
}

fn check(
    patch: &mut Patch<'_>,
    pos: [i32; 3],
    state: &BlockState,
    unknown: bool,
) -> io::Result<bool> {
    let below = offset(pos, 0);
    match state.name().to_string_lossy().as_str() {
        name if cake::cake(name) => Ok(patch
            .block(below)
            .and_then(|s| patch.solid(&s))
            .unwrap_or(unknown)),
        name if cake::candle(name) => Ok(patch
            .block(below)
            .and_then(|s| patch.registry.chunk_metadata(&s))
            .is_none_or(|meta| meta.center_support_faces & 2 != 0)),
        name if attached::applies(name) => Ok(attached::survives(patch, pos, state, unknown)),
        "minecraft:snow" => Ok(snow::survives(patch, pos)),
        garden::pitcher::ID => garden::pitcher::survives(patch, pos, state),
        "minecraft:melon_stem"
        | "minecraft:pumpkin_stem"
        | "minecraft:attached_melon_stem"
        | "minecraft:attached_pumpkin_stem" => Ok(stems::survives(patch, pos)),
        "minecraft:wheat"
        | "minecraft:carrots"
        | "minecraft:potatoes"
        | "minecraft:beetroots"
        | "minecraft:torchflower_crop" => Ok(patch
            .block(below)
            .is_some_and(|s| *s.name() == "minecraft:farmland")
            && (patch.settings.crops_ignore_light_check || patch.brightness(pos)? >= 8)),
        "minecraft:nether_wart" => Ok(patch
            .block(below)
            .is_some_and(|s| *s.name() == "minecraft:soul_sand")),
        "minecraft:sugar_cane" => Ok(cane(patch, below).unwrap_or(unknown)),
        name if aquatic::plant(name) => {
            Ok(aquatic::supported(patch, pos, state).unwrap_or(unknown))
        }
        name if matches!(name, "minecraft:cocoa" | dripleaf::STEM)
            || garden::sound(name).is_some() =>
        {
            garden::survives(patch, pos, state, unknown)
        }
        name if nether::vegetation(name) => Ok(patch
            .block(below)
            .is_some_and(|s| nether::supports(&s.name().to_string_lossy()))),
        "minecraft:cactus" => Ok(patch
            .block(below)
            .is_some_and(|s| *s.name() == "minecraft:cactus" || sand(&s.name().to_string_lossy()))
            && crops::cactus_survives(patch, pos).unwrap_or(unknown)),
        // VegetationBlock checks only the support tag, even for saplings in the dark.
        name if name == "minecraft:sweet_berry_bush" || saplings::is_sapling(name) => Ok(patch
            .block(below)
            .is_some_and(|s| supports_vegetation(&s.name().to_string_lossy()))),
        "minecraft:cactus_flower" => Ok(patch.block(below).is_some_and(|s| {
            *s.name() == "minecraft:cactus"
                || *s.name() == "minecraft:farmland"
                || patch
                    .registry
                    .chunk_metadata(&s)
                    .is_some_and(|m| m.center_support_faces & (1 << 1) != 0)
        })),
        _ => Ok(true),
    }
}

/// EndermanLeaveBlockGoal updates the default state from its neighbours
/// before canPlaceBlock. Vegetation with invalid support becomes air here,
/// while a cactus retains its state and fails the subsequent survival check.
pub(in crate::play::world) fn enderman_placement(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    ground: &ground::Ground,
    pos: [i32; 3],
    carried: &BlockState,
    below: &BlockState,
) -> io::Result<Option<BlockState>> {
    let Some(base) = sim.registry.chunk_metadata(below) else {
        return Ok(None);
    };
    if !base.full_collision || base.is_air || *below.name() == "minecraft:bedrock" {
        return Ok(None);
    }
    let name = carried.name().to_string_lossy();
    let support = below.name().to_string_lossy();
    let supported = match name.as_str() {
        "minecraft:grass_block" | "minecraft:mycelium" | "minecraft:podzol" => {
            let [x, y, z] = pos;
            if chunks[&cell(pos)]
                .chunk
                .read()
                .unwrap()
                .block(x, y + 1, z)
                .is_some_and(|above| {
                    matches!(
                        above.name().to_string_lossy().as_str(),
                        "minecraft:snow" | "minecraft:snow_block" | "minecraft:powder_snow"
                    )
                })
            {
                return Ok(Some(carried.clone().with_property("snowy", "true")));
            }
            true
        }
        "minecraft:cactus" => {
            if !check(&mut Patch::new(sim, chunks, ground), pos, carried, false)? {
                return Ok(None);
            }
            true
        }
        "minecraft:cactus_flower" => base.center_support_faces & 2 != 0,
        "minecraft:brown_mushroom" | "minecraft:red_mushroom" => {
            if matches!(
                support.as_str(),
                "minecraft:mycelium"
                    | "minecraft:podzol"
                    | "minecraft:crimson_nylium"
                    | "minecraft:warped_nylium"
            ) {
                true
            } else if base.solid_render {
                let mut patch = Patch::new(sim, chunks, ground);
                let (sky, block) = patch.light.sample(&patch.terrain, patch.registry, pos)?;
                block < 13 && (!sim.dimension.skylight() || sky < 13)
            } else {
                false
            }
        }
        name if nether::vegetation(name) => nether::supports(&support),
        "minecraft:wither_rose" => {
            supports_vegetation(&support)
                || matches!(
                    support.as_str(),
                    "minecraft:netherrack" | "minecraft:soul_sand" | "minecraft:soul_soil"
                )
        }
        name if crate::mobs::carried::small_flower(name) => supports_vegetation(&support),
        _ => true,
    };
    Ok(Some(if supported {
        carried.clone()
    } else {
        BlockState::new("minecraft:air")
    }))
}

pub(super) fn supports_vegetation(name: &str) -> bool {
    name == "minecraft:farmland" || substrate_overworld(name)
}

fn sand(name: &str) -> bool {
    matches!(
        name,
        "minecraft:sand" | "minecraft:red_sand" | "minecraft:suspicious_sand"
    )
}

pub(super) fn substrate_overworld(name: &str) -> bool {
    matches!(
        name,
        "minecraft:dirt"
            | "minecraft:coarse_dirt"
            | "minecraft:rooted_dirt"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
            | "minecraft:moss_block"
            | "minecraft:pale_moss_block"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:mycelium"
    )
}

fn cane(patch: &Patch<'_>, below: [i32; 3]) -> Option<bool> {
    let Some(base) = patch.block(below) else {
        return Some(false);
    };
    let name = base.name().to_string_lossy();
    if name == "minecraft:sugar_cane" {
        return Some(true);
    }
    if !sand(&name) && !substrate_overworld(&name) {
        return Some(false);
    }
    let mut complete = true;
    for side in 2..6 {
        let Some(neighbor) = patch.block(offset(below, side)) else {
            complete = false;
            continue;
        };
        // Adjacent support includes waterlogged blocks and flowing water.
        let meta = patch.registry.chunk_metadata(&neighbor)?;
        if *neighbor.name() == "minecraft:frosted_ice"
            || matches!(
                patch.registry.fluid_state(meta.fluid_state)?.name.as_str(),
                "minecraft:water" | "minecraft:flowing_water"
            )
        {
            return Some(true);
        }
    }
    complete.then_some(false)
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn saplings_use_vegetation_support_and_drop_when_uprooted() -> io::Result<()> {
    use crate::loot::{LootTables, VANILLA_LOOT};

    let settings = PlaySettings {
        loot: Some(Arc::new(LootTables::load(VANILLA_LOOT)?)),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let registry = patch.registry;
        let supports = registry
            .tag_ids("minecraft:block", "minecraft:supports_vegetation")?
            .unwrap();
        for (id, name) in registry
            .entries("minecraft:block")
            .unwrap()
            .iter()
            .enumerate()
        {
            assert_eq!(
                supports_vegetation(name),
                supports.contains(&(id as u32)),
                "{name}"
            );
        }

        let base = [40, 63, 40];
        let pos = offset(base, 1);
        let stone = BlockState::new("minecraft:stone");
        patch.set(base, stone.clone())?;
        for (name, soil) in [
            ("minecraft:oak_sapling", BlockState::new("minecraft:dirt")),
            (
                "minecraft:acacia_sapling",
                BlockState::new("minecraft:coarse_dirt"),
            ),
            (
                "minecraft:birch_sapling",
                BlockState::new("minecraft:pale_moss_block"),
            ),
            (
                "minecraft:spruce_sapling",
                BlockState::new("minecraft:farmland").with_property("moisture", "0"),
            ),
        ] {
            let item = Item::new(name, 1)?;
            assert_eq!(plant(patch, base, &stone, 1, &item)?, None);
            patch.set(base, soil.clone())?;
            assert_eq!(plant(patch, base, &soil, 1, &item)?, Some(pos));
            let placed = patch.block(pos).unwrap();
            assert_eq!(placed, BlockState::new(name).with_property("stage", "0"));
            assert!(needs_support(&placed));
            patch.set(base, stone.clone())?;
            patch.check_support(pos)?;
            assert_eq!(patch.block(pos), Some(BlockState::new("minecraft:air")));
            assert!(
                matches!(patch.drops.pop(), Some((ground::Source::Block(at), drop)) if at == pos && drop == item)
            );
        }
        assert!(patch.drops.is_empty());
        Ok(())
    })
}

#[test]
fn only_scaffolding_can_target_an_existing_scaffold_for_replacement() {
    let registry = crate::registry::terrain_registry(&[scaffold::ID]);
    let state = BlockState::new(scaffold::ID);
    assert!(can_replace_block(&registry, &state, scaffold::ID));
    assert!(!can_replace_block(&registry, &state, "minecraft:stone"));
    assert!(!replaceable(&registry, &state));
}
