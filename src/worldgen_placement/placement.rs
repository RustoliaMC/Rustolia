//! Placement modifier dispatch and position expansion.

use super::block_predicates::BlockPredicate;
use super::codec::*;
use super::context::{Heightmap, PlacementContext, PlacementWorld};
use super::height_providers::HeightProvider;
use crate::components::NbtValues;
use crate::noise::{Noise, SimplexNoise};
use crate::phys::{BlockPos, Direction};
use crate::random::{LegacyRandomSource, RandomSource, WorldgenRandom};
use crate::value_providers::{IntProvider, IntProviders};
use serde_json::{Value, json};
use std::{io, sync::LazyLock};

static BIOME_INFO_NOISE: LazyLock<SimplexNoise> = LazyLock::new(|| {
    SimplexNoise::with_discarded_offset(
        &mut WorldgenRandom::new(LegacyRandomSource::new(2345)),
        true,
    )
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaveSurface {
    Ceiling,
    Floor,
}

impl CaveSurface {
    pub const fn direction(self) -> Direction {
        match self {
            Self::Ceiling => Direction::Up,
            Self::Floor => Direction::Down,
        }
    }

    pub const fn y(self) -> i32 {
        self.direction().step()[1]
    }

    pub fn from_json(value: &Value) -> io::Result<Self> {
        match string(value)? {
            "ceiling" => Ok(Self::Ceiling),
            "floor" => Ok(Self::Floor),
            name => Err(invalid(format!("unknown cave surface {name}"))),
        }
    }

    pub fn to_json(self) -> Value {
        json!(match self {
            Self::Ceiling => "ceiling",
            Self::Floor => "floor",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlacementFilter {
    Biome,
    BlockPredicate(BlockPredicate),
    RandomChance(f32),
    Rarity(i32),
    SurfaceWaterDepth(i32),
    SurfaceRelativeThreshold {
        heightmap: Heightmap,
        min_inclusive: i32,
        max_inclusive: i32,
    },
}

impl PlacementFilter {
    pub const fn type_id(&self) -> &'static str {
        match self {
            Self::Biome => "minecraft:biome",
            Self::BlockPredicate(_) => "minecraft:block_predicate_filter",
            Self::RandomChance(_) => "minecraft:random_chance",
            Self::Rarity(_) => "minecraft:rarity_filter",
            Self::SurfaceWaterDepth(_) => "minecraft:surface_water_depth_filter",
            Self::SurfaceRelativeThreshold { .. } => "minecraft:surface_relative_threshold_filter",
        }
    }

    pub fn should_place(
        &self,
        context: &PlacementContext<'_>,
        random: &mut impl RandomSource,
        origin: BlockPos,
    ) -> io::Result<bool> {
        let [x, y, z] = origin;
        let world = context.world;
        Ok(match self {
            Self::Biome => {
                let feature = context.top_feature.ok_or_else(|| {
                    invalid("tried to biome check an unregistered or unrestricted feature")
                })?;
                context
                    .generator
                    .biome_has_feature(world.biome_at(origin), feature)
            }
            Self::BlockPredicate(predicate) => predicate.test(world, origin),
            Self::RandomChance(chance) => random.next_float() < *chance,
            Self::Rarity(chance) => random.next_float() < 1.0_f32 / *chance as f32,
            Self::SurfaceWaterDepth(max_depth) => {
                let floor = world.heightmap(Heightmap::OceanFloor, x, z);
                let surface = world.heightmap(Heightmap::WorldSurface, x, z);
                surface.wrapping_sub(floor) <= *max_depth
            }
            Self::SurfaceRelativeThreshold {
                heightmap,
                min_inclusive,
                max_inclusive,
            } => {
                let surface = i64::from(world.heightmap(*heightmap, x, z));
                (surface + i64::from(*min_inclusive)..=surface + i64::from(*max_inclusive))
                    .contains(&i64::from(y))
            }
        })
    }

    fn to_json(&self) -> Value {
        let id = self.type_id();
        match self {
            Self::Biome => typed(id, []),
            Self::BlockPredicate(predicate) => typed(id, [("predicate", predicate.to_json())]),
            Self::RandomChance(chance) => typed(id, [("chance", json!(chance))]),
            Self::Rarity(chance) => typed(id, [("chance", json!(chance))]),
            Self::SurfaceWaterDepth(max_depth) => {
                typed(id, [("max_water_depth", json!(max_depth))])
            }
            Self::SurfaceRelativeThreshold {
                heightmap,
                min_inclusive,
                max_inclusive,
            } => typed(
                id,
                [("heightmap", json!(heightmap.name()))]
                    .into_iter()
                    .chain(
                        (*min_inclusive != i32::MIN)
                            .then(|| ("min_inclusive", json!(min_inclusive))),
                    )
                    .chain(
                        (*max_inclusive != i32::MAX)
                            .then(|| ("max_inclusive", json!(max_inclusive))),
                    ),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RepeatingPlacement {
    Count(IntProvider),
    NoiseBasedCount {
        noise_to_count_ratio: i32,
        noise_factor: f64,
        noise_offset: f64,
    },
    NoiseThresholdCount {
        noise_level: f64,
        below_noise: i32,
        above_noise: i32,
    },
}

impl RepeatingPlacement {
    pub const fn type_id(&self) -> &'static str {
        match self {
            Self::Count(_) => "minecraft:count",
            Self::NoiseBasedCount { .. } => "minecraft:noise_based_count",
            Self::NoiseThresholdCount { .. } => "minecraft:noise_threshold_count",
        }
    }

    pub fn count(&self, random: &mut impl RandomSource, [x, _, z]: BlockPos) -> i32 {
        match *self {
            Self::Count(ref count) => count.sample(random),
            Self::NoiseBasedCount {
                noise_to_count_ratio,
                noise_factor,
                noise_offset,
            } => {
                let noise = BIOME_INFO_NOISE
                    .get_2d(f64::from(x) / noise_factor, f64::from(z) / noise_factor);
                ((f64::from(noise) + noise_offset) * f64::from(noise_to_count_ratio)).ceil() as i32
            }
            Self::NoiseThresholdCount {
                noise_level,
                below_noise,
                above_noise,
            } => {
                let noise = BIOME_INFO_NOISE.get_2d(f64::from(x) / 200.0, f64::from(z) / 200.0);
                if f64::from(noise) < noise_level {
                    below_noise
                } else {
                    above_noise
                }
            }
        }
    }

    fn to_json(&self) -> Value {
        let id = self.type_id();
        match self {
            Self::Count(count) => typed(id, [("count", IntProviders::to_json(count))]),
            Self::NoiseBasedCount {
                noise_to_count_ratio,
                noise_factor,
                noise_offset,
            } => typed(
                id,
                [
                    ("noise_to_count_ratio", json!(noise_to_count_ratio)),
                    ("noise_factor", json!(noise_factor)),
                ]
                .into_iter()
                .chain(
                    (noise_offset.to_bits() != 0).then(|| ("noise_offset", json!(noise_offset))),
                ),
            ),
            Self::NoiseThresholdCount {
                noise_level,
                below_noise,
                above_noise,
            } => typed(
                id,
                [
                    ("noise_level", json!(noise_level)),
                    ("below_noise", json!(below_noise)),
                    ("above_noise", json!(above_noise)),
                ],
            ),
        }
    }
}

pub struct PlacementModifierTypes;

impl PlacementModifierTypes {
    pub const IDS: &[&str] = &[
        "minecraft:block_predicate_filter",
        "minecraft:rarity_filter",
        "minecraft:random_chance",
        "minecraft:surface_relative_threshold_filter",
        "minecraft:surface_water_depth_filter",
        "minecraft:biome",
        "minecraft:count",
        "minecraft:noise_based_count",
        "minecraft:noise_threshold_count",
        "minecraft:count_on_every_layer",
        "minecraft:cuboid",
        "minecraft:environment_scan",
        "minecraft:heightmap",
        "minecraft:height_range",
        "minecraft:in_square",
        "minecraft:offset",
        "minecraft:randomly_selected",
        "minecraft:fixed_placement",
    ];
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlacementModifier {
    Filter(PlacementFilter),
    Repeat(RepeatingPlacement),
    CountOnEveryLayer(IntProvider),
    Fixed(Vec<BlockPos>),
    HeightRange(HeightProvider),
    Heightmap(Heightmap),
    InSquare,
    Offset {
        x: IntProvider,
        y: IntProvider,
        z: IntProvider,
    },
    EnvironmentScan {
        direction_of_search: Direction,
        target_condition: BlockPredicate,
        allowed_search_condition: BlockPredicate,
        max_steps: i32,
    },
    RandomlySelected(Vec<Self>),
    Cuboid {
        xz_size: IntProvider,
        y_size: IntProvider,
        include_edges: bool,
        include_interior: bool,
    },
}

impl PlacementModifier {
    pub const fn type_id(&self) -> &'static str {
        match self {
            Self::Filter(filter) => filter.type_id(),
            Self::Repeat(repeat) => repeat.type_id(),
            Self::CountOnEveryLayer(_) => "minecraft:count_on_every_layer",
            Self::Fixed(_) => "minecraft:fixed_placement",
            Self::HeightRange(_) => "minecraft:height_range",
            Self::Heightmap(_) => "minecraft:heightmap",
            Self::InSquare => "minecraft:in_square",
            Self::Offset { .. } => "minecraft:offset",
            Self::EnvironmentScan { .. } => "minecraft:environment_scan",
            Self::RandomlySelected(_) => "minecraft:randomly_selected",
            Self::Cuboid { .. } => "minecraft:cuboid",
        }
    }

    pub fn from_json(value: &Value) -> io::Result<Self> {
        Self::from_json_with(value, &NbtValues)
    }

    pub fn from_json_with(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        let get = |key| field(fields, key);
        let provider = |key, min, max| int_provider(get(key)?, min, max);
        let predicate = |v: &Value| BlockPredicate::from_json_with(v, codecs);
        let heightmap = |key| Heightmap::from_json(get(key)?);
        Ok(match dispatch(fields)?.as_str() {
            "minecraft:biome" => Self::Filter(PlacementFilter::Biome),
            "minecraft:block_predicate_filter" => Self::Filter(PlacementFilter::BlockPredicate(
                predicate(get("predicate")?)?,
            )),
            "minecraft:random_chance" => {
                let chance = float(get("chance")?)?;
                if !(0.0..=1.0).contains(&chance) {
                    return Err(invalid("chance is outside [0, 1]"));
                }
                Self::Filter(PlacementFilter::RandomChance(chance))
            }
            "minecraft:rarity_filter" => Self::Filter(PlacementFilter::Rarity(int_in(
                get("chance")?,
                1,
                i32::MAX,
            )?)),
            "minecraft:surface_water_depth_filter" => Self::Filter(
                PlacementFilter::SurfaceWaterDepth(integer(get("max_water_depth")?)?),
            ),
            "minecraft:surface_relative_threshold_filter" => {
                Self::Filter(PlacementFilter::SurfaceRelativeThreshold {
                    heightmap: heightmap("heightmap")?,
                    min_inclusive: optional(fields, "min_inclusive", i32::MIN, integer)?,
                    max_inclusive: optional(fields, "max_inclusive", i32::MAX, integer)?,
                })
            }
            "minecraft:count" => {
                Self::Repeat(RepeatingPlacement::Count(provider("count", 0, 4096)?))
            }
            "minecraft:noise_based_count" => Self::Repeat(RepeatingPlacement::NoiseBasedCount {
                noise_to_count_ratio: integer(get("noise_to_count_ratio")?)?,
                noise_factor: number(get("noise_factor")?)?,
                noise_offset: optional(fields, "noise_offset", 0.0, number)?,
            }),
            "minecraft:noise_threshold_count" => {
                Self::Repeat(RepeatingPlacement::NoiseThresholdCount {
                    noise_level: number(get("noise_level")?)?,
                    below_noise: integer(get("below_noise")?)?,
                    above_noise: integer(get("above_noise")?)?,
                })
            }
            "minecraft:count_on_every_layer" => Self::CountOnEveryLayer(provider("count", 0, 256)?),
            "minecraft:fixed_placement" => Self::Fixed(
                list(get("positions")?)?
                    .iter()
                    .map(position)
                    .collect::<io::Result<_>>()?,
            ),
            "minecraft:height_range" => {
                Self::HeightRange(HeightProvider::from_json(get("height")?)?)
            }
            "minecraft:heightmap" => Self::Heightmap(heightmap("heightmap")?),
            "minecraft:in_square" => Self::InSquare,
            "minecraft:offset" => Self::Offset {
                x: provider("x", -16, 16)?,
                y: provider("y", -16, 16)?,
                z: provider("z", -16, 16)?,
            },
            "minecraft:environment_scan" => {
                let direction_of_search = direction(get("direction_of_search")?)?;
                if !matches!(direction_of_search, Direction::Up | Direction::Down) {
                    return Err(invalid("environment scan direction must be vertical"));
                }
                Self::EnvironmentScan {
                    direction_of_search,
                    target_condition: predicate(get("target_condition")?)?,
                    allowed_search_condition: optional(
                        fields,
                        "allowed_search_condition",
                        BlockPredicate::True,
                        predicate,
                    )?,
                    max_steps: int_in(get("max_steps")?, 1, 32)?,
                }
            }
            "minecraft:randomly_selected" => {
                let placements = list(get("placements")?)?;
                if placements.is_empty() {
                    return Err(invalid("randomly_selected requires at least one modifier"));
                }
                Self::RandomlySelected(
                    placements
                        .iter()
                        .map(|v| Self::from_json_with(v, codecs))
                        .collect::<io::Result<_>>()?,
                )
            }
            "minecraft:cuboid" => Self::Cuboid {
                xz_size: provider("xz_size", 1, 16)?,
                y_size: provider("y_size", 1, 16)?,
                include_edges: optional(fields, "include_edges", true, boolean)?,
                include_interior: optional(fields, "include_interior", true, boolean)?,
            },
            id => return Err(invalid(format!("unknown placement modifier {id}"))),
        })
    }

    pub fn to_json(&self) -> Value {
        let id = self.type_id();
        match self {
            Self::Filter(filter) => filter.to_json(),
            Self::Repeat(repeat) => repeat.to_json(),
            Self::CountOnEveryLayer(count) => typed(id, [("count", IntProviders::to_json(count))]),
            Self::Fixed(positions) => typed(id, [("positions", json!(positions))]),
            Self::HeightRange(height) => typed(id, [("height", height.to_json())]),
            Self::Heightmap(heightmap) => typed(id, [("heightmap", json!(heightmap.name()))]),
            Self::InSquare => typed(id, []),
            Self::Offset { x, y, z } => typed(
                id,
                [
                    ("x", IntProviders::to_json(x)),
                    ("y", IntProviders::to_json(y)),
                    ("z", IntProviders::to_json(z)),
                ],
            ),
            Self::EnvironmentScan {
                direction_of_search,
                target_condition,
                allowed_search_condition,
                max_steps,
            } => typed(
                id,
                [
                    (
                        "direction_of_search",
                        json!(direction_name(*direction_of_search)),
                    ),
                    ("target_condition", target_condition.to_json()),
                    ("max_steps", json!(max_steps)),
                ]
                .into_iter()
                .chain(
                    (*allowed_search_condition != BlockPredicate::True).then(|| {
                        (
                            "allowed_search_condition",
                            allowed_search_condition.to_json(),
                        )
                    }),
                ),
            ),
            Self::RandomlySelected(placements) => typed(
                id,
                [(
                    "placements",
                    Value::Array(placements.iter().map(Self::to_json).collect()),
                )],
            ),
            Self::Cuboid {
                xz_size,
                y_size,
                include_edges,
                include_interior,
            } => typed(
                id,
                [
                    ("xz_size", IntProviders::to_json(xz_size)),
                    ("y_size", IntProviders::to_json(y_size)),
                ]
                .into_iter()
                .chain((!*include_edges).then(|| ("include_edges", json!(false))))
                .chain((!*include_interior).then(|| ("include_interior", json!(false)))),
            ),
        }
    }

    /// Emits this modifier's positions in order before the next modifier starts.
    pub fn modify(
        &self,
        context: &PlacementContext<'_>,
        random: &mut impl RandomSource,
        origin: BlockPos,
        mut output: impl FnMut(BlockPos),
    ) -> io::Result<()> {
        self.emit(context, random, origin, &mut output)
    }

    fn emit(
        &self,
        context: &PlacementContext<'_>,
        random: &mut impl RandomSource,
        origin: BlockPos,
        output: &mut dyn FnMut(BlockPos),
    ) -> io::Result<()> {
        let world = context.world;
        let [x, _, z] = origin;
        match self {
            Self::Filter(filter) => {
                if filter.should_place(context, random, origin)? {
                    output(origin);
                }
            }
            Self::Repeat(repeat) => {
                for _ in 0..repeat.count(random, origin) {
                    output(origin);
                }
            }
            Self::CountOnEveryLayer(count) => each_layer(world, random, origin, count, output),
            Self::Fixed(positions) => {
                for &position in positions {
                    if position[0] >> 4 == x >> 4 && position[2] >> 4 == z >> 4 {
                        output(position);
                    }
                }
            }
            Self::HeightRange(height) => {
                output([x, height.sample(random, context.generation_height()), z])
            }
            Self::Heightmap(heightmap) => {
                let height = world.heightmap(*heightmap, x, z);
                if height > world.bounds().min_y {
                    output([x, height, z]);
                }
            }
            Self::InSquare => output(spread_square(random, origin)),
            Self::Offset { x, y, z } => output(add(
                origin,
                [x.sample(random), y.sample(random), z.sample(random)],
            )),
            Self::EnvironmentScan {
                direction_of_search,
                target_condition,
                allowed_search_condition,
                max_steps,
            } => {
                let mut pos = origin;
                if !allowed_search_condition.test(world, pos) {
                    return Ok(());
                }
                for _ in 0..*max_steps {
                    if target_condition.test(world, pos) {
                        output(pos);
                        return Ok(());
                    }
                    pos = add(pos, direction_of_search.step());
                    if !world.inside_build_height(pos[1]) {
                        return Ok(());
                    }
                    if !allowed_search_condition.test(world, pos) {
                        break;
                    }
                }
                if target_condition.test(world, pos) {
                    output(pos);
                }
            }
            Self::RandomlySelected(placements) => {
                if placements.is_empty() {
                    return Ok(());
                }
                let index = random.next_bounded(placements.len() as i32) as usize;
                placements[index].emit(context, random, origin, output)?;
            }
            Self::Cuboid {
                xz_size,
                y_size,
                include_edges,
                include_interior,
            } => {
                let height = y_size.sample(random);
                let width = xz_size.sample(random);
                let length = xz_size.sample(random);
                for dx in 0..=width {
                    for dy in 0..=height {
                        for dz in 0..=length {
                            let boundaries = u8::from(dx == 0 || dx == width)
                                + u8::from(dy == 0 || dy == height)
                                + u8::from(dz == 0 || dz == length);
                            if (*include_edges || boundaries < 2)
                                && (*include_interior || boundaries != 0)
                            {
                                output(add(origin, [dx, dy, dz]));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn spread_square(random: &mut impl RandomSource, origin: BlockPos) -> BlockPos {
    add(
        origin,
        [random.next_bounded(16), 0, random.next_bounded(16)],
    )
}

fn each_layer(
    world: &dyn PlacementWorld,
    random: &mut impl RandomSource,
    origin: BlockPos,
    count: &IntProvider,
    output: &mut dyn FnMut(BlockPos),
) {
    let mut layer = 0;
    loop {
        let mut found = false;
        let mut i = 0;
        // The Java loop samples its limit on every condition check.
        while i < count.sample(random) {
            let [x, _, z] = spread_square(random, origin);
            let start_y = world.heightmap(Heightmap::MotionBlocking, x, z);
            if let Some(y) = ground_on_layer(world, x, start_y, z, layer) {
                output([x, y, z]);
                found = true;
            }
            i += 1;
        }
        if !found {
            break;
        }
        layer += 1;
    }
}

fn ground_on_layer(
    world: &dyn PlacementWorld,
    x: i32,
    start_y: i32,
    z: i32,
    layer: i32,
) -> Option<i32> {
    let empty = |state: super::context::BlockSample<'_>| {
        state.air || matches!(state.block, "minecraft:water" | "minecraft:lava")
    };
    let mut current = world.block_at([x, start_y, z]);
    let mut current_layer = 0;
    for y in (world.bounds().min_y.wrapping_add(1)..=start_y).rev() {
        let below = world.block_at([x, y.wrapping_sub(1), z]);
        if !empty(below) && empty(current) && below.block != "minecraft:bedrock" {
            if current_layer == layer {
                return (y != i32::MAX).then_some(y);
            }
            current_layer += 1;
        }
        current = below;
    }
    None
}
