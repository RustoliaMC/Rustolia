//! Live NaturalSpawner monster, creature and aquatic groups.
//! Original creature generation is separate from this per-tick pass.
use super::*;
use crate::canvas_runtime::world::chunk_spawn::{
    NatureSpawnChunkMap, SpawnRadiusEvent, default_spawn_radius,
};
use crate::drops::motion::Blocks;
use crate::level::BuiltinDimension;
use crate::mobs::Target;
use crate::random::RandomSource;
use crate::registry::CollisionBox;

mod cats;
mod fortress;
pub(super) mod habitat;
mod patrol;
mod siege;
mod tables;
mod thunder;
mod trader;
pub(in crate::play::world) use cats::{Claim, claims};
pub(in crate::play::world) use fortress::{SpawnBounds, SpawnStructure, spawn_bounds};
use habitat::{Charge, Habitat};

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

// Attempts are clamped to the source column. The 14-block light search,
// zoomed biomes and entity collision checks fit within its eight neighbors.
fn spawn_halo(ticking: &[(u64, ChunkPos)]) -> HashSet<ChunkPos> {
    ticking
        .iter()
        .flat_map(|&(_, key)| {
            (-1..=1)
                .flat_map(move |dx| (-1..=1).map(move |dz| ChunkPos::new(key.x + dx, key.z + dz)))
        })
        .collect()
}

fn spawn_terrain(
    chunks: &Chunks,
    halo: &HashSet<ChunkPos>,
    charges: impl Iterator<Item = ChunkPos>,
) -> Terrain {
    let mut terrain = Terrain::new();
    for key in halo.iter().copied().chain(charges) {
        if let std::collections::hash_map::Entry::Vacant(entry) = terrain.entry(key)
            && let Some(loaded) = chunks.get(&key)
            && loaded.editable
            && !loaded.copied
        {
            entry.insert(loaded.chunk.read().unwrap().clone());
        }
    }
    terrain
}

#[test]
fn spawn_terrain_only_snapshots_ticking_halo_and_charge_columns() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let center = ChunkPos::new(-2, 0);
    let (_view, _) = world.watch(center)?;
    world.call(center, move |chunks| {
        let charge = ChunkPos::new(-4, 0);
        let terrain = spawn_terrain(chunks, &spawn_halo(&[(1, center)]), [charge].into_iter());
        assert_eq!(terrain.len(), 10);
        assert!(terrain.contains_key(&charge));
        assert!(terrain.contains_key(&ChunkPos::new(-3, -1)));
        assert!(!terrain.contains_key(&ChunkPos::new(0, 0)));
        assert!(spawn_terrain(chunks, &spawn_halo(&[]), std::iter::empty()).is_empty());
    })?;
    executor.shutdown().unwrap();
    Ok(())
}

fn nearest(players: &[Target], [x, y, z]: [f64; 3]) -> Option<f64> {
    players
        .iter()
        .map(|p| {
            let [a, b, c] = p.pos;
            (a - x) * (a - x) + (b - y) * (b - y) + (c - z) * (c - z)
        })
        .reduce(f64::min)
}

pub(super) fn charge_candidate(mob: &Mob) -> bool {
    use crate::mobs::SpawnOrigin::{ChunkGen, Natural};
    matches!(mob.spawn_origin, Some(Natural | ChunkGen)) && Charge::applies(mob.kind)
}

fn population_category(mob: &Mob) -> Option<Category> {
    use crate::mobs::SpawnOrigin::{ChunkGen, Natural};
    if mob.health > 0. && matches!(mob.spawn_origin, Some(Natural | ChunkGen)) && !persistent(mob) {
        cap_category(mob.kind)
    } else {
        None
    }
}

fn passenger(mob: &Mob) -> bool {
    mob.brain.cart.is_some() || mob.brain.mob_mount.is_some()
}

fn persistent(mob: &Mob) -> bool {
    mob.persistent
        || passenger(mob)
        || mob.kind.nautilus() && mob.horse.tamed
        || mob.fish.from_bucket
        || mob.brain.raid.is_some()
        || mob.kind == Kind::Warden
        || mob.carried_block.is_some()
        || mob.has_leash()
        || mob.kind == Kind::ZombieVillager
            && (mob.conversion_time.is_some() || mob.villager.xp != 0)
}

