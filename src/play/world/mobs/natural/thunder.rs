//! ServerChunkCache.tickSpawningChunk and ServerLevel.tickThunder.
//! Chunk countdowns are transient. They advance on the natural-spawn
//! chunk list only, before the random block ticks for the region.
use super::*;
use crate::random::LegacyRandomSource;
use crate::redstone;

type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

// LevelChunk initializes its delay from a separate java.util.Random,
// even when Spigot overrides the bound for subsequent strikes. Lazily
// initialize it on first use to avoid work outside thunderstorms.
fn due(delay: &mut Option<i32>) -> io::Result<bool> {
    let current = match *delay {
        Some(value) => value,
        None => {
            let seed = getrandom::u64().map_err(io::Error::other)?;
            LegacyRandomSource::new(seed as i64).next_bounded(100_000) << 1
        }
    };
    *delay = Some(current.wrapping_sub(1));
    Ok(current <= 0)
}

fn rod(state: &BlockState) -> bool {
    // Reject the common non-rod palettes without allocating block names.
    let id = state.name();
    id.as_utf16()
        .ends_with(&[b'r' as u16, b'o' as u16, b'd' as u16])
        && redstone::kind(&id.to_string_lossy()) == redstone::Kind::LightningRod
}

// The owner has the current block palettes, including updates that have
// not been written to POI storage. A rod must top WORLD_SURFACE, even
// when the covering block would transmit sky light.
fn rods(sim: &Simulation, terrain: &Terrain) -> io::Result<Vec<Pos>> {
    let mut found = Vec::new();
    for (&key, chunk) in terrain {
        let mut heights = [None; 256];
        for section in chunk.sections() {
            let Some(palette) = section.block_palette() else {
                continue;
            };
            if !palette.iter().any(rod) {
                continue;
            }
            let eligible: Vec<_> = palette.iter().map(rod).collect();
            for index in 0..4096 {
                if !section.block_index(index).is_some_and(|id| eligible[id]) {
                    continue;
                }
                let x = (key.x << 4) + (index & 15) as i32;
                let z = (key.z << 4) + ((index >> 4) & 15) as i32;
                let y = (i32::from(section.y()) << 4) + (index >> 8) as i32;
                let height = &mut heights[index & 255];
                if height.is_none() {
                    *height = Some(surface(chunk, sim, x, z)?);
                }
                if *height == Some(y + 1) {
                    found.push([x, y, z]);
                }
            }
        }
    }
    Ok(found)
}

fn nearest_rod(rods: &[Pos], center: Pos) -> Option<Pos> {
    rods.iter()
        .copied()
        .filter_map(|[x, y, z]| {
            let distance: i64 = [x, y, z]
                .into_iter()
                .zip(center)
                .map(|(a, b)| (i64::from(a) - i64::from(b)).pow(2))
                .sum();
            // PoiAccess restores the vanilla section traversal order on ties.
            (distance <= 128 * 128).then_some(((distance, z >> 4, x >> 4, y >> 4), [x, y + 1, z]))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, above)| above)
}

impl Simulation {
    pub(super) fn thundering(&self) -> bool {
        if self.dimension != BuiltinDimension::Overworld || self.thunder_chance <= 0 {
            return false;
        }
        let (_, weather) = self.clock.climate();
        weather.is_raining() && weather.is_thundering()
    }

