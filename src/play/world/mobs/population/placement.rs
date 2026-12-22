//! SpawnPlacements and the terrain checks in spawnMobsForChunkGeneration.
//! WorldGenRegion exposes no entities, so group members never obstruct one
//! another. Every probe stays in the supplied chunk.
use super::{ChunkData, Kind, RegistrySnapshot};
use crate::chunk_wire::ChunkIds;
use crate::drops::motion::Blocks;
use crate::protocol::invalid;
use crate::registry::{BlockMetadata, BlockState, CollisionBox};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Attempt {
    Rejected,
    Retry,
    Obstructed,
    Spawn([f64; 3]),
}

/// A shadowed column can need lateral light. Cache a lit copy for this
/// chunk only, without changing the live chunk or acquiring neighbors.
#[derive(Default)]
pub(super) struct Light(Option<Box<ChunkData>>);

struct Terrain<'a> {
    chunk: &'a ChunkData,
    registry: &'a RegistrySnapshot,
}

impl<'a> Terrain<'a> {
    fn at(&self, x: i32, y: i32, z: i32) -> io::Result<(&'a BlockState, &'a BlockMetadata)> {
        let id = match self.chunk.block(x, y, z) {
            Some(s) => self.registry.block_id(s),
            None => self.registry.default_block_state("minecraft:air"),
        }
        .ok_or_else(|| invalid("unknown block in mob spawn column"))?;
        self.registry
            .block_state(id)
            .zip(self.registry.block_metadata(id))
            .ok_or_else(|| invalid("missing mob spawn block metadata"))
    }

    // Preview generation discards the original WG maps before activation.
    // Only the parrot uses MOTION_BLOCKING with leaves in this creature pool.
    fn top(&self, x: i32, z: i32, leaves: bool, nether: bool) -> io::Result<i32> {
        let (min_y, height) = if nether { (0, 256) } else { (-64, 384) };
        let name = if leaves {
            "MOTION_BLOCKING"
        } else {
            "MOTION_BLOCKING_NO_LEAVES"
        };
        if let Some(y) = self
            .chunk
            .heightmap(name, x, z, height)
            .map_err(io::Error::other)?
        {
            return Ok(y);
        }
        for y in (min_y..min_y + height as i32).rev() {
            let Some(state) = self.chunk.block(x, y, z) else {
                continue;
            };
            if *state.name() == "minecraft:air" {
                continue;
            }
            let meta = self
                .registry
                .chunk_metadata(state)
                .ok_or_else(|| invalid("unknown mob heightmap block"))?;
            let blocks = if leaves {
                meta.motion_blocking
            } else {
                meta.motion_blocking_no_leaves
            };
            if blocks {
                return Ok(y + 1);
            }
        }
        Ok(min_y)
    }

    fn bright(&self, light: &mut Light, [x, y, z]: [i32; 3]) -> io::Result<bool> {
        // Animal.isBrightEnoughToSpawn uses raw brightness without time
        // darkening. The SPAWN step follows LIGHT in the Java pipeline.
        let lit = |chunk: &ChunkData| {
            let sky = chunk.sky_light(x, y, z);
            let block = chunk.block_light(x, y, z);
            if sky.max(block).is_some_and(animal_brightness) {
                Some(true)
            } else {
                sky.zip(block).map(|_| false)
            }
        };
        if let Some(result) = lit(self.chunk) {
            return Ok(result);
        }
        if let Some(copy) = light.0.as_deref() {
            return Ok(lit(copy).unwrap_or(false));
        }
        for height in y..320 {
            let Some(state) = self.chunk.block(x, height, z) else {
                continue;
            };
            if *state.name() == "minecraft:air" {
                continue;
            }
            let meta = self
                .registry
                .chunk_metadata(state)
                .ok_or_else(|| invalid("unknown mob lighting block"))?;
            if meta.opacity == 0 && !(meta.can_occlude && meta.uses_shape_for_light_occlusion) {
                continue;
            }
            let mut copy = Box::new(self.chunk.clone());
            let layer = crate::lighting::compute([self.chunk], self.registry, 24, true)?
                .into_iter()
                .next()
                .ok_or_else(|| invalid("missing mob lighting result"))?;
            layer.apply(&mut copy)?;
            let result = lit(&copy).unwrap_or(false);
            light.0 = Some(copy);
            return Ok(result);
        }
        Ok(true)
    }
}