// Mob.checkDespawn runs before serverAiStep. The default Paper ranges
// for monsters are spheres of radius 32 and 128. NoActionTime is transient.
pub(super) fn despawn(
    mob: &mut Mob,
    players: &[Target],
    terrain: &Terrain,
    sim: &Simulation,
    climate: &exposure::Climate<'_>,
) -> io::Result<bool> {
    // Spawn provenance affects the cap, not Mob.checkDespawn.
    if mob.health <= 0.
        || passenger(mob)
        || mob.kind == Kind::Wither
        || !(mob.kind.hostile()
            || mob.chicken_jockey
            || mob.kind == Kind::Bat
            || mob.kind.aquatic() && !mob.persistent && !mob.fish.from_bucket
            || matches!(mob.kind, Kind::ZombieHorse | Kind::CamelHusk)
            || (mob.kind == Kind::Cat && mob.wolf.owner.is_none()
                || mob.kind == Kind::Ocelot && !mob.cat.trusting)
                && mob.ticks > 2400)
    {
        return Ok(false);
    }
    if let Some(distance) = nearest(players, mob.pose.pos) {
        let far = if mob.kind.fish() { 64. } else { 128. };
        // AbstractFish and Axolotl override removeWhenFarAway. Other
        // named mobs rely on the separate PersistenceRequired flag, which
        // a PlayerNameEntityEvent listener may choose not to set.
        let may_remove = !persistent(mob)
            && mob.leash.is_none()
            && !(mob.custom_name.is_some() && (mob.kind.fish() || mob.kind == Kind::Axolotl));
        if may_remove && distance > far * far {
            return Ok(true);
        }
        if distance <= 32. * 32. {
            mob.brain.no_action_time = 0;
        } else if may_remove
            && mob.brain.no_action_time > 600
            && !mob.pillager.as_deref().is_some_and(|p| p.patrolling)
        {
            let mut rng = mob.brain.rng();
            let discard = rng.next_bounded(800) == 0;
            mob.brain.random = rng.state().seed;
            if discard {
                return Ok(true);
            }
        }
    }
    // Monster.updateNoActionTime adds two more ticks in bright light.
    // Blazes always return 1.0. Cubes extend AgeableMob, not Monster.
    if mob.kind.raider() {
        mob.brain.no_action_time = mob.brain.no_action_time.wrapping_add(2);
    } else if let Some(chunk) = terrain.get(&mob.pose.chunk()) {
        let bright = if matches!(mob.kind, Kind::Blaze | Kind::Vex) {
            true
        } else if mob.kind.cube_size().is_some()
            || mob.kind.aquatic()
            || matches!(mob.kind, Kind::Bat | Kind::Ghast)
        {
            false
        } else {
            let (sky, block, dark) = climate.eye_levels(mob, chunk, &sim.registry)?;
            // LevelReader's float curve exceeds 0.5 at raw 12 in the
            // Overworld and Nether, and 11 with End ambient light 0.25.
            let threshold = if sim.dimension == BuiltinDimension::End {
                11
            } else {
                12
            };
            sky.saturating_sub(dark).max(block) >= threshold
        };
        let step = if bright { 3 } else { 1 };
        mob.brain.no_action_time = mob.brain.no_action_time.wrapping_add(step);
    }
    Ok(false)
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Category {
    Monster,
    Creature,
    Axolotls,
    UndergroundWaterCreature,
    WaterCreature,
    WaterAmbient,
    Ambient,
}

// EntityTypes categories are independent of the AI's hostile predicate.
fn cap_category(kind: Kind) -> Option<Category> {
    Some(match kind {
        Kind::Villager
        | Kind::IronGolem
        | Kind::SnowGolem
        | Kind::CopperGolem
        | Kind::Mannequin => {
            return None;
        }
        Kind::Bat => Category::Ambient,
        Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish => Category::WaterAmbient,
        Kind::Axolotl => Category::Axolotls,
        Kind::GlowSquid => Category::UndergroundWaterCreature,
        Kind::Squid | Kind::Dolphin | Kind::Nautilus => Category::WaterCreature,
        Kind::Allay
        | Kind::Armadillo
        | Kind::Bee
        | Kind::Camel
        | Kind::Cat
        | Kind::Chicken
        | Kind::Cow
        | Kind::Donkey
        | Kind::Fox
        | Kind::Frog
        | Kind::Goat
        | Kind::HappyGhast
        | Kind::Horse
        | Kind::Llama
        | Kind::Mooshroom
        | Kind::Mule
        | Kind::Ocelot
        | Kind::Panda
        | Kind::Parrot
        | Kind::Pig
        | Kind::PolarBear
        | Kind::Rabbit
        | Kind::Sheep
        | Kind::SkeletonHorse
        | Kind::Sniffer
        | Kind::Strider
        | Kind::Tadpole
        | Kind::TraderLlama
        | Kind::Turtle
        | Kind::WanderingTrader
        | Kind::Wolf => Category::Creature,
        Kind::Blaze
        | Kind::Bogged
        | Kind::Breeze
        | Kind::CamelHusk
        | Kind::CaveSpider
        | Kind::Creaking
        | Kind::Creeper
        | Kind::Drowned
        | Kind::ElderGuardian
        | Kind::Enderman
        | Kind::Endermite
        | Kind::Evoker
        | Kind::Ghast
        | Kind::Giant
        | Kind::Guardian
        | Kind::Hoglin
        | Kind::Husk
        | Kind::Illusioner
        | Kind::MagmaCube(_)
        | Kind::Parched
        | Kind::Phantom(_)
        | Kind::Piglin
        | Kind::PiglinBrute
        | Kind::Pillager
        | Kind::Ravager
        | Kind::Shulker
        | Kind::Silverfish
        | Kind::Skeleton
        | Kind::Slime(_)
        | Kind::Spider
        | Kind::Stray
        | Kind::SulfurCube
        | Kind::Vex
        | Kind::Vindicator
        | Kind::Warden
        | Kind::Witch
        | Kind::Wither
        | Kind::WitherSkeleton
        | Kind::Zoglin
        | Kind::Zombie
        | Kind::ZombieHorse
        | Kind::ZombieNautilus
        | Kind::ZombieVillager
        | Kind::ZombifiedPiglin => Category::Monster,
    })
}

#[test]
fn natural_and_generated_residents_debit_their_own_categories() -> io::Result<()> {
    use crate::mobs::SpawnOrigin::{ChunkGen, Natural, SpawnerEgg};
    let mut cap = Cap {
        center: ChunkPos::new(0, 0),
        tick_radius: 3,
        remaining: [2; CATEGORIES.len()],
    };
    let cell = ChunkPos::new(8, -8);
    assert!(cap.counts(cell) && !cap.ticking(cell));
    assert!(!cap.counts(ChunkPos::new(9, 0)));
    for (kind, expected) in [
        (Kind::Bat, Category::Ambient),
        (Kind::Cod, Category::WaterAmbient),
        (Kind::Squid, Category::WaterCreature),
        (Kind::GlowSquid, Category::UndergroundWaterCreature),
        (Kind::Axolotl, Category::Axolotls),
        (Kind::Cow, Category::Creature),
        (Kind::Zombie, Category::Monster),
        (Kind::SulfurCube, Category::Monster),
    ] {
        let mut mob = Mob::new(1, kind, EntityPose::default(), false)?;
        mob.spawn_origin = Some(SpawnerEgg);
        assert!(population_category(&mob).is_none());
        for origin in [Natural, ChunkGen] {
            mob.spawn_origin = Some(origin);
            let category = population_category(&mob).unwrap();
            assert!(category == expected);
            cap.debit(category, cell, 1);
        }
        assert_eq!(cap.remaining[expected as usize], 0);
        mob.persistent = true;
        assert!(population_category(&mob).is_none());
    }
    assert_eq!(cap.remaining, [0; CATEGORIES.len()]);
    Ok(())
}

const CATEGORIES: [Category; 7] = [
    Category::Monster,
    Category::Creature,
    Category::Ambient,
    Category::Axolotls,
    Category::UndergroundWaterCreature,
    Category::WaterCreature,
    Category::WaterAmbient,
];

#[derive(Default)]
struct SpawnGroup {
    spider: Option<Option<crate::effects::Kind>>,
    age: Option<u8>,
    leader: Option<i32>,
    tropical: Option<i32>,
    axolotls: Option<[u8; 2]>,
    solitary: bool,
}

impl SpawnGroup {
    fn spider_effect(
        &mut self,
        roll: impl FnOnce() -> Option<crate::effects::Kind>,
    ) -> Option<crate::effects::Kind> {
        *self.spider.get_or_insert_with(roll)
    }
}

#[test]
fn spider_group_shares_the_first_roll_including_no_effect() {
    for result in [None, Some(crate::effects::Kind::Strength)] {
        let mut pack = SpawnGroup::default();
        assert_eq!(pack.spider_effect(|| result), result);
        assert_eq!(
            pack.spider_effect(|| panic!("rerolled pack effect")),
            result
        );
    }
}

// Count NATURAL and CHUNK_GEN within ChunkTickConstants.PLAYER_SPAWN_TRACK_RANGE.
// Paper's default is per-player spawning, with countAllMobsForSpawning=false.
const CAP_RADIUS: i32 = 8;

struct Cap {
    center: ChunkPos,
    tick_radius: u8,
    remaining: [usize; CATEGORIES.len()],
}

impl Cap {
    fn debit(&mut self, category: Category, cell: ChunkPos, count: usize) {
        if self.counts(cell) {
            let left = &mut self.remaining[category as usize];
            *left = left.saturating_sub(count);
        }
    }

    fn counts(&self, cell: ChunkPos) -> bool {
        self.center.x.abs_diff(cell.x) <= CAP_RADIUS as u32
            && self.center.z.abs_diff(cell.z) <= CAP_RADIUS as u32
    }

    // NaturalSpawner uses TICK_VIEW_DISTANCE when consulting the cap,
    // but ChunkMap counts existing mobs in the larger fixed SPAWN_RANGE.
    fn ticking(&self, cell: ChunkPos) -> bool {
        self.center
            .x
            .abs_diff(cell.x)
            .max(self.center.z.abs_diff(cell.z))
            <= u32::from(self.tick_radius)
    }
}

fn natural_spawn_map(
    players: impl Iterator<Item = (i32, ChunkPos, u8)>,
    range: i8,
    mut decide: impl FnMut(i32, i32) -> Option<i32>,
) -> NatureSpawnChunkMap {
    let mut map = NatureSpawnChunkMap::default();
    for (id, center, view) in players {
        if let Some(radius) = decide(id, default_spawn_radius(range, view)) {
            map.add_player(
                center,
                false,
                Some(SpawnRadiusEvent { radius, cancelled: false }),
            );
        }
    }
    map.build();
    map
}

#[test]
fn natural_spawn_map_uses_each_players_cancellation_and_edited_radius() {
    let mut seen = Vec::new();
    let cancelled = ChunkPos::new(-20, 0);
    let shrunk = ChunkPos::new(0, 0);
    let expanded = ChunkPos::new(20, 0);
    let negative = ChunkPos::new(40, 0);
    let map = natural_spawn_map(
        [(1, cancelled, 4), (2, shrunk, 6), (3, expanded, 2), (4, negative, 10)]
            .into_iter(),
        7,
        |id, radius| {
            seen.push((id, radius));
            match id {
                1 => None,
                2 => Some(1),
                3 => Some(12),
                _ => Some(-1),
            }
        },
    );
    assert_eq!(seen, [(1, 4), (2, 6), (3, 2), (4, 7)]);
    assert!(!map.contains(cancelled));
    assert!(!map.contains(negative));
    assert!(map.contains(ChunkPos::new(1, 0)));
    assert!(!map.contains(ChunkPos::new(1, 1)));
    assert!(map.contains(ChunkPos::new(28, 0)));
    assert!(!map.contains(ChunkPos::new(29, 0)));
}

fn count_column(caps: &[Cap], key: ChunkPos, accessible: impl FnOnce() -> bool) -> bool {
    caps.iter().any(|cap| cap.counts(key)) && accessible()
}

#[test]
fn caps_count_the_same_residents_across_an_owner_seam() {
    let mut caps = [
        Cap {
            center: ChunkPos::new(7, 0),
            tick_radius: 8,
            remaining: [3; CATEGORIES.len()],
        },
        Cap {
            center: ChunkPos::new(8, 0),
            tick_radius: 8,
            remaining: [3; CATEGORIES.len()],
        },
    ];
    let west = ChunkPos::new(7, 0);
    let east = ChunkPos::new(8, 0);
    let dormant = ChunkPos::new(9, 0);
    for key in [west, east, dormant] {
        if count_column(&caps, key, || key != dormant) {
            for cap in &mut caps {
                cap.debit(Category::Monster, key, 1);
            }
        }
    }
    assert!(
        caps.iter()
            .all(|cap| cap.remaining[Category::Monster as usize] == 1)
    );
    for cap in &mut caps {
        cap.debit(Category::Monster, east, 1);
    }
    assert!(
        caps.iter()
            .all(|cap| cap.remaining[Category::Monster as usize] == 0)
    );
}

struct Pass<'a> {
    sim: &'a Simulation,
    players: Vec<Target>,
    terrain: Terrain,
    light: point_light::Light,
    habitat: Habitat,
    bodies: Vec<CollisionBox>,
    charges: Vec<Charge>,
}

