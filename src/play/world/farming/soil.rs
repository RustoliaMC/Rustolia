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

pub(super) fn convert_farmland(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    source: Option<crate::play::PlateEntity>,
) -> io::Result<bool> {
    if source.is_none() && !patch.allow_decay(pos, state, Some(BlockState::new("minecraft:dirt"))) {
        return Ok(false);
    }
    if !to_dirt(patch, pos)? {
        return Ok(false);
    }
    patch.batch.farmland_changes.push((pos, source));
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
        if *state.name() == FARMLAND {
            convert_farmland(patch, pos, state, None)?;
        } else {
            to_dirt(patch, pos)?;
        }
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
            convert_farmland(patch, pos, state, None)?;
        }
        return Ok(());
    };
    if next != current {
        let mut new = state.clone().with_property("moisture", next.to_string());
        if let Some(handler) = &patch.ground.moisture_change_events {
            let Some(state) = patch.registry.block_id(&new) else {
                return Ok(());
            };
            let event = BlockLevelChange {
                world: patch.sim.dimension,
                pos,
                state,
            };
            let Some(id) = handler(event).filter(|&id| {
                patch
                    .registry
                    .block_metadata(id)
                    .is_some_and(|m| !m.has_block_entity)
            }) else {
                return Ok(());
            };
            if id != state {
                new = liquid::state(patch.registry, id)?;
            }
        }
        patch.set(pos, new)?;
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
    fn farmland_fades_only_after_approval_and_emits_block_change_with_source() -> io::Result<()> {
        use crate::play::{HitMob, PlateEntity};
        use std::sync::Mutex;

        let dir = tempfile::tempdir()?;
        let dry_pos = [40, 75, 40];
        let covered_pos = [42, 75, 40];
        let trampled_pos = [43, 75, 40];
        let fades = Arc::new(Mutex::new(Vec::new()));
        let changes = Arc::new(Mutex::new(Vec::new()));
        let settings = PlaySettings {
            decay_events: Some(Arc::new({
                let fades = fades.clone();
                move |event| {
                    assert_eq!(*event.old.name(), FARMLAND);
                    assert_eq!(event.fade, Some(BlockState::new("minecraft:dirt")));
                    let mut fades = fades.lock().unwrap();
                    let allow = fades.contains(&event.pos);
                    fades.push(event.pos);
                    allow
                }
            })),
            game_events: Some(Arc::new({
                let changes = changes.clone();
                move |event| {
                    if event.name == "minecraft:block_change" && !event.listener {
                        let [x, y, z] = event.pos;
                        assert_eq!(
                            *event.chunk.block(x, y, z).unwrap().name(),
                            "minecraft:dirt"
                        );
                        let source = match event.source {
                            None => None,
                            Some(PlateEntity::Mob(id, mob)) => Some((id, mob.uuid)),
                            _ => panic!("unexpected farmland change source"),
                        };
                        changes.lock().unwrap().push((event.pos, source));
                    }
                    Some(event.radius)
                }
            })),
            ..Default::default()
        };
        let (world, executor, _, _) = dispense::tests::world(dir.path(), settings)?;
        let (_view, _) = world.watch(CENTER)?;
        let mobs = world.mobs.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let sim = mobs.get().unwrap();
            let ground = ground.get().unwrap();
            let farmland = BlockState::new(FARMLAND).with_property("moisture", "0");
            let mut patch = Patch::new(sim, chunks, ground);
            for pos in [dry_pos, covered_pos, trampled_pos] {
                assert!(patch.set(pos, farmland.clone())?);
            }
            assert!(patch.set([42, 76, 40], BlockState::new("minecraft:stone"))?);
            random_tick(&mut patch, dry_pos, &farmland)?;
            survival(&mut patch, covered_pos, &farmland)?;
            assert_eq!(patch.block(dry_pos), Some(farmland.clone()));
            assert_eq!(patch.block(covered_pos), Some(farmland.clone()));
            assert!(patch.batch.dirt_lifts.is_empty());
            assert!(patch.batch.farmland_changes.is_empty());

            random_tick(&mut patch, dry_pos, &farmland)?;
            survival(&mut patch, covered_pos, &farmland)?;
            patch
                .finish(chunks)?
                .publish(sim, chunks, ground, None, None)?;
            assert!(trample_soil(
                sim,
                chunks,
                ground,
                trampled_pos,
                &farmland,
                trample::Actor::Mob(
                    42,
                    HitMob {
                        uuid: [5; 16],
                        pose: Default::default(),
                        health: 10.,
                        kind: "minecraft:cow",
                    }
                ),
            )?);
            Ok(())
        })??;
        assert_eq!(
            *fades.lock().unwrap(),
            [dry_pos, covered_pos, dry_pos, covered_pos]
        );
        assert_eq!(
            *changes.lock().unwrap(),
            [
                (dry_pos, None),
                (covered_pos, None),
                (trampled_pos, Some((42, [5; 16])))
            ],
        );
        executor.shutdown().unwrap();
        Ok(())
    }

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

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn gameplay_moisture_and_sponge_vetoes_and_edits() -> io::Result<()> {
    use crate::play::{CENTER, Roster, World, time};
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let moist = registry
        .block_id(&BlockState::new(FARMLAND).with_property("moisture", "3"))
        .unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let first = std::sync::atomic::AtomicBool::new(true);
    let absorb = std::sync::atomic::AtomicBool::new(true);
    let mut settings = PlaySettings {
        moisture_change_events: Some(Arc::new(move |_| {
            (!first.swap(false, std::sync::atomic::Ordering::Relaxed)).then_some(moist)
        })),
        sponge_absorb_events: Some(Arc::new(move |_, _, blocks| {
            assert_eq!(blocks.len(), 2);
            (!absorb.swap(false, std::sync::atomic::Ordering::Relaxed))
                .then_some(vec![([41, 65, 40], stone)])
        })),
        ..Default::default()
    };
    settings.farming.farmland_always_moist = true;
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    let sim = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let mut patch = Patch::new(sim.get().unwrap(), chunks, ground.get().unwrap());
        let soil = [40, 64, 40];
        let dry = BlockState::new(FARMLAND).with_property("moisture", "0");
        patch.set(soil, dry.clone())?;
        for expected in [0, 3] {
            random_tick(&mut patch, soil, &dry)?;
            assert_eq!(moisture(&patch.block(soil).unwrap()), expected);
        }
        let origin = [40, 65, 40];
        let sponge = BlockState::new(sponge::DRY);
        let water = BlockState::new("minecraft:water").with_property("level", "0");
        patch.set(origin, sponge.clone())?;
        for x in [41, 42] {
            patch.set([x, 65, 40], water.clone())?;
        }
        let prior = patch.batch.edits.len();
        sponge::update(&mut patch, origin, &sponge)?;
        assert_eq!(patch.batch.edits.len(), prior);
        sponge::update(&mut patch, origin, &sponge)?;
        assert_eq!(patch.block(origin), Some(BlockState::new(sponge::WET)));
        assert_eq!(
            patch.block([41, 65, 40]),
            Some(BlockState::new("minecraft:stone"))
        );
        assert_eq!(patch.block([42, 65, 40]), Some(water));
        Ok(())
    })??;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
