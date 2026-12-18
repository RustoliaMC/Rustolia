use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::ops::RangeInclusive;
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::Value;

use crate::noise::{Noise, SimplexNoise};
use crate::random::{LegacyRandomSource, WorldgenRandom};

use super::super::{
    BlockAndLightGetter, BlockPos, Direction, DryFoliageColor, FoliageColor, GrassColor,
    LevelReader, LightLayer, MobCategory, material::Fluid,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Precipitation {
    None,
    Rain,
    Snow,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TemperatureModifier {
    #[default]
    None,
    Frozen,
}

impl TemperatureModifier {
    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GrassColorModifier {
    #[default]
    None,
    DarkForest,
    Swamp,
}

impl GrassColorModifier {
    fn is_none(&self) -> bool {
        *self == Self::None
    }

    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::DarkForest => "dark_forest",
            Self::Swamp => "swamp",
        }
    }

    pub fn modify_color(self, x: f64, z: f64, base_color: i32) -> i32 {
        match self {
            Self::None => base_color,
            Self::DarkForest => {
                (((base_color & 0xfe_fefe) + 2_634_762) >> 1) | 0xff00_0000_u32 as i32
            }
            Self::Swamp => {
                if f64::from(noise().info.get_2d(x * 0.0225, z * 0.0225)) < -0.1 {
                    -11766212
                } else {
                    -9801671
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct BiomeSpecialEffects {
    #[serde(
        serialize_with = "serialize_color",
        deserialize_with = "deserialize_color"
    )]
    pub water_color: i32,
    #[serde(
        rename = "foliage_color",
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_color",
        deserialize_with = "deserialize_optional_color"
    )]
    pub foliage_color_override: Option<i32>,
    #[serde(
        rename = "dry_foliage_color",
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_color",
        deserialize_with = "deserialize_optional_color"
    )]
    pub dry_foliage_color_override: Option<i32>,
    #[serde(
        rename = "grass_color",
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_color",
        deserialize_with = "deserialize_optional_color"
    )]
    pub grass_color_override: Option<i32>,
    #[serde(default, skip_serializing_if = "GrassColorModifier::is_none")]
    pub grass_color_modifier: GrassColorModifier,
}

impl BiomeSpecialEffects {
    pub const fn new(water_color: i32) -> Self {
        Self {
            water_color,
            foliage_color_override: None,
            dry_foliage_color_override: None,
            grass_color_override: None,
            grass_color_modifier: GrassColorModifier::None,
        }
    }
}

fn rgb_text(color: i32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

fn read_rgb(value: Value) -> Option<i32> {
    if let Value::String(hex) = value {
        let hex = hex.strip_prefix('#')?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return Some(i32::from_str_radix(hex, 16).ok()? | 0xff00_0000_u32 as i32);
    }
    if let Some(integer) = value.as_i64() {
        return Some(integer as i32);
    }
    let [r, g, b] = value.as_array()?.as_slice() else {
        return None;
    };
    let channel = |v: &Value| Some(((v.as_f64()? as f32) * 255.0).floor() as i32);
    Some(0xff00_0000_u32 as i32 | (channel(r)? << 16) | (channel(g)? << 8) | channel(b)?)
}

fn serialize_color<S: Serializer>(color: &i32, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&rgb_text(*color))
}

fn serialize_optional_color<S: Serializer>(
    color: &Option<i32>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match color {
        Some(color) => serialize_color(color, serializer),
        None => serializer.serialize_none(),
    }
}

fn deserialize_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    read_rgb(Value::deserialize(deserializer)?)
        .ok_or_else(|| de::Error::custom("invalid biome RGB color"))
}