impl Simulation {
    pub(in crate::play::world) fn owner_light(&self) -> point_light::Light {
        let holders = self
            .gateway_world
            .get()
            .and_then(Weak::upgrade)
            .map(|world| world.index.clone());
        point_light::Light::for_level(holders, self.dimension.skylight())
    }

    fn natural_spawn_limits(
        &self,
        rules: &crate::gamerules::GameRules,
        redstone_time: i64,
    ) -> [usize; CATEGORIES.len()] {
        if !self.natural_spawning || !rules.spawn_mobs {
            return [0; CATEGORIES.len()];
        }
        let world = self.gateway_world.get().and_then(Weak::upgrade);
        let settings = world.as_ref().map(|world| world.runtime_settings.read().unwrap());
        let monsters = settings.as_ref().is_none_or(|state| state.monsters);
        let animals = settings.as_ref().is_none_or(|state| state.animals);
        let mut limits = [0; CATEGORIES.len()];
        // ServerChunkCache uses the owner redstone clock independently of daylight.
        for category in CATEGORIES {
            let active = match category {
                Category::Monster => {
                    monsters && rules.spawn_monsters && self.difficulty() != Difficulty::Peaceful
                }
                Category::Creature => animals && self.dimension != BuiltinDimension::End,
                _ => animals && self.dimension == BuiltinDimension::Overworld,
            };
            if active {
                let i = category as usize;
                limits[i] = self.spawn_limits.due(i, redstone_time);
            }
        }
        limits
    }

