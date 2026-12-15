//! SpawnUtil.LEGACY_IRON_GOLEM chooses one potential floor per column.
//! The intervening PreCreatureSpawnEvent runs even if the golem then
//! fails its own three-cell obstruction check.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::registry::{BlockMetadata, BlockState as Registered};

pub(super) enum Result {
    Skipped,
    Abort,
    Summon(Box<Mob>),
}

fn support(state: &Registered, metadata: &BlockMetadata) -> bool {
    let name = state.name.as_str();
    !matches!(
        name,
        "minecraft:cobweb"
            | "minecraft:cactus"
            | "minecraft:glass_pane"
            | "minecraft:conduit"
            | "minecraft:ice"
            | "minecraft:tnt"
            | "minecraft:glowstone"
            | "minecraft:beacon"
            | "minecraft:sea_lantern"
            | "minecraft:frosted_ice"
            | "minecraft:tinted_glass"
            | "minecraft:glass"
    ) && !name.ends_with("_stained_glass_pane")
        && !name.ends_with("_stained_glass")
        && !name.ends_with("_leaves")
        && (metadata.legacy_solid || name == "minecraft:powder_snow")
}

fn cell<'a>(
    sim: &'a Simulation,
    data: &ChunkData,
    [x, y, z]: Pos,
) -> Option<(&'a Registered, &'a BlockMetadata)> {
    let id = if sim.dimension.build_range().contains(&y) {
        sim.registry.block_id(data.block(x, y, z)?)?
    } else {
        sim.registry.default_block_state("minecraft:void_air")?
    };
    Some((
        sim.registry.block_state(id)?,
        sim.registry.block_metadata(id)?,
    ))
}

fn column(sim: &Simulation, data: &ChunkData, [x, y, z]: Pos) -> Option<Pos> {
    let mut above = cell(sim, data, [x, y + 6, z])?;
    for dy in (-6..=6).rev() {
        let below = cell(sim, data, [x, y + dy - 1, z])?;
        if (above.1.is_air || matches!(above.0.name.as_str(), "minecraft:water" | "minecraft:lava"))
            && support(below.0, below.1)
        {
            return Some([x, y + dy, z]);
        }
        above = below;
    }
    None
}

fn unobstructed(sim: &Simulation, data: &ChunkData, pos @ [x, y, z]: Pos) -> bool {
    if !cell(sim, data, [x, y - 1, z]).is_some_and(|(_, below)| below.sturdy_faces & 2 != 0) {
        return false;
    }
    // IronGolem passes an empty fluid to NaturalSpawner for its feet
    // only. The floor search has already restricted this to air/liquid.
    if !cell(sim, data, pos)
        .is_some_and(|(state, meta)| meta.is_air || state.name == "minecraft:water")
    {
        return false;
    }
    (1..3).all(|dy| {
        cell(sim, data, [x, y + dy, z])
            .is_some_and(|(state, meta)| population::empty("iron_golem", state, meta))
    })
}

pub(super) fn attempt(
    sim: &Simulation,
    chunks: &Chunks,
    live: &TickWorld,
    origin @ [x, y, z]: Pos,
) -> io::Result<Result> {
    let border = sim.border.at(sim.clock.game_time());
    let half = border.size * 0.5;
    for _ in 0..10 {
        let (x, z) = farming::precipitation::with_level_random(|rng| {
            Ok((x + rng.next_bounded(17) - 8, z + rng.next_bounded(17) - 8))
        })?;
        let target = key([x, y, z]);
        if f64::from(x + 1) <= border.center_x - half
            || f64::from(x) >= border.center_x + half
            || f64::from(z + 1) <= border.center_z - half
            || f64::from(z) >= border.center_z + half
            || !live.owns(target)
        {
            continue;
        }
        let Some(loaded) = chunks
            .get(&target)
            .filter(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
        else {
            continue;
        };
        let data = loaded.chunk.read().unwrap().clone();
        let Some(pos) = column(sim, &data, [x, y, z]) else {
            continue;
        };
        if let Some(listener) = &sim.village_defense_events {
            let Some(owner) = sim.owner.upgrade() else {
                return Ok(Result::Skipped);
            };
            let chunk = chunks[&key(origin)].chunk.read().unwrap().clone();
            match listener(events::VillageDefenseEvent {
                creaking: false,
                warden: false,
                pos: origin,
                chunk,
                owner,
            }) {
                None => return Ok(Result::Abort),
                Some(false) => return Ok(Result::Skipped),
                Some(true) => {}
            }
        }
        // EntityType.create finalizes the mob even when the obstruction
        // check fails. All three draws use the level stream.
        let angle = farming::precipitation::with_level_random(|rng| {
            let angle = rng.next_float() * 360.;
            rng.triangle(0., 0.11485000000000001);
            rng.next_float();
            Ok(angle)
        })?;
        let mut point = center(pos);
        point[1] -= 0.5;
        let body = Kind::IronGolem.body(point);
        let valid = [-1, 1].into_iter().all(|dx| {
            [-1, 1].into_iter().all(|dz| {
                let k = key([x + dx, y, z + dz]);
                live.owns(k) && chunks.contains_key(&k)
            })
        });
        if !valid
            || !game::allowed(point)
            || !unobstructed(sim, &data, pos)
            || sim.blocks_building(target, body)
        {
            continue;
        }
        let mut mob = sim.spawn(Kind::IronGolem, point, false)?;
        mob.pose.rotation[0] = if angle >= 180. { angle - 360. } else { angle };
        mob.brain.head_yaw = mob.pose.rotation[0];
        mob.brain.body_yaw = mob.pose.rotation[0];
        if sim.approve_creature(&mob, events::CreatureSpawnReason::VillageDefense, || data) {
            return Ok(Result::Summon(Box::new(mob)));
        }
        break;
    }
    Ok(Result::Skipped)
}
