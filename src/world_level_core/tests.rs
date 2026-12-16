use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::ops::ControlFlow;

use crate::random::{LegacyRandomSource, RandomSource};
use serde_json::json;

use super::biome::*;
use super::blockscan::*;
use super::dimension::end::*;
use super::dimension::*;
use super::gamerules::*;
use super::material::*;
use super::validation::*;
use super::*;

#[test]
fn chunk_positions_match_canvas_packing_and_iteration() {
    for (x, z, packed, hash, distance) in [
        (1, -2, -8_589_934_591, 851_074_640, 2),
        (-33, 31, 137_438_953_439, 1_408_077_373, 33),
        (
            2_097_061,
            -2_097_061,
            -9_006_808_410_619_995,
            1_945_564_739,
            2_097_061,
        ),
    ] {
        let chunk = ChunkPos::new(x, z);
        assert_eq!(chunk.as_long(), packed);
        assert_eq!(ChunkPos::unpack(packed), chunk);
        assert_eq!(chunk.java_hash(), hash);
        assert_eq!(chunk.chessboard_distance(ChunkPos::ZERO), distance);
        assert!(chunk.is_valid());
    }
    let range: Vec<_> = ChunkPos::range_closed(ChunkPos::new(1, 1), ChunkPos::new(-1, 0))
        .map(|p| (p.x, p.z))
        .collect();
    assert_eq!(range, [(1, 1), (0, 1), (-1, 1), (1, 0), (0, 0), (-1, 0)]);
    assert_eq!(
        ChunkPos::from_coordinates(&[1, -2]),
        Some(ChunkPos::new(1, -2))
    );
    assert!(ChunkPos::from_coordinates(&[1, -2, 3]).is_none());
    assert_eq!(
        ChunkPos::from_wire_bytes([255, 255, 255, 254, 0, 0, 0, 1]),
        ChunkPos::new(1, -2)
    );

    assert_eq!(ChunkPos::ZERO.range_around(1).count(), 9);
    assert_eq!(ChunkPos::new(-1, -33).region(), ChunkPos::new(-1, -2));
    assert_eq!(ChunkPos::new(-1, -33).region_local(), ChunkPos::new(31, 31));
    assert_eq!(ChunkPos::containing([-17, 10, -1]), ChunkPos::new(-2, -1));
    assert_eq!(ChunkPos::new(-2, -1).middle_block(10), [-24, 10, -8]);
    let extreme = ChunkPos::new(i32::MIN, i32::MAX);
    assert_eq!(ChunkPos::unpack(extreme.as_long()), extreme);
    assert!(!extreme.is_valid());
    let packed_section = (i64::from(45) << 42) | (((-9_i64) & 0x3f_ffff) << 20) | 17;
    assert_eq!(
        ChunkPos::from_section_node(packed_section),
        ChunkPos::new(45, -9)
    );
}

#[test]
fn charges_caps_and_spawn_data() {
    let mut potential = PotentialCalculator::default();
    potential.add_charge([0; 3], 8.0);
    potential.add_charge([0, 0, 6], 4.0);
    potential.add_charge([0, 0, 2], 0.0);
    assert_eq!(potential.potential_energy_change([0, 0, 2], 2.0), 10.0);
    assert_eq!(
        potential.potential_energy_change([0; 3], 3.0),
        f64::INFINITY
    );
    assert_eq!(potential.potential_energy_change([0; 3], 0.0), 0.0);
    assert!(
        potential
            .potential_energy_change([i32::MIN, i32::MAX, 0], 1.0)
            .is_finite()
    );

    let lookups = Cell::new(0);
    let mut caps = LocalMobCapCalculator::new(|chunk: ChunkPos| {
        lookups.set(lookups.get() + 1);
        match chunk.x {
            0 => vec![1],
            1 => vec![1, 2],
            _ => vec![],
        }
    });
    for _ in 0..10 {
        caps.add_mob(ChunkPos::ZERO, MobCategory::Creature);
    }
    assert!(!caps.can_spawn(ChunkPos::ZERO, MobCategory::Creature));
    assert!(caps.can_spawn(ChunkPos::new(1, 0), MobCategory::Creature));
    assert!(!caps.can_spawn(ChunkPos::new(2, 0), MobCategory::Creature));
    assert_eq!(lookups.get(), 3);

    let mut settings = MobSpawnSettings::no_spawns();
    settings.add_spawn(
        MobCategory::Creature,
        2,
        SpawnerData::new("bad", MobCategory::Misc, "pig", 1..=2),
    );
    settings.add_spawn(
        MobCategory::Creature,
        3,
        SpawnerData::new("cow", MobCategory::Creature, "pig", 2..=4),
    );
    assert_eq!(
        settings
            .choose_spawn(MobCategory::Creature, |_| 1)
            .unwrap()
            .entity_type,
        "pig"
    );
    assert_eq!(
        settings
            .choose_spawn(MobCategory::Creature, |_| 2)
            .unwrap()
            .entity_type,
        "cow"
    );
    assert_eq!(settings.defined_categories().count(), 8);
    settings.dont_override(MobCategory::Monster);
    assert!(settings.mobs_in_category(MobCategory::Monster).is_none());

    let entity = json!({"id":"pig", "Health":20})
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(
        SpawnData::new(entity, None, None).entity_id(),
        Some("minecraft:pig")
    );
    assert!(CustomSpawnRules::new(0..=15, 0..=16).is_none());
}