    pub(in crate::play::world) fn tick_natural_spawns(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        redstone_time: i64,
        random: &mut Option<farming::FastRandom>,
    ) -> io::Result<()> {
        let rules = self.clock.rules();
        if !self.natural_spawning || !rules.spawn_mobs {
            return Ok(());
        }
        let world = self.gateway_world.get().and_then(Weak::upgrade);
        if world.as_ref().is_some_and(|world| {
            let settings = world.runtime_settings.read().unwrap();
            !settings.animals
                && (!settings.monsters
                    || !rules.spawn_monsters
                    || self.difficulty() == Difficulty::Peaceful)
        }) {
            return Ok(());
        }
        let limits = self.natural_spawn_limits(&rules, redstone_time);
        let thunder = self.thundering();
        let spawning = limits.iter().any(|&n| n != 0);
        let handler = world
            .as_ref()
            .and_then(|world| world.paper_events.natural_spawn.as_ref());
        if !spawning && !thunder && handler.is_none() {
            return Ok(());
        }
        let (players, radii) = self.players.spawn_targets();
        if players.is_empty() {
            return Ok(());
        }
        let mut caps: Vec<_> = players
            .iter()
            .zip(&radii)
            .map(|(p, &[_, _, tick_radius, _])| {
                let [x, _, z] = p.pos.map(|n| n.floor() as i32);
                let center = ChunkPos::new(x >> 4, z >> 4);
                Cap {
                    center,
                    tick_radius,
                    remaining: limits,
                }
            })
            .collect();
        // Only this region's players contribute to its spawning chunk map.
        // Neighboring players still contribute to distance checks and mob caps.
        let spawn_map = natural_spawn_map(
            players
                .iter()
                .zip(&caps)
                .zip(radii)
                .filter_map(|((player, cap), [view, ..])| {
                    self.players.owns_entity(player.id).then_some((player.id, cap.center, view))
                }),
            self.mob_spawn_range,
            |id, radius| match handler {
                Some(event) => event(
                    crate::play::GameplayActor { world: self.dimension, id },
                    radius,
                ),
                None => Some(radius),
            },
        );
        // ServerChunkCache.tickSpawningChunk runs thunder before the
        // monster cap and border checks, in Peaceful difficulty as well.
        if thunder {
            self.tick_thunder(chunks, live, &players, &spawn_map)?;
        }
        if !spawning {
            return Ok(());
        }
        // Adjacent owners share these per-player limits. Keep the cap snapshot
        // and the spawns it authorizes in one pass across the dimension.
        let Ok(_pass) = self.natural_spawn_pass.try_lock() else {
            return Ok(());
        };
        let border = self.border.at(self.clock.game_time());
        let half = border.size * 0.5;
        // WorldBorder.isWithinBounds(ChunkPos) checks both opposite corners.
        let inside = |center: f64, n: i32| {
            let min = f64::from(n << 4);
            min >= center - half && min + 15. < center + half
        };
        let mut ticking: Vec<_> = chunks
            .entity_ticking_keys()
            .iter()
            .filter_map(|&key| {
                let loaded = chunks.get(&key)?;
                if !spawn_map.contains(key)
                    || !live.owns(key)
                    || !loaded.editable
                    || loaded.copied
                    || loaded.writing.strong_count() != 0
                    || !inside(border.center_x, key.x)
                    || !inside(border.center_z, key.z)
                {
                    return None;
                }
                let state = live.tick_readiness(key)?;
                (state.status == FullChunkStatus::EntityTicking)
                    .then_some((state.tick_activation, key))
            })
            .collect();
        // The owner exposes activation IDs for ordering the visible holders.
        ticking.sort_unstable();
        if ticking.is_empty() {
            return Ok(());
        }
        // A cap can straddle owners. Probe the fixed tracking squares directly
        // and deduplicate overlapping players before acquiring the index lock.
        caps.retain(|cap| ticking.iter().any(|&(_, key)| cap.ticking(key)));
        if caps.is_empty() {
            return Ok(());
        }
        let halo = spawn_halo(&ticking);
        let mut columns = halo.clone();
        for cap in &caps {
            for dx in -CAP_RADIUS..=CAP_RADIUS {
                for dz in -CAP_RADIUS..=CAP_RADIUS {
                    columns.insert(ChunkPos::new(cap.center.x + dx, cap.center.z + dz));
                }
            }
        }
        let nether = self.dimension == BuiltinDimension::Nether;
        let groups = {
            let state = self.state.lock().unwrap();
            if let Some(charges) = &state.charge_columns {
                columns.extend(
                    charges
                        .iter()
                        .filter(|key| chunks.contains_key(key))
                        .copied(),
                );
            }
            columns
                .into_iter()
                .filter_map(|pos| {
                    let group = state.by_chunk.get(&pos)?;
                    Some((pos, group.clone()))
                })
                .collect::<Vec<_>>()
        };
        let groups: Vec<_> = groups
            .into_iter()
            .filter_map(|(pos, group)| {
                let count = count_column(&caps, pos, || {
                    live.tick_readiness(pos)
                        .is_some_and(|ready| ready.status != FullChunkStatus::Inaccessible)
                });
                (count || halo.contains(&pos) || nether && chunks.contains_key(&pos))
                    .then_some((count, pos, group))
            })
            .collect();
        for (count, mob) in groups
            .iter()
            .flat_map(|(count, _, g)| g.iter().map(|mob| (*count, mob)))
        {
            if count && let Some(category) = population_category(mob) {
                for cap in &mut caps {
                    cap.debit(category, mob.pose.chunk(), 1);
                }
            }
        }
        if caps.iter().all(|p| p.remaining == [0; CATEGORIES.len()]) {
            return Ok(());
        }
        let mut bodies: Vec<_> = players.iter().map(|p| p.body).collect();
        bodies.extend(
            groups
                .iter()
                .filter(|(_, key, _)| halo.contains(key))
                .flat_map(|(_, _, group)| group.iter())
                .filter(|mob| mob.health > 0.)
                .map(|mob| mob.body(mob.pose.pos)),
        );
        {
            let boats = self.boats.lock().unwrap();
            for key in &halo {
                if let Some(group) = boats.get(key) {
                    bodies.extend(group.iter().map(Boat::body));
                }
            }
        }
        // Nether potential has no distance cutoff. Keep its biome samples
        // independent of the much smaller collision search.
        let charged = || {
            groups
                .iter()
                .filter(|(_, key, _)| nether && chunks.contains_key(key))
                .flat_map(|(_, _, group)| group.iter())
                .filter(|mob| Charge::applies(mob.kind) && population_category(mob).is_some())
        };
        let charge_columns = charged().flat_map(|mob| {
            let [x, _, z] = self
                .biomes
                .zoomed_cell(mob.pose.pos.map(|n| n.floor() as i32));
            [mob.pose.chunk(), ChunkPos::new(x >> 4, z >> 4)]
        });
        let terrain = spawn_terrain(chunks, &halo, charge_columns);
        let charges = charged()
            .filter_map(|mob| {
                let point = mob.pose.pos.map(|n| n.floor() as i32);
                Charge::at(self, &terrain, mob.kind, point)
            })
            .collect();
        let mut pass = Pass {
            sim: self,
            players,
            terrain,
            light: self.owner_light(),
            habitat: Habitat::new(self),
            bodies,
            charges,
        };
        if random.is_none() {
            *random = Some(farming::FastRandom::new(
                getrandom::u64().map_err(io::Error::other)? as i64,
            ));
        }
        let rng = random.as_mut().unwrap();
        for (_, key) in ticking {
            // NaturalSpawner.spawnForChunk visits categories in enum order.
            for category in CATEGORIES {
                if limits[category as usize] == 0 {
                    continue;
                }
                let allowance = caps
                    .iter()
                    .filter(|cap| cap.ticking(key))
                    .map(|cap| cap.remaining[category as usize])
                    .min()
                    .unwrap_or(0);
                if allowance == 0 {
                    continue;
                }
                let added = pass.spawn_chunk(
                    category,
                    key,
                    &chunks[&key].spawn_bounds,
                    rng,
                    allowance.min(if category == Category::WaterAmbient {
                        8
                    } else {
                        4
                    }),
                )?;
                if added != 0 {
                    for cap in &mut caps {
                        cap.debit(category, key, added);
                    }
                }
            }
        }
        Ok(())
    }
}