    pub(super) fn tick_thunder(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        players: &[Target],
        caps: &[Cap],
    ) -> io::Result<()> {
        let mut attempts = Vec::new();
        for &key in chunks.entity_ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || !caps
                    .iter()
                    .any(|p| p.spawning_chunk(key, self.mob_spawn_range))
            {
                continue;
            }
            if let Some(state) = live.tick_readiness(key)
                && state.status == FullChunkStatus::EntityTicking
                && live.owns(key)
                && due(&mut loaded.lightning_tick)?
            {
                attempts.push((state.tick_activation, key));
            }
        }
        if attempts.is_empty() {
            return Ok(());
        }
        attempts.sort_unstable();
        // Never force or read foreign chunks for attraction. Ordinary ticks
        // with no due strike haven't cloned terrain or inspected any palette.
        let mut terrain = Terrain::new();
        for &(_, center) in &attempts {
            for x in center.x - 8..=center.x + 8 {
                for z in center.z - 8..=center.z + 8 {
                    let key = ChunkPos::new(x, z);
                    if let Some(loaded) = chunks.get(&key)
                        && loaded.editable
                        && !loaded.copied
                        && live.owns(key)
                    {
                        terrain
                            .entry(key)
                            .or_insert_with(|| loaded.chunk.read().unwrap().clone());
                    }
                }
            }
        }
        let rods = rods(self, &terrain)?;
        for (_, key) in attempts {
            let Some(chunk) = terrain.get(&key) else {
                continue;
            };
            let target = farming::precipitation::with_level_random(|rng| {
                // Folia SimpleThreadLocalRandomSource.nextInt(bound) uses
                // the high product, followed by Level.getBlockRandomPos.
                let bound = u64::from(self.thunder_chance as u32);
                let delay = ((u64::from(rng.next_int() as u32) * bound) >> 32) as i32;
                chunks.get_mut(&key).unwrap().lightning_tick = Some(delay << 1);
                let bits = rng.next_int() >> 2;
                let x = (key.x << 4) + (bits & 15);
                let z = (key.z << 4) + ((bits >> 8) & 15);
                let y = farming::precipitation::surface(chunk, &self.registry, x, z) + 1;
                let center = [x, y, z];
                let pos = nearest_rod(&rods, center)
                    .unwrap_or_else(|| self.lightning_target(&terrain, players, center, rng));
                if !self.raining_at(&terrain, pos) {
                    return Ok(None);
                }
                // ServerLevel checks SPAWN_MOBS before the draw and the
                // lightning rod after it.
                let trap = self.clock.rules().spawn_mobs
                    && rng.next_double()
                        < f64::from(self.clock.effective_difficulty(self.difficulty()))
                            * self.skeleton_horse_chance
                    && !rods.contains(&[pos[0], pos[1] - 1, pos[2]]);
                Ok(Some((pos, trap)))
            })?;
            if let Some((pos @ [x, y, z], trap)) = target
                && chunks
                    .get(&cell(pos))
                    .is_some_and(|loaded| loaded.writing.strong_count() == 0)
            {
                if trap {
                    let mut horse = self.spawn(Kind::SkeletonHorse, pos.map(f64::from), false)?;
                    horse.horse.trap = true;
                    horse.spawn_origin = Some(crate::mobs::SpawnOrigin::Lightning);
                    if self.approve_creature(&horse, events::CreatureSpawnReason::Lightning, || {
                        chunks[&cell(pos)].chunk.read().unwrap().clone()
                    }) {
                        self.state.lock().unwrap().insert(horse);
                    }
                }
                self.strike_lightning(
                    chunks,
                    [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                    if trap {
                        LightningAction::WeatherTrap
                    } else {
                        LightningAction::Weather
                    },
                )?;
            }
        }
        Ok(())
    }

    fn lightning_target(
        &self,
        terrain: &Terrain,
        players: &[Target],
        center: Pos,
        rng: &mut impl RandomSource,
    ) -> Pos {
        let [x, y, z] = center.map(f64::from);
        // AABB.encapsulatingFullBlocks up to maxY + 1, inflated by 3.
        let search = CollisionBox {
            min: [x - 3., y - 3., z - 3.],
            max: [x + 4., 324., z + 4.],
        };
        let mut targets = Vec::new();
        let mut inspect = |id: i32, point: [f64; 3], body: CollisionBox| {
            if !search.intersects_entity(&body) {
                return;
            }
            let pos @ [x, y, z] = point.map(|v| v.floor() as i32);
            let Some(chunk) = terrain.get(&cell(pos)) else {
                return;
            };
            let sky = chunk.sky_light(x, y, z).map_or_else(
                || point_light::direct_sky(chunk, &self.registry, x, y, z).sky <= y,
                |light| light == 15,
            );
            if sky {
                targets.push((id, pos));
            }
        };
        for player in players {
            inspect(player.id, player.pos, player.body);
        }
        let groups = {
            let state = self.state.lock().unwrap();
            terrain
                .keys()
                .filter(|key| {
                    key.x.abs_diff(cell(center).x) <= 1 && key.z.abs_diff(cell(center).z) <= 1
                })
                .filter_map(|key| state.by_chunk.get(key).cloned())
                .collect::<Vec<_>>()
        };
        for mob in groups
            .iter()
            .flat_map(|group| group.iter())
            .filter(|mob| mob.health > 0.)
        {
            inspect(mob.id, mob.pose.pos, mob.body(mob.pose.pos));
        }
        if !targets.is_empty() {
            targets.sort_unstable_by_key(|&(id, _)| id);
            targets[rng.next_bounded(targets.len() as i32) as usize].1
        } else if center[1] == -65 {
            [center[0], -63, center[2]]
        } else {
            center
        }
    }
}
