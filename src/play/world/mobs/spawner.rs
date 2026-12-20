//! BaseSpawner runs on the chunk's owner, after living entities. Ordinary
//! countdowns touch only the block entity. The first actual placement attempt
//! in a tick snapshots terrain. Only nearby entities affect placement.
use super::*;
use crate::chunk::Spawner;
use crate::mobs::Target;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::CollisionBox;

pub(super) mod checks;
mod packets;
mod trial;

/// Invalidated when a block edit, inventory save or egg publishes a new
/// chunk. A chunk with no spawners needs neither a random stream nor light.
pub(in crate::play::world) struct Spawners {
    entries: Vec<Spawner>,
    trials: Vec<crate::chunk::trial::Trial>,
    light: Option<Box<checks::Light>>,
    random: Option<LegacyRandomSource>,
}

impl Spawners {
    fn load(data: &ChunkData) -> Self {
        Self {
            entries: data.spawners(),
            trials: data.trials(),
            light: None,
            random: None,
        }
    }
}

fn active(spawner: &Spawner, players: &[Target]) -> bool {
    if spawner.spawn_count <= 0 || spawner.max_nearby_entities <= 0 {
        return false;
    }
    let radius = f64::from(spawner.required_player_range);
    let center = spawner.pos.map(|n| f64::from(n) + 0.5);
    players.iter().any(|p| {
        radius < 0.
            || p.pos
                .into_iter()
                .zip(center)
                .map(|(n, c)| (n - c).powi(2))
                .sum::<f64>()
                < radius * radius
    })
}

fn delay(spawner: &Spawner, random: &mut impl RandomSource) -> i32 {
    let min = spawner.min_spawn_delay;
    let max = spawner.max_spawn_delay;
    let delay = if min >= max {
        min
    } else {
        min + random.next_bounded(max - min)
    };
    if spawner.single_potential {
        // BaseSpawner.delay also draws from the weight-one list.
        let _ = random.next_bounded(1);
    }
    delay
}

fn candidate(spawner: &Spawner, random: &mut impl RandomSource) -> [f64; 3] {
    let [x, y, z] = spawner.pos.map(f64::from);
    let range = f64::from(spawner.spawn_range);
    [
        x + (random.next_double() - random.next_double()) * range + 0.5,
        y + f64::from(random.next_bounded(3)) - 1.,
        z + (random.next_double() - random.next_double()) * range + 0.5,
    ]
}

// Include a column of padding for bodies straddling the search box.
// A custom spawn range can be much larger than the loaded area.
pub(super) fn visit_nearby(
    state: &State,
    bounds: CollisionBox,
    mut visit: impl FnMut(ChunkPos, &[Mob]),
) {
    let min = bounds.min.map(|v| (v.floor() as i32 >> 4) - 1);
    let max = bounds.max.map(|v| (v.floor() as i32 >> 4) + 1);
    let width = i64::from(max[0] - min[0] + 1);
    let depth = i64::from(max[2] - min[2] + 1);
    if width * depth > state.by_chunk.len() as i64 {
        for (&key, group) in &state.by_chunk {
            if (min[0]..=max[0]).contains(&key.x) && (min[2]..=max[2]).contains(&key.z) {
                visit(key, group);
            }
        }
    } else {
        for x in min[0]..=max[0] {
            for z in min[2]..=max[2] {
                let key = ChunkPos::new(x, z);
                if let Some(group) = state.by_chunk.get(&key) {
                    visit(key, group);
                }
            }
        }
    }
}

struct Area<'a> {
    terrain: HashMap<ChunkPos, Arc<ChunkData>>,
    players: &'a [Target],
    mobs: Vec<(Kind, CollisionBox)>,
}

impl<'a> Area<'a> {
    fn new(sim: &Simulation, chunks: &Chunks, players: &'a [Target]) -> Self {
        let terrain = chunks.take_terrain(TerrainKind::Gameplay, |_, loaded| {
            sim.gameplay_editable(loaded)
        });
        Self {
            terrain,
            players,
            mobs: Vec::new(),
        }
    }

