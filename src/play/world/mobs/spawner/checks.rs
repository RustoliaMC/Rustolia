//! BaseSpawner placement for ordinary spawners without custom rules.
use super::super::Simulation;
use crate::chunk::ChunkData;
use crate::chunk_wire::ChunkIds;
use crate::drops::motion::Blocks;
use crate::mobs::{Kind, sky_darkening};
pub(super) use crate::play::world::point_light::Light;
use crate::random::RandomSource;
use crate::region::ChunkPos;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

/// EntityType.getSpawnAABB and Mob.checkSpawnObstruction shared by both
/// spawner types. Trial spawners bypass natural light and floor checks.
pub(in crate::play::world::mobs) fn shape(
    sim: &Simulation,
    terrain: &Terrain,
    kind: Kind,
    pos: [f64; 3],
) -> io::Result<Option<bool>> {
    // EntityType.getSpawnAABB uses spawnDimensionsScale(4) for a slime.
    // The later entity obstruction and liquid checks use the initial size
    // of one, before finalizeSpawn draws the actual size.
    let spawn = match kind {
        Kind::Slime(_) => Kind::Slime(4),
        Kind::MagmaCube(_) => Kind::MagmaCube(4),
        _ => kind,
    };
    let bounds = spawn.body(pos);
    let height = sim.dimension.build_range();
    if !pos.iter().all(|v| v.is_finite())
        || pos[0].abs().max(pos[2].abs()) >= 30_000_000.
        || bounds.min[1] < f64::from(height.start)
        || bounds.max[1] > f64::from(height.end)
        || !sim.allowed(kind)
    {
        return Ok(None);
    }
    let registry = &*sim.registry;
    let state = |x, y, z| terrain.get(&ChunkPos::new(x >> 4, z >> 4))?.block(x, y, z);
    let mut view = Blocks {
        registry,
        block: |x, y, z| registry.block_id(state(x, y, z)?),
    };
    if !view.obstacles(bounds)?.is_empty() {
        return Ok(None);
    }
    let bounds = kind.body(pos);
    // LevelReader.containsAnyLiquid scans BlockPos.containing(min) through
    // BlockPos.containing(max), inclusive. Never load an adjacent column.
    let [x0, y0, z0] = bounds.min.map(|n| n.floor() as i32);
    let [x1, y1, z1] = bounds.max.map(|n| n.floor() as i32);
    let mut dry = true;
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in y0..=y1 {
                let Some((_, meta)) = view.at([x, y, z])? else {
                    return Ok(None);
                };
                dry &= !meta.has_fluid;
            }
        }
    }
    Ok(Some(dry))
}