// LevelChunk.getHeight(WORLD_SURFACE) + 1. Block edits invalidate the
// saved map. Skip empty sections when scanning a modified or void column.
pub(super) fn surface(chunk: &ChunkData, sim: &Simulation, x: i32, z: i32) -> io::Result<i32> {
    let _trace = crate::scheduler::trace::span("surface");
    let range = sim.dimension.build_range();
    if let Some(top) = chunk
        .heightmap("WORLD_SURFACE", x, z, range.len() as u32)
        .map_err(io::Error::other)?
    {
        return Ok(top);
    }
    for layer in sim.dimension.section_range().rev() {
        let Some(section) = chunk.section(layer) else {
            continue;
        };
        if section
            .block_palette()
            .is_none_or(|palette| matches!(palette,[only] if *only.name()=="minecraft:air"))
        {
            continue;
        }
        for y in (layer * 16..layer * 16 + 16).rev() {
            if let Some(state) = section.block(x, y, z)
                && *state.name() != "minecraft:air"
                && sim
                    .registry
                    .chunk_metadata(state)
                    .is_some_and(|meta| !meta.is_air)
            {
                return Ok(y + 1);
            }
        }
    }
    Ok(range.start)
}

// NaturalSpawner.getRandomSpawnMobAt rolls before looking up the table.
// Later placements in the same group only check table membership.
fn suppress_group(
    category: Category,
    selected: bool,
    reduced: impl FnOnce() -> bool,
    rng: &mut impl RandomSource,
) -> bool {
    !selected && category == Category::WaterAmbient && reduced() && rng.next_float() < 0.98
}

#[test]
fn reduced_river_spawns_roll_once_before_weight_and_count() -> io::Result<()> {
    use crate::random::XoroshiroRandomSource;

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let biomes = exposure::Biomes::load(&registry, 0)?;
    for name in ["minecraft:river", "minecraft:frozen_river", "minecraft:ocean"] {
        let reduced = || biomes.reduced_water_ambient.iter().any(|id| *id == name);
        assert_eq!(reduced(), name != "minecraft:ocean");
        let mut rng = XoroshiroRandomSource::new(166);
        let mut expected = rng.clone();
        for category in [Category::WaterCreature, Category::Monster] {
            assert!(!suppress_group(category, false, reduced, &mut rng));
        }
        assert!(!suppress_group(Category::WaterAmbient, true, reduced, &mut rng));
        let mut accepted = 0;
        for _ in 0..1024 {
            let reject = reduced() && expected.next_float() < 0.98;
            assert_eq!(suppress_group(Category::WaterAmbient, false, reduced, &mut rng), reject);
            if !reject {
                accepted += 1;
                let (group, size) = tables::water_ambient(name).choose(&mut rng).unwrap();
                if reduced() {
                    expected.next_bounded(5);
                    assert_eq!(group.kind, Some(Kind::Salmon));
                    assert_eq!(size, expected.next_int_inclusive(1, 5));
                } else {
                    tables::water_ambient(name).choose(&mut expected).unwrap();
                }
            }
            assert_eq!(rng.next_long(), expected.next_long());
        }
        assert!(accepted > 0 && (accepted < 1024) == reduced());
    }
    Ok(())
}

