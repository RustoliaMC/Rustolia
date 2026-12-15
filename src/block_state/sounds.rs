//! Ambient block sound checks. The caller provides world tags, height, and playback.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::command_args::resources::identifier_char;
use crate::phys::{BlockPos, Direction};
use crate::random::RandomSource;

const HORIZONTAL_DIRECTIONS: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

pub const DESERT_SAND_TAG: &str = "minecraft:triggers_ambient_desert_sand_block_sounds";
pub const DESERT_VEGETATION_TAG: &str =
    "minecraft:triggers_ambient_desert_dry_vegetation_block_sounds";
pub const TERRACOTTA_TAG: &str = "minecraft:terracotta";

pub trait AmbientWorld {
    fn block_id(&self, pos: BlockPos) -> &str;
    fn has_block_tag(&self, pos: BlockPos, tag: &str) -> bool;

    /// The WORLD_SURFACE heightmap value, one above the highest occupied block.
    fn world_surface_height(&self, x: i32, z: i32) -> i32;

    fn is_air(&self, pos: BlockPos) -> bool {
        matches!(
            self.block_id(pos),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }

    fn play_ambient(&mut self, sound: AmbientSound<'_>);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SoundEventRef<'a> {
    Registered(&'a str),
    Direct {
        sound_id: &'a str,
        range: Option<f32>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundOrigin {
    Local(BlockPos),
    Player,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientSound<'a> {
    pub event: SoundEventRef<'a>,
    pub origin: SoundOrigin,
    pub volume: f32,
    pub pitch: f32,
    pub distance_delay: bool,
}

impl<'a> AmbientSound<'a> {
    fn new(event: SoundEventRef<'a>, origin: SoundOrigin) -> Self {
        Self {
            event,
            origin,
            volume: 1.0,
            pitch: 1.0,
            distance_delay: false,
        }
    }
}

fn relative(pos: BlockPos, direction: Direction, distance: i32) -> BlockPos {
    let step = direction.step();
    std::array::from_fn(|i| pos[i].wrapping_add(step[i].wrapping_mul(distance)))
}

pub struct AmbientDesertBlockSoundsPlayer;

impl AmbientDesertBlockSoundsPlayer {
    pub fn play_ambient_sand_sounds(
        world: &mut impl AmbientWorld,
        pos: BlockPos,
        random: &mut impl RandomSource,
    ) {
        if world.block_id(relative(pos, Direction::Up, 1)) == "minecraft:air"
            && random.next_bounded(2100) == 0
            && should_play_sand(world, pos)
        {
            world.play_ambient(AmbientSound::new(
                SoundEventRef::Registered("minecraft:block.sand.idle"),
                SoundOrigin::Local(pos),
            ));
        }
    }

    pub fn play_ambient_dry_grass_sounds(
        world: &mut impl AmbientWorld,
        pos: BlockPos,
        random: &mut impl RandomSource,
    ) {
        if random.next_bounded(200) == 0
            && Self::should_play_desert_dry_vegetation_block_sounds(
                world,
                relative(pos, Direction::Down, 1),
            )
        {
            world.play_ambient(AmbientSound::new(
                SoundEventRef::Registered("minecraft:block.dry_grass.ambient"),
                SoundOrigin::Player,
            ));
        }
    }

    pub fn play_ambient_dead_bush_sounds(
        world: &mut impl AmbientWorld,
        pos: BlockPos,
        random: &mut impl RandomSource,
    ) {
        if random.next_bounded(130) != 0 {
            return;
        }
        let below = relative(pos, Direction::Down, 1);
        if (world.block_id(below) == "minecraft:red_sand"
            || world.has_block_tag(below, TERRACOTTA_TAG))
            && random.next_bounded(3) != 0
        {
            return;
        }

        if Self::should_play_desert_dry_vegetation_block_sounds(world, below) {
            world.play_ambient(AmbientSound::new(
                SoundEventRef::Registered("minecraft:block.deadbush.idle"),
                SoundOrigin::Local(pos),
            ));
        }
    }

    pub fn should_play_desert_dry_vegetation_block_sounds(
        world: &impl AmbientWorld,
        below: BlockPos,
    ) -> bool {
        world.has_block_tag(below, DESERT_VEGETATION_TAG)
            && world.has_block_tag(relative(below, Direction::Down, 1), DESERT_VEGETATION_TAG)
    }
}

fn should_play_sand(world: &impl AmbientWorld, pos: BlockPos) -> bool {
    let mut matching = 0;
    for (i, direction) in HORIZONTAL_DIRECTIONS.into_iter().enumerate() {
        if column_contains_trigger(world, relative(pos, direction, 8)) {
            matching += 1;
            // Java's post-increment compares the number of previous matches.
            if matching == 4 {
                return true;
            }
        }
        if HORIZONTAL_DIRECTIONS.len() - (i + 1) + matching < 3 {
            return false;
        }
    }
    false
}

fn column_contains_trigger(world: &impl AmbientWorld, [x, y, z]: BlockPos) -> bool {
    let surface = world.world_surface_height(x, z).wrapping_sub(1);
    if (-5..=5).contains(&surface.wrapping_sub(y)) {
        return world.is_air([x, surface.wrapping_add(1), z])
            && world.has_block_tag([x, surface, z], DESERT_SAND_TAG);
    }

    let mut air_above = world.is_air([x, y.wrapping_add(6), z]);
    for offset in (-4..=5).rev() {
        let pos = [x, y.wrapping_add(offset), z];
        if air_above && world.has_block_tag(pos, DESERT_SAND_TAG) {
            return true;
        }
        air_above = world.is_air(pos);
    }
    false
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SoundEvent {
    Registered(#[serde(deserialize_with = "read_identifier")] String),
    Direct {
        #[serde(deserialize_with = "read_identifier")]
        sound_id: String,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_range"
        )]
        range: Option<f32>,
    },
}

impl SoundEvent {
    pub fn as_ref(&self) -> SoundEventRef<'_> {
        match self {
            Self::Registered(id) => SoundEventRef::Registered(id),
            Self::Direct { sound_id, range } => SoundEventRef::Direct {
                sound_id,
                range: *range,
            },
        }
    }
}

const fn default_chance() -> i32 {
    300
}
const fn default_satisfying() -> i32 {
    1
}
const fn default_leaves() -> i32 {
    3
}

fn is_default_chance(value: &i32) -> bool {
    *value == default_chance()
}
fn is_default_satisfying(value: &i32) -> bool {
    *value == default_satisfying()
}
fn is_default_leaves(value: &i32) -> bool {
    *value == default_leaves()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientLeavesBlockSoundPlayer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_sound: Option<SoundEvent>,
    #[serde(
        default = "default_chance",
        deserialize_with = "read_non_negative",
        serialize_with = "write_non_negative",
        skip_serializing_if = "is_default_chance"
    )]
    pub chance: i32,
    #[serde(
        default,
        deserialize_with = "read_optional_identifier",
        skip_serializing_if = "Option::is_none"
    )]
    pub satisfying_blocks: Option<String>,
    #[serde(
        default = "default_satisfying",
        deserialize_with = "read_non_negative",
        serialize_with = "write_non_negative",
        skip_serializing_if = "is_default_satisfying"
    )]
    pub nearby_satisfying_blocks_required: i32,
    #[serde(
        default = "default_leaves",
        deserialize_with = "read_non_negative",
        serialize_with = "write_non_negative",
        skip_serializing_if = "is_default_leaves"
    )]
    pub nearby_same_leaves_required: i32,
}

