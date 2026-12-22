//! Native spawn conditions, applied only after the candidate has
//! passed the local biome/structure and ground checks.
use super::*;
use crate::nbt::NbtString;

// Natural mob spawns use the zoomed biome, including across section seams.
// Never acquire a new chunk solely to sample the outer edge of the view.
// Ocelot.checkSpawnObstruction and PolarBear.checkPolarBearSpawnRules
// are common to natural and spawner attempts. Ocelots have no light gate.
pub(in crate::play::world::mobs) fn wild_floor(
    sim: &Simulation,
    terrain: &Terrain,
    kind: Kind,
    point @ [x, y, z]: [i32; 3],
    random: &mut impl RandomSource,
) -> bool {
    let Some(chunk) = terrain.get(&ChunkPos::new(x >> 4, z >> 4)) else {
        return false;
    };
    let Some(floor) = chunk.block(x, y - 1, z) else {
        return false;
    };
    if matches!(kind, Kind::Camel | Kind::Mooshroom) {
        return population::surface(kind.id(), &floor.name().to_string_lossy(), chunk, point);
    }
    if kind == Kind::Ocelot {
        return random.next_bounded(3) != 0
            && y >= sim.sea_level
            && (*floor.name() == "minecraft:grass_block"
                || floor.name().to_string_lossy().ends_with("_leaves"));
    }
    if kind == Kind::PolarBear
        && biome(sim, terrain, point).is_some_and(|name| {
            *name == "minecraft:frozen_ocean" || *name == "minecraft:deep_frozen_ocean"
        })
    {
        return *floor.name() == "minecraft:ice";
    }
    kind.animal_floor(floor.name())
}

pub(in crate::play::world::mobs) fn biome<'a>(
    sim: &Simulation,
    terrain: &'a Terrain,
    point: [i32; 3],
) -> Option<&'a NbtString> {
    let range = sim.dimension.build_range();
    let cell = |[x, y, z]: [i32; 3]| {
        terrain.get(&ChunkPos::new(x >> 4, z >> 4))?.biome(
            x,
            y.clamp(range.start, range.end - 1),
            z,
        )
    };
    cell(sim.biomes.zoomed_cell(point)).or_else(|| cell(point))
}

// WaterAnimal.checkSurfaceWaterAnimalSpawnRules reads the fluid below and
// requires a water block above. Only lush cave tropical fish ignore depth.
pub(in crate::play::world::mobs) fn fish_depth(
    sim: &Simulation,
    terrain: &Terrain,
    light: &mut point_light::Light,
    kind: Kind,
    point @ [x, y, z]: [i32; 3],
) -> io::Result<bool> {
    let Some(chunk) = terrain.get(&ChunkPos::new(x >> 4, z >> 4)) else {
        return Ok(false);
    };
    let sea = sim.sea_level;
    if kind == Kind::Axolotl {
        return Ok(chunk
            .block(x, y - 1, z)
            .is_some_and(|s| *s.name() == "minecraft:clay"));
    }
    if kind == Kind::GlowSquid {
        return Ok(y <= sea - 33
            && chunk
                .block(x, y, z)
                .is_some_and(|s| *s.name() == "minecraft:water")
            && light.sample(terrain, &sim.registry, point)? == (0, 0));
    }
    let depth = if kind.nautilus() {
        sea - 25..=sea - 5
    } else {
        sea - 13..=sea
    };
    if !depth.contains(&y)
        && !(kind == Kind::TropicalFish
            && biome(sim, terrain, point).is_some_and(|b| *b == "minecraft:lush_caves"))
    {
        return Ok(false);
    }
    let Some(below) = chunk
        .block(x, y - 1, z)
        .and_then(|s| sim.registry.chunk_metadata(s))
    else {
        return Ok(false);
    };
    Ok(
        matches!(sim.registry.fluid_properties(below)?, Some(("water", _)))
            && chunk
                .block(x, y + 1, z)
                .is_some_and(|s| *s.name() == "minecraft:water"),
    )
}

pub(super) struct Habitat {
    darkness: u8,
    thunder: bool,
    moon: f32,
    spawn: Option<[f64; 3]>,
    tables: HashMap<(NbtString, Category), tables::Table>,
    strider_riders: Vec<Mob>,
}