#[test]
fn command_block_and_level_settings_round_trip() {
    let config = WorldDataConfiguration::parse(
        &json!({"DataPacks": {"Enabled":["custom"],"Disabled":["vanilla"]}}),
    );
    assert_eq!(config.data_packs.enabled, ["custom"]);
    assert_eq!(WorldDataConfiguration::parse(&config.save()), config);
    assert_eq!(
        WorldDataConfiguration::parse(
            &json!({"enabled_features":["redstone_experiments","unknown"]})
        )
        .enabled_features,
        ["minecraft:vanilla".into()].into()
    );
    assert_eq!(
        WorldDataConfiguration::parse(&json!({"enabled_features":["redstone_experiments"]}))
            .enabled_features,
        ["minecraft:redstone_experiments".into()].into()
    );
    let level = LevelSettings::parse(&json!({"LevelName":"Test", "GameType":1}), config.clone());
    assert!(level.allow_commands);
    let level = level
        .with_difficulty(Difficulty::Hard)
        .with_hardcore(true)
        .with_difficulty_lock(true);
    assert_eq!(LevelSettings::parse(&level.save(), config), level);

    let mut cmd = BaseCommandBlock::load(
        &json!({"SuccessCount":4, "LastExecution":713, "LastOutput":{"text":"test"}}),
    );
    assert_eq!(cmd.name(), json!("@"));
    assert_eq!(cmd.output(), json!({"text":"test"}));
    assert!(!cmd.perform_command());
    assert_eq!(cmd.success_count, 4);
    cmd.set_command("tellraw @a {}");
    let mut source = cmd.source(true, false);
    assert!(source.accepts_success());
    assert!(source.accepts_failure());
    assert!(!source.should_inform_admins());
    source.close();
    assert!(!source.accepts_failure());
    assert_eq!(BaseCommandBlock::load(&cmd.save()), cmd);
    assert_eq!(cmd.success_count, 0);

    let height = LevelHeight {
        min_y: -64,
        height: 384,
    };
    assert_eq!((height.max_y(), height.sections_count()), (319, 24));
    assert_eq!(height.section_index(-50), 0);
    let mut column = NoiseColumn::new(-64, vec![1, 2], 0);
    assert_eq!(*column.block(-63), 2);
    assert_eq!(*column.block(i32::MAX), 0);
    assert_eq!(column.set_block(-60, 4), Err(-60));
    column.set_block(-64, 4).unwrap();
    assert_eq!(*column.block(-64), 4);
}

#[test]
fn structure_references_resolve_valid_starts_and_pieces() {
    let mut manager = StructureManager::new(true);
    let origin = ChunkPos::ZERO;
    let neighbor = ChunkPos::new(1, 0);
    let piece = StructureBounds {
        min: [16, 0, 0],
        max: [19, 10, 10],
    };
    manager.set_start_for_structure(
        origin,
        "village",
        StructureStart {
            bounds: StructureBounds {
                min: [8, 0, 0],
                max: [25, 10, 10],
            },
            pieces: vec![piece],
            references: 0,
        },
    );
    assert!(manager.add_reference_for_structure(neighbor, "village", origin));
    assert!(!manager.add_reference_for_structure(neighbor, "village", origin));
    assert!(
        manager
            .structure_at([24, 1, 1], |key| key == "village")
            .is_some()
    );
    assert!(
        manager
            .structure_with_piece_at([24, 1, 1], |_| true)
            .is_none()
    );
    assert!(
        manager
            .structure_with_piece_at([19, 1, 1], |_| true)
            .is_some()
    );
    assert_eq!(
        manager.check_structure_presence(origin, "village", true, || false),
        StructureCheckResult::StartPresent
    );
    manager.add_reference(origin, "village");
    assert_eq!(
        manager.check_structure_presence(origin, "village", true, || true),
        StructureCheckResult::StartNotPresent
    );
    assert!(
        EmptyStructureManager::INSTANCE
            .starts_for_structure(origin, "village")
            .is_empty()
    );
}

#[derive(Default)]
struct CollisionWorld {
    states: BTreeMap<BlockPos, &'static str>,
    collision_loads: Cell<usize>,
}

impl CollisionGetter for CollisionWorld {
    type State = &'static str;
    type Chunk = ChunkPos;

    fn air_state(&self) -> Self::State {
        "minecraft:air"
    }