impl AmbientLeavesBlockSoundPlayer {
    pub fn of(ambient_sound: SoundEvent, satisfying_blocks: impl Into<String>) -> Self {
        Self {
            ambient_sound: Some(ambient_sound),
            chance: default_chance(),
            satisfying_blocks: Some(satisfying_blocks.into()),
            nearby_satisfying_blocks_required: default_satisfying(),
            nearby_same_leaves_required: default_leaves(),
        }
    }

    pub const fn no_ambient_sound() -> Self {
        Self {
            ambient_sound: None,
            chance: 0,
            satisfying_blocks: None,
            nearby_satisfying_blocks_required: 0,
            nearby_same_leaves_required: 0,
        }
    }

    pub fn play_ambient_leaves_sounds(
        &self,
        world: &mut impl AmbientWorld,
        pos: BlockPos,
        block: &str,
        random: &mut impl RandomSource,
    ) {
        let Some(sound) = &self.ambient_sound else {
            return;
        };
        if self.chance <= 0 || random.next_bounded(self.chance) != 0 {
            return;
        }

        let (mut satisfying, mut leaves) = (0, 0);
        for direction in HORIZONTAL_DIRECTIONS {
            let neighbor = relative(pos, direction, 1);
            if self
                .satisfying_blocks
                .as_deref()
                .is_some_and(|tag| world.has_block_tag(neighbor, tag))
            {
                satisfying += 1;
            }
            if world.block_id(neighbor) == block {
                leaves += 1;
            }
            if satisfying == self.nearby_satisfying_blocks_required
                && leaves == self.nearby_same_leaves_required
            {
                world.play_ambient(AmbientSound::new(sound.as_ref(), SoundOrigin::Local(pos)));
                return;
            }
        }
    }
}

fn read_non_negative<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    let value = i32::deserialize(deserializer)?;
    if value < 0 {
        return Err(serde::de::Error::custom("value must be non-negative"));
    }
    Ok(value)
}

fn write_non_negative<S: serde::Serializer>(value: &i32, serializer: S) -> Result<S::Ok, S::Error> {
    if *value < 0 {
        return Err(serde::ser::Error::custom("value must be non-negative"));
    }
    serializer.serialize_i32(*value)
}

fn read_range<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f32>, D::Error> {
    Ok(Value::deserialize(deserializer)?
        .as_f64()
        .map(|range| range as f32))
}

fn normalize_identifier<E: serde::de::Error>(name: String) -> Result<String, E> {
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name.as_str()));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    if namespace.contains('/')
        || path.contains(':')
        || !namespace.chars().chain(path.chars()).all(identifier_char)
        || namespace.len() + path.len() + 1 > i16::MAX as usize
    {
        return Err(E::custom(format_args!("invalid identifier {name}")));
    }
    Ok(format!("{namespace}:{path}"))
}

fn read_identifier<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    normalize_identifier(String::deserialize(deserializer)?)
}

fn read_optional_identifier<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(normalize_identifier)
        .transpose()
}
