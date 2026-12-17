//! FarmlandBlock and the two hoe transforms in BlockTransformers.
use super::*;
use crate::canvas_runtime::world::block::BlockTags as CanvasBlockTags;

const FARMLAND: &str = "minecraft:farmland";
pub(super) const DIRT_PATH: &str = "minecraft:dirt_path";

pub(in crate::play) fn dirt_lift(
    pos: [i32; 3],
    body: crate::registry::CollisionBox,
) -> Option<f64> {
    let [x, y, z] = pos.map(f64::from);
    let slab = crate::registry::CollisionBox {
        min: [x, y + 15. / 16., z],
        max: [x + 1., y + 1., z + 1.],
    };
    slab.intersects_entity(&body).then_some(slab.max[1])
}

// In the pinned registry the heightmap motion tag agrees with legacy
// BlockState.isSolid except for cobwebs, bamboo saplings and signs. This
// fallback also covers worlds without the optional fluid snapshot.
pub(in crate::play::world) fn solid(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    registry.chunk_metadata(state).is_some_and(|meta| {
        meta.blocks_motion
            || *state.name() == "minecraft:cobweb"
            || *state.name() == "minecraft:bamboo_sapling"
            || state.name().to_string_lossy().ends_with("_sign")
    })
}

pub(super) fn moisture(state: &BlockState) -> u8 {
    match state.property("moisture").map(|s| s.as_utf16()) {
        Some(&[digit @ 48..=55]) => digit as u8 - b'0',
        _ => 0,
    }
}

// Vanilla BlockTags.MAINTAINS_FARMLAND includes the fence_gates tag and moving
// pistons. These exceptions apply both to drying and to a new solid cover.
fn maintains(above: &BlockState) -> bool {
    let name = above.name().to_string_lossy();
    matches!(
        name.as_str(),
        "minecraft:pumpkin_stem"
            | "minecraft:attached_pumpkin_stem"
            | "minecraft:melon_stem"
            | "minecraft:attached_melon_stem"
            | "minecraft:beetroots"
            | "minecraft:carrots"
            | "minecraft:potatoes"
            | "minecraft:torchflower_crop"
            | "minecraft:torchflower"
            | "minecraft:pitcher_crop"
            | "minecraft:wheat"
            | "minecraft:moving_piston"
    ) || name.ends_with("_fence_gate")
}

fn cover(patch: &Patch<'_>, [x, y, z]: [i32; 3]) -> Option<BlockState> {
    if y == 319 {
        Some(BlockState::new("minecraft:void_air"))
    } else {
        patch.block([x, y + 1, z])
    }
}

fn survives(patch: &Patch<'_>, pos: [i32; 3]) -> Option<bool> {
    let above = cover(patch, pos)?;
    Some(maintains(&above) || !patch.solid(&above)?)
}

pub(super) fn placement(patch: &Patch<'_>, pos: [i32; 3]) -> Option<BlockState> {
    Some(if survives(patch, pos)? {
        let wet = patch.settings.farmland_always_moist;
        BlockState::new(FARMLAND).with_property("moisture", if wet { "7" } else { "0" })
    } else {
        BlockState::new("minecraft:dirt")
    })
}

pub(super) fn to_dirt(patch: &mut Patch<'_>, pos: [i32; 3]) -> io::Result<bool> {
    let raises_surface = patch
        .block(pos)
        .is_some_and(|old| *old.name() == FARMLAND || *old.name() == DIRT_PATH);
    if !patch.set(pos, BlockState::new("minecraft:dirt"))? {
        return Ok(false);
    }
    if raises_surface {
        patch.batch.dirt_lifts.push(pos);
    }
    Ok(true)
}

/// A shape change above schedules this check one tick later. Re-read the
/// cover so a block removed in the meantime leaves the farmland intact.
pub(super) fn survival(patch: &mut Patch<'_>, pos: [i32; 3], state: &BlockState) -> io::Result<()> {
    let survives = if *state.name() == DIRT_PATH {
        cover(patch, pos).and_then(|above| {
            let gate = above.name().to_string_lossy().ends_with("_fence_gate");
            Some(gate || !patch.solid(&above)?)
        })
    } else {
        survives(patch, pos)
    };
    if survives == Some(false) {
        to_dirt(patch, pos)?;
    }
    Ok(())
}