    fn chunk_for_collisions(&self, pos: ChunkPos) -> Option<Self::Chunk> {
        self.collision_loads.set(self.collision_loads.get() + 1);
        (pos.x == 0 && pos.z == 0).then_some(pos)
    }

    fn block_state(&self, _chunk: Self::Chunk, pos: BlockPos) -> Self::State {
        self.states.get(&pos).copied().unwrap_or("minecraft:air")
    }

    fn block_key<'a>(&self, state: &'a Self::State) -> &'a str {
        state
    }

    fn block_shape(
        &self,
        state: &Self::State,
        _: BlockPos,
        _: ClipBlock,
        _: CollisionContext,
    ) -> VoxelShape {
        match *state {
            "minecraft:stone" => vec![Aabb::UNIT],
            "minecraft:fence" => vec![Aabb::new([0.375, 0.0, 0.375], [0.625, 1.5, 0.625])],
            "minecraft:moving_piston" => vec![Aabb::new([0.0; 3], [1.0, 1.5, 1.5])],
            _ => vec![],
        }
    }

    fn has_large_collision_shape(&self, state: &Self::State) -> bool {
        *state == "minecraft:fence"
    }
    fn is_suffocating(&self, state: &Self::State, _: BlockPos) -> bool {
        *state == "minecraft:stone"
    }

    fn fluid_state(&self, state: &Self::State) -> FluidState {
        if *state == "minecraft:water" {
            Fluid::Water.default_state()
        } else {
            FluidState::EMPTY
        }
    }
}

#[test]
fn voxel_collision_filters_faces_edges_and_suffocation() {
    let mut world = CollisionWorld::default();
    world.states.extend([
        ([1, 1, 1], "minecraft:stone"),
        ([1, 0, 1], "minecraft:fence"),
        ([1, 0, 0], "minecraft:moving_piston"),
        ([0, 0, 0], "minecraft:moving_piston"),
    ]);
    let area = Aabb::new([1.4, 1.2, 1.4], [1.6, 1.3, 1.6]);
    let context = CollisionContext::default();
    let hits: Vec<_> = world
        .block_collisions(area, context)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(hits, [[1, 0, 0], [1, 0, 1], [1, 1, 1]]);
    world.states.remove(&[1, 0, 0]);
    assert_eq!(
        world
            .block_collisions(area, context)
            .map(|(pos, _)| pos)
            .collect::<Vec<_>>(),
        [[1, 0, 1], [1, 1, 1]]
    );
    assert!(world.collides_with_suffocating_block(area, context));
    assert_eq!(
        world.find_supporting_block(area, context, [1.5, 1.5, 1.5]),
        Some([1; 3])
    );
    assert!(world.no_collision(Aabb::new([8.0; 3], [8.1; 3]), context));
}

#[test]
fn clip_modes_find_fluid_and_loaded_block_hits() {
    let mut world = CollisionWorld::default();
    world.states.extend([
        ([1, 0, 0], "minecraft:water"),
        ([2, 0, 0], "minecraft:stone"),
    ]);
    let mut ray = ClipContext {
        from: [0.25, 0.5, 0.5],
        to: [2.75, 0.5, 0.5],
        block: ClipBlock::Collider,
        fluid: ClipFluid::Water,
        collision: CollisionContext::default(),
    };
    let hit = world.clip(ray);
    assert_eq!(
        world.clip(ClipContext {
            fluid: ClipFluid::Any,
            ..ray
        }),
        hit
    );
    assert_eq!(hit.location, [1.0, 0.5, 0.5]);
    assert_eq!(hit.direction, Direction::West);
    assert_eq!(hit.pos, [1, 0, 0]);
    ray.fluid = ClipFluid::None;
    assert_eq!(world.clip(ray).pos, [2, 0, 0]);
    ray.from[0] = 2.5;
    assert!(world.clip(ray).inside);
    ray.from[0] = -1.0;
    assert!(world.clip(ray).miss);
    let line = ClipBlockStateContext {
        from: [0.25, 0.5, 0.5],
        to: [2.75, 0.5, 0.5],
        is_target_block: |key: &&str| *key == "minecraft:stone",
    };
    assert!(!world.is_block_in_line(line).miss);
    assert!(!ClipFluid::SourceOnly.can_pick(Fluid::FlowingWater.default_state()));
}