// Unsupported species share the random walk. Keep their adult widths,
// heights and spawn predicates even though they are never published.
fn dimensions(species: &str) -> Option<[f64; 2]> {
    if let Some(kind) = Kind::from_id(species) {
        return Some(kind.dimensions());
    }
    let size: [f32; 2] = match species {
        "strider" => return Some(Kind::Strider.dimensions()),
        "armadillo" => [0.7, 0.65],
        "parrot" => [0.5, 0.9],
        "panda" => [1.3, 1.25],
        "turtle" => [1.2, 0.4],
        "rabbit" => [0.49, 0.6],
        "fox" => [0.6, 0.7],
        "polar_bear" => [1.4, 1.4],
        "camel" => [1.7, 2.375],
        "wolf" => [0.6, 0.85],
        "goat" => [0.9, 1.3],
        "frog" => [0.5, 0.5],
        "donkey" => [1.3964844, 1.5],
        "mooshroom" => [0.9, 1.4],
        "horse" => [1.3964844, 1.6],
        "llama" => [0.9, 1.87],
        _ => return None,
    };
    Some(size.map(f64::from))
}

fn land_path(state: &BlockState, meta: &BlockMetadata) -> bool {
    let name = state.name.as_str();
    if name == "minecraft:snow" {
        return state
            .pairs()
            .any(|(k, v)| k == "layers" && matches!(v, "1" | "2" | "3" | "4"));
    }
    !meta.full_collision
        && name != "minecraft:lava"
        && !["_slab", "_stairs", "_fence", "_wall"]
            .iter()
            .any(|s| name.ends_with(s))
}

fn fire_immune(species: &str) -> bool {
    matches!(
        species,
        "blaze" | "wither_skeleton" | "magma_cube" | "zombified_piglin"
    )
}

pub(in crate::play::world::mobs) fn portal_floor(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    [x, y, z]: [i32; 3],
) -> io::Result<bool> {
    let (state, meta) = Terrain { chunk, registry }.at(x, y, z)?;
    // NetherPortalBlock checks BlockState.isValidSpawn directly, skipping
    // ZombifiedPiglin.checkSpawnRules and the natural headroom test.
    Ok(state.name == "minecraft:nether_wart_block" || valid_floor("zombified_piglin", state, meta))
}

fn valid_floor(species: &str, state: &BlockState, meta: &BlockMetadata) -> bool {
    match state.name.as_str() {
        "minecraft:nether_wart_block" if species == "zombified_piglin" => false,
        "minecraft:ice" | "minecraft:frosted_ice" => species == "polar_bear",
        name if name.ends_with("_leaves") => species == "parrot",
        name if name.ends_with("_glass") || name.ends_with("_trapdoor") => false,
        "minecraft:magma_block" => fire_immune(species),
        "minecraft:glass" | "minecraft:bedrock" | "minecraft:barrier" | "minecraft:scaffolding" => {
            false
        }
        "minecraft:jack_o_lantern" | "minecraft:redstone_lamp" => true,
        _ => meta.sturdy_faces & 2 != 0 && meta.emission < 14,
    }
}

pub(in crate::play::world::mobs) fn empty(
    species: &str,
    state: &BlockState,
    meta: &BlockMetadata,
) -> bool {
    if meta.full_collision || meta.signal_source || meta.has_fluid {
        return false;
    }
    match state.name.as_str() {
        "minecraft:rail"
        | "minecraft:powered_rail"
        | "minecraft:detector_rail"
        | "minecraft:activator_rail" => false,
        "minecraft:fire"
        | "minecraft:soul_fire"
        | "minecraft:lava_cauldron"
        | "minecraft:magma_block" => fire_immune(species),
        "minecraft:wither_rose" => species == "wither_skeleton",
        "minecraft:sweet_berry_bush" | "minecraft:cactus" => false,
        "minecraft:campfire" | "minecraft:soul_campfire" => {
            fire_immune(species) || !state.pairs().any(|p| p == ("lit", "true"))
        }
        "minecraft:powder_snow" => species == "polar_bear",
        _ => true,
    }
}