impl Habitat {
    pub(super) fn new(sim: &Simulation) -> Self {
        let (day, levels) = sim.clock.climate();
        let spawn = (sim.dimension == BuiltinDimension::Overworld)
            .then(|| sim.world_spawn.get().pos.map(|n| n.floor() + 0.5));
        Self {
            darkness: crate::mobs::sky_darkening(day, levels.rain, levels.thunder),
            thunder: levels.is_thundering(),
            moon: sim.clock.moon().1,
            spawn,
            tables: HashMap::new(),
            strider_riders: Vec::new(),
        }
    }

    pub(super) fn near_spawn(&self, [x, y, z]: [f64; 3]) -> bool {
        self.spawn.is_some_and(|[a, b, c]| {
            (a - x) * (a - x) + (b - y) * (b - y) + (c - z) * (c - z) < 576.
        })
    }
}

// Pass::try_spawn can veto the primary after finalizeSpawn. Publish
// passengers only for accepted, still linked mounts on this owner.
impl Drop for Pass<'_> {
    fn drop(&mut self) {
        if self.habitat.strider_riders.is_empty() {
            return;
        }
        let _save = self.sim.rewards.read().unwrap();
        let mut state = self.sim.state.lock().unwrap();
        for rider in self.habitat.strider_riders.drain(..) {
            if state
                .by_chunk
                .get(&rider.pose.chunk())
                .is_some_and(|group| {
                    group.iter().any(|mount| {
                        Some(mount.id) == rider.brain.mob_mount
                            && mount.mob_passenger() == Some(rider.id)
                    })
                })
            {
                state.insert(rider);
            }
        }
    }
}

