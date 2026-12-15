use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::RangeInclusive;

use super::{
    BlockAndLightGetter, BlockPos, ChunkPos, LevelReader, LightLayer, Vec3, material::FluidState,
};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum MobCategory {
    Monster,
    Creature,
    Ambient,
    Axolotls,
    UndergroundWaterCreature,
    WaterCreature,
    WaterAmbient,
    Misc,
}

impl MobCategory {
    pub const ALL: [Self; 8] = [
        Self::Monster,
        Self::Creature,
        Self::Ambient,
        Self::Axolotls,
        Self::UndergroundWaterCreature,
        Self::WaterCreature,
        Self::WaterAmbient,
        Self::Misc,
    ];

    pub const fn cap(self) -> i32 {
        [70, 10, 15, 5, 5, 5, 20, -1][self as usize]
    }
}

pub struct LocalMobCapCalculator<P, F> {
    source: F,
    by_chunk: HashMap<ChunkPos, Vec<P>>,
    counts: HashMap<P, [i32; 8]>,
}

impl<P: Clone + Eq + Hash, F: FnMut(ChunkPos) -> Vec<P>> LocalMobCapCalculator<P, F> {
    pub fn new(source: F) -> Self {
        Self {
            source,
            by_chunk: HashMap::new(),
            counts: HashMap::new(),
        }
    }

    pub fn add_mob(&mut self, chunk: ChunkPos, category: MobCategory) {
        for player in self
            .by_chunk
            .entry(chunk)
            .or_insert_with(|| (self.source)(chunk))
        {
            let count = &mut self.counts.entry(player.clone()).or_default()[category as usize];
            *count = count.wrapping_add(1);
        }
    }

    pub fn can_spawn(&mut self, chunk: ChunkPos, category: MobCategory) -> bool {
        self.by_chunk
            .entry(chunk)
            .or_insert_with(|| (self.source)(chunk))
            .iter()
            .any(|player| {
                self.counts
                    .get(player)
                    .is_none_or(|counts| counts[category as usize] < category.cap())
            })
    }
}

#[derive(Clone, Debug, Default)]
pub struct PotentialCalculator {
    charges: Vec<(BlockPos, f64)>,
}

impl PotentialCalculator {
    pub fn add_charge(&mut self, pos: BlockPos, charge: f64) {
        if charge != 0.0 {
            self.charges.push((pos, charge));
        }
    }

    pub fn potential_energy_change(&self, pos: BlockPos, charge: f64) -> f64 {
        if charge == 0.0 {
            return 0.0;
        }
        self.charges
            .iter()
            .map(|&(center, charge)| {
                let distance = distance_squared(pos.map(f64::from), center.map(f64::from));
                if distance == 0.0 {
                    f64::INFINITY
                } else {
                    charge / distance.sqrt()
                }
            })
            .fold(0.0, |sum, value| sum + value)
            * charge
    }
}

fn distance_squared(a: Vec3, b: Vec3) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| {
            let delta = a - b;
            delta * delta
        })
        .sum()
}

pub trait CustomSpawner<W> {
    fn tick(&mut self, level: &mut W, spawn_enemies: bool);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CustomSpawnRules {
    pub block_light_limit: RangeInclusive<u8>,
    pub sky_light_limit: RangeInclusive<u8>,
}

impl Default for CustomSpawnRules {
    fn default() -> Self {
        Self {
            block_light_limit: 0..=15,
            sky_light_limit: 0..=15,
        }
    }
}

impl CustomSpawnRules {
    pub fn new(block: RangeInclusive<u8>, sky: RangeInclusive<u8>) -> Option<Self> {
        let valid = |r: &RangeInclusive<u8>| !r.is_empty() && *r.end() <= 15;
        (valid(&block) && valid(&sky)).then_some(Self {
            block_light_limit: block,
            sky_light_limit: sky,
        })
    }

    pub fn parse(input: &Value) -> Result<Self, SpawnDataError> {
        let input = input.as_object().ok_or(SpawnDataError::Rules)?;
        let block = input
            .get("block_light_limit")
            .and_then(decode_light_range)
            .unwrap_or((0, 15));
        let sky = input
            .get("sky_light_limit")
            .and_then(decode_light_range)
            .unwrap_or((0, 15));
        let checked = |(min, max): (i32, i32)| {
            let min = u8::try_from(min).ok()?;
            let max = u8::try_from(max).ok()?;
            Some(min..=max)
        };
        Self::new(
            checked(block).ok_or(SpawnDataError::LightRange)?,
            checked(sky).ok_or(SpawnDataError::LightRange)?,
        )
        .ok_or(SpawnDataError::LightRange)
    }