pub(in crate::play::world::mobs) fn surface_with_leaves(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    x: i32,
    z: i32,
) -> io::Result<i32> {
    Terrain { chunk, registry }.top(x, z, true, false)
}

// SpawnPlacementTypes.ON_GROUND checks the floor, feet and head cells.
pub(in crate::play::world::mobs) fn surface_without_leaves(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    x: i32,
    z: i32,
) -> io::Result<i32> {
    Terrain { chunk, registry }.top(x, z, false, false)
}

// PatrolSpawner calls isValidEmptySpawnBlock only at the feet, then
// Mob.checkMobSpawnRules against the block below.
pub(in crate::play::world::mobs) fn patrol_ground(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    [x, y, z]: [i32; 3],
) -> io::Result<bool> {
    let terrain = Terrain { chunk, registry };
    let (feet, cell) = terrain.at(x, y, z)?;
    let (state, meta) = terrain.at(x, y - 1, z)?;
    Ok(empty("pillager", feet, cell) && valid_floor("pillager", state, meta))
}

// Shared by the live NaturalSpawner pass in all dimensions.
pub(in crate::play::world::mobs) fn valid_ground(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    species: &str,
    [x, y, z]: [i32; 3],
) -> io::Result<bool> {
    let terrain = Terrain { chunk, registry };
    let (state, meta) = terrain.at(x, y - 1, z)?;
    if !valid_floor(species, state, meta) {
        return Ok(false);
    }
    for h in [y, y + 1] {
        let (state, meta) = terrain.at(x, h, z)?;
        if !empty(species, state, meta) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(in crate::play::world::mobs) fn animal_brightness(raw: u8) -> bool {
    raw > 8
}

// Vanilla *_spawnable_on tags and Turtle.checkTurtleSpawnRules.
pub(in crate::play::world::mobs) fn surface(
    species: &str,
    floor: &str,
    chunk: &ChunkData,
    [x, y, z]: [i32; 3],
) -> bool {
    let grass = floor == "minecraft:grass_block";
    let sand = matches!(
        floor,
        "minecraft:sand" | "minecraft:red_sand" | "minecraft:suspicious_sand"
    );
    let snowy = matches!(floor, "minecraft:snow" | "minecraft:snow_block");
    match species.strip_prefix("minecraft:").unwrap_or(species) {
        "armadillo" => {
            grass
                || matches!(
                    floor,
                    "minecraft:red_sand"
                        | "minecraft:coarse_dirt"
                        | "minecraft:terracotta"
                        | "minecraft:white_terracotta"
                        | "minecraft:yellow_terracotta"
                        | "minecraft:orange_terracotta"
                        | "minecraft:red_terracotta"
                        | "minecraft:brown_terracotta"
                        | "minecraft:light_gray_terracotta"
                )
        }
        "parrot" => {
            grass
                || floor == "minecraft:air"
                || ["_leaves", "_log", "_wood", "_stem", "_hyphae"]
                    .iter()
                    .any(|s| floor.ends_with(s))
        }
        "turtle" => y < 67 && sand,
        "camel" => sand,
        "fox" | "wolf" => {
            grass || snowy || matches!(floor, "minecraft:podzol" | "minecraft:coarse_dirt")
        }
        "rabbit" => grass || snowy || floor == "minecraft:sand",
        "goat" => {
            grass
                || snowy
                || matches!(
                    floor,
                    "minecraft:stone" | "minecraft:packed_ice" | "minecraft:gravel"
                )
        }
        "frog" => {
            grass
                || matches!(
                    floor,
                    "minecraft:mud" | "minecraft:mangrove_roots" | "minecraft:muddy_mangrove_roots"
                )
        }
        "mooshroom" => floor == "minecraft:mycelium",
        "polar_bear"
            if chunk.biome(x, y, z).is_some_and(|b| {
                *b == "minecraft:frozen_ocean" || *b == "minecraft:deep_frozen_ocean"
            }) =>
        {
            floor == "minecraft:ice"
        }
        _ => grass,
    }
}

pub(super) fn attempt(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    species: &str,
    x: i32,
    z: i32,
    light: &mut Light,
) -> io::Result<Attempt> {
    if (x >> 4, z >> 4) != (chunk.pos().x, chunk.pos().z) {
        return Ok(Attempt::Rejected);
    }
    let species = species.strip_prefix("minecraft:").unwrap_or(species);
    let Some([width, height]) = dimensions(species) else {
        return Ok(Attempt::Rejected);
    };
    let terrain = Terrain { chunk, registry };
    let strider = species == "strider";
    let mut y = terrain.top(x, z, species == "parrot", strider)?;
    if y <= -64 {
        return Ok(Attempt::Rejected);
    }
    if strider {
        // NaturalSpawner.getTopNonCollidingPos descends through the ceiling
        // and then through its first air pocket. IN_LAVA uses the first
        // non-air block itself. A completely solid column has no candidate.
        while y > 0 && !terrain.at(x, y - 1, z)?.1.is_air {
            y -= 1;
        }
        while y > 0 && terrain.at(x, y - 1, z)?.1.is_air {
            y -= 1;
        }
        if y == 0 || terrain.at(x, y - 1, z)?.0.name != "minecraft:lava" {
            return Ok(Attempt::Rejected);
        }
        y -= 1;
    } else if !matches!(species, "fox" | "panda") {
        let (state, meta) = terrain.at(x, y - 1, z)?;
        if land_path(state, meta) {
            y -= 1;
        }
        if !valid_ground(chunk, registry, species, [x, y, z])? {
            return Ok(Attempt::Rejected);
        }
    }

    // NaturalSpawner clamps the integer coordinates by the full width.
    // It does not center in the selected block. Check the entire AABB.
    let clamp = |n: i32| {
        let origin = f64::from(n & !15);
        f64::from(n).clamp(origin + width, origin + 16. - width)
    };
    let (fx, fz) = (clamp(x), clamp(z));
    let point = [fx, f64::from(y), fz];
    let bounds = CollisionBox {
        min: [fx - width * 0.5, f64::from(y), fz - width * 0.5],
        max: [fx + width * 0.5, f64::from(y) + height, fz + width * 0.5],
    };
    let mut view = Blocks {
        registry,
        block: |x, y, z| registry.block_id(chunk.block(x, y, z)?),
    };
    if !view.obstacles(bounds)?.is_empty() {
        return Ok(Attempt::Retry);
    }
    let pos = point.map(|v| v.floor() as i32);
    if strider {
        // Strider.checkStriderSpawnRules requires open air over the lava.
        // Unlike Mob.checkSpawnObstruction it permits fluid inside the box.
        let mut above = y + 1;
        while above < 256 && terrain.at(pos[0], above, pos[2])?.0.name == "minecraft:lava" {
            above += 1;
        }
        return Ok(if terrain.at(pos[0], above, pos[2])?.1.is_air {
            Attempt::Spawn(point)
        } else {
            Attempt::Retry
        });
    }
    let (floor, _) = terrain.at(pos[0], y - 1, pos[2])?;
    if !surface(species, &floor.name, chunk, pos) || !terrain.bright(light, pos)? {
        return Ok(Attempt::Retry);
    }
    // Mob.checkSpawnObstruction runs only after Entity.snapTo draws yaw.
    let [x0, y0, z0] = bounds.min.map(|v| v.floor() as i32);
    let [x1, y1, z1] = bounds.max.map(|v| v.ceil() as i32);
    for bx in x0..x1 {
        for by in y0..y1 {
            for bz in z0..z1 {
                if terrain.at(bx, by, bz)?.1.has_fluid {
                    return Ok(Attempt::Obstructed);
                }
            }
        }
    }
    Ok(Attempt::Spawn(point))
}