#[test]
fn biome_zoom_matches_30000_canvas_samples() {
    let expected = [
        (
            0,
            8_794_265_229_978_523_055_i64,
            7_283_466_774_400_732_857_i64,
        ),
        (1, -6_467_378_160_175_308_932, 5_538_283_177_534_901_608),
        (-1, 6_759_447_113_877_070_610, 805_670_038_836_785_353),
        (
            i64::MIN,
            6_374_347_445_474_471_398,
            -2_500_193_661_534_858_604,
        ),
        (
            i64::MAX,
            7_179_146_226_492_139_882,
            -5_434_233_416_067_860_188,
        ),
        (
            948_934_072_957_930,
            -6_792_815_579_022_708_221,
            3_940_203_265_878_138_630,
        ),
    ];
    let mut random = LegacyRandomSource::new(840392);
    for (seed, zoom, checksum) in expected {
        let mut manager = BiomeManager::from_world_seed(|pos: BlockPos| pos, seed);
        assert_eq!(manager.zoom_seed(), zoom);
        let mut sum = 0_i64;
        for _ in 0..5000 {
            let pos = std::array::from_fn(|_| random.next_int());
            for coord in manager.get_biome(pos) {
                sum = sum.wrapping_mul(31).wrapping_add(i64::from(coord));
            }
        }
        assert_eq!(sum, checksum, "world seed {seed}");
    }
    assert_eq!(
        get_fiddled_distance(3279312, [-3, 6, 8], [-0.75, 0.25, 0.0]).to_bits(),
        0x3fde_2c30_70a3_d709
    );
}

#[test]
fn climate_boxes_match_the_full_canvas_export() {
    let points = OverworldBiomeBuilder::points();
    assert_eq!(points.len(), 7594);
    let mut records = String::new();
    for point in points {
        for axis in point.axes {
            write!(records, "{} {} ", axis.min, axis.max).unwrap();
        }
        writeln!(records, "{} {}", point.offset, point.biome).unwrap();
        assert!(keys::ALL.contains(&point.biome));
    }
    let digest: String = crate::crypto::sha256(records.as_bytes())
        .into_iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    assert_eq!(
        digest,
        "71698f812f900964a83b488012b7b625b77c4b787c591d7ca65a76c7821faa98"
    );
    assert_eq!(keys::ALL.len(), 67);
    assert_eq!(keys::ALL.into_iter().collect::<HashSet<_>>().len(), 67);
    assert!(keys::ALL.contains(&"minecraft:dappled_forest"));
    assert!(keys::ALL.contains(&"minecraft:sulfur_caves"));
}

#[test]
fn feature_sort_matches_canvas_order_and_reports_cycle_sources() {
    let sorted = FeatureSorter::build_features_per_step(
        &[
            vec![vec!['a', 'b'], vec!['c']],
            vec![vec!['d', 'b'], vec!['c', 'e']],
            vec![vec!['e'], vec!['a']],
        ],
        true,
    )
    .unwrap();
    assert_eq!(sorted[0].features(), ['e', 'd', 'a', 'b']);
    assert_eq!(sorted[1].features(), ['a', 'c', 'e']);
    assert_eq!(sorted[1].index_of(&'c'), Some(1));
    assert_eq!(sorted[0].index_of(&'c'), None);
    let cycle = [vec![vec!['a', 'b']], vec![vec!['b', 'a']], vec![vec!['c']]];
    assert_eq!(
        FeatureSorter::build_features_per_step(&cycle, true)
            .unwrap_err()
            .involved_sources,
        [0, 1]
    );
    assert_eq!(
        FeatureSorter::build_features_per_step(&cycle, false)
            .unwrap_err()
            .to_string(),
        "Feature order cycle found"
    );
    let steps = FeatureSorter::build_features_per_step(&[vec![vec!['a'], vec![]]], false).unwrap();
    assert_eq!(steps.len(), 2);
    assert!(steps[1].features().is_empty());
    assert!(FeatureSorter::build_features_per_step(&[vec![vec!['a', 'a']]], true).is_err());
}

#[test]
fn checkerboard_and_end_sources_follow_java_boundaries() {
    let mut checkerboard = CheckerboardColumnBiomeSource::new(vec!["a", "b", "c"], 2).unwrap();
    assert_eq!(checkerboard.noise_biome([-1, 317, 0]), "c");
    assert_eq!(checkerboard.noise_biome([16, -231, 15]), "b");
    let mut extreme = CheckerboardColumnBiomeSource::new(vec!["a", "b", "c"], 62).unwrap();
    assert_eq!(extreme.noise_biome([-1, 0, 0]), "c");
    assert!(CheckerboardColumnBiomeSource::<&str>::new(vec![], 2).is_none());

    let sampled = Cell::new(None);
    let value = Cell::new(0.25);
    let mut end = TheEndBiomeSource::vanilla(|pos| {
        sampled.set(Some(pos));
        value.get()
    });
    assert_eq!(end.noise_biome([256, 10, 0]), keys::THE_END);
    assert_eq!(sampled.get(), None);
    assert_eq!(end.noise_biome([-257, 10, 0]), keys::END_MIDLANDS);
    assert_eq!(sampled.get(), Some([-1032, 40, 8]));
    value.set(-0.21875);
    assert_eq!(end.noise_biome([260, 10, 0]), keys::END_BARRENS);
    value.set(-0.22);
    assert_eq!(end.noise_biome([260, 10, 0]), keys::SMALL_END_ISLANDS);
}

#[derive(Default)]
struct Section {
    stones: HashSet<[u8; 3]>,
}

impl BlockSection for Section {
    type State = bool;

