//! NoiseBasedChunkGenerator.spawnOriginalMobs and the CREATURE loop from
//! NaturalSpawner.spawnMobsForChunkGeneration in the seeded Overworld and Nether.
use super::{ChunkData, EntityPose, Kind, RegistrySnapshot};
use crate::level::BuiltinDimension;
use crate::protocol::invalid;
use crate::random::{LegacyRandomSource, RandomSource, WorldgenRandom};
use placement::Attempt;
pub(super) use placement::{
    animal_brightness, empty, patrol_ground, portal_floor, surface, surface_with_leaves,
    surface_without_leaves, valid_ground,
};
use std::io;

mod placement;
mod tables;
pub(super) use tables::creatures;

// Use local coordinates for the random walk. On leaving the chunk both
// coordinates are retried relative to the original group position.
fn walk(random: &mut impl RandomSource, mut at: [i32; 2], start: [i32; 2]) -> [i32; 2] {
    loop {
        let next = at.map(|v| v + random.next_bounded(5) - random.next_bounded(5));
        if next.iter().all(|v| (0..16).contains(v)) {
            return next;
        }
        at = start;
    }
}

pub(super) fn animals(
    chunk: &ChunkData,
    registry: &RegistrySnapshot,
    seed: i64,
    dimension: BuiltinDimension,
    biome: impl FnOnce() -> io::Result<String>,
) -> io::Result<Vec<(Kind, EntityPose, bool)>> {
    let mut animals = Vec::new();
    let (xo, zo) = (chunk.pos().x << 4, chunk.pos().z << 4);
    // All five Nether biomes have the same CREATURE list and default
    // probability. Neither the zoomed nor the raw lookup can change it.
    let probability = match dimension {
        BuiltinDimension::End => return Ok(animals),
        BuiltinDimension::Nether => 0.1,
        BuiltinDimension::Overworld => {
            let raw = chunk
                .biome(xo, 319, zo)
                .ok_or_else(|| invalid("missing creature spawn probability biome"))?;
            tables::creatures(&raw.to_string_lossy()).0
        }
    };
    let mut light = placement::Light::default();
    let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
    random.set_decoration_seed(seed, xo, zo);
    // This decoration stream belongs only to this chunk. Skip the more
    // expensive zoomed lookup when the first probability draw fails.
    if random.next_float() >= probability {
        return Ok(animals);
    }
    let entries = if dimension == BuiltinDimension::Nether {
        &[("minecraft:strider", 60, 1, 2)][..]
    } else {
        tables::creatures(&biome()?).1
    };
    let weight: i32 = entries.iter().map(|entry| entry.1).sum();
    if weight == 0 {
        return Ok(animals);
    }
    loop {
        let mut selection = random.next_bounded(weight);
        let &(species, _, min, max) = entries
            .iter()
            .find(|entry| {
                selection -= entry.1;
                selection < 0
            })
            .ok_or_else(|| invalid("invalid creature spawn weight"))?;
        // MobSpawnSettings.Builder uses ConstantInt for a fixed group size.
        let count = if min == max {
            min
        } else {
            random.next_int_inclusive(min, max)
        };
        let start = [random.next_bounded(16), random.next_bounded(16)];
        let mut at = start;
        let mut first = true;
        for _ in 0..count {
            for _ in 0..4 {
                let result = placement::attempt(
                    chunk,
                    registry,
                    species,
                    xo + at[0],
                    zo + at[1],
                    &mut light,
                )?;
                match result {
                    // noCollision or the placement rules failed. Java's
                    // continue skips the random walk on this attempt.
                    Attempt::Retry => continue,
                    Attempt::Rejected => {}
                    Attempt::Obstructed => {
                        // checkSpawnObstruction runs after snapTo draws yaw.
                        random.next_float();
                    }
                    Attempt::Spawn(pos) => {
                        let yaw = random.next_float() * 360.;
                        // Unsupported species still take their place in the
                        // weighted list and consume the same group draws.
                        let kind = match dimension {
                            BuiltinDimension::Nether => Some(Kind::Strider),
                            _ => Kind::from_id(species)
                                .filter(|kind| kind.farm_animal() || *kind == Kind::Parrot),
                        };
                        if let Some(kind) = kind {
                            let pose = EntityPose {
                                pos,
                                rotation: [yaw, 0.],
                                ..Default::default()
                            };
                            pose.validate()?;
                            // Only successful placements advance AgeableMobGroupData.
                            animals.push((kind, pose, first));
                            first = false;
                        }
                    }
                }
                // A successful placement also moves the walk, even on the
                // final member of the final group.
                at = walk(&mut random, at, start);
                if matches!(result, Attempt::Spawn(_)) {
                    break;
                }
            }
        }
        if random.next_float() >= probability {
            break;
        }
    }
    Ok(animals)
}
#[cfg(test)]
mod tests;