    fn nearby(&mut self, sim: &Simulation, spawner: &Spawner) {
        let range = f64::from(spawner.spawn_range).abs();
        let bounds = CollisionBox {
            min: spawner.pos.map(|n| f64::from(n) - range),
            max: spawner.pos.map(|n| f64::from(n) + 1. + range),
        };
        self.mobs.clear();
        let state = sim.state.lock().unwrap();
        visit_nearby(&state, bounds, |key, group| {
            if self.terrain.contains_key(&key) {
                self.mobs
                    .extend(group.iter().map(|m| (m.kind, m.body(m.pose.pos))));
            }
        });
    }

    fn full(&self, spawner: &Spawner, kind: Kind) -> bool {
        let range = f64::from(spawner.spawn_range);
        let bounds = CollisionBox {
            min: spawner.pos.map(|n| f64::from(n) - range),
            max: spawner.pos.map(|n| f64::from(n) + 1. + range),
        };
        self.mobs
            .iter()
            .filter(|(k, body)| k.id() == kind.id() && bounds.intersects_entity(body))
            .nth(spawner.max_nearby_entities as usize - 1)
            .is_some()
    }

    fn obstructed(&self, body: &CollisionBox) -> bool {
        self.players
            .iter()
            .any(|player| player.body.intersects_entity(body))
            || self
                .mobs
                .iter()
                .any(|(_, other)| other.intersects_entity(body))
    }

    /// The nearby limit is tested only after a candidate passes block and
    /// spawn rules. A blocked room retries next tick without resetting.
    fn attempt(
        &mut self,
        sim: &Simulation,
        spawner: &Spawner,
        random: &mut impl RandomSource,
        light: &mut checks::Light,
    ) -> io::Result<bool> {
        let Some(kind) = Kind::from_id(&spawner.entity) else {
            // No entity has been assigned to a newly placed spawner.
            return Ok(true);
        };
        self.nearby(sim, spawner);
        let mut spawned = false;
        for _ in 0..spawner.spawn_count {
            let pos = candidate(spawner, random);
            if !game::allowed(pos) {
                continue;
            }
            let Some(dry) = checks::check(sim, &self.terrain, kind, pos, random, light)? else {
                continue;
            };
            if !sim
                .reload
                .get(sim.spawner.disable_max_nearby_entities_check, |s| {
                    s.spawner.disable_max_nearby_entities_check
                })
                && self.full(spawner, kind)
            {
                return Ok(true);
            }
            let yaw = random.next_float() * 360.;
            let body = kind.body(pos);
            if !dry || self.obstructed(&body) {
                continue;
            }
            let pose = EntityPose {
                pos,
                rotation: [yaw, 0.],
                ..Default::default()
            };
            if !self.terrain.contains_key(&pose.chunk()) {
                continue;
            }
            let kind = match kind {
                Kind::Slime(_) => sim.finalize_slime(random),
                Kind::MagmaCube(_) => sim.finalize_magma_cube(random),
                _ => kind,
            };
            let mut mob = sim.spawn_at(kind, pose, false)?;
            if kind.nether() {
                mob.finalize_nether(false, random)?;
            }
            if kind == Kind::Parrot {
                mob.finalize_parrot(random);
            }
            if kind.finalize_equipment() {
                sim.equip(&mut mob, random, None);
            }
            if kind.horse_family() {
                mob.roll_horse(random, None);
            }
            mob.from_spawner = true;
            mob.brain.spawn_animation = true;
            if matches!(kind, Kind::Wolf | Kind::Frog) || kind.wild_group() {
                let [x, y, z] = sim.biomes.zoomed_cell(pos.map(|n| n.floor() as i32));
                let name = self
                    .terrain
                    .get(&ChunkPos::new(x >> 4, z >> 4))
                    .and_then(|c| c.biome(x, y, z))
                    .or_else(|| {
                        let [x, y, z] = pos.map(|n| n.floor() as i32);
                        self.terrain[&pose.chunk()].biome(x, y, z)
                    });
                if let Some(name) = name {
                    if let Some(frog) = &mut mob.frog {
                        frog.initialize(&name.to_string_lossy(), random);
                    } else if kind.wild_group() {
                        mob.finalize_wild(&name.to_string_lossy(), None, random);
                    } else {
                        mob.wolf.finalize(random, &name.to_string_lossy(), None);
                    }
                }
            }
            if kind == Kind::Sheep {
                let cell = sim.biomes.zoomed_cell(pos.map(|n| n.floor() as i32));
                let chunk = self.terrain.get(&ChunkPos::new(cell[0] >> 4, cell[2] >> 4));
                mob.wool_color = sim.sheep_color(cell, chunk.map(AsRef::as_ref), None, random)?;
            }
            let snapshot = || self.terrain[&pose.chunk()].clone();
            if sim.approve_slime(&mob, SlimeSpawnReason::Spawner, snapshot)
                && sim.approve_silverfish(&mob, events::CreatureSpawnReason::Spawner, snapshot)
                && (!(mob.kind.aquatic()
                    || mob.kind.nether()
                    || matches!(
                        mob.kind,
                        Kind::Frog | Kind::Parrot | Kind::Bat | Kind::Turtle | Kind::Phantom(_)
                    ))
                    || sim.approve_creature(&mob, events::CreatureSpawnReason::Spawner, snapshot))
            {
                self.mobs.push((kind, mob.body(pos)));
                if let Some(body) = sim.insert_spawn(mob, snapshot, random)? {
                    let companion = if kind == Kind::Spider {
                        Kind::Skeleton
                    } else {
                        Kind::Chicken
                    };
                    self.mobs.push((companion, body));
                }
            }
            // tryAddFreshEntityWithPassengers reports success after its
            // UUID check even if CreatureSpawnEvent vetoes the add.
            sim.spawner_success(spawner.pos);
            spawned = true;
        }
        Ok(spawned)
    }
}