/// None rejects before the nearby count. Some(false) still consumes the yaw
/// draw if the cap allows it, then fails Mob.checkSpawnObstruction on liquid.
pub(in crate::play::world::mobs) fn check(
    sim: &Simulation,
    terrain: &Terrain,
    kind: Kind,
    pos: [f64; 3],
    random: &mut impl RandomSource,
    light: &mut Light,
) -> io::Result<Option<bool>> {
    let Some(dry) = shape(sim, terrain, kind, pos)? else {
        return Ok(None);
    };
    let registry = &*sim.registry;
    let state = |x, y, z| terrain.get(&ChunkPos::new(x >> 4, z >> 4))?.block(x, y, z);
    if matches!(kind, Kind::ZombifiedPiglin | Kind::Piglin | Kind::Hoglin) {
        let [x, y, z] = pos.map(|n| n.floor() as i32);
        return Ok(state(x, y - 1, z)
            .filter(|s| *s.name() != "minecraft:nether_wart_block")
            .map(|_| dry));
    }
    // Monster.checkAnyLightMonsterSpawnRules for a fortress blaze:
    // no light draw. Mob.checkMobSpawnRules skips the floor for SPAWNER.
    if kind == Kind::Ghast {
        return Ok((random.next_bounded(20) == 0).then_some(dry));
    }
    if matches!(
        kind,
        Kind::Blaze | Kind::Endermite | Kind::Silverfish | Kind::Slime(_) | Kind::MagmaCube(_)
    ) {
        return Ok(Some(dry));
    }
    let point @ [_, y, _] = pos.map(|n| n.floor() as i32);
    if matches!(kind, Kind::Tadpole | Kind::ZombieNautilus) {
        // No SpawnPlacements entry. AbstractFish only checks obstruction.
        return Ok(Some(true));
    }
    if kind == Kind::Bat {
        let (day, weather) = sim.clock.climate();
        let darkness = sky_darkening(day, weather.rain, weather.thunder);
        return Ok(
            super::super::bat::can_spawn(sim, terrain, light, point, random, darkness)?
                .then_some(dry),
        );
    }
    if matches!(kind, Kind::Phantom(_)) {
        // Phantom has no registered SpawnPlacements rule.
        return Ok(Some(dry));
    }
    if kind.aquatic() {
        // BaseSpawner calls the species rule directly. WaterAnimal overrides
        // the ordinary liquid obstruction rejection.
        return Ok(
            super::super::natural::habitat::fish_depth(sim, terrain, light, kind, point)?
                .then_some(true),
        );
    }
    // Mob.checkMobSpawnRules bypasses the floor for SPAWNER. The animal
    // predicate instead requires #animals_spawnable_on and unadjusted light.
    if !kind.hostile() && !matches!(kind, Kind::ZombieHorse | Kind::CamelHusk) {
        if (kind == Kind::Turtle && y >= sim.sea_level + 4)
            || kind != Kind::SkeletonHorse
                && !super::super::natural::habitat::wild_floor(sim, terrain, kind, point, random)
        {
            return Ok(None);
        }
        if kind == Kind::Ocelot {
            return Ok(Some(dry));
        }
        let (sky, block) = light.sample(terrain, registry, point)?;
        return Ok((sky.max(block) > 8).then_some(dry));
    }
    let light = sim.monster_light(terrain, light, point, random, || {
        let (day, weather) = sim.clock.climate();
        if weather.is_thundering() {
            10
        } else {
            sky_darkening(day, weather.rain, weather.thunder)
        }
    })?;
    Ok(light.map(|_| dry || kind == Kind::Drowned))
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn spawner_light_matches_loaded_halo_after_edits_and_unload() {
    use crate::chunk::BlockState;
    use crate::registry::RegistrySnapshot;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let east = ChunkPos::new(0, 0);
    let west = ChunkPos::new(-1, 0);
    let roof = [
        (132, BlockState::new("minecraft:air")),
        (1, BlockState::new("minecraft:stone")),
    ];
    let mut room = ChunkData::new_flat(west, -4, 24, &roof, "minecraft:plains").unwrap();
    room.set_block(-2, 67, 8, BlockState::new("minecraft:oak_slab"))
        .unwrap();
    room.set_block(-4, 66, 8, BlockState::new("minecraft:water"))
        .unwrap();
    let mut terrain = Terrain::from([(west, Arc::new(room))]);
    let mut light = Light::default();
    let mut compare = |chunks: &Terrain| {
        let layers =
            crate::lighting::compute(chunks.values().map(AsRef::as_ref), &registry, 24, true)
                .unwrap();
        let mut lit = (*chunks[&west]).clone();
        layers
            .into_iter()
            .find(|v| v.pos() == west)
            .unwrap()
            .apply(&mut lit)
            .unwrap();
        for x in [-1, -2, -4, -9, -14, -15] {
            for y in [66, 67, 69] {
                let expected = (
                    lit.sky_light(x, y, 8).unwrap(),
                    lit.block_light(x, y, 8).unwrap(),
                );
                assert_eq!(
                    light.sample(chunks, &registry, [x, y, 8]).unwrap(),
                    expected,
                    "x={x}, y={y}"
                );
                // The daylight fast path may omit dimmer values, but must
                // exactly match all levels that can affect mob brightness.
                let bright = crate::play::world::point_light::bright_levels(
                    chunks,
                    &registry,
                    [x, y, 8],
                    true,
                )
                .unwrap();
                for (level, actual) in [(expected.0, bright.0), (expected.1, bright.1)] {
                    assert_eq!(actual.max(11), level.max(11), "x={x}, y={y}");
                }
            }
        }
    };
    compare(&terrain);
    let mut source = ChunkData::new_flat(east, -4, 24, &[], "minecraft:plains").unwrap();
    source
        .set_block(0, 66, 8, BlockState::new("minecraft:glowstone"))
        .unwrap();
    terrain.insert(east, Arc::new(source));
    compare(&terrain);
    Arc::make_mut(terrain.get_mut(&east).unwrap())
        .set_block(0, 66, 8, BlockState::new("minecraft:air"))
        .unwrap();
    compare(&terrain);
    terrain.remove(&east);
    compare(&terrain);
}
