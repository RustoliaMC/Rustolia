use super::*;
mod player;

// ServerLevel.END_SPAWN_POINT is [100, 50, 0]. Entity.portalAsync
// places players one block below, on the generated platform at Y=48.
const END_PLAYER: [i32; 3] = [100, 49, 0];

const CHUNKS: [ChunkPos; 5] = [
    ChunkPos::new(2, 2),
    ChunkPos::new(3, 2),
    ChunkPos::new(2, 3),
    ChunkPos::new(1, 2),
    ChunkPos::new(2, 1),
];

fn hazard(state: &BlockState) -> bool {
    matches!(
        state.name().to_string_lossy().as_str(),
        "minecraft:lava"
            | "minecraft:fire"
            | "minecraft:soul_fire"
            | "minecraft:campfire"
            | "minecraft:soul_campfire"
            | "minecraft:cactus"
            | "minecraft:magma_block"
            | "minecraft:powder_snow"
            | "minecraft:sweet_berry_bush"
            | "minecraft:wither_rose"
            | "minecraft:pointed_dripstone"
    )
}

fn clear(chunk: &ChunkData, registry: &RegistrySnapshot, [x, y, z]: [i32; 3]) -> bool {
    [y, y + 1].into_iter().all(|h| {
        chunk
            .block(x, h, z)
            .and_then(|s| registry.chunk_metadata(s))
            .is_some_and(|m| m.is_air)
    })
}

// Check the four neighbors at foot and head height within the same chunk.
fn clear_sides(chunk: &ChunkData, [x, y, z]: [i32; 3]) -> bool {
    crate::redstone::DIRECTIONS[2..].iter().all(|&[dx, _, dz]| {
        [y, y + 1].into_iter().all(|h| {
            chunk
                .block(x + dx, h, z + dz)
                .is_some_and(|state| !hazard(state))
        })
    })
}

fn solid(state: &BlockState, registry: &RegistrySnapshot) -> bool {
    registry.chunk_metadata(state).is_some_and(|meta| {
        meta.blocks_motion_no_leaves
            && meta.full_collision
            && !meta.has_fluid
            && !meta.dynamic_shape
            && !hazard(state)
    })
}

// PlayerSpawnFinder looks at the decorated column. WORLD_SURFACE_WG stores
// the first free Y. Promoted chunks discard it, so use the live blocks.
fn spawn_column(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    x: i32,
    z: i32,
) -> io::Result<Option<i32>> {
    let surface = chunk
        .heightmap("WORLD_SURFACE_WG", x, z, 384)
        .map_err(io::Error::other)?
        .unwrap_or(320);
    let state = |y| {
        chunk
            .block(x, y, z)
            .and_then(|state| registry.chunk_metadata(state))
    };
    let mut highest = None;
    let Some(top) = (-64..surface).rev().find(|&y| {
        state(y).is_some_and(|s| {
            if !s.is_air {
                highest.get_or_insert(y);
            }
            s.motion_blocking
        })
    }) else {
        return Ok(None);
    };
    // WORLD_SURFACE equals MOTION_BLOCKING above OCEAN_FLOOR when
    // the topmost non-air block is a fluid without a solid surface.
    if highest == Some(top) && state(top).is_some_and(|s| !s.blocks_motion) {
        return Ok(None);
    }
    for y in (-64..=(top + 1).min(319)).rev() {
        let block = state(y).ok_or_else(|| invalid("missing spawn layer"))?;
        if block.has_fluid {
            break;
        }
        if block.full_collision_face(1) {
            return Ok(Some(y + 1));
        }
    }
    Ok(None)
}

pub(super) fn select(generator: &Generator, registry: &RegistrySnapshot) -> io::Result<[i32; 3]> {
    // MinecraftServer.setInitialSpawn keeps the generator's fallback height
    // at the center of the origin chunk when the spiral finds no floor.
    let origin = generator.spawn_origin()?;
    let (mut cx, mut cz, mut dx, mut dz) = (0, 0, 0, -1);
    for _ in 0..121 {
        let pos = ChunkPos::new(origin.x + cx, origin.z + cz);
        let chunk = generator.generate(pos)?;
        for x in pos.x * 16..pos.x * 16 + 16 {
            for z in pos.z * 16..pos.z * 16 + 16 {
                if let Some(y) = spawn_column(&chunk, registry, x, z)? {
                    return Ok([x, y, z]);
                }
            }
        }
        if cx == cz || (cx < 0 && cx == -cz) || (cx > 0 && cx == 1 - cz) {
            (dx, dz) = (-dz, dx);
        }
        cx += dx;
        cz += dz;
    }
    Ok([
        origin.x * 16 + 8,
        generator.flat_height().unwrap_or(64),
        origin.z * 16 + 8,
    ])
}