fn deserialize_optional_color<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i32>, D::Error> {
    deserialize_color(deserializer).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct ClimateSettings {
    pub has_precipitation: bool,
    pub temperature: f32,
    pub downfall: f32,
    #[serde(default, skip_serializing_if = "TemperatureModifier::is_none")]
    pub temperature_modifier: TemperatureModifier,
}

struct BiomeNoise {
    temperature: SimplexNoise,
    frozen: [SimplexNoise; 3],
    info: SimplexNoise,
}

fn noise() -> &'static BiomeNoise {
    static NOISE: OnceLock<BiomeNoise> = OnceLock::new();
    NOISE.get_or_init(|| {
        let mut frozen = WorldgenRandom::new(LegacyRandomSource::new(3456));
        BiomeNoise {
            temperature: SimplexNoise::with_discarded_offset(
                &mut WorldgenRandom::new(LegacyRandomSource::new(1234)),
                true,
            ),
            info: SimplexNoise::with_discarded_offset(
                &mut WorldgenRandom::new(LegacyRandomSource::new(2345)),
                true,
            ),
            frozen: std::array::from_fn(|_| SimplexNoise::with_discarded_offset(&mut frozen, true)),
        }
    })
}

impl ClimateSettings {
    pub fn temperature_at(self, [x, y, z]: BlockPos, sea_level: i32) -> f32 {
        let noises = noise();
        let mut adjusted = self.temperature;
        if self.temperature_modifier == TemperatureModifier::Frozen {
            let (x, z) = (f64::from(x), f64::from(z));
            let mut frozen = 0.0;
            for (layer, (frequency, amplitude)) in
                noises
                    .frozen
                    .iter()
                    .zip([(1.0, 0.14285715), (0.5, 0.2857143), (0.25, 0.5714286)])
            {
                frozen += layer.get_2d((x * 0.05) * frequency, (z * 0.05) * frequency) * amplitude;
            }
            let ice = f64::from(frozen * 7.0) + f64::from(noises.info.get_2d(x * 0.2, z * 0.2));
            if ice < 0.3 && f64::from(noises.info.get_2d(x * 0.09, z * 0.09)) < 0.8 {
                adjusted = 0.2;
            }
        }
        let snow = sea_level.wrapping_add(17);
        if y <= snow {
            return adjusted;
        }
        let variation = noises
            .temperature
            .get_2d(f64::from(x as f32 / 8.0), f64::from(z as f32 / 8.0))
            * 8.0;
        adjusted - (variation + y as f32 - snow as f32) * 0.05 / 40.0
    }