// A missing neighbor cannot prove the soil is dry. A known water state
// anywhere in the two 9x9 layers still proves irrigation, even at a seam.
fn near_water(patch: &Patch<'_>, [x, y, z]: [i32; 3]) -> Option<bool> {
    let mut complete = true;
    for dz in -4..=4 {
        for dx in -4..=4 {
            for height in y..=(y + 1).min(319) {
                let pos = [x + dx, height, z + dz];
                let Some(id) = patch
                    .terrain
                    .get(&cell(pos))
                    .and_then(|chunk| chunk.block(pos[0], pos[1], pos[2]))
                    .and_then(|state| patch.registry.block_id(state))
                else {
                    complete = false;
                    continue;
                };
                // Canvas's water bit includes contained water in waterlogged blocks.
                let flags = match patch
                    .sim
                    .fluids
                    .as_ref()
                    .and_then(|table| table.block_tags(id))
                {
                    Some(flags) => flags,
                    None => {
                        let Some(meta) = patch.registry.block_metadata(id) else {
                            complete = false;
                            continue;
                        };
                        CanvasBlockTags::contained_fluid(patch.registry, meta)?
                    }
                };
                if flags & CanvasBlockTags::WATER != 0 {
                    return Some(true);
                }
            }
        }
    }
    complete.then_some(false)
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: [i32; 3],
    state: &BlockState,
) -> io::Result<()> {
    let current = moisture(state);
    let wet = if patch.settings.farmland_always_moist || patch.raining_at([x, y + 1, z]) {
        true
    } else if let Some(water) = near_water(patch, pos) {
        water
    } else {
        return Ok(());
    };
    let next = if wet {
        7
    } else if current > 0 {
        current - 1
    } else {
        if cover(patch, pos).is_some_and(|above| !maintains(&above)) {
            to_dirt(patch, pos)?;
        }
        return Ok(());
    };
    if next != current {
        patch.set(
            pos,
            state.clone().with_property("moisture", next.to_string()),
        )?;
    }
    Ok(())
}

pub(super) fn till(
    patch: &mut Patch<'_>,
    pos: [i32; 3],
    state: &BlockState,
    face: usize,
) -> io::Result<bool> {
    if *state.name() == "minecraft:rooted_dirt" {
        // Rooted dirt has its own transform with no face or air constraint.
        let roots = Item::new("hanging_roots", 1)?;
        if !to_dirt(patch, pos)? {
            return Ok(false);
        }
        patch.drop_item(pos, roots, face);
        return Ok(true);
    }
    if face == 0 || !air_above(patch, pos) {
        return Ok(false);
    }
    match state.name().to_string_lossy().as_str() {
        // TURNS_INTO_FARMLAND uses the default state provider. Canvas's
        // getStateForPlacement override is only called for direct placement.
        "minecraft:grass_block" | "minecraft:dirt_path" | "minecraft:dirt" => patch.set(
            pos,
            BlockState::new(FARMLAND).with_property("moisture", "0"),
        ),
        "minecraft:coarse_dirt" => to_dirt(patch, pos),
        _ => Ok(false),
    }
}

fn air_above(patch: &Patch<'_>, pos: [i32; 3]) -> bool {
    cover(patch, pos).is_some_and(|above| patch.registry.is_air(&above))
}

pub(super) fn flatten(
    patch: &mut Patch<'_>,
    pos: [i32; 3],
    state: &BlockState,
    face: usize,
) -> io::Result<bool> {
    if face == 0
        || !matches!(
            state.name().to_string_lossy().as_str(),
            "minecraft:grass_block"
                | "minecraft:dirt"
                | "minecraft:coarse_dirt"
                | "minecraft:rooted_dirt"
                | "minecraft:podzol"
                | "minecraft:mycelium"
        )
        || !air_above(patch, pos)
    {
        return Ok(false);
    }
    patch.set(pos, BlockState::new(DIRT_PATH))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soil_checks_farmland_cover_membership() {
        for block in [
            "minecraft:wheat",
            "minecraft:torchflower",
            "minecraft:attached_melon_stem",
            "minecraft:moving_piston",
            "minecraft:oak_fence_gate",
        ] {
            assert!(maintains(&BlockState::new(block)), "{block}");
        }
        for block in [
            "minecraft:air",
            "minecraft:water",
            "minecraft:lava_cauldron",
            "minecraft:oak_fence",
            "minecraft:stone",
        ] {
            assert!(!maintains(&BlockState::new(block)), "{block}");
        }
    }

    #[test]
    fn soil_moisture_reads_the_full_state_property_range() {
        let dry = BlockState::new(FARMLAND);
        for expected in 0..=7 {
            assert_eq!(
                moisture(&dry.clone().with_property("moisture", expected.to_string())),
                expected
            );
        }
        assert_eq!(moisture(&dry), 0);
        for invalid in ["", "8", "07", "-1"] {
            assert_eq!(moisture(&dry.clone().with_property("moisture", invalid)), 0);
        }
    }
}

#[test]
#[ignore = "requires the pinned vanilla registry and fluids snapshots"]
fn cached_water_irrigates_farmland_across_a_chunk_seam() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let fluids = crate::fluids::Fluids::load(crate::fluids::VANILLA_FLUIDS, &registry)?;
    for fluids in [None, Some(Arc::new(fluids))] {
        crops::with_owner(
            PlaySettings {
                fluids,
                ..Default::default()
            },
            |patch| {
                let soil = [47, 64, 47];
                let neighbor = [48, 65, 48];
                let dry = BlockState::new(FARMLAND).with_property("moisture", "0");
                let slab = BlockState::new("minecraft:oak_slab").with_property("type", "bottom");
                patch.set(soil, dry.clone())?;
                patch.set(neighbor, slab.clone().with_property("waterlogged", "false"))?;
                assert_eq!(near_water(patch, soil), Some(false));
                patch.set(neighbor, slab.with_property("waterlogged", "true"))?;
                random_tick(patch, soil, &dry)?;
                assert_eq!(moisture(&patch.block(soil).unwrap()), 7);
                Ok(())
            },
        )?;
    }
    Ok(())
}