impl Pass<'_> {
    fn spawn_chunk(
        &mut self,
        category: Category,
        key: ChunkPos,
        structures: &[Arc<SpawnBounds>],
        rng: &mut impl RandomSource,
        limit: usize,
    ) -> io::Result<usize> {
        let chunk = self.terrain[&key].clone();
        let [x0, z0] = [key.x << 4, key.z << 4];
        let x = x0 + rng.next_bounded(16);
        let z = z0 + rng.next_bounded(16);
        let min = self.sim.dimension.build_range().start;
        let y = rng.next_int_inclusive(min, surface(&chunk, self.sim, x, z)?);
        if y <= min
            || chunk
                .block(x, y, z)
                .and_then(|s| self.sim.registry.chunk_metadata(s))
                .is_some_and(|m| m.redstone_conductor)
        {
            return Ok(0);
        }
        let mut added = 0;
        for _ in 0..3 {
            let mut attempts = (rng.next_float() * 4.).ceil() as i32;
            let mut selected = None;
            let mut data = SpawnGroup::default();
            let mut index = 0;
            while index < attempts {
                index += 1;
                // Canvas replaces the triangular walk with one packed draw
                // per trial. Both offsets stay relative to the initial column.
                let pair = rng.next_long() as u64;
                let offset = |bits: u64| (((bits & 0xffff) * 11) >> 16) as i32 - 5;
                let px = (x + offset(pair)).clamp(x0, x0 + 15);
                let pz = (z + offset(pair >> 32)).clamp(z0, z0 + 15);
                let pos = [f64::from(px) + 0.5, f64::from(y), f64::from(pz) + 0.5];
                let Some(distance) = nearest(&self.players, pos) else {
                    continue;
                };
                if distance <= 24. * 24. || self.habitat.near_spawn(pos) {
                    continue;
                }
                let point = [px, y, pz];
                if suppress_group(
                    category,
                    selected.is_some(),
                    || {
                        habitat::biome(self.sim, &self.terrain, point)
                            .is_some_and(|name| self.sim.biomes.reduced_water_ambient.contains(name))
                    },
                    rng,
                ) {
                    break;
                }
                let Some(table) = self.table(category, &chunk, structures, point) else {
                    if selected.is_none() {
                        break;
                    }
                    continue;
                };
                let group = if let Some(group) = selected {
                    if !table.contains(group) {
                        continue;
                    }
                    group
                } else {
                    let Some((group, count)) = table.choose(rng) else {
                        break;
                    };
                    selected = Some(group);
                    attempts = count;
                    group
                };
                let Some(kind) = group.kind else {
                    continue;
                };
                // EntityType.Builder enables canSpawnFarFromPlayer for
                // CREATURE, and Animal.removeWhenFarAway returns false.
                let far = if kind.fish() { 64. } else { 128. };
                if (category == Category::Creature || distance <= far * far)
                    && self.try_spawn(kind, &chunk, point, pos, rng, &mut data, structures)?
                {
                    added += 1;
                    if added >= limit || kind == Kind::Ghast || (kind == Kind::Salmon && added >= 5)
                    {
                        return Ok(added);
                    }
                    if data.solitary {
                        break;
                    }
                }
            }
        }
        Ok(added)
    }

    fn try_spawn(
        &mut self,
        kind: Kind,
        chunk: &Arc<ChunkData>,
        point: [i32; 3],
        pos: [f64; 3],
        rng: &mut impl RandomSource,
        data: &mut SpawnGroup,
        structures: &[Arc<SpawnBounds>],
    ) -> io::Result<bool> {
        let _trace = crate::scheduler::trace::span("attempt");
        let species = kind.id().trim_start_matches("minecraft:");
        if !kind.guardian()
            && !kind.aquatic()
            && !matches!(kind, Kind::Strider | Kind::Drowned)
            && !population::valid_ground(chunk, &self.sim.registry, species, point)?
        {
            return Ok(false);
        }
        if !self.allows(kind, point, rng)? {
            return Ok(false);
        }
        let registry = &*self.sim.registry;
        let spawn = match kind {
            Kind::MagmaCube(_) => Kind::MagmaCube(4),
            Kind::Slime(_) => Kind::Slime(4),
            _ => kind,
        };
        let body = kind.body(pos);
        let mut view = Blocks {
            registry,
            block: |x, y, z| {
                let cell = self.terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
                registry.block_id(cell.block(x, y, z)?)
            },
        };
        if !view.obstacles(spawn.body(pos))?.is_empty() {
            return Ok(false);
        }
        let charged = Charge::at(self.sim, &self.terrain, kind, point);
        if charged
            .as_ref()
            .is_some_and(|cost| cost.exceeds(&self.charges))
        {
            return Ok(false);
        }
        let pose = EntityPose {
            pos,
            rotation: [rng.next_float() * 360., 0.],
            ..Default::default()
        };
        // Mob.checkSpawnObstruction tests the entire pre-finalization
        // body for liquid. A spider can straddle several columns.
        let [x0, y0, z0] = body.min.map(|n| n.floor() as i32);
        let [x1, y1, z1] = body.max.map(|n| n.ceil() as i32);
        for x in x0..x1 {
            for z in z0..z1 {
                if !self.terrain.contains_key(&ChunkPos::new(x >> 4, z >> 4)) {
                    return Ok(false);
                }
                for y in y0..y1 {
                    if !kind.guardian()
                        && !kind.aquatic()
                        && !matches!(kind, Kind::Strider | Kind::Drowned)
                        && view.at([x, y, z])?.is_some_and(|(_, m)| m.has_fluid)
                    {
                        return Ok(false);
                    }
                }
            }
        }
        if self
            .bodies
            .iter()
            .any(|other| body.intersects_entity(other))
        {
            return Ok(false);
        }
        let room_for_camel = if kind == Kind::Husk {
            let [x, y, z] = point.map(f64::from);
            let camel = Kind::CamelHusk.body([x + 0.5, y, z + 0.5]);
            boats::loaded(&self.terrain, camel)
                && view.obstacles(camel)?.is_empty()
                && !self
                    .bodies
                    .iter()
                    .any(|other| camel.intersects_entity(other))
        } else {
            false
        };
        // AbstractCubeMob.setSpawnSize uses level.random, independent of
        // the regional NaturalSpawner draws.
        let kind = if kind.cube_size().is_some() {
            farming::precipitation::with_level_random(|level| {
                Ok(if matches!(kind, Kind::MagmaCube(_)) {
                    self.sim.finalize_magma_cube(level)
                } else {
                    self.sim.finalize_slime(level)
                })
            })?
        } else {
            kind
        };
        let mut mob = self.sim.spawn_at(kind, pose, false)?;
        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
        mob.brain.cannot_join_raid = kind == Kind::Witch;
        if kind == Kind::Spider {
            mob.brain.spider_effect = data.spider_effect(|| {
                let difficulty = self.sim.difficulty();
                let mut random = mob.brain.rng();
                let effect = targeting::spider_effect(
                    difficulty,
                    self.sim.clock.effective_difficulty(difficulty),
                    &mut random,
                );
                mob.brain.random = random.state().seed;
                effect
            });
        }
        let group = &mut data.age;
        if kind.schooling() {
            mob.fish.leader = data.leader;
            if kind == Kind::TropicalFish {
                if let Some(variant) = data.tropical {
                    mob.fish.tropical = variant;
                    mob.fish.rare = false;
                } else {
                    // TropicalFish.finalizeSpawn draws this first variant
                    // from the level, independently of the placement walk.
                    farming::precipitation::with_level_random(|level| {
                        mob.fish.initialize(kind, level);
                        Ok(())
                    })?;
                    data.solitary = mob.fish.rare;
                    if !data.solitary {
                        data.tropical = Some(mob.fish.tropical);
                    }
                }
            }
        }
        if kind == Kind::ZombieVillager {
            let Some(name) = habitat::biome(self.sim, &self.terrain, point) else {
                return Ok(false);
            };
            mob.villager.biome = crate::mobs::Villager::for_biome(&name.to_string_lossy());
        }
        // The group's first finalized zombie determines the age of every
        // member. Animal groups only test whether group data already exists.
        if kind.finalize_equipment() {
            farming::precipitation::with_level_random(|level| {
                self.sim
                    .equip(&mut mob, level, (*group).map(|baby| baby != 0));
                Ok(())
            })?;
            *group = Some(u8::from(mob.baby_zombie));
        }
        if kind.nether() {
            farming::precipitation::with_level_random(|level| mob.finalize_nether(false, level))?;
        } else if kind.horse_family() {
            *group = Some(farming::precipitation::with_level_random(|level| {
                Ok(mob.roll_horse(level, *group))
            })?);
        } else if kind.wild_group() {
            let Some(name) = habitat::biome(self.sim, &self.terrain, point) else {
                return Ok(false);
            };
            *group = Some(farming::precipitation::with_level_random(|level| {
                Ok(mob.finalize_wild(&name.to_string_lossy(), *group, level))
            })?);
        } else if kind == Kind::Parrot {
            farming::precipitation::with_level_random(|level| {
                mob.finalize_parrot(level);
                Ok(())
            })?;
        } else if kind == Kind::Cat {
            farming::precipitation::with_level_random(|level| {
                let hut = structures.iter().any(|bounds| {
                    bounds.kind == SpawnStructure::SwampHut && bounds.contains(point, false)
                });
                self.sim.finalize_cat(&mut mob, hut, level);
                Ok(())
            })?;
        } else if kind == Kind::Wolf {
            let Some(name) = habitat::biome(self.sim, &self.terrain, point) else {
                return Ok(false);
            };
            *group = Some(farming::precipitation::with_level_random(|level| {
                Ok(mob.wolf.finalize(level, &name.to_string_lossy(), *group))
            })?);
        } else if kind == Kind::Axolotl {
            // The first two are adults. Every successive axolotl is a
            // juvenile, drawn from the same two common colors.
            mob.fish.axolotl = farming::precipitation::with_level_random(|level| {
                let variants = data
                    .axolotls
                    .get_or_insert_with(|| crate::mobs::Fish::axolotl_group(level));
                Ok(variants[level.next_bounded(2) as usize])
            })?;
            let size = group.unwrap_or(0);
            if size >= 2 {
                mob.age = -24_000;
            }
            *group = Some(size + 1);
        } else if kind.farm_animal() || kind.ageable_water() {
            self.finalize_animal(&mut mob, point, group.is_none())?;
            // finalizeSpawn advances group data even on insertion veto.
            *group = Some(0);
        }
        // Husk.finalizeSpawn rolls only on a natural spawn with room for
        // the mount. The secondary creatures do not increase the pack count.
        let mut camel = None;
        let mut parched = None;
        if kind == Kind::Husk
            && farming::precipitation::with_level_random(|level| {
                level.next_float(); // Husk's second canPickUpLoot draw
                Ok(room_for_camel && level.next_float() < 0.1)
            })?
        {
            mob.jockey_spear();
            let mut mount = self.sim.spawn(Kind::CamelHusk, pos, false)?;
            mount.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
            mount.camel.stand_at(self.sim.clock.game_time());
            mount.camel.animation_time = self.sim.clock.game_time();
            if mount.mount_jockey(&mut mob)
                && self
                    .sim
                    .approve_creature(&mount, events::CreatureSpawnReason::Default, || {
                        chunk.clone()
                    })
            {
                camel = Some(mount);
            } else {
                mob.brain.mob_mount = None;
                mob.pose = pose;
            }
            let mut archer = self.sim.spawn_at(Kind::Parched, pose, false)?;
            archer.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
            farming::precipitation::with_level_random(|level| {
                self.sim.equip(&mut archer, level, None);
                Ok(())
            })?;
            if let Some(mount) = &mut camel {
                mount.mount_jockey(&mut archer);
            }
            if self
                .sim
                .approve_creature(&archer, events::CreatureSpawnReason::Default, || {
                    chunk.clone()
                })
            {
                parched = Some(archer);
            } else if let Some(mount) = &mut camel {
                mount.camel.rear_mob = None;
            }
        }
        let approved = if kind.cube_size().is_some() {
            self.sim
                .approve_slime(&mob, crate::play::SlimeSpawnReason::Natural, || {
                    chunk.clone()
                })
        } else {
            self.sim
                .approve_creature(&mob, events::CreatureSpawnReason::Natural, || chunk.clone())
        };
        if camel.is_some() || parched.is_some() {
            if let Some(mount) = &mut camel {
                if !approved {
                    mount.set_mob_passenger(None);
                    mount.camel.rear_mob = None;
                    if let Some(rider) = &mut parched {
                        rider.brain.mob_mount = None;
                        mount.mount_jockey(rider);
                    }
                }
                self.bodies.push(mount.body(pos));
            }
            if approved {
                self.bodies.push(mob.body(mob.pose.pos));
            }
            if let Some(rider) = &parched {
                self.bodies.push(rider.body(rider.pose.pos));
            }
            if approved && let Some(charge) = charged {
                self.charges.push(charge);
            }
            let _save = self.sim.rewards.read().unwrap();
            let mut state = self.sim.state.lock().unwrap();
            if let Some(mount) = camel {
                state.insert(mount);
            }
            if let Some(rider) = parched {
                state.insert(rider);
            }
            if approved {
                state.insert(mob);
            }
            return Ok(approved);
        }
        if !approved {
            return Ok(false);
        }
        if kind.schooling() {
            data.leader.get_or_insert(mob.id);
        }
        self.bodies.push(mob.body(pos));
        if let Some(body) = farming::precipitation::with_level_random(|level| {
            self.sim.insert_spawn(mob, || chunk.clone(), level)
        })? {
            self.bodies.push(body);
        }
        if let Some(charge) = charged {
            self.charges.push(charge);
        }
        Ok(true)
    }
}