    fn texture_coordinates(self) -> (f64, f64) {
        (
            f64::from(self.temperature.clamp(0.0, 1.0)),
            f64::from(self.downfall.clamp(0.0, 1.0)),
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Biome<C, F, A> {
    #[serde(flatten)]
    pub climate: ClimateSettings,
    #[serde(default)]
    pub attributes: A,
    pub effects: BiomeSpecialEffects,
    #[serde(flatten)]
    pub generation: BiomeGenerationSettings<C, F>,
}

impl<C, F, A> Biome<C, F, A> {
    pub fn decode_network(input: Value) -> Result<Self, serde_json::Error>
    where
        A: de::DeserializeOwned + Default,
    {
        let climate = serde_json::from_value(input.clone())?;
        let effects = serde_json::from_value(input.get("effects").cloned().unwrap_or_default())?;
        let attributes = input
            .get("attributes")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            climate,
            attributes,
            effects,
            generation: BiomeGenerationSettings::default(),
        })
    }

    pub fn warm_enough_to_rain(&self, pos: BlockPos, sea_level: i32) -> bool {
        self.climate.temperature_at(pos, sea_level) >= 0.15
    }

    pub fn precipitation_at(&self, pos: BlockPos, sea_level: i32) -> Precipitation {
        if !self.climate.has_precipitation {
            Precipitation::None
        } else if self.warm_enough_to_rain(pos, sea_level) {
            Precipitation::Rain
        } else {
            Precipitation::Snow
        }
    }

    pub fn should_melt_frozen_ocean_iceberg_slightly(&self, pos: BlockPos, sea_level: i32) -> bool {
        self.climate.temperature_at(pos, sea_level) > 0.1
    }

    pub fn should_freeze<W: LevelReader>(
        &self,
        level: &W,
        pos: BlockPos,
        check_neighbors: bool,
    ) -> bool {
        if self.warm_enough_to_rain(pos, level.sea_level())
            || level.is_outside_build_height(pos[1])
            || BlockAndLightGetter::brightness(level, LightLayer::Block, pos) >= 10
        {
            return false;
        }
        let state = level.state(pos);
        level.fluid_state(&state).fluid() == Fluid::Water
            && level.is_liquid_block(&state)
            && (!check_neighbors
                || [
                    Direction::West,
                    Direction::East,
                    Direction::North,
                    Direction::South,
                ]
                .into_iter()
                .any(|d| !level.is_water_at(d.offset(pos))))
    }

    pub fn should_snow<W: LevelReader>(
        &self,
        level: &W,
        pos: BlockPos,
        can_survive: impl FnOnce(&W, BlockPos) -> bool,
    ) -> bool {
        if self.precipitation_at(pos, level.sea_level()) != Precipitation::Snow
            || level.is_outside_build_height(pos[1])
            || BlockAndLightGetter::brightness(level, LightLayer::Block, pos) >= 10
        {
            return false;
        }
        let state = level.state(pos);
        (level.is_air(&state) || level.block_key(&state) == "minecraft:snow")
            && can_survive(level, pos)
    }

    pub fn grass_color(&self, colors: GrassColor<'_>, x: f64, z: f64) -> i32 {
        let (t, rain) = self.climate.texture_coordinates();
        let base = self
            .effects
            .grass_color_override
            .unwrap_or_else(|| colors.get(t, rain));
        self.effects.grass_color_modifier.modify_color(x, z, base)
    }

    pub fn foliage_color(&self, colors: FoliageColor<'_>) -> i32 {
        let (t, rain) = self.climate.texture_coordinates();
        self.effects
            .foliage_color_override
            .unwrap_or_else(|| colors.get(t, rain))
    }

    pub fn dry_foliage_color(&self, colors: DryFoliageColor<'_>) -> i32 {
        let (t, rain) = self.climate.texture_coordinates();
        self.effects
            .dry_foliage_color_override
            .unwrap_or_else(|| colors.get(t, rain))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct BiomeGenerationSettings<C, F> {
    pub carvers: Vec<C>,
    pub features: Vec<Vec<F>>,
}

impl<C, F> Default for BiomeGenerationSettings<C, F> {
    fn default() -> Self {
        Self {
            carvers: vec![],
            features: vec![],
        }
    }
}

impl<C, F: PartialEq> BiomeGenerationSettings<C, F> {
    pub fn add_feature(&mut self, step: usize, feature: F) -> Result<(), usize> {
        let count = step.checked_add(1).ok_or(step)?;
        if count > self.features.len() {
            self.features
                .try_reserve(count - self.features.len())
                .map_err(|_| step)?;
            self.features.resize_with(count, Vec::new);
        }
        self.features.get_mut(step).ok_or(step)?.push(feature);
        Ok(())
    }

    pub fn add_carver(&mut self, carver: C) {
        self.carvers.push(carver);
    }
    pub fn has_feature(&self, feature: &F) -> bool {
        self.features.iter().flatten().any(|f| f == feature)
    }

    pub fn bone_meal_features<'a, T: 'a>(
        &'a self,
        features: impl FnMut(&'a F) -> Vec<&'a T>,
        mut can_spawn_from_bone_meal: impl FnMut(&T) -> bool,
    ) -> Vec<&'a T> {
        self.features
            .iter()
            .flatten()
            .flat_map(features)
            .filter(|f| can_spawn_from_bone_meal(f))
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpawnerData<T, C = RangeInclusive<i32>> {
    pub entity_type: T,
    pub count: C,
}

impl<T, C> SpawnerData<T, C> {
    pub fn new(entity_type: T, category: MobCategory, pig: T, count: C) -> Self {
        Self {
            entity_type: if category == MobCategory::Misc {
                pig
            } else {
                entity_type
            },
            count,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WeightedSpawn<T, C> {
    pub weight: u32,
    pub spawn: SpawnerData<T, C>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobSpawnCost {
    pub energy_budget: f64,
    pub charge: f64,
}

type SpawnList<T, C> = Vec<WeightedSpawn<T, C>>;

#[derive(Clone, Debug)]
pub struct MobSpawnSettings<T, C = RangeInclusive<i32>> {
    by_category: BTreeMap<MobCategory, SpawnList<T, C>>,
    costs: HashMap<T, MobSpawnCost>,
}

impl<T, C> Default for MobSpawnSettings<T, C> {
    fn default() -> Self {
        Self {
            by_category: BTreeMap::new(),
            costs: HashMap::new(),
        }
    }
}

impl<T: Eq + Hash, C> MobSpawnSettings<T, C> {
    pub const DEFAULT_CREATURE_WORLD_GEN_SPAWN_PROBABILITY: f32 = 0.1;

    pub fn no_spawns() -> Self {
        Self {
            by_category: MobCategory::ALL
                .into_iter()
                .map(|cat| (cat, vec![]))
                .collect(),
            costs: HashMap::new(),
        }
    }

    pub fn mobs_to_spawn(&self, category: MobCategory) -> &[WeightedSpawn<T, C>] {
        self.mobs_in_category(category).unwrap_or_default()
    }

    pub fn mobs_in_category(&self, category: MobCategory) -> Option<&[WeightedSpawn<T, C>]> {
        self.by_category.get(&category).map(Vec::as_slice)
    }

    pub fn defined_categories(&self) -> impl Iterator<Item = MobCategory> + '_ {
        self.by_category.keys().copied()
    }
    pub fn add_spawn(&mut self, category: MobCategory, weight: u32, spawn: SpawnerData<T, C>) {
        self.by_category
            .entry(category)
            .or_default()
            .push(WeightedSpawn { weight, spawn });
    }
    pub fn add_all_spawns(
        &mut self,
        category: MobCategory,
        spawns: impl IntoIterator<Item = WeightedSpawn<T, C>>,
    ) {
        self.by_category.entry(category).or_default().extend(spawns);
    }
    pub fn clear_category(&mut self, category: MobCategory) {
        self.by_category.insert(category, vec![]);
    }
    pub fn dont_override(&mut self, category: MobCategory) {
        self.by_category.remove(&category);
    }
    pub fn add_mob_spawn_cost(&mut self, entity_type: T, charge: f64, energy_budget: f64) {
        self.costs.insert(
            entity_type,
            MobSpawnCost {
                energy_budget,
                charge,
            },
        );
    }
    pub fn add_all_costs(&mut self, costs: impl IntoIterator<Item = (T, MobSpawnCost)>) {
        self.costs.extend(costs);
    }
    pub fn mob_spawn_cost(&self, entity_type: &T) -> Option<MobSpawnCost> {
        self.costs.get(entity_type).copied()
    }
    pub fn all_spawn_costs(&self) -> &HashMap<T, MobSpawnCost> {
        &self.costs
    }

    pub fn choose_spawn(
        &self,
        category: MobCategory,
        random_below: impl FnOnce(u32) -> u32,
    ) -> Option<&SpawnerData<T, C>> {
        let options = self.mobs_to_spawn(category);
        let total = options
            .iter()
            .try_fold(0_u32, |sum, spawn| sum.checked_add(spawn.weight))?;
        if total == 0 || total > i32::MAX as u32 {
            return None;
        }
        let mut index = random_below(total);
        for option in options {
            if index < option.weight {
                return Some(&option.spawn);
            }
            index -= option.weight;
        }
        None
    }
}