pub(super) fn dimension_spawn(generator: &Generator) -> io::Result<[i32; 3]> {
    if let Some(custom) = generator.custom_dimension() {
        let min = custom.dimension_type.min_y;
        let top = min + custom.dimension_type.height;
        let chunk = generator.generate(ChunkPos::new(0, 0))?;
        let registry = generator.dimension_registry();
        for (x, z) in std::iter::once((8, 8)).chain((0..16).flat_map(|x| (0..16).map(move |z| (x, z)))) {
            for y in (min + 1..top - 1).rev() {
                if clear(&chunk, registry, [x, y, z])
                    && chunk.block(x, y - 1, z).is_some_and(|floor| solid(floor, registry))
                {
                    return Ok([x, y, z]);
                }
            }
        }
        return Ok([8, custom.sea_level().clamp(min, top - 2), 8]);
    }
    if generator.dimension() == level::BuiltinDimension::End {
        return Ok(END_PLAYER);
    }
    // A heightmap search would select the bedrock roof. Find a two-high
    // cavity with a sound floor inside the playable part of the Nether.
    let registry = generator.dimension_registry();
    let limit = generator.dimension().logical_height();
    for pos in CHUNKS {
        let chunk = generator.generate(pos)?;
        let mut columns = (1..15)
            .flat_map(|z| (1..15).map(move |x| (pos.x * 16 + x, pos.z * 16 + z)))
            .collect::<Vec<_>>();
        columns.sort_by_key(|&(x, z)| (x - 40).pow(2) + (z - 40).pow(2));
        for (x, z) in columns {
            for y in (1..limit - 1).rev() {
                let at = [x, y, z];
                if clear(&chunk, registry, at)
                    && chunk
                        .block(x, y - 1, z)
                        .is_some_and(|floor| solid(floor, registry))
                    && clear_sides(&chunk, at)
                {
                    return Ok(at);
                }
            }
        }
    }
    Err(invalid("no safe Nether spawn beneath the roof"))
}

fn record(generator: &Generator, [x, y, z]: [i32; 3], version: &str) -> String {
    format!(
        "{}spawn {version} {x} {y} {z}\n",
        generator.preview_metadata()
    )
}

pub(super) fn store(directory: &Path, generator: &Generator, pos: [i32; 3]) -> io::Result<()> {
    let mut file = File::create_new(directory.join("terrain.spawn"))?;
    let version = if generator.custom_dimension().is_some() {
        "v3"
    } else if generator.dimension() == level::BuiltinDimension::Overworld {
        "v2"
    } else {
        "v1"
    };
    file.write_all(record(generator, pos, version).as_bytes())?;
    file.sync_all()
}

pub(super) fn restore(directory: &Path, generator: &Generator) -> io::Result<[i32; 3]> {
    let file = match level::open_regular(&directory.join("terrain.spawn"), false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound && generator.custom_dimension().is_none() && generator.allows_legacy_spawn() => {
            // Lab previews and older saves always use this original surface.
            let y = generator
                .generate(CHUNKS[0])?
                .heightmap("WORLD_SURFACE_WG", 40, 40, 384)
                .map_err(io::Error::other)?
                .filter(|&y| (-63..=320).contains(&y))
                .ok_or_else(|| invalid("missing terrain spawn surface"))?;
            return Ok([40, y, 40]);
        }
        Err(e) => return Err(e),
    };
    let mut text = String::new();
    file.take(generation::PROFILE_LIMIT + 128)
        .read_to_string(&mut text)?;
    let mut words = text.split_ascii_whitespace().rev();
    let mut next = || {
        words
            .next()
            .and_then(|v| v.parse::<i32>().ok())
            .ok_or_else(|| invalid("invalid terrain spawn"))
    };
    let (z, y, x) = (next()?, next()?, next()?);
    let version = words
        .next()
        .ok_or_else(|| invalid("missing spawn version"))?;
    let valid = match (version, generator.dimension()) {
        ("v3", _) => generator.custom_dimension().is_some_and(|custom| {
            (0..16).contains(&x) && (0..16).contains(&z)
                && (custom.dimension_type.min_y..custom.dimension_type.min_y + custom.dimension_type.height).contains(&y)
        }),
        ("v2", level::BuiltinDimension::Overworld) => {
            let origin = generator.spawn_origin()?;
            (x >> 4).abs_diff(origin.x) <= 5
                && (z >> 4).abs_diff(origin.z) <= 5
                && (-64..=320).contains(&y)
        }
        ("v1", level::BuiltinDimension::End) => [x, y, z] == END_PLAYER,
        ("v1", dimension) if generator.flat_height().is_none() => {
            // Original terrain previews searched just these five chunks.
            CHUNKS.contains(&ChunkPos::new(x >> 4, z >> 4))
                && (dimension.min_section() * 16 + 1
                    ..dimension.min_section() * 16 + dimension.logical_height() - 1)
                    .contains(&y)
        }
        _ => false,
    };
    if !valid || text != record(generator, [x, y, z], version) {
        return Err(invalid("invalid terrain spawn or mismatched terrain seed"));
    }
    Ok([x, y, z])
}