fn strider_passenger(monsters: bool, random: &mut impl RandomSource) -> Option<Kind> {
    if random.next_bounded(30) == 0 && monsters {
        Some(Kind::ZombifiedPiglin)
    } else if random.next_bounded(10) == 0 {
        Some(Kind::Strider)
    } else {
        None
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn strider_jockey(
        &self,
        mount: &mut Mob,
        random: &mut impl RandomSource,
    ) -> io::Result<Option<Mob>> {
        if mount.baby() {
            return Ok(None);
        }
        let monsters =
            self.clock.rules().spawn_monsters && self.difficulty() != Difficulty::Peaceful;
        let Some(kind) = strider_passenger(monsters, random) else {
            return Ok(None);
        };
        let mut rider = self.spawn_at(kind, mount.pose, false)?;
        rider.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
        if kind == Kind::ZombifiedPiglin {
            let baby = random.next_float() < 0.05;
            self.equip(&mut rider, random, Some(baby));
            rider.brain.jockey = None;
            rider.brain.piglin.spear = false;
            rider.nether.get_or_insert_default().weapon = Some(crate::player_data::Item::new(
                "minecraft:warped_fungus_on_a_stick",
                1,
            )?);
            mount.saddle = Some(crate::player_data::Item::new("minecraft:saddle", 1)?);
            mount.saddle_drop = true;
        } else {
            rider.age = -24_000;
        }
        Ok(mount.mount_command(&mut rider).then_some(rider))
    }
}

impl Simulation {
    /// Monster.isDarkEnoughToSpawn. Return the sampled sky light for
    /// surface-only monster checks. A constant light test draws no RNG.
    pub(in crate::play::world::mobs) fn monster_light(
        &self,
        terrain: &Terrain,
        light: &mut point_light::Light,
        point: [i32; 3],
        rng: &mut impl RandomSource,
        dark: impl FnOnce() -> u8,
    ) -> io::Result<Option<u8>> {
        let sky_roll = rng.next_bounded(32);
        let limit = self.monster_spawn_max_light_level;
        if self.dimension == BuiltinDimension::Nether {
            // Zero skylight. Keep the small search radius when the
            // dimension's raw-light test (7) is already stricter.
            let (_, block) = if limit >= 7 {
                point_light::above_threshold::<8>(terrain, &self.registry, point, false)?
            } else {
                point_light::above_threshold::<1>(terrain, &self.registry, point, false)?
            };
            return Ok((block <= limit.min(7)).then_some(0));
        }
        let (sky, block) = light.sample(terrain, &self.registry, point)?;
        if i32::from(sky) > sky_roll || block > limit {
            return Ok(None);
        }
        if self.dimension == BuiltinDimension::End {
            return Ok(Some(sky));
        }
        let raw = sky.saturating_sub(dark()).max(block);
        Ok((i32::from(raw) <= rng.next_bounded(8)).then_some(sky))
    }
}

impl Pass<'_> {
    pub(super) fn table(
        &mut self,
        category: Category,
        chunk: &ChunkData,
        structures: &[Arc<SpawnBounds>],
        point @ [x, y, z]: [i32; 3],
    ) -> Option<tables::Table> {
        let contains = |kind| {
            let mut bounds = structures
                .iter()
                .filter(|bounds| bounds.kind == kind)
                .peekable();
            if bounds.peek().is_some() {
                let bricks = kind == SpawnStructure::Fortress
                    && chunk
                        .block(x, y - 1, z)
                        .is_some_and(|state| *state.name() == "minecraft:nether_bricks");
                return bounds.any(|bounds| bounds.contains(point, bricks));
            }
            match kind {
                SpawnStructure::TrialChambers => chunk.trial_piece_contains(point),
                SpawnStructure::AncientCity => chunk.ancient_city_contains(point),
                SpawnStructure::Outpost => chunk.outpost_contains(point),
                SpawnStructure::SwampHut => chunk.hut_contains(point),
                _ => false,
            }
        };
        let dimension = self.sim.dimension;
        match dimension {
            BuiltinDimension::Overworld => {
                if contains(SpawnStructure::TrialChambers) || contains(SpawnStructure::AncientCity)
                {
                    return None;
                }
                if category == Category::Monster && contains(SpawnStructure::Outpost) {
                    return Some(tables::OUTPOST);
                }
                if matches!(category, Category::Monster | Category::Creature)
                    && contains(SpawnStructure::SwampHut)
                {
                    return Some(if category == Category::Monster {
                        tables::HUT
                    } else {
                        tables::HUT_CAT
                    });
                }
                if contains(SpawnStructure::Monument) {
                    match category {
                        Category::Monster => return Some(tables::MONUMENT),
                        Category::UndergroundWaterCreature | Category::Axolotls => return None,
                        _ => {}
                    }
                }
            }
            BuiltinDimension::End => return Some(tables::END),
            BuiltinDimension::Nether => {
                if category == Category::Creature {
                    return Some(tables::STRIDER);
                }
                if category == Category::Monster && contains(SpawnStructure::Fortress) {
                    return Some(tables::FORTRESS);
                }
            }
        }
        let name = biome(self.sim, &self.terrain, point)?;
        Some(
            *self
                .habitat
                .tables
                .entry((name.clone(), category))
                .or_insert_with(|| {
                    let id = name.to_string_lossy();
                    if category == Category::Creature {
                        tables::animals(&id)
                    } else if category == Category::Ambient {
                        tables::ambient(&id)
                    } else if category == Category::WaterAmbient {
                        tables::water_ambient(&id)
                    } else if category != Category::Monster {
                        tables::water_creatures(category, &id)
                    } else if dimension == BuiltinDimension::Nether {
                        tables::nether(&id)
                    } else {
                        tables::overworld(&id)
                    }
                }),
        )
    }

    pub(super) fn finalize_animal(
        &mut self,
        mob: &mut Mob,
        point: [i32; 3],
        first: bool,
    ) -> io::Result<()> {
        // Strider.finalizeSpawn creates a fresh group for each adult.
        if mob.kind == Kind::Strider {
            let rider = farming::precipitation::with_level_random(|level| {
                self.sim.strider_jockey(mob, level)
            })?;
            if let Some(rider) = rider {
                if self
                    .sim
                    .approve_creature(&rider, events::CreatureSpawnReason::Jockey, || {
                        self.terrain[&mob.pose.chunk()].clone()
                    })
                {
                    self.bodies.push(rider.body(rider.pose.pos));
                    self.habitat.strider_riders.push(rider);
                } else {
                    mob.set_mob_passenger(None);
                }
            }
            return Ok(());
        }
        farming::precipitation::with_level_random(|level| {
            if !mob.kind.farm_sounds().is_empty() {
                let local = biome(self.sim, &self.terrain, point).map(NbtString::to_string_lossy);
                self.sim.finalize_farm_variants(
                    mob,
                    local.as_deref().unwrap_or("minecraft:plains"),
                    level,
                )?;
            } else if matches!(mob.kind, Kind::Sheep | Kind::Frog) {
                if let Some(name) = biome(self.sim, &self.terrain, point) {
                    self.sim.wild_variant(mob, &name.to_string_lossy(), level)?;
                }
                if mob.kind == Kind::Frog {
                    return Ok(());
                }
            } else if mob.kind != Kind::Turtle && !mob.kind.ageable_water() {
                level.next_bounded(1);
                level.next_bounded(2);
            }
            let chance = if mob.kind == Kind::Dolphin { 0.1 } else { 0.05 };
            if !first && level.next_float() <= chance {
                mob.age = -24_000;
            }
            Ok(())
        })
    }

    pub(super) fn allows(
        &mut self,
        kind: Kind,
        point @ [x, y, z]: [i32; 3],
        rng: &mut impl RandomSource,
    ) -> io::Result<bool> {
        let registry = &*self.sim.registry;
        match kind {
            Kind::Drowned
            | Kind::Guardian
            | Kind::Cod
            | Kind::Salmon
            | Kind::Pufferfish
            | Kind::TropicalFish
            | Kind::Axolotl
            | Kind::Squid
            | Kind::GlowSquid
            | Kind::Dolphin
            | Kind::Nautilus => {
                let chunk = &self.terrain[&ChunkPos::new(x >> 4, z >> 4)];
                let meta = |h| {
                    chunk
                        .block(x, h, z)
                        .and_then(|s| registry.chunk_metadata(s))
                };
                let water = |h| -> io::Result<bool> {
                    let Some(block) = meta(h) else {
                        return Ok(false);
                    };
                    Ok(registry
                        .fluid_properties(block)?
                        .is_some_and(|(name, _)| name == "water"))
                };
                // IN_WATER placement precedes Guardian.checkGuardianSpawnRules.
                if !water(y)? || meta(y + 1).is_some_and(|m| m.redstone_conductor) {
                    return Ok(false);
                }
                if kind.aquatic() {
                    return fish_depth(self.sim, &self.terrain, &mut self.light, kind, point);
                }
                if kind == Kind::Drowned {
                    if !water(y - 1)? {
                        return Ok(false);
                    }
                    // Drowned.checkDrownedSpawnRules rolls the biome gate even when
                    // the preceding darkness test fails. The river tag covers both.
                    let dark = self
                        .sim
                        .monster_light(&self.terrain, &mut self.light, point, rng, || {
                            if self.habitat.thunder {
                                10
                            } else {
                                self.habitat.darkness
                            }
                        })?
                        .is_some();
                    let river = biome(self.sim, &self.terrain, point).is_some_and(|name| {
                        *name == "minecraft:river" || *name == "minecraft:frozen_river"
                    });
                    return Ok(if river {
                        rng.next_bounded(15) == 0 && dark
                    } else {
                        rng.next_bounded(40) == 0 && y < self.sim.sea_level - 5 && dark
                    });
                }
                let ignore_sky = rng.next_bounded(20) == 0;
                if !water(y - 1)? {
                    return Ok(false);
                }
                if ignore_sky {
                    return Ok(true);
                }
                // LevelReader.canSeeSkyFromBelowWater ignores only actual
                // liquid blocks, not every block with a waterlogged state.
                let sea = 63.max(y);
                if self.light.sample(&self.terrain, registry, [x, sea, z])?.0 < 15 {
                    return Ok(true);
                }
                return Ok((y + 1..sea).any(|h| {
                    chunk.block(x, h, z).is_some_and(|s| {
                        *s.name() != "minecraft:water"
                            && *s.name() != "minecraft:lava"
                            && *s.name() != "minecraft:bubble_column"
                            && registry.chunk_metadata(s).is_some_and(|m| m.opacity > 0)
                    })
                }));
            }
            Kind::Strider => {
                // IN_LAVA and Strider.checkStriderSpawnRules allow a deep
                // source if the first non-lava block above it is air.
                let chunk = &self.terrain[&ChunkPos::new(x >> 4, z >> 4)];
                if chunk
                    .block(x, y, z)
                    .is_none_or(|s| *s.name() != "minecraft:lava")
                {
                    return Ok(false);
                }
                for h in y + 1..self.sim.dimension.build_range().end {
                    let Some(state) = chunk.block(x, h, z) else {
                        return Ok(true);
                    };
                    if *state.name() != "minecraft:lava" {
                        return Ok(registry
                            .chunk_metadata(state)
                            .is_some_and(|meta| meta.is_air));
                    }
                }
                return Ok(true);
            }
            Kind::Bat => {
                return super::super::bat::can_spawn(
                    self.sim,
                    &self.terrain,
                    &mut self.light,
                    point,
                    rng,
                    self.habitat.darkness,
                );
            }
            Kind::Horse
            | Kind::Donkey
            | Kind::Llama
            | Kind::Mule
            | Kind::Cow
            | Kind::Camel
            | Kind::Mooshroom
            | Kind::Pig
            | Kind::Sheep
            | Kind::Chicken
            | Kind::Bee
            | Kind::Wolf
            | Kind::Parrot
            | Kind::Rabbit
            | Kind::Fox
            | Kind::Panda
            | Kind::Ocelot
            | Kind::PolarBear
            | Kind::Armadillo
            | Kind::Goat
            | Kind::Frog
            | Kind::Turtle
            | Kind::Cat => {
                if kind == Kind::Turtle && y >= self.sim.sea_level + 4 {
                    return Ok(false);
                }
                if !wild_floor(self.sim, &self.terrain, kind, point, rng) {
                    return Ok(false);
                }
                if kind == Kind::Ocelot {
                    return Ok(true);
                }
                // Animal.isBrightEnoughToSpawn ignores daylight darkening.
                let (sky, block) = self.light.sample(&self.terrain, registry, point)?;
                return Ok(population::animal_brightness(sky.max(block)));
            }
            // PatrollingMonster checks block light alone, including at noon.
            Kind::Pillager => return Ok(self.light.sample(&self.terrain, registry, point)?.1 <= 8),
            Kind::Blaze | Kind::ZombifiedPiglin | Kind::MagmaCube(_) => return Ok(true),
            Kind::Ghast => return Ok(rng.next_bounded(20) == 0),
            Kind::Hoglin | Kind::Piglin => {
                return Ok(self.terrain[&ChunkPos::new(x >> 4, z >> 4)]
                    .block(x, y - 1, z)
                    .is_some_and(|state| *state.name() != "minecraft:nether_wart_block"));
            }
            Kind::Slime(_) => {
                // Slime.checkSlimeSpawnRules first tries the surface branch.
                // A failed moon or brightness roll still permits the chunk draw.
                if y > 50
                    && y < 70
                    && biome(self.sim, &self.terrain, point).is_some_and(|name| {
                        *name == "minecraft:swamp" || *name == "minecraft:mangrove_swamp"
                    })
                    && rng.next_float() < self.habitat.moon * 0.5
                {
                    let (sky, block) = self.light.sample(&self.terrain, registry, point)?;
                    let raw = sky.saturating_sub(self.habitat.darkness).max(block);
                    if i32::from(raw) <= rng.next_bounded(8) {
                        return Ok(true);
                    }
                }
                return Ok(rng.next_bounded(10) == 0
                    && y < 40
                    && crate::random::seed_slime_chunk(
                        x >> 4,
                        z >> 4,
                        self.sim.seed,
                        987_234_911,
                    )
                    .next_bounded(10)
                        == 0);
            }
            _ => {}
        }

        let Some(sky) =
            self.sim
                .monster_light(&self.terrain, &mut self.light, point, rng, || {
                    if self.habitat.thunder {
                        10
                    } else {
                        self.habitat.darkness
                    }
                })?
        else {
            return Ok(false);
        };
        // Stray ascends through powder snow before checking sky. ON_GROUND
        // already excludes powder snow in the head cell of a natural spawn.
        Ok(!matches!(kind, Kind::Husk | Kind::Stray | Kind::Parched) || sky == 15)
    }
}