    pub fn save(&self) -> Value {
        let encode = |range: &RangeInclusive<u8>| {
            if range.start() == range.end() {
                json!(range.start())
            } else {
                json!([range.start(), range.end()])
            }
        };
        let mut output = json!({});
        if self.block_light_limit != (0..=15) {
            output["block_light_limit"] = encode(&self.block_light_limit);
        }
        if self.sky_light_limit != (0..=15) {
            output["sky_light_limit"] = encode(&self.sky_light_limit);
        }
        output
    }

    pub fn is_valid_position<W: LevelReader>(&self, pos: BlockPos, level: &W) -> bool {
        self.block_light_limit
            .contains(&BlockAndLightGetter::brightness(
                level,
                LightLayer::Block,
                pos,
            ))
            && self
                .sky_light_limit
                .contains(&level.effective_sky_brightness(pos))
    }
}

fn decode_light_range(value: &Value) -> Option<(i32, i32)> {
    let number = |value: &Value| i32::try_from(value.as_i64()?).ok();
    let (min, max) = if let Some(number) = number(value) {
        (number, number)
    } else if let Some(array) = value.as_array() {
        let [min, max] = array.as_slice() else {
            return None;
        };
        (number(min)?, number(max)?)
    } else {
        (
            number(value.get("min_inclusive")?)?,
            number(value.get("max_inclusive")?)?,
        )
    };
    (min <= max).then_some((min, max))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpawnDataError {
    Entity,
    Rules,
    LightRange,
}

impl std::fmt::Display for SpawnDataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Entity => "spawn data must contain an entity object",
            Self::Rules => "custom spawn rules must be an object",
            Self::LightRange => "light values must be between 0 and 15",
        })
    }
}

impl std::error::Error for SpawnDataError {}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpawnData {
    pub entity_to_spawn: Map<String, Value>,
    pub custom_spawn_rules: Option<CustomSpawnRules>,
    pub equipment: Option<Value>,
}

impl SpawnData {
    pub const ENTITY_TAG: &str = "entity";

    pub fn new(
        mut entity: Map<String, Value>,
        rules: Option<CustomSpawnRules>,
        equipment: Option<Value>,
    ) -> Self {
        if let Some(id) = entity
            .get("id")
            .and_then(Value::as_str)
            .and_then(super::settings::normalize_identifier)
        {
            entity.insert("id".into(), Value::String(id));
        } else {
            entity.remove("id");
        }
        Self {
            entity_to_spawn: entity,
            custom_spawn_rules: rules,
            equipment,
        }
    }

    pub fn parse(input: &Value) -> Result<Self, SpawnDataError> {
        let entity = input
            .get(Self::ENTITY_TAG)
            .and_then(Value::as_object)
            .ok_or(SpawnDataError::Entity)?;
        let rules = input
            .get("custom_spawn_rules")
            .map(CustomSpawnRules::parse)
            .transpose()?;
        let equipment = input.get("equipment").cloned();
        Ok(Self::new(entity.clone(), rules, equipment))
    }

    pub fn save(&self) -> Value {
        let mut output = json!({ "entity": self.entity_to_spawn });
        if let Some(rules) = &self.custom_spawn_rules {
            output["custom_spawn_rules"] = rules.save();
        }
        if let Some(equipment) = &self.equipment {
            output["equipment"] = equipment.clone();
        }
        output
    }

    pub fn entity_id(&self) -> Option<&str> {
        self.entity_to_spawn.get("id")?.as_str()
    }
}

pub trait Spawner<R> {
    fn set_entity_data(&mut self, data: Map<String, Value>, random: &mut R);

