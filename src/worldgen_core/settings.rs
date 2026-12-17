//! Noise settings, decoration order and dimension registry assembly.

use super::{
    aquifer::{AquiferBlock, AquiferConfig, FluidStatus},
    block_codec, default_block,
    random::RandomAlgorithm,
};
pub use crate::worldgen_density::presets::{ChunkGenerator, LevelStem};
use crate::worldgen_density::presets::{END, NETHER, OVERWORLD, WorldPreset};
use crate::{
    climate::{Parameter, quantize, unquantize},
    phys::BlockPos,
    registry::BlockState,
    worldgen_density::{
        DensityFunction, DensitySamplerSet, SamplerContext, material::MaterialRule,
    },
    worldgen_placement::GenerationHeight,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decoration {
    RawGeneration,
    Lakes,
    LocalModifications,
    UndergroundStructures,
    SurfaceStructures,
    Strongholds,
    UndergroundOres,
    UndergroundDecoration,
    FluidSprings,
    VegetalDecoration,
    TopLayerModification,
}

pub struct GenerationStep;

impl GenerationStep {
    pub const DECORATION: [Decoration; 11] = [
        Decoration::RawGeneration,
        Decoration::Lakes,
        Decoration::LocalModifications,
        Decoration::UndergroundStructures,
        Decoration::SurfaceStructures,
        Decoration::Strongholds,
        Decoration::UndergroundOres,
        Decoration::UndergroundDecoration,
        Decoration::FluidSprings,
        Decoration::VegetalDecoration,
        Decoration::TopLayerModification,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "NoiseBounds")]
pub struct NoiseSettings {
    pub min_y: i32,
    pub height: i32,
}

#[derive(Deserialize)]
struct NoiseBounds {
    min_y: i32,
    height: i32,
}

impl TryFrom<NoiseBounds> for NoiseSettings {
    type Error = &'static str;

    fn try_from(bounds: NoiseBounds) -> Result<Self, Self::Error> {
        Self::new(bounds.min_y, bounds.height)
    }
}

impl NoiseSettings {
    pub const Y_SIZE: i32 = 4064;
    pub const MIN_Y: i32 = -2032;
    pub const MAX_Y: i32 = 2031;
    pub const OVERWORLD: Self = Self {
        min_y: -64,
        height: 384,
    };
    pub const NETHER: Self = Self {
        min_y: 0,
        height: 128,
    };
    pub const END: Self = Self::NETHER;
    pub const CAVES: Self = Self {
        min_y: -64,
        height: 192,
    };
    pub const FLOATING_ISLANDS: Self = Self {
        min_y: 0,
        height: 256,
    };

    pub fn new(min_y: i32, height: i32) -> Result<Self, &'static str> {
        if !(Self::MIN_Y..=Self::MAX_Y).contains(&min_y) || !(0..=Self::Y_SIZE).contains(&height) {
            return Err("noise settings outside dimension bounds");
        }
        if min_y + height > Self::MAX_Y + 1 {
            return Err("min_y + height exceeds the dimension ceiling");
        }
        if height % 16 != 0 || min_y % 16 != 0 {
            return Err("min_y and height must be multiples of 16");
        }
        Ok(Self { min_y, height })
    }

    pub fn clamp_to_height(self, bounds: GenerationHeight) -> Self {
        let min_y = self.min_y.max(bounds.min_y);
        let height = (self.min_y + self.height).min(bounds.min_y + bounds.height) - min_y;
        Self { min_y, height }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseRouter {
    pub temperature: DensityFunction,
    pub vegetation: DensityFunction,
    pub continents: DensityFunction,
    pub erosion: DensityFunction,
    pub depth: DensityFunction,
    pub ridges: DensityFunction,
    pub chunk_surface_level: DensityFunction,
    pub final_density: DensityFunction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebugFunctionEntry {
    pub label: String,
    pub function: DensityFunction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseGeneratorSettings {
    pub noise: NoiseSettings,
    #[serde(with = "block_codec")]
    pub default_block: BlockState,
    #[serde(with = "block_codec")]
    pub default_fluid: BlockState,
    pub noise_router: NoiseRouter,
    #[serde(alias = "surface_rule")]
    pub material_rule: MaterialRule,
    #[serde(default)]
    pub aquifers_enabled: bool,
    #[serde(default = "enabled")]
    pub ore_veins_enabled: bool,
    pub spawn_target: Vec<SpawnTargetPoint>,
    pub sea_level: i32,
    pub disable_mob_generation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquifers: Option<AquiferConfig>,
    pub legacy_random_source: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub debug_functions: Vec<DebugFunctionEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum NoiseSettingsHolder {
    Reference(String),
    Inline(Box<NoiseGeneratorSettings>),
}

impl<'de> Deserialize<'de> for NoiseSettingsHolder {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(id) => super::identifier(&id)
                .map(Self::Reference)
                .ok_or_else(|| serde::de::Error::custom("invalid noise settings identifier")),
            value => serde_json::from_value(value)
                .map(Self::Inline)
                .map_err(serde::de::Error::custom),
        }
    }
}

fn enabled() -> bool {
    true
}

impl NoiseGeneratorSettings {
    pub const KEYS: [&'static str; 7] = [
        "minecraft:overworld",
        "minecraft:large_biomes",
        "minecraft:amplified",
        "minecraft:nether",
        "minecraft:end",
        "minecraft:caves",
        "minecraft:floating_islands",
    ];

    pub fn random_algorithm(&self) -> RandomAlgorithm {
        if self.legacy_random_source {
            RandomAlgorithm::Legacy
        } else {
            RandomAlgorithm::Xoroshiro
        }
    }

    /// The vanilla generator gives lava priority below both the lava and sea levels.
    pub fn fluid_picker(&self) -> impl Fn(BlockPos) -> FluidStatus<BlockState> + use<> {
        self.fluid_picker_with_debug(false)
    }

    pub fn fluid_picker_with_debug(
        &self,
        disable_fluid_generation: bool,
    ) -> impl Fn(BlockPos) -> FluidStatus<BlockState> + use<> {
        let sea_level = self.sea_level;
        let default_fluid = self.default_fluid.clone();
        move |[_, y, _]| {
            if disable_fluid_generation {
                FluidStatus {
                    level: NoiseSettings::MIN_Y * 2,
                    fluid: BlockState::air(),
                }
            } else if y < (-54).min(sea_level) {
                FluidStatus {
                    level: -54,
                    fluid: BlockState::lava(),
                }
            } else {
                FluidStatus {
                    level: sea_level,
                    fluid: default_fluid.clone(),
                }
            }
        }
    }

    pub fn bootstrap() -> BTreeMap<&'static str, Self> {
        Self::KEYS
            .into_iter()
            .zip([
                overworld("overworld", "overworld"),
                overworld("overworld_large_biomes", "overworld_large_biomes"),
                overworld("overworld", "overworld_amplified"),
                other_preset(OtherPreset::Nether),
                other_preset(OtherPreset::End),
                other_preset(OtherPreset::Caves),
                other_preset(OtherPreset::FloatingIslands),
            ])
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnTargetPoint(pub BTreeMap<String, Parameter>);

fn interval_bounds(value: &Value) -> Option<(f32, f32)> {
    let read = |v: &Value| v.as_number()?.to_string().parse::<f32>().ok();
    match value {
        Value::Number(_) => read(value).map(|point| (point, point)),
        Value::Array(values) => {
            let [min, max] = values.as_slice() else {
                return None;
            };
            Some((read(min)?, read(max)?))
        }
        Value::Object(fields) => Some((read(fields.get("min")?)?, read(fields.get("max")?)?)),
        _ => None,
    }
}

impl<'de> Deserialize<'de> for SpawnTargetPoint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        BTreeMap::<String, Value>::deserialize(d)?
            .into_iter()
            .map(|(key, value)| {
                let key = super::identifier(&key)
                    .ok_or_else(|| serde::de::Error::custom("invalid spawn density key"))?;
                let (min, max) = interval_bounds(&value).ok_or_else(|| {
                    serde::de::Error::custom("expected a climate point or interval")
                })?;
                if !(-2.0..=2.0).contains(&min) || !(-2.0..=2.0).contains(&max) || min > max {
                    return Err(serde::de::Error::custom("invalid climate interval"));
                }
                Ok((
                    key,
                    Parameter {
                        min: quantize(min),
                        max: quantize(max),
                    },
                ))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }
}

impl Serialize for SpawnTargetPoint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (key, interval) in &self.0 {
            let (min, max) = (unquantize(interval.min), unquantize(interval.max));
            if min == max {
                map.serialize_entry(key, &min)?;
            } else {
                map.serialize_entry(key, &[min, max])?;
            }
        }
        map.end()
    }
}

impl SpawnTargetPoint {
    pub fn sample_fitness<S: DensitySamplerSet>(
        &self,
        samplers: &mut S,
        context: &mut SamplerContext,
        pos: BlockPos,
    ) -> Result<i64, S::Error> {
        self.0.iter().try_fold(0i64, |sum, (key, parameter)| {
            let value =
                samplers.sample_value(&DensityFunction::Reference(key.clone()), context, pos)?;
            let delta = parameter.distance(quantize(value));
            Ok(sum.wrapping_add(delta.wrapping_mul(delta)))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverworldFunctionSet<T> {
    pub temperature: T,
    pub vegetation: T,
    pub continents: T,
    pub erosion: T,
    pub offset: T,
    pub factor: T,
    pub jaggedness: T,
    pub depth: T,
    pub sloped_cheese: T,
    pub preliminary_surface_level: T,
    pub chunk_surface_level: T,
    pub final_density: T,
}

impl<T> OverworldFunctionSet<T> {
    pub fn map<U>(&self, mut f: impl FnMut(&T) -> U) -> OverworldFunctionSet<U> {
        OverworldFunctionSet {
            temperature: f(&self.temperature),
            vegetation: f(&self.vegetation),
            continents: f(&self.continents),
            erosion: f(&self.erosion),
            offset: f(&self.offset),
            factor: f(&self.factor),
            jaggedness: f(&self.jaggedness),
            depth: f(&self.depth),
            sloped_cheese: f(&self.sloped_cheese),
            preliminary_surface_level: f(&self.preliminary_surface_level),
            chunk_surface_level: f(&self.chunk_surface_level),
            final_density: f(&self.final_density),
        }
    }
}

impl OverworldFunctionSet<String> {
    pub fn keys(climate: &str, terrain: &str) -> Self {
        Self {
            temperature: format!("minecraft:{climate}/temperature"),
            vegetation: format!("minecraft:{climate}/vegetation"),
            continents: format!("minecraft:{climate}/continents"),
            erosion: format!("minecraft:{climate}/erosion"),
            offset: format!("minecraft:{terrain}/offset"),
            factor: format!("minecraft:{terrain}/factor"),
            jaggedness: format!("minecraft:{terrain}/jaggedness"),
            depth: format!("minecraft:{terrain}/depth"),
            sloped_cheese: format!("minecraft:{terrain}/sloped_cheese"),
            preliminary_surface_level: format!("minecraft:{terrain}/preliminary_surface_level"),
            chunk_surface_level: format!("minecraft:{terrain}/chunk_surface_level"),
            final_density: format!("minecraft:{terrain}/final_density"),
        }
    }
}

fn density(value: Value) -> DensityFunction {
    serde_json::from_value(value).expect("valid builtin density function")
}

fn noise(id: &str, xz: f64, y: f64) -> DensityFunction {
    density(json!({"type":"minecraft:noise", "noise":id, "xz_scale":xz, "y_scale":y}))
}

fn debug_entries(entries: &[(&str, &DensityFunction)]) -> Vec<DebugFunctionEntry> {
    entries
        .iter()
        .map(|&(label, function)| DebugFunctionEntry {
            label: label.into(),
            function: function.clone(),
        })
        .collect()
}

fn overworld(climate: &str, terrain: &str) -> NoiseGeneratorSettings {
    let keys = OverworldFunctionSet::keys(climate, terrain);
    let functions = keys.map(|name| DensityFunction::Reference(name.clone()));
    let ridges_key = "minecraft:overworld/ridges";
    let ridges = DensityFunction::Reference(ridges_key.into());
    let pv = density(json!({"type":"minecraft:mul","right":-3.0,"left":{
        "type":"minecraft:add","right":-1.0f32/3.0,"left":{
            "type":"minecraft:abs","input":{"type":"minecraft:add","right":-2.0f32/3.0,
            "left":{"type":"minecraft:abs","input":ridges_key}}
        }
    }}));
    let debug_functions = debug_entries(&[
        ("N", &functions.final_density),
        ("T", &functions.temperature),
        ("V", &functions.vegetation),
        ("C", &functions.continents),
        ("E", &functions.erosion),
        ("D", &functions.depth),
        ("W", &ridges),
        ("PV", &pv),
        ("PS", &functions.preliminary_surface_level),
    ]);
    let spawn_target = [(-1.0, -0.16), (0.16, 1.0)].map(|(low, high)| {
        let parameter = |min, max| Parameter {
            min: quantize(min),
            max: quantize(max),
        };
        SpawnTargetPoint(
            [
                (ridges_key.into(), parameter(low, high)),
                (keys.continents.clone(), parameter(-0.11, 1.0)),
                (keys.temperature.clone(), parameter(-1.0, 1.0)),
                (keys.vegetation.clone(), parameter(-1.0, 1.0)),
                (keys.erosion.clone(), parameter(-1.0, 1.0)),
            ]
            .into_iter()
            .collect(),
        )
    });
    let aquifers = AquiferConfig {
        barrier: noise("minecraft:aquifer_barrier", 1.0, 0.5),
        fluid_level_floodedness: noise("minecraft:aquifer_fluid_level_floodedness", 1.0, 0.67),
        fluid_level_spread: noise("minecraft:aquifer_fluid_level_spread", 1.0, 1.0 / 1.4),
        lava: noise("minecraft:aquifer_lava", 1.0, 1.0),
        exclusion: density(json!({"type":"minecraft:min",
            "left":{"type":"minecraft:sub","left":-0.225,"right":functions.erosion},
            "right":{"type":"minecraft:max","left":{"type":"minecraft:sub","left":functions.depth,"right":0.9},"right":0.0}
        })),
        surface_level: functions.preliminary_surface_level,
    };
    NoiseGeneratorSettings {
        noise: NoiseSettings::OVERWORLD,
        default_block: default_block("minecraft:stone"),
        default_fluid: default_block("minecraft:water"),
        noise_router: NoiseRouter {
            temperature: functions.temperature,
            vegetation: functions.vegetation,
            continents: functions.continents,
            erosion: functions.erosion,
            depth: functions.depth,
            ridges,
            chunk_surface_level: functions.chunk_surface_level,
            final_density: functions.final_density,
        },
        material_rule: MaterialRule::Reference("minecraft:overworld".into()),
        spawn_target: spawn_target.into(),
        sea_level: 63,
        disable_mob_generation: false,
        aquifers_enabled: true,
        ore_veins_enabled: true,
        aquifers: Some(aquifers),
        legacy_random_source: false,
        debug_functions,
    }
}

#[derive(Clone, Copy)]
enum OtherPreset {
    Nether,
    End,
    Caves,
    FloatingIslands,
}

fn other_preset(preset: OtherPreset) -> NoiseGeneratorSettings {
    use OtherPreset::*;
    let (shape, sea_level, material, block, fluid) = match preset {
        Nether => (NoiseSettings::NETHER, 32, "nether", "netherrack", "lava"),
        End => (NoiseSettings::END, 0, "end", "end_stone", "air"),
        Caves => (
            NoiseSettings::CAVES,
            32,
            "overworld_caves",
            "stone",
            "water",
        ),
        FloatingIslands => (
            NoiseSettings::FLOATING_ISLANDS,
            -64,
            "overworld_floating_islands",
            "stone",
            "water",
        ),
    };
    let (bottom, top, bottom_density, top_density, base, cell_xz, cell_y) = match preset {
        Nether => (
            [-8, 24],
            [104, 128],
            2.5,
            0.9375,
            "nether/base_3d_noise",
            4,
            8,
        ),
        Caves => (
            [-72, -40],
            [104, 128],
            2.5,
            0.9375,
            "nether/base_3d_noise",
            4,
            8,
        ),
        End => (
            [4, 32],
            [56, 312],
            -0.234375,
            -23.4375,
            "end/sloped_cheese",
            8,
            4,
        ),
        FloatingIslands => (
            [4, 32],
            [184, 440],
            -0.234375,
            -23.4375,
            "end/base_3d_noise",
            8,
            4,
        ),
    };
    let gradient = |[from, to]: [i32; 2], first: f32, second: f32| {
        json!({"type":"minecraft:gradient","axis":"y",
        "from_coordinate":from,"to_coordinate":to,"from_value":first,"to_value":second})
    };
    let slide = json!({"type":"minecraft:lerp","alpha":gradient(bottom, 0.0, 1.0),
        "first":bottom_density,"second":{"type":"minecraft:lerp","alpha":gradient(top, 1.0, 0.0),
        "first":top_density,"second":format!("minecraft:{base}")}});
    let final_density = density(json!({"type":"minecraft:add",
        "left":{"type":"minecraft:squeeze","input":{"type":"minecraft:interpolated",
        "cell_size_xz":cell_xz,"cell_size_y":cell_y,"input":{
            "type":"minecraft:mul","left":{"type":"minecraft:blend_density","input":slide},"right":0.64
        }}}, "right":{"type":"minecraft:beardifier"}}));
    let zero = || density(json!(0.0));
    let mut router = NoiseRouter {
        temperature: zero(),
        vegetation: zero(),
        continents: zero(),
        erosion: zero(),
        depth: zero(),
        ridges: zero(),
        chunk_surface_level: zero(),
        final_density,
    };
    match preset {
        Nether => {
            router.temperature = noise("minecraft:nether/temperature", 0.25, 0.0);
            router.vegetation = noise("minecraft:nether/vegetation", 0.25, 0.0);
        }
        End => router.erosion = DensityFunction::Reference("minecraft:end/islands".into()),
        _ => {}
    }
    let debug_functions = match preset {
        Nether => debug_entries(&[
            ("N", &router.final_density),
            ("T", &router.temperature),
            ("V", &router.vegetation),
        ]),
        End => debug_entries(&[("N", &router.final_density), ("IS", &router.erosion)]),
        _ => debug_entries(&[("N", &router.final_density)]),
    };
    NoiseGeneratorSettings {
        noise: shape,
        default_block: default_block(&format!("minecraft:{block}")),
        default_fluid: default_block(&format!("minecraft:{fluid}")),
        noise_router: router,
        material_rule: MaterialRule::Reference(format!("minecraft:{material}")),
        spawn_target: Vec::new(),
        sea_level,
        disable_mob_generation: matches!(preset, End),
        aquifers_enabled: false,
        ore_veins_enabled: false,
        aquifers: None,
        legacy_random_source: true,
        debug_functions,
    }
}

const BUILTIN_ORDER: [&str; 3] = [OVERWORLD, NETHER, END];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorldDimensions(WorldPreset);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialWorldProperty {
    None,
    Flat,
    Debug,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompleteDimensions {
    pub dimensions: Vec<(String, LevelStem)>,
    pub stable: bool,
    pub special_world_property: SpecialWorldProperty,
}

impl WorldDimensions {
    pub fn new(dimensions: BTreeMap<String, LevelStem>) -> Result<Self, &'static str> {
        if !dimensions.contains_key(OVERWORLD) {
            return Err("overworld settings missing");
        }
        Ok(Self(WorldPreset { dimensions }))
    }

    pub fn overworld(&self) -> &ChunkGenerator {
        &self.0.dimensions[OVERWORLD].generator
    }

    pub fn get(&self, key: &str) -> Option<&LevelStem> {
        self.0.dimensions.get(&super::identifier(key)?)
    }

    pub fn levels(&self) -> impl Iterator<Item = &str> {
        self.0.dimensions.keys().map(String::as_str)
    }

    pub fn replace_overworld_generator(&mut self, generator: ChunkGenerator) {
        self.0.dimensions.get_mut(OVERWORLD).unwrap().generator = generator;
    }

    pub fn is_debug(&self) -> bool {
        matches!(self.overworld(), ChunkGenerator::Debug)
    }

    pub fn bake(&self, base: &BTreeMap<String, LevelStem>) -> CompleteDimensions {
        let mut all = self.0.dimensions.clone();
        all.extend(base.clone());
        let special_world_property = match all[OVERWORLD].generator {
            ChunkGenerator::Flat { .. } => SpecialWorldProperty::Flat,
            ChunkGenerator::Debug => SpecialWorldProperty::Debug,
            ChunkGenerator::Noise { .. } => SpecialWorldProperty::None,
        };
        let stable = BUILTIN_ORDER.iter().all(|&key| all.contains_key(key))
            && all.iter().all(|(key, stem)| is_stable(key, stem));
        let mut dimensions: Vec<_> = BUILTIN_ORDER
            .into_iter()
            .filter_map(|key| all.remove_entry(key))
            .collect();
        dimensions.extend(all);
        CompleteDimensions {
            dimensions,
            stable,
            special_world_property,
        }
    }
}

fn is_stable(key: &str, stem: &LevelStem) -> bool {
    fn is_id(value: &Value, expected: &str) -> bool {
        value.as_str().and_then(super::identifier).as_deref() == Some(expected)
    }
    let multi = |source: &Value, preset: &str| {
        is_id(&source["type"], "minecraft:multi_noise") && is_id(&source["preset"], preset)
    };
    match key {
        OVERWORLD => {
            (is_id(&stem.dimension_type, OVERWORLD)
                || is_id(&stem.dimension_type, "minecraft:overworld_caves"))
                && match &stem.generator {
                    ChunkGenerator::Noise { biome_source, .. }
                        if is_id(&biome_source["type"], "minecraft:multi_noise") =>
                    {
                        multi(biome_source, OVERWORLD)
                    }
                    _ => true,
                }
        }
        NETHER | END => {
            let ChunkGenerator::Noise {
                biome_source,
                settings,
            } = &stem.generator
            else {
                return false;
            };
            is_id(&stem.dimension_type, key)
                && if key == NETHER {
                    is_id(settings, "minecraft:nether") && multi(biome_source, "minecraft:nether")
                } else {
                    is_id(settings, "minecraft:end")
                        && is_id(&biome_source["type"], "minecraft:the_end")
                }
        }
        _ => false,
    }
}