// NetherBiomes and PotentialCalculator. A nearby charge can contribute
// across a boundary even if the two positions have different costs.
pub(super) struct Charge {
    point: [i32; 3],
    value: f64,
    budget: f64,
}

impl Charge {
    pub(super) fn applies(kind: Kind) -> bool {
        matches!(
            kind,
            Kind::Skeleton | Kind::Strider | Kind::Enderman | Kind::Ghast
        )
    }

    pub(super) fn at(
        sim: &Simulation,
        terrain: &Terrain,
        kind: Kind,
        point: [i32; 3],
    ) -> Option<Self> {
        if sim.dimension != BuiltinDimension::Nether || !Self::applies(kind) {
            return None;
        }
        let name = biome(sim, terrain, point)?;
        let (value, budget) = if *name == "minecraft:soul_sand_valley" {
            (0.7, 0.15)
        } else if kind == Kind::Enderman && *name == "minecraft:warped_forest" {
            (1., 0.12)
        } else {
            return None;
        };
        Some(Self {
            point,
            value,
            budget,
        })
    }

    pub(super) fn exceeds(&self, charges: &[Self]) -> bool {
        let mut potential = 0.;
        for other in charges {
            let mut distance = 0.;
            for i in 0..3 {
                let delta = f64::from(self.point[i] - other.point[i]);
                distance += delta * delta;
            }
            potential += other.value / distance.sqrt();
            if potential * self.value > self.budget {
                return true;
            }
        }
        false
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn natural_farm_animals_pick_the_variant_at_their_feet() -> io::Result<()> {
    use super::super::wool::with_farm_simulation;
    use crate::mobs::ChickenVariant;

    with_farm_simulation(|sim| {
        let key = ChunkPos::new(0, 0);
        let point = [8, 64, 8];
        for (name, variant) in [
            ("minecraft:jungle", ChickenVariant::Warm),
            ("minecraft:taiga", ChickenVariant::Cold),
            ("minecraft:plains", ChickenVariant::Temperate),
        ] {
            let chunk = ChunkData::new_flat(key, 0, 8, &[], name).map_err(io::Error::other)?;
            let mut pass = Pass {
                sim,
                players: vec![],
                terrain: HashMap::from([(key, Arc::new(chunk))]),
                light: sim.owner_light(),
                habitat: Habitat::new(sim),
                bodies: vec![],
                charges: vec![],
            };
            for kind in [Kind::Cow, Kind::Pig, Kind::Chicken] {
                let mut mob = sim.spawn(kind, point.map(f64::from), false)?;
                pass.finalize_animal(&mut mob, point, true)?;
                let found = if kind == Kind::Chicken {
                    mob.chicken_variant
                } else {
                    mob.land_variant
                };
                assert_eq!(found, variant, "{kind:?} in {name}");
                assert!(kind.farm_sounds().contains(&mob.sound_variant));
            }
        }
        Ok(())
    })
}

#[test]
fn natural_strider_passengers_are_mutually_exclusive_and_babies_do_not_roll() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    super::super::wool::with_farm_simulation(|sim| {
        for kind in [Kind::ZombifiedPiglin, Kind::Strider] {
            let seed = (0..10000)
                .find(|&s| strider_passenger(true, &mut LegacyRandomSource::new(s)) == Some(kind))
                .unwrap();
            let mut random = LegacyRandomSource::new(seed);
            let mut mount = sim.spawn(Kind::Strider, [8., 64., 8.], false)?;
            let rider = sim.strider_jockey(&mut mount, &mut random)?.unwrap();
            assert_eq!(rider.kind, kind);
            assert_eq!(mount.mob_passenger(), Some(rider.id));
            assert_eq!(rider.brain.mob_mount, Some(mount.id));
            assert!(rider.pose.pos[1] > mount.pose.pos[1]);
            assert!(!mount.baby());
            if kind == Kind::ZombifiedPiglin {
                assert_eq!(
                    rider.equipped_item(0).unwrap().id,
                    "minecraft:warped_fungus_on_a_stick"
                );
                assert_eq!(mount.saddle.as_ref().unwrap().id, "minecraft:saddle");
                assert!(mount.saddle_drop);
                assert_ne!(
                    strider_passenger(false, &mut LegacyRandomSource::new(seed)),
                    Some(kind)
                );
            } else {
                assert_eq!(rider.age, -24_000);
                assert!(mount.saddle.is_none());
            }
            let root = tempfile::tempdir()?;
            std::fs::write(
                root.path().join("rustolia.flat"),
                b"Rustolia disposable flat world v1\n",
            )?;
            let store = store::Store::open(root.path())?;
            store.load(|| unreachable!())?;
            let equipment = rider.equipped_item(0);
            store.save(&[mount, rider], &HashSet::new(), &HashSet::new(), &[], &[])?;
            let (loaded, ..) = store.load(|| sim.allocate())?;
            assert_eq!(loaded.len(), 2);
            assert_eq!(loaded[0].mob_passenger(), Some(loaded[1].id));
            assert_eq!(loaded[1].equipped_item(0), equipment);
            let mut baby = sim.spawn(Kind::Strider, [8., 64., 8.], false)?;
            baby.age = -24_000;
            assert!(
                sim.strider_jockey(&mut baby, &mut LegacyRandomSource::new(seed))?
                    .is_none()
            );
        }
        Ok(())
    })
}

#[test]
fn strider_pass_only_publishes_riders_of_accepted_mounts() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    super::super::wool::with_farm_simulation(|sim| {
        let key = ChunkPos::new(0, 0);
        let mut pass = Pass {
            sim,
            players: vec![],
            terrain: HashMap::new(),
            light: sim.owner_light(),
            habitat: Habitat::new(sim),
            bodies: vec![],
            charges: vec![],
        };
        let mut accepted = None;
        for approved in [false, true] {
            let mut mount = sim.spawn(Kind::Strider, [8., 64., 8.], false)?;
            let mut rng = LegacyRandomSource::new(0);
            let rider = sim.strider_jockey(&mut mount, &mut rng)?.unwrap();
            if approved {
                accepted = Some(rider.id);
                sim.insert_spawn(mount, || unreachable!(), &mut rng)?;
            }
            pass.habitat.strider_riders.push(rider);
        }
        drop(pass);
        let state = sim.state.lock().unwrap();
        let group = &state.by_chunk[&key];
        assert_eq!(group.len(), 2);
        assert_eq!(group[0].mob_passenger(), accepted);
        assert_eq!(Some(group[1].id), accepted);
        assert_eq!(group[1].brain.mob_mount, Some(group[0].id));
        Ok(())
    })
}