    fn maybe_has(&self, predicate: &dyn Fn(&bool) -> bool) -> bool {
        (self.stones.len() < 4096 && predicate(&false))
            || (!self.stones.is_empty() && predicate(&true))
    }

    fn block_state(&self, relative: [u8; 3]) -> &bool {
        assert!(relative.into_iter().all(|n| n < 16));
        if self.stones.contains(&relative) {
            &true
        } else {
            &false
        }
    }
}

struct ScanWorld {
    sections: BTreeMap<BlockPos, Section>,
    empty: Section,
    reads: Cell<usize>,
}

impl LevelHeightAccessor for ScanWorld {
    fn min_y(&self) -> i32 {
        0
    }
    fn height(&self) -> i32 {
        32
    }
}

impl SectionReader for ScanWorld {
    type Section = Section;
    fn section(&self, pos: BlockPos) -> Option<&Section> {
        self.reads.set(self.reads.get() + 1);
        Some(self.sections.get(&pos).unwrap_or(&self.empty))
    }
    fn air(&self) -> &bool {
        &false
    }
}

fn scan_world() -> (ScanWorld, [BlockPos; 6]) {
    let mut world = ScanWorld {
        sections: BTreeMap::new(),
        empty: Section::default(),
        reads: Cell::new(0),
    };
    let coordinates = [
        [-1, 0, 15],
        [0, 0, 15],
        [0, 0, 16],
        [0, 1, 15],
        [-1, 16, 15],
        [0, 16, 16],
    ];
    for pos in coordinates {
        world
            .sections
            .entry(pos.map(|n| n >> 4))
            .or_default()
            .stones
            .insert(pos.map(|n| (n & 15) as u8));
    }
    (world, coordinates)
}

#[test]
fn box_scan_matches_canvas_section_order_air_and_counts() {
    let (world, _) = scan_world();
    let matcher =
        BoxBlockMatcher::new(&world, [0, 17, 16], [-1, 0, 15]).filter_state(|state| *state);
    let mut seen = Vec::new();
    matcher.for_each(|pos, _| seen.push(pos));
    assert_eq!(
        seen,
        [
            [-1, 0, 15],
            [-1, 16, 15],
            [0, 0, 15],
            [0, 1, 15],
            [0, 0, 16],
            [0, 16, 16]
        ]
    );
    assert!(matcher.at_least_matched(6));
    assert!(!matcher.at_most_matched(5));
    assert!(!matcher.all_matched());
    let mut seen_air = Vec::new();
    BoxBlockMatcher::new(&world, [0, -2, 15], [0, -2, 15]).for_each(|pos, state| {
        assert!(!state);
        seen_air.push(pos);
    });
    assert_eq!(seen_air, [[0, -2, 15], [0, -1, 15]]);
}

#[test]
fn ordered_scan_matches_canvas_and_caches_palette_misses() {
    let (world, points) = scan_world();
    let matcher = OrderedBlockMatcher::new(
        &world,
        [points[5], points[0], [0, -1, 16], points[5], points[1]],
    )
    .filter_state(|state| *state);
    let mut seen = Vec::new();
    matcher.for_each(|pos, _| seen.push(pos));
    assert_eq!(seen, [points[5], points[0], points[5], points[1]]);
    assert_eq!(world.reads.get(), 3);
    assert_eq!(matcher.find_first(), Some(points[5]));
    assert_eq!(
        matcher.find_first_where(|pos, _| pos[0] < 0),
        Some(points[0])
    );
    let reads = world.reads.get();
    assert!(matcher.for_each_until(|_, _| ControlFlow::Break(())));
    assert_eq!(world.reads.get(), reads + 1);
    let mut cache = FilteredSectionCache::new(&world, &|state| *state);
    assert_eq!(cache.block_state([32, 0, 0]), None);
    assert_eq!(cache.block_state([33, 0, 0]), None);
    assert_eq!(world.reads.get(), reads + 2);
}

#[test]
fn palette_matches_all_canvas_shades() {
    let hash = (0..256).fold(0_i64, |hash, value| {
        hash.wrapping_mul(31)
            .wrapping_add(i64::from(MapColor::from_packed(value)))
    });
    assert_eq!(hash, -4_863_197_267_914_444_112);
    assert_eq!(MapColor::ALL.len(), 62);
    assert_eq!(MapColor::GLOW_LICHEN.argb(Brightness::High), 0xff7fa796);
    assert_eq!(MapColor::from_packed(-1), 0);
    assert_eq!(Brightness::by_id(4), None);
    assert_eq!(MapColor::by_id(64), None);
    for c in MapColor::ALL {
        for shade in Brightness::ALL {
            assert_eq!(
                MapColor::from_packed(i32::from(c.packed(shade))),
                c.argb(shade)
            );
        }
    }
}

