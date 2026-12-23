//! BaseSpawner runs on the chunk's owner, after living entities. Ordinary
//! countdowns touch only the block entity. The first actual placement attempt
//! in a tick snapshots terrain. Only nearby entities affect placement.
use super::*;
use crate::chunk::Spawner;
use crate::mobs::Target;
use crate::nbt::Tag;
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

fn reset(spawner: &mut Spawner, random: &mut impl RandomSource) {
    let min = spawner.min_spawn_delay;
    let max = spawner.max_spawn_delay;
    spawner.delay = if min >= max {
        min
    } else {
        min + random.next_bounded(max - min)
    };
    spawner.choose_next(random);
}

fn candidate(spawner: &Spawner, random: &mut impl RandomSource) -> [f64; 3] {
    if let Some(Tag::List(pos)) = spawner.custom_entity().and_then(|entity| entity.get("Pos"))
        && let [x, y, z] = pos.as_slice()
        && let (Ok(x), Ok(y), Ok(z)) = (summon::number(x), summon::number(y), summon::number(z))
    {
        return [x, y, z];
    }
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
        let mut reset_delay = false;
        let [x, _, z] = spawner.pos;
        let spawner_chunk = self.terrain.get(&ChunkPos::new(x >> 4, z >> 4)).cloned();
        for _ in 0..spawner.spawn_count {
            let pos = candidate(spawner, random);
            if !game::allowed(pos) {
                continue;
            }
            let dry = if let Some(rules) = spawner.light_rules() {
                let Some(dry) = checks::shape(sim, &self.terrain, kind, pos)? else {
                    continue;
                };
                let point = pos.map(|n| n.floor() as i32);
                let (sky, block) = light.sample(&self.terrain, &sim.registry, point)?;
                let (day, weather) = sim.clock.climate();
                let sky = sky.saturating_sub(crate::mobs::sky_darkening(
                    day,
                    weather.rain,
                    weather.thunder,
                ));
                if !(rules.block[0]..=rules.block[1]).contains(&block)
                    || !(rules.sky[0]..=rules.sky[1]).contains(&sky)
                {
                    continue;
                }
                dry || kind.aquatic() || kind == Kind::Drowned
            } else {
                let Some(dry) = checks::check(sim, &self.terrain, kind, pos, random, light)? else {
                    continue;
                };
                dry
            };
            if let Some(handler) = &sim.pre_spawner_spawn_events
                && let Some(chunk) = &spawner_chunk
                && let Some(owner) = sim.owner.upgrade()
            {
                use events::PreSpawnerSpawnDecision::{Abort, Continue, Skip};
                match handler(events::PreSpawnerSpawnEvent {
                    spawner: spawner.pos,
                    pos,
                    kind: kind.id(),
                    chunk: chunk.clone(),
                    owner,
                }) {
                    Continue => {}
                    Skip => {
                        reset_delay = true;
                        continue;
                    }
                    Abort => return Ok(true),
                }
            }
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
            let custom = spawner.custom_entity();
            if !dry || custom.is_none() && self.obstructed(&kind.body(pos)) {
                continue;
            }
            let pose = EntityPose {
                pos,
                rotation: [yaw, 0.],
                ..Default::default()
            };
            if !self.terrain.contains_key(&pose.chunk())
                || custom.is_some()
                    && !sim
                        .owner
                        .upgrade()
                        .is_some_and(|owner| owner.owns(pose.chunk()))
            {
                continue;
            }
            let mut mob = if let Some(entity) = custom {
                let mut entity = entity.clone();
                // Each attempt owns a fresh identity even when the template
                // came from the saved NBT of an existing entity.
                entity.remove("UUID");
                match sim.import_spawner_cart_mob(kind, pose, entity) {
                    Ok(mob) => mob,
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(true),
                    Err(error) => return Err(error),
                }
            } else {
                self.finalize_mob(sim, kind, pose, random)?
            };
            if custom.is_some() && self.obstructed(&mob.body(mob.pose.pos)) {
                continue;
            }
            mob.from_spawner = true;
            mob.brain.spawn_animation = true;
            reset_delay = true;
            if let Some(handler) = &sim.spawner_spawn_events
                && let Some(chunk) = &spawner_chunk
                && let Some(owner) = sim.owner.upgrade()
                && !handler(events::SpawnerSpawnEvent {
                    spawner: spawner.pos,
                    entity: mob.id,
                    mob: events::HitMob {
                        uuid: mob.uuid,
                        kind: mob.kind.id(),
                        pose: mob.pose,
                        health: mob.health,
                    },
                    slime_size: mob.kind.cube_size().unwrap_or_default(),
                    chunk: chunk.clone(),
                    owner,
                })
            {
                continue;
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
                let kind = mob.kind;
                self.mobs.push((kind, mob.body(mob.pose.pos)));
                if custom.is_some() {
                    sim.state.lock().unwrap().insert(mob);
                } else if let Some(body) = sim.insert_spawn(mob, snapshot, random)? {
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
        }
        Ok(reset_delay)
    }

    fn finalize_mob(
        &self,
        sim: &Simulation,
        kind: Kind,
        pose: EntityPose,
        random: &mut impl RandomSource,
    ) -> io::Result<Mob> {
        let pos = pose.pos;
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
        Ok(mob)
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
                let mut update_data = false;
                let previous_entity = (before <= 0).then(|| spawner.entity.clone());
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
                        reset(spawner, random);
                        update_data = true;
                        self.spawner_reset(spawner.pos);
                    }
                    if spawner.delay <= 0 {
                        if !spawner.has_spawn_data {
                            spawner.choose_next(random);
                            spawner.has_spawn_data = true;
                            update_data = true;
                        }
                        let area = area.get_or_insert_with(|| Area::new(self, chunks, &players));
                        if area.attempt(
                            self,
                            spawner,
                            random,
                            cache.light.get_or_insert_with(|| {
                                Box::new(checks::Light::for_level(None, self.dimension.skylight()))
                            }),
                        )? {
                            reset(spawner, random);
                            update_data = true;
                            self.spawner_reset(spawner.pos);
                        }
                    } else {
                        spawner.delay -= 1;
                    }
                } else {
                    spawner.delay -= 1;
                }
                if update_data || before != spawner.delay {
                    let mut published = chunks[&key].chunk.write().unwrap();
                    Arc::make_mut(&mut published).save_spawner_tick(spawner, update_data)?;
                    changed = true;
                }
                if previous_entity.is_some_and(|id| id != spawner.entity)
                    && Kind::from_id(&spawner.entity).is_some()
                {
                    self.spawner_changed(spawner)?();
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

#[test]
fn ordinary_spawner_selects_and_spawns_custom_entity_from_pool() -> io::Result<()> {
    use crate::nbt::Compound;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let center = ChunkPos::new(2, 2);
    let pos = [40, 68, 40];
    let spawn = [41.5f64, 70., 40.5];
    let mut chunk = crate::storage::flat_chunk(center);
    chunk
        .set_block(pos[0], pos[1], pos[2], BlockState::new("minecraft:spawner"))
        .map_err(io::Error::other)?;
    let mut record = crate::terrain::structure::spawner_nbt(pos, "minecraft:spider");
    record.remove("SpawnData");
    for (key, value) in [("Delay", 0), ("SpawnCount", 1), ("MinSpawnDelay", 200)] {
        record.insert(key, Tag::Short(value));
    }
    let mut entity = Compound::new();
    entity.insert("id", Tag::String("minecraft:pig".into()));
    entity.insert(
        "Pos",
        Tag::List(spawn.map(|n| Tag::Double(n.to_bits())).into()),
    );
    entity.insert("CustomName", Tag::String("Spawner pig".into()));
    entity.insert("Health", Tag::Float(6f32.to_bits()));
    entity.insert("NoAI", Tag::Byte(1));
    entity.insert("NoGravity", Tag::Byte(1));
    let mut rules = Compound::new();
    rules.insert("sky_light_limit", Tag::IntArray(vec![10, 15]));
    rules.insert("block_light_limit", Tag::Int(0));
    let mut data = Compound::new();
    data.insert("entity", Tag::Compound(entity));
    data.insert("custom_spawn_rules", Tag::Compound(rules));
    let mut weighted = Compound::new();
    weighted.insert("data", Tag::Compound(data));
    weighted.insert("weight", Tag::Int(3));
    record.insert("SpawnPotentials", Tag::List(vec![Tag::Compound(weighted)]));
    let mut nbt = chunk.into_nbt();
    nbt.insert("block_entities", Tag::List(vec![Tag::Compound(record)]));
    world::Save::open(root.path())?.write(&ChunkData::from_nbt(nbt).map_err(io::Error::other)?)?;

    let (mut world, executor) = World::open(root.path(), crate::tick::TickRate::new(80.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(crate::play::time::Time::start(
        root.path(),
        &registry,
        &world,
        None,
    )?);
    let roster = crate::play::Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(center)?;
    let slot = roster
        .reserve(
            &world,
            &crate::play::Profile {
                id: [5; 16],
                name: "SpawnerViewer".into(),
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.move_to(center)?;
    slot.stage(
        crate::play::roster::Pose {
            pos: [36.5, 64., 40.5],
            ..Default::default()
        },
        Default::default(),
        crate::properties::GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    for _ in 0..40 {
        world.call(center, |_| ())?;
        let groups = world.mob_snapshot(center);
        if let Some(mob) = groups
            .iter()
            .flat_map(|group| group.iter())
            .find(|m| m.from_spawner)
        {
            assert_eq!(mob.kind, Kind::Pig);
            assert_eq!(mob.pose.pos, spawn);
            assert!(mob.no_ai && mob.no_gravity);
            assert_eq!(mob.health, 6.);
            assert_eq!(mob.custom_name.as_deref(), Some("Spawner pig"));
            assert_eq!(
                view.chunk(center).unwrap().spawner(pos)?.entity,
                "minecraft:pig"
            );
            executor.shutdown().unwrap();
            return Ok(());
        }
    }
    Err(invalid("weighted spawner did not spawn its custom pig"))
}

#[cfg(test)]
mod event_tests {
    use super::*;

    const EVENT_SPAWNER: [i32; 3] = [40, 68, 40];
    const EVENT_CANDIDATE: [f64; 3] = [42.5, 70., 40.5];

    fn attempt_event_spawns(settings: &PlaySettings) -> io::Result<(bool, Vec<Mob>)> {
        use crate::nbt::Compound;

        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let center = crate::play::CENTER;
        let [x, y, z] = EVENT_SPAWNER;
        let mut chunk = crate::storage::flat_chunk(center);
        chunk
            .set_block(x, y, z, BlockState::new("minecraft:spawner"))
            .map_err(io::Error::other)?;
        let mut record = crate::terrain::structure::spawner_nbt(EVENT_SPAWNER, "minecraft:silverfish");
        record.insert("SpawnCount", Tag::Short(2));
        let mut entity = Compound::new();
        entity.insert("id", Tag::String("minecraft:silverfish".into()));
        entity.insert(
            "Pos",
            Tag::List(EVENT_CANDIDATE.map(|n| Tag::Double(n.to_bits())).into()),
        );
        entity.insert("Health", Tag::Float(6f32.to_bits()));
        let mut data = Compound::new();
        data.insert("entity", Tag::Compound(entity));
        record.insert("SpawnData", Tag::Compound(data));
        let mut nbt = chunk.into_nbt();
        nbt.insert("block_entities", Tag::List(vec![Tag::Compound(record)]));
        let chunk = Arc::new(ChunkData::from_nbt(nbt).map_err(io::Error::other)?);
        let spawner = chunk.spawner(EVENT_SPAWNER)?;

        let (mut world, executor) = World::open(root.path(), settings.rate)?;
        world.registry = Some(registry.clone());
        world.time = Some(crate::play::time::Time::start(root.path(), &registry, &world, None)?);
        let roster = crate::play::Roster::default();
        world.install_mobs(root.path(), registry, roster.entities(), settings, false)?;
        let (_view, _) = world.watch(center)?;
        let mobs = world.mobs.clone();
        let result = world.call(center, move |_| -> io::Result<_> {
            let sim = mobs.get().unwrap();
            let mut area = Area {
                terrain: HashMap::from([(center, chunk)]),
                players: &[],
                mobs: Vec::new(),
            };
            let mut light = checks::Light::for_level(None, sim.dimension.skylight());
            let delay = area.attempt(sim, &spawner, &mut LegacyRandomSource::new(0), &mut light)?;
            let state = sim.state.lock().unwrap();
            let residents = state.by_chunk.get(&center).map(|group| group.as_ref().clone());
            Ok((delay, residents.unwrap_or_default()))
        })??;
        executor.shutdown().unwrap();
        Ok(result)
    }

    #[test]
    fn pre_spawner_cancellation_skips_one_candidate_or_aborts_the_batch() -> io::Result<()> {
        use events::PreSpawnerSpawnDecision::{Abort, Continue, Skip};

        for (first, rest, expected_attempts, expected_spawns) in
            [(Skip, Continue, 2, 1), (Skip, Skip, 2, 0), (Abort, Continue, 1, 0)]
        {
            let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let observed = attempts.clone();
            let constructed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let constructed_events = constructed.clone();
            let settings = PlaySettings {
                pre_spawner_spawn_events: Some(Arc::new(move |event| {
                    assert_eq!(event.kind, "minecraft:silverfish");
                    assert_eq!(event.spawner, EVENT_SPAWNER);
                    assert_eq!(event.pos, EVENT_CANDIDATE);
                    if observed.fetch_add(1, Ordering::Relaxed) == 0 {
                        first
                    } else {
                        rest
                    }
                })),
                spawner_spawn_events: Some(Arc::new(move |_| {
                    constructed_events.fetch_add(1, Ordering::Relaxed);
                    true
                })),
                ..Default::default()
            };
            let (delay, mobs) = attempt_event_spawns(&settings)?;
            assert!(delay);
            assert_eq!(attempts.load(Ordering::Relaxed), expected_attempts);
            assert_eq!(constructed.load(Ordering::Relaxed), expected_spawns);
            assert_eq!(mobs.len(), expected_spawns);
        }
        Ok(())
    }

    #[test]
    fn spawner_spawn_veto_precedes_generic_approval_and_publication() -> io::Result<()> {
        let proposed = Arc::new(Mutex::new(Vec::new()));
        let spawner = proposed.clone();
        let generic = Arc::new(Mutex::new(Vec::new()));
        let creature = generic.clone();
        let settings = PlaySettings {
            spawner_spawn_events: Some(Arc::new(move |event| {
                assert_eq!(event.spawner, EVENT_SPAWNER);
                assert_eq!(event.mob.pose.pos, EVENT_CANDIDATE);
                assert_eq!(event.mob.health, 6.);
                let mut candidates = spawner.lock().unwrap();
                candidates.push(event.entity);
                candidates.len() == 2
            })),
            creature_spawn_events: Some(Arc::new(move |event| {
                assert_eq!(event.reason, events::CreatureSpawnReason::Spawner);
                creature.lock().unwrap().push(event.id);
                true
            })),
            ..Default::default()
        };
        let (delay, mobs) = attempt_event_spawns(&settings)?;
        assert!(delay);
        let proposed = proposed.lock().unwrap();
        assert_eq!(proposed.len(), 2);
        assert_ne!(proposed[0], proposed[1]);
        assert_eq!(generic.lock().unwrap().as_slice(), &proposed[1..]);
        assert_eq!(mobs.len(), 1);
        assert_eq!(mobs[0].id, proposed[1]);
        Ok(())
    }
}