impl Simulation {
    pub(in crate::play::world) fn tick_spawners(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        // Trial spawners can finish an encounter or reset an active wave
        // even with ordinary spawner blocks disabled.
        let ordinary = self.spawners_enabled();
        let mut trials = Vec::new();
        let mut keys = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !self.gameplay_editable(loaded) || loaded.writing.strong_count() != 0 {
                continue;
            }
            let cache = loaded
                .spawners
                .get_or_insert_with(|| Spawners::load(&loaded.chunk.read().unwrap()));
            if (!cache.trials.is_empty() || ordinary && !cache.entries.is_empty())
                && live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                if !cache.trials.is_empty() {
                    trials.push(key);
                }
                if ordinary && !cache.entries.is_empty() {
                    keys.push(key);
                }
            }
        }
        if !trials.is_empty() {
            self.tick_trials(chunks, live, ground, trials)?;
        }
        if keys.is_empty() {
            return Ok(());
        }
        let players = self.players.mob_targets();
        if players.is_empty() {
            return Ok(());
        }
        keys.sort_unstable();
        let mut area = None;
        for key in keys {
            debug_assert!(live.owns(key));
            let Some(mut cache) = chunks.get_mut(&key).and_then(|c| c.spawners.take()) else {
                continue;
            };
            let mut changed = false;
            for spawner in &mut cache.entries {
                if !active(spawner, &players) {
                    continue;
                }
                let before = spawner.delay;
                let mut initialized = false;
                if spawner.delay <= 0 {
                    if cache.random.is_none() {
                        cache.random = Some(LegacyRandomSource::new(
                            getrandom::u64().map_err(io::Error::other)? as i64,
                        ));
                    }
                    let random = cache.random.as_mut().unwrap();
                    // Paper's default mobSpawner tick rate is one. -1 attempts
                    // immediately. More negative delays initialize first.
                    if spawner.delay < -1 {
                        spawner.delay = delay(spawner, random);
                        self.spawner_reset(spawner.pos);
                    }
                    if spawner.delay <= 0 {
                        initialized = !spawner.has_spawn_data;
                        spawner.has_spawn_data = true;
                        let area = area.get_or_insert_with(|| Area::new(self, chunks, &players));
                        if area.attempt(
                            self,
                            spawner,
                            random,
                            cache.light.get_or_insert_with(Default::default),
                        )? {
                            spawner.delay = delay(spawner, random);
                            self.spawner_reset(spawner.pos);
                        }
                    } else {
                        spawner.delay -= 1;
                    }
                } else {
                    spawner.delay -= 1;
                }
                if initialized || before != spawner.delay {
                    let mut published = chunks[&key].chunk.write().unwrap();
                    Arc::make_mut(&mut published).set_spawner_delay(spawner.pos, spawner.delay)?;
                    changed = true;
                }
            }
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.spawners = Some(cache);
            if changed {
                self.dirty.mark(key, loaded);
            }
        }
        if let Some(area) = area {
            chunks.return_terrain(TerrainKind::Gameplay, area.terrain);
        }
        Ok(())
    }
}