#[test]
fn fluid_registry_defaults_and_height_match_canvas() {
    let defaults: Vec<_> = Fluids::ALL
        .map(|fluid| fluid.default_state().registry_id())
        .into();
    assert_eq!(defaults, [0, 1, 17, 19, 35]);
    for id in 0..37 {
        assert_eq!(FluidState::by_registry_id(id).unwrap().registry_id(), id);
    }
    let flowing = FluidState::by_registry_id(3).unwrap();
    assert_eq!(flowing.fluid(), Fluid::FlowingWater);
    assert!(flowing.falling());
    assert_eq!(flowing.amount(), 3);
    assert_eq!(flowing.legacy_block(), ("minecraft:water", 13));
    assert_eq!(flowing.height(Fluid::Water.default_state()), 1.0);
    assert_eq!(flowing.height(Fluid::Lava.default_state()), 3.0 / 9.0);
    assert!(flowing.can_be_replaced_with(FluidState::EMPTY, Fluid::Lava, Direction::Down));
    assert!(!flowing.can_be_replaced_with(FluidState::EMPTY, Fluid::Lava, Direction::East));
    assert_eq!(
        Fluid::Water
            .default_state()
            .camera_height(FluidState::EMPTY, true),
        1.0
    );
    assert_eq!(Fluid::FlowingLava.tick_delay(true), 10);
    assert_eq!(FluidState::by_registry_id(37), None);
}

#[derive(Default)]
struct DragonTrace {
    events: Vec<String>,
    spikes: Vec<EndSpike>,
    removed: Vec<BlockPos>,
}

impl DragonRespawnWorld for DragonTrace {
    type Crystal = u8;

    fn set_stage(&mut self, stage: DragonRespawnStage) {
        self.events.push(stage.serialized_name().into());
    }
    fn set_beam_target(&mut self, crystal: u8, pos: Option<BlockPos>) {
        self.events.push(format!("beam {crystal} {pos:?}"));
    }
    fn summon_roar(&mut self, pos: BlockPos) {
        assert_eq!(pos, [0, 128, 0]);
        self.events.push("roar".into());
    }
    fn spikes(&self) -> &[EndSpike] {
        &self.spikes
    }
    fn remove_block(&mut self, pos: BlockPos) {
        self.removed.push(pos);
    }
    fn explode_blocks(&mut self, center: Vec3, radius: f32) {
        assert_eq!((center, radius), ([9.5, 82.0, -6.5], 5.0));
        self.events.push("explode spike".into());
    }
    fn place_invulnerable_spike(&mut self, spike: EndSpike, origin: BlockPos, beam: BlockPos) {
        assert_eq!(spike, self.spikes[0]);
        assert_eq!((origin, beam), ([9, 45, -7], [0, 128, 0]));
        self.events.push("place spike".into());
    }
    fn reset_spike_crystals(&mut self) {
        self.events.push("reset".into());
    }
    fn explode_and_discard_crystal(&mut self, crystal: u8, radius: f32) {
        assert_eq!(radius, 6.0);
        self.events.push(format!("discard {crystal}"));
    }
}

#[test]
fn dragon_stages_and_gamerule_registration() {
    let mut trace = DragonTrace {
        spikes: vec![EndSpike {
            center_x: 9,
            center_z: -7,
            height: 82,
            radius: 3,
            guarded: true,
        }],
        ..DragonTrace::default()
    };
    let crystals = [7];
    DragonRespawnStage::Start.tick(&mut trace, &crystals, 0);
    let prepare = DragonRespawnStage::PreparingToSummonPillars;
    for time in [49, 50, 52, 53, 94, 95, 99, 100] {
        prepare.tick(&mut trace, &crystals, time);
    }
    let pillars = DragonRespawnStage::SummoningPillars;
    for time in [0, 1, 39, 40] {
        pillars.tick(&mut trace, &crystals, time);
    }
    DragonRespawnStage::SummoningDragon.tick(&mut trace, &crystals, 100);
    assert_eq!(trace.removed.len(), 21_usize.pow(3));
    assert_eq!(trace.removed.first(), Some(&[-1, 72, -17]));
    assert_eq!(trace.removed.last(), Some(&[19, 92, 3]));
    assert_eq!(
        trace.events,
        [
            "beam 7 Some([0, 128, 0])",
            "preparing_to_summon_pillars",
            "roar",
            "roar",
            "roar",
            "roar",
            "summoning_pillars",
            "beam 7 Some([9, 83, -7])",
            "explode spike",
            "place spike",
            "summoning_dragon",
            "end",
            "reset",
            "beam 7 None",
            "discard 7",
        ]
    );
    assert_eq!(
        DimensionDefaults::OVERWORLD_CLOUD_HEIGHT.to_bits(),
        192.33_f32.to_bits()
    );
    let mut categories = GameRuleCategories::default();
    assert_eq!(categories.categories().len(), 7);
    assert!(categories.register("player").is_err());
    let category = categories.register("test:custom/rule").unwrap();
    assert_eq!(category.label(), "gamerule.category.test.custom/rule");
}