#[test]
fn command_and_spawner_hostiles_despawn_without_counting_toward_caps() -> io::Result<()> {
    super::wool::with_farm_simulation(|sim| {
        let mut mob = sim.spawn(Kind::Zombie, [8., 64., 8.], false)?;
        let mut player = Target {
            id: 1,
            pos: [137., 64., 8.],
            vulnerable: true,
            lures: 0,
            tempt_range: 0.,
            eye: 65.,
            body: mob.body([137., 64., 8.]),
        };
        let check = |m: &mut Mob, p| despawn(m, &[p], &Terrain::new(), sim, &sim.climate());
        for kind in [Kind::Zombie, Kind::Skeleton] {
            for spawner in [true, false] {
                mob.kind = kind;
                mob.from_spawner = spawner;
                assert!(population_category(&mob).is_none());
                assert!(check(&mut mob, player)?);
                mob.persistent = true;
                assert!(!check(&mut mob, player)?);
                mob.persistent = false;
                mob.brain.mob_mount = Some(2);
                assert!(!check(&mut mob, player)?);
                mob.brain.mob_mount = None;
                mob.leash = Some(crate::mobs::Leash::new([1; 16], None));
                assert!(!check(&mut mob, player)?);
                mob.leash = None;
            }
        }
        for kind in [Kind::Wither, Kind::Warden, Kind::Shulker, Kind::Cow] {
            assert!(!check(&mut sim.spawn(kind, mob.pose.pos, false)?, player)?);
        }
        player.pos[0] = 136.;
        mob.brain.no_action_time = 600;
        assert!(!check(&mut mob, player)?);
        mob.brain.no_action_time = 601;
        mob.brain.random = (0..100000)
            .find(|&seed| {
                let mut probe = mob.clone();
                probe.brain.random = seed;
                probe.brain.rng().next_bounded(800) == 0
            })
            .unwrap();
        assert!(check(&mut mob, player)?);
        Ok(())
    })
}