#[test]
fn strider_finalize_rolls_thirty_first_and_ten_only_without_a_piglin() {
    use crate::random::LegacyRandomSource;
    for monsters in [false, true] {
        for seed in 0..1000 {
            let mut reference = LegacyRandomSource::new(seed);
            let expected = if reference.next_bounded(30) == 0 && monsters {
                Some(Kind::ZombifiedPiglin)
            } else if reference.next_bounded(10) == 0 {
                Some(Kind::Strider)
            } else {
                None
            };
            let mut actual = LegacyRandomSource::new(seed);
            assert_eq!(strider_passenger(monsters, &mut actual), expected);
            assert_eq!(actual.state().seed, reference.state().seed);
        }
    }
}

#[test]
fn camels_and_mooshrooms_need_their_tagged_floor_and_animal_brightness() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    super::super::wool::with_farm_simulation(|sim| {
        let key = ChunkPos::new(0, 0);
        let point = [8, 64, 8];
        let mut rng = LegacyRandomSource::new(0);
        let mut pass = Pass {
            sim,
            players: vec![],
            terrain: HashMap::new(),
            light: sim.owner_light(),
            habitat: Habitat::new(sim),
            bodies: vec![],
            charges: vec![],
        };
        // Raw sky light still allows animals when the world clock makes it night.
        pass.habitat.darkness = 11;
        for (floor, camel, mooshroom) in [
            ("minecraft:sand", true, false),
            ("minecraft:red_sand", true, false),
            ("minecraft:suspicious_sand", true, false),
            ("minecraft:mycelium", false, true),
            ("minecraft:grass_block", false, false),
        ] {
            let mut chunk = crate::storage::flat_chunk(key);
            chunk
                .set_block(8, 63, 8, BlockState::new(floor))
                .map_err(io::Error::other)?;
            pass.terrain.insert(key, Arc::new(chunk));
            pass.light = sim.owner_light();
            assert_eq!(pass.allows(Kind::Camel, point, &mut rng)?, camel, "{floor}");
            assert_eq!(
                pass.allows(Kind::Mooshroom, point, &mut rng)?,
                mooshroom,
                "{floor}"
            );

            pass.light = point_light::Light::for_level(None, false);
            assert!(!pass.allows(Kind::Camel, point, &mut rng)?);
            assert!(!pass.allows(Kind::Mooshroom, point, &mut rng)?);
        }
        Ok(())
    })
}