#[test]
fn allow_list_matches_canvas_prefix_glob_and_regex() {
    let rules = b"# test\n[prefix]/safe/data\n[glob]/storage/**/resources.{zip,jar}\n[regex]relative/[a-z]+-[0-9]{2}\\.zip\n";
    let allow = PathAllowList::read_plain(&rules[..]).unwrap();
    for (path, expected) in [
        ("/safe/database", true),
        ("/unsafe/data", false),
        ("/storage/a/b/resources.zip", true),
        ("/storage/resources.jar", false),
        ("relative/pack-12.zip", true),
        ("relative/pack-1.zip", false),
        ("relative/Pack-12.zip", false),
    ] {
        assert_eq!(
            allow.matches(std::path::Path::new(path)),
            expected,
            "{path}"
        );
    }
    let invalid = PathAllowList::read_plain(&b"/allowed\n[regex]("[..]).unwrap();
    assert!(invalid.invalid_pattern().is_some());
    assert!(!invalid.matches(std::path::Path::new("/allowed")));
    assert!(PathAllowList::read_plain(&b"[typo]content"[..]).is_err());
}

#[cfg(unix)]
#[test]
fn validator_reports_raw_targets_and_never_walks_nested_links() {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    let temp = tempfile::tempdir().unwrap();
    let tree = temp.path().join("tree");
    fs::create_dir(&tree).unwrap();
    symlink("/safe/database", tree.join("inside")).unwrap();
    symlink(&tree, tree.join("loop")).unwrap();
    let top = temp.path().join("top");
    symlink(&tree, &top).unwrap();

    let validator =
        DirectoryValidator::new(PathAllowList::new([PathRule::Prefix("/safe/data".into())]));
    let expected = [ForbiddenSymlinkInfo {
        link: tree.join("loop"),
        target: tree.clone(),
    }];
    assert_eq!(
        validator.validate_directory(&tree, false).unwrap(),
        expected
    );
    assert_eq!(
        validator.validate_directory(&top, false).unwrap(),
        [ForbiddenSymlinkInfo {
            link: top.clone(),
            target: tree.clone()
        }]
    );
    assert_eq!(validator.validate_directory(&top, true).unwrap(), expected);
    assert!(
        validator
            .validate_directory(&temp.path().join("absent"), true)
            .unwrap()
            .is_empty()
    );

    let self_link = temp.path().join("cycle");
    symlink(&self_link, &self_link).unwrap();
    assert_eq!(
        validator
            .validate_directory(&self_link, true)
            .unwrap()
            .len(),
        1
    );
    let relative = tree.join("relative");
    symlink("../outside", &relative).unwrap();
    assert_eq!(
        validator.validate_symlink(&relative).unwrap()[0].target,
        PathBuf::from("../outside")
    );

    let regular = temp.path().join("file");
    fs::write(&regular, []).unwrap();
    assert_eq!(
        validator
            .validate_directory(&regular, false)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::NotADirectory
    );
    let message = ContentValidationException {
        directory: tree.clone(),
        entries: expected.to_vec(),
    }
    .to_string();
    assert_eq!(
        message,
        format!(
            "Failed to validate '{}'. Found forbidden symlinks: {}->{}",
            tree.display(),
            tree.join("loop").display(),
            tree.display()
        )
    );
}