#[test]
fn dedicated_superflat_runs_natural_spawning_without_original_population() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let generator = crate::generation::Generator::load(
        registry.clone(),
        crate::climate::BiomePreset::Overworld,
        0,
    )?
    .request_superflat(&Default::default());
    let (mut world, executor) =
        World::dedicated_terrain(root.path(), &settings, generator, &registry, false)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        Roster::default().entities(),
        &settings,
        true,
    )?;
    let sim = world.mobs.get().unwrap();
    assert!(world.flat());
    assert!(!sim.populate);
    let mut rules = sim.clock.rules();
    let limits = sim.natural_spawn_limits(&rules, 0);
    for category in [
        Category::Monster,
        Category::Creature,
        Category::WaterAmbient,
    ] {
        assert!(limits[category as usize] > 0);
    }
    rules.spawn_monsters = false;
    let limits = sim.natural_spawn_limits(&rules, 0);
    assert_eq!(limits[Category::Monster as usize], 0);
    assert!(limits[Category::Creature as usize] > 0);
    rules.spawn_mobs = false;
    assert_eq!(sim.natural_spawn_limits(&rules, 0), [0; CATEGORIES.len()]);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn miscellaneous_residents_and_natural_jockey_passengers_leave_caps_available() -> io::Result<()> {
    use crate::mobs::SpawnOrigin::{ChunkGen, Natural};

    let mut villager = Mob::new(1, Kind::Villager, EntityPose::default(), false)?;
    villager.spawn_origin = Some(ChunkGen);
    assert!(!villager.persistent);
    assert!(population_category(&villager).is_none());

    let mut camel = Mob::new(2, Kind::CamelHusk, EntityPose::default(), false)?;
    let mut husk = Mob::new(3, Kind::Husk, EntityPose::default(), false)?;
    let mut parched = Mob::new(4, Kind::Parched, EntityPose::default(), false)?;
    for mob in [&mut camel, &mut husk, &mut parched] {
        mob.spawn_origin = Some(Natural);
        assert!(population_category(mob) == Some(Category::Monster));
    }
    assert!(camel.mount_jockey(&mut husk));
    assert!(camel.mount_jockey(&mut parched));
    assert!(population_category(&camel) == Some(Category::Monster));
    assert!(population_category(&husk).is_none());
    assert!(population_category(&parched).is_none());

    husk.brain.mob_mount = None;
    assert!(population_category(&husk) == Some(Category::Monster));
    husk.brain.cart = Some(5);
    assert!(population_category(&husk).is_none());
    Ok(())
}