    fn set_entity_id(&mut self, id: &str, random: &mut R) {
        if let Some(id) = super::settings::normalize_identifier(id) {
            self.set_entity_data(Map::from_iter([("id".into(), id.into())]), random);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TooltipColor {
    Gray,
    Blue,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpawnerTooltip {
    pub translation: String,
    pub color: Option<TooltipColor>,
    pub leading_space: bool,
}

pub fn spawner_entity_display_name(
    block_entity_data: Option<&Value>,
    next_spawn_data_key: &str,
    resolve_description: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let id = block_entity_data?
        .get(next_spawn_data_key)?
        .get(SpawnData::ENTITY_TAG)?
        .get("id")?
        .as_str()?;
    let key = super::settings::normalize_identifier(id)?;
    resolve_description(&key)
}

pub fn spawner_tooltip(name: Option<String>) -> Vec<SpawnerTooltip> {
    let line = |translation, color, leading_space| SpawnerTooltip {
        translation,
        color,
        leading_space,
    };
    if let Some(name) = name {
        vec![line(name, Some(TooltipColor::Gray), false)]
    } else {
        vec![
            line(String::new(), None, false),
            line(
                "block.minecraft.spawner.desc1".into(),
                Some(TooltipColor::Gray),
                false,
            ),
            line(
                "block.minecraft.spawner.desc2".into(),
                Some(TooltipColor::Blue),
                true,
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Explosion {
    pub center: Vec3,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ExplosionBlock<'a> {
    pub pos: BlockPos,
    pub key: &'a str,
    pub is_air: bool,
    pub resistance: f32,
    pub fluid: FluidState,
}

#[derive(Clone, Copy, Debug)]
pub struct ExplosionEntity {
    pub pos: Vec3,
    pub is_player: bool,
    pub flying: bool,
}

pub trait ExplosionDamageCalculator {
    fn block_resistance(&self, _explosion: Explosion, block: ExplosionBlock<'_>) -> Option<f32> {
        base_resistance(block)
    }

    fn should_block_explode(
        &self,
        _explosion: Explosion,
        _block: ExplosionBlock<'_>,
        _power: f32,
    ) -> bool {
        true
    }
    fn should_damage_entity(&self, _explosion: Explosion, _entity: ExplosionEntity) -> bool {
        true
    }
    fn knockback_multiplier(&self, _entity: ExplosionEntity) -> f32 {
        1.0
    }

    fn entity_damage_amount(
        &self,
        explosion: Explosion,
        entity: ExplosionEntity,
        exposure: f32,
    ) -> f32 {
        let double_radius = explosion.radius * 2.0;
        let distance =
            distance_squared(entity.pos, explosion.center).sqrt() / f64::from(double_radius);
        let power = (1.0 - distance) * f64::from(exposure);
        ((power * power + power) / 2.0 * 7.0 * f64::from(double_radius) + 1.0) as f32
    }
}

fn base_resistance(block: ExplosionBlock<'_>) -> Option<f32> {
    (!block.is_air || !block.fluid.is_empty()).then(|| {
        if block.resistance.is_nan() {
            block.resistance
        } else {
            block.resistance.max(block.fluid.explosion_resistance())
        }
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultExplosionDamageCalculator;
impl ExplosionDamageCalculator for DefaultExplosionDamageCalculator {}

pub struct SimpleExplosionDamageCalculator {
    pub explodes_blocks: bool,
    pub damages_entities: bool,
    pub knockback: Option<f32>,
    pub immune_blocks: Option<HashSet<String>>,
}

impl ExplosionDamageCalculator for SimpleExplosionDamageCalculator {
    fn block_resistance(&self, _explosion: Explosion, block: ExplosionBlock<'_>) -> Option<f32> {
        match &self.immune_blocks {
            Some(immune) => immune.contains(block.key).then_some(3_600_000.0),
            None => base_resistance(block),
        }
    }

    fn should_block_explode(
        &self,
        _explosion: Explosion,
        _block: ExplosionBlock<'_>,
        _power: f32,
    ) -> bool {
        self.explodes_blocks
    }
    fn should_damage_entity(&self, _explosion: Explosion, _entity: ExplosionEntity) -> bool {
        self.damages_entities
    }
    fn knockback_multiplier(&self, entity: ExplosionEntity) -> f32 {
        if entity.is_player && entity.flying {
            0.0
        } else {
            self.knockback.unwrap_or(1.0)
        }
    }
}

pub trait ExplosionSource {
    fn resistance(&self, explosion: Explosion, block: ExplosionBlock<'_>, base: f32) -> f32;
    fn should_explode(&self, explosion: Explosion, block: ExplosionBlock<'_>, power: f32) -> bool;
}

pub struct EntityBasedExplosionDamageCalculator<S>(pub S);

impl<S: ExplosionSource> ExplosionDamageCalculator for EntityBasedExplosionDamageCalculator<S> {
    fn block_resistance(&self, explosion: Explosion, block: ExplosionBlock<'_>) -> Option<f32> {
        base_resistance(block).map(|resistance| self.0.resistance(explosion, block, resistance))
    }
    fn should_block_explode(
        &self,
        explosion: Explosion,
        block: ExplosionBlock<'_>,
        power: f32,
    ) -> bool {
        self.0.should_explode(explosion, block, power)
    }
}