#[test]
fn biome_keys_and_weather_match_canvas() {
    let mut records = keys::ALL.join("\n");
    records.push('\n');
    let digest: String = crate::crypto::sha256(records.as_bytes())
        .into_iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    assert_eq!(
        digest,
        "e7aa0d699ab2161273c3222d5575d0862450c21c249eb05900f9037a020c59e2"
    );

    for (modifier, expected) in [
        (TemperatureModifier::None, 38_692_307_178_500_041_i64),
        (TemperatureModifier::Frozen, 7_251_537_955_272_141_245),
    ] {
        let climate = ClimateSettings {
            temperature: -0.33,
            downfall: 0.7,
            has_precipitation: true,
            temperature_modifier: modifier,
        };
        let mut rng = LegacyRandomSource::new(223075);
        let mut hash = 0_i64;
        for _ in 0..4096 {
            let x = rng.next_bounded(2_000_000) - 1_000_000;
            let y = rng.next_bounded(512) - 64;
            let z = rng.next_bounded(2_000_000) - 1_000_000;
            let temperature = climate.temperature_at([x, y, z], 63);
            let color = GrassColorModifier::Swamp.modify_color(f64::from(x), f64::from(z), 0);
            hash = hash
                .wrapping_mul(31)
                .wrapping_add(i64::from(temperature.to_bits() as i32));
            hash = hash.wrapping_mul(31).wrapping_add(i64::from(color));
        }
        assert_eq!(hash, expected, "{modifier:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn directory_walk_keeps_its_open_parent_after_replacement() {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let outside = temp.path().join("outside");
    let moved = temp.path().join("moved");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    symlink("original-1", root.join("a")).unwrap();
    symlink("original-2", root.join("b")).unwrap();
    symlink("outside-target", outside.join("b")).unwrap();

    let replaced = Cell::new(false);
    let matcher = |_: &Path| {
        if !replaced.replace(true) {
            fs::rename(&root, &moved).unwrap();
            symlink(&outside, &root).unwrap();
        }
        false
    };
    let issues = DirectoryValidator::new(matcher)
        .validate_directory(&root, false)
        .unwrap();
    assert_eq!(issues.len(), 2);
    assert!(
        issues
            .iter()
            .all(|issue| issue.link.parent() == Some(&root))
    );
    let targets: HashSet<_> = issues
        .iter()
        .map(|issue| issue.target.to_str().unwrap())
        .collect();
    assert_eq!(targets, HashSet::from(["original-1", "original-2"]));
}

#[test]
fn path_rules_handle_lookarounds_and_quoted_metacharacters() {
    use std::path::Path;

    let allow = PathAllowList::new([
        PathRule::Regex(r"shared/(?=pack-)pack-(?<!tmp-)[0-9]+\.zip".into()),
        PathRule::Regex(r"quoted/\Qa.b\E+".into()),
    ]);
    assert!(allow.matches(Path::new("shared/pack-12.zip")));
    assert!(!allow.matches(Path::new("shared/tmp-12.zip")));
    assert!(allow.matches(Path::new("quoted/a.bbb")));
    assert!(!allow.matches(Path::new("quoted/a.ba.b")));
}

#[test]
fn biome_and_spawn_codecs_preserve_canvas_field_names() {
    let biome_value = json!({
        "temperature": 0.46, "downfall": 0.2, "has_precipitation": true,
        "effects": {"water_color":"#3f76e4","foliage_color":[1.0,0.5,0.0]},
        "carvers": ["minecraft:cave"], "features": [["minecraft:lake_lava_underground"]],
    });
    type TestBiome = Biome<String, String, BTreeMap<String, serde_json::Value>>;
    let biome: TestBiome = serde_json::from_value(biome_value.clone()).unwrap();
    assert_eq!(biome.effects.water_color as u32, 0xff3f76e4);
    assert_eq!(
        biome.effects.foliage_color_override.map(|argb| argb as u32),
        Some(0xffff7f00)
    );
    assert!(
        biome
            .generation
            .has_feature(&"minecraft:lake_lava_underground".into())
    );
    let output = serde_json::to_value(&biome).unwrap();
    assert_eq!(output["effects"]["foliage_color"], json!("#ff7f00"));
    assert!(output.get("temperature_modifier").is_none());
    assert!(
        TestBiome::decode_network(biome_value)
            .unwrap()
            .generation
            .features
            .is_empty()
    );

    let input = json!({"entity":{"id":"pig"},"custom_spawn_rules":{
        "block_light_limit":{"min_inclusive":2,"max_inclusive":7},"sky_light_limit":4
    }});
    let spawn = SpawnData::parse(&input).unwrap();
    assert_eq!(spawn.entity_id(), Some("minecraft:pig"));
    assert_eq!(
        spawn.save()["custom_spawn_rules"],
        json!({"block_light_limit":[2,7],"sky_light_limit":4})
    );
    assert_eq!(SpawnData::parse(&spawn.save()).unwrap(), spawn);
}

#[derive(Default)]
struct TickProbe {
    sequence: i64,
    blocks: Vec<ScheduledTick<&'static str>>,
    fluids: Vec<ScheduledTick<Fluid>>,
}

impl ScheduledTickAccess for TickProbe {
    type Block = &'static str;
    fn redstone_game_time(&self) -> i64 {
        510
    }
    fn next_sub_tick_count(&mut self) -> i64 {
        self.sequence += 1;
        self.sequence
    }
    fn submit_block_tick(&mut self, tick: ScheduledTick<Self::Block>) {
        self.blocks.push(tick);
    }
    fn submit_fluid_tick(&mut self, tick: ScheduledTick<Fluid>) {
        self.fluids.push(tick);
    }
}

#[test]
fn block_and_fluid_ticks_share_redstone_time_and_sub_tick_order() {
    let mut probe = TickProbe::default();
    probe.schedule_block_tick([1, 2, 3], "minecraft:sand", 7, TickPriority::High);
    probe.schedule_fluid_tick([1, 2, 4], Fluid::Water, 5, TickPriority::Normal);
    assert_eq!(probe.blocks[0].trigger_tick, 517);
    assert_eq!(probe.fluids[0].trigger_tick, 515);
    assert_eq!(probe.blocks[0].sub_tick_order, 1);
    assert_eq!(probe.fluids[0].sub_tick_order, 2);
    assert_eq!(
        TickPriority::by_value(i32::MIN),
        TickPriority::ExtremelyHigh
    );
    assert_eq!(TickPriority::by_value(i32::MAX), TickPriority::ExtremelyLow);
}
