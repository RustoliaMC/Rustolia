//! Material rule codecs and evaluation against a generation column.
use super::compiler::{CompileError, DensityFunctionCompiler};
use super::sampler::Sampler;
use super::{DensityBuffer, DensityFunction, DensityVolume, SamplerContext};
use crate::phys::BlockPos;
use crate::worldgen_placement::{GenerationHeight, VerticalAnchor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub trait MaterialEnvironment {
    fn ore_veins_enabled(&self) -> bool {
        true
    }
    fn flat_bedrock(&self) -> bool {
        false
    }
    fn surface_depth(&self, x: i32, z: i32) -> i32;
    fn surface_secondary(&self, x: i32, z: i32) -> f64;
    fn biome(&self, pos: BlockPos) -> String;
    fn cold_enough_to_snow(&self, biome: &str, pos: BlockPos, sea_level: i32) -> bool;
    fn noise(&self, id: &str, pos: BlockPos) -> f64;
    fn biome_matches(&self, set: &Value, biome: &str) -> bool {
        match set {
            Value::String(id) => super::identifier(id) == biome,
            Value::Array(values) => values
                .iter()
                .any(|id| id.as_str().is_some_and(|id| super::identifier(id) == biome)),
            _ => false,
        }
    }
    fn positional_random(&self, id: &str, pos: BlockPos, draw: usize) -> f32;
    fn band(&self, pos: BlockPos) -> Value;
}

pub struct MaterialRuleContext<'a> {
    pub height: GenerationHeight,
    pub expected_volume: DensityVolume,
    pub samplers: SamplerContext,
    pub possible_biomes: Option<HashSet<String>>,
    environment: &'a dyn MaterialEnvironment,
    preliminary_surface: Sampler,
    preliminary_buffer: Option<(DensityVolume, DensityBuffer)>,
    column_update: u64,
    block_update: u64,
    surface_secondary: Option<f64>,
    minimum_surface: Option<i32>,
    biome: Option<String>,
    noise_samples: HashMap<(String, bool), (u64, f64)>,
    pos: BlockPos,
    gradient: [i32; 2],
    surface_depth: i32,
    stone_depth_above: i32,
    stone_depth_below: i32,
    water_height: i32,
}

impl<'a> MaterialRuleContext<'a> {
    pub fn new(
        height: GenerationHeight,
        expected_volume: DensityVolume,
        samplers: SamplerContext,
        environment: &'a dyn MaterialEnvironment,
        preliminary_surface: Sampler,
    ) -> Self {
        Self {
            height,
            expected_volume,
            samplers,
            environment,
            preliminary_surface,
            possible_biomes: None,
            preliminary_buffer: None,
            column_update: 0,
            block_update: 0,
            surface_secondary: None,
            minimum_surface: None,
            biome: None,
            noise_samples: HashMap::new(),
            pos: [0; 3],
            gradient: [0; 2],
            surface_depth: 0,
            stone_depth_above: 0,
            stone_depth_below: 0,
            water_height: i32::MIN,
        }
    }

    pub fn update_xz(&mut self, x: i32, z: i32, gradient_x: i32, gradient_z: i32) {
        self.column_update = self.column_update.wrapping_add(1);
        self.block_update = self.block_update.wrapping_add(1);
        self.pos[0] = x;
        self.pos[2] = z;
        self.gradient = [gradient_x, gradient_z];
        self.surface_depth = self.environment.surface_depth(x, z);
        self.surface_secondary = None;
        self.minimum_surface = None;
        self.biome = None;
    }

    pub fn update_y(&mut self, above: i32, below: i32, water: i32, y: i32) {
        self.block_update = self.block_update.wrapping_add(1);
        self.pos[1] = y;
        self.stone_depth_above = above;
        self.stone_depth_below = below;
        self.water_height = water;
        self.biome = None;
    }

    pub fn block_pos(&self) -> BlockPos {
        self.pos
    }
    pub fn surface_depth(&self) -> i32 {
        self.surface_depth
    }
    pub fn stone_depth_below(&self) -> i32 {
        self.stone_depth_below
    }
    pub fn stone_depth_above(&self) -> i32 {
        self.stone_depth_above
    }
    pub fn water_height(&self) -> i32 {
        self.water_height
    }
    pub fn resolve_anchor_y(&self, anchor: VerticalAnchor) -> i32 {
        anchor.resolve(self.height)
    }

    pub fn surface_secondary(&mut self) -> f64 {
        *self
            .surface_secondary
            .get_or_insert_with(|| self.environment.surface_secondary(self.pos[0], self.pos[2]))
    }

    pub fn biome(&mut self) -> &str {
        self.biome
            .get_or_insert_with(|| self.environment.biome(self.pos))
    }

    pub fn min_surface_level(&mut self) -> i32 {
        if let Some(level) = self.minimum_surface {
            return level;
        }
        let [sx, _, sz] = self.expected_volume.dimensions();
        let [x, _, z] = self.expected_volume.origin();
        let volume = DensityVolume::new([sx, 1, sz], [x, 0, z], [1; 3]).unwrap();
        let pos = [self.pos[0], 0, self.pos[2]];
        let value = if let Some(index) = volume.index_of_block(pos) {
            let (_, buffer) = self.preliminary_buffer.get_or_insert_with(|| {
                let mut buffer = DensityBuffer::create_unpooled(volume.size());
                self.preliminary_surface
                    .sample_volume(&mut self.samplers, &mut buffer, volume);
                (volume, buffer)
            });
            buffer.get(index)
        } else {
            self.preliminary_surface
                .sample_value(&mut self.samplers, pos)
        };
        let level = (value.floor() as i32)
            .wrapping_add(self.surface_depth)
            .wrapping_sub(8);
        self.minimum_surface = Some(level);
        level
    }

    pub fn noise(&mut self, id: &str, is_3d: bool) -> f64 {
        let key = (super::identifier(id), is_3d);
        let epoch = if is_3d {
            self.block_update
        } else {
            self.column_update
        };
        let entry = self
            .noise_samples
            .entry(key.clone())
            .or_insert((epoch.wrapping_sub(1), 0.));
        if entry.0 != epoch {
            let [x, y, z] = self.pos;
            *entry = (
                epoch,
                self.environment
                    .noise(&key.0, [x, if is_3d { y } else { 0 }, z]),
            );
        }
        entry.1
    }

    pub fn densities(&mut self, sampler: Sampler, prefill: bool) -> MaterialDensity {
        let volume = self.expected_volume;
        let buffer = prefill.then(|| {
            let mut buffer = self.samplers.acquire_buffer(volume);
            sampler.sample_volume(&mut self.samplers, &mut buffer, volume);
            (volume, buffer)
        });
        MaterialDensity { sampler, buffer }
    }
}

pub struct MaterialDensity {
    sampler: Sampler,
    buffer: Option<(DensityVolume, super::ScopedDensityBuffer)>,
}
impl MaterialDensity {
    pub fn get(&self, context: &mut MaterialRuleContext<'_>) -> f32 {
        if let Some((volume, buffer)) = &self.buffer
            && let Some(index) = volume.index_of_block(context.pos)
        {
            return buffer.get(index);
        }
        self.sampler
            .sample_value(&mut context.samplers, context.pos)
    }
}

pub trait ConditionEvaluator {
    fn test(&mut self, context: &mut MaterialRuleContext<'_>) -> bool;
}
impl<F: FnMut(&mut MaterialRuleContext<'_>) -> bool> ConditionEvaluator for F {
    fn test(&mut self, context: &mut MaterialRuleContext<'_>) -> bool {
        self(context)
    }
}

pub trait RuleEvaluator {
    fn try_apply(&mut self, context: &mut MaterialRuleContext<'_>, pos: BlockPos) -> Option<Value>;
}
impl<F: FnMut(&mut MaterialRuleContext<'_>, BlockPos) -> Option<Value>> RuleEvaluator for F {
    fn try_apply(&mut self, context: &mut MaterialRuleContext<'_>, pos: BlockPos) -> Option<Value> {
        self(context, pos)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaterialCondition {
    Reference(String),
    Direct(Condition),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    #[serde(rename = "minecraft:temperature", alias = "temperature")]
    Temperature,
    #[serde(rename = "minecraft:y_above", alias = "y_above")]
    YAbove(YCondition),
    #[serde(rename = "minecraft:biome", alias = "biome")]
    Biome { biome_is: Value },
    #[serde(rename = "minecraft:noise_threshold", alias = "noise_threshold")]
    NoiseThreshold {
        noise: String,
        min_threshold: f64,
        max_threshold: f64,
        #[serde(default)]
        is_3d: bool,
    },
    #[serde(rename = "minecraft:vertical_gradient", alias = "vertical_gradient")]
    VerticalGradient {
        random_name: String,
        #[serde(with = "anchor")]
        true_at_and_below: VerticalAnchor,
        #[serde(with = "anchor")]
        false_at_and_above: VerticalAnchor,
    },
    #[serde(rename = "paper:optionally_flat_bedrock_material_condition")]
    OptionallyFlatBedrock {
        random_name: String,
        #[serde(with = "anchor")]
        true_at_and_below: VerticalAnchor,
        #[serde(with = "anchor")]
        false_at_and_above: VerticalAnchor,
        is_roof: bool,
    },
    #[serde(rename = "minecraft:water", alias = "water")]
    Water {
        offset: i32,
        #[serde(deserialize_with = "multiplier")]
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    #[serde(rename = "minecraft:steep", alias = "steep")]
    Steep,
    #[serde(rename = "minecraft:not", alias = "not")]
    Not { invert: Box<MaterialCondition> },
    #[serde(rename = "minecraft:hole", alias = "hole")]
    Hole,
    #[serde(
        rename = "minecraft:above_preliminary_surface",
        alias = "above_preliminary_surface"
    )]
    AbovePreliminarySurface,
    #[serde(rename = "minecraft:stone_depth", alias = "stone_depth")]
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_depth_range: i32,
        surface_type: SurfaceType,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceType {
    Floor,
    Ceiling,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YCondition {
    #[serde(with = "anchor")]
    pub anchor: VerticalAnchor,
    #[serde(deserialize_with = "multiplier")]
    pub surface_depth_multiplier: i32,
    pub add_stone_depth: bool,
}

impl YCondition {
    pub fn test(&self, cx: &MaterialRuleContext<'_>) -> bool {
        with_stone_depth(cx, self.add_stone_depth)
            >= depth_threshold(
                cx,
                cx.resolve_anchor_y(self.anchor),
                self.surface_depth_multiplier,
            )
    }
}

pub struct TemperatureCondition;
impl TemperatureCondition {
    pub fn test(cx: &mut MaterialRuleContext<'_>) -> bool {
        let (environment, pos, sea_level) = (cx.environment, cx.pos, cx.height.sea_level);
        environment.cold_enough_to_snow(cx.biome(), pos, sea_level)
    }
}

fn vertical_gradient(cx: &MaterialRuleContext<'_>, id: &str, lo: i32, hi: i32) -> bool {
    let y = cx.pos[1];
    if y <= lo {
        return true;
    }
    if y >= hi {
        return false;
    }
    let t = (f64::from(y) - f64::from(lo)) / (f64::from(hi) - f64::from(lo));
    f64::from(
        cx.environment
            .positional_random(&super::identifier(id), cx.pos, 0),
    ) < 1. - t
}

fn with_stone_depth(cx: &MaterialRuleContext<'_>, enabled: bool) -> i32 {
    cx.pos[1].wrapping_add(if enabled { cx.stone_depth_above } else { 0 })
}
fn depth_threshold(cx: &MaterialRuleContext<'_>, base: i32, multiplier: i32) -> i32 {
    base.wrapping_add(cx.surface_depth.wrapping_mul(multiplier))
}

fn multiplier<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    let value = i32::deserialize(d)?;
    if (-20..=20).contains(&value) {
        Ok(value)
    } else {
        Err(serde::de::Error::custom(
            "surface depth multiplier outside -20..=20",
        ))
    }
}

mod anchor {
    use super::*;
    pub fn serialize<S: Serializer>(a: &VerticalAnchor, s: S) -> Result<S::Ok, S::Error> {
        a.to_json().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<VerticalAnchor, D::Error> {
        VerticalAnchor::from_json(&Value::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum MaterialRule {
    Reference(String),
    Direct(Rule),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum Rule {
    #[serde(rename = "minecraft:block", alias = "block")]
    Block { result_state: Value },
    #[serde(rename = "minecraft:bandlands", alias = "bandlands")]
    Bandlands,
    #[serde(rename = "minecraft:sequence", alias = "sequence")]
    Sequence { sequence: Vec<MaterialRule> },
    #[serde(rename = "minecraft:condition", alias = "condition")]
    Condition {
        if_true: MaterialCondition,
        then_run: Box<MaterialRule>,
    },
    #[serde(rename = "minecraft:ore_vein", alias = "ore_vein")]
    OreVein {
        ore_block: Value,
        raw_ore_block: Value,
        filler_block: Value,
        raw_ore_chance: f32,
        density: DensityFunction,
        richness: DensityFunction,
        filler_gap: DensityFunction,
    },
}

macro_rules! holder_codec {
    ($holder:ident,$direct:ident) => {
        impl Serialize for $holder {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                match self {
                    Self::Reference(id) => id.serialize(s),
                    Self::Direct(value) => value.serialize(s),
                }
            }
        }
        impl<'de> Deserialize<'de> for $holder {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let value = Value::deserialize(d)?;
                if let Some(id) = value.as_str() {
                    if super::valid_identifier(id) {
                        return Ok(Self::Reference(super::identifier(id)));
                    }
                }
                serde_json::from_value::<$direct>(value)
                    .map(Self::Direct)
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}
holder_codec!(MaterialCondition, Condition);
holder_codec!(MaterialRule, Rule);

#[derive(Default)]
pub struct MaterialRegistry {
    pub conditions: HashMap<String, MaterialCondition>,
    pub rules: HashMap<String, MaterialRule>,
}

#[derive(Debug)]
pub enum MaterialError {
    UnknownHolder(String),
    ReferenceCycle(String),
    Density(CompileError),
    InvalidOreChance,
}

impl From<CompileError> for MaterialError {
    fn from(value: CompileError) -> Self {
        Self::Density(value)
    }
}

fn lazy(mut evaluator: Box<dyn ConditionEvaluator>, column: bool) -> Box<dyn ConditionEvaluator> {
    let mut cached = None;
    Box::new(move |cx: &mut MaterialRuleContext<'_>| {
        let epoch = if column {
            cx.column_update
        } else {
            cx.block_update
        };
        if let Some((key, value)) = cached
            && key == epoch
        {
            return value;
        }
        let value = evaluator.test(cx);
        cached = Some((epoch, value));
        value
    })
}

impl MaterialCondition {
    pub fn compile(
        &self,
        registry: &MaterialRegistry,
    ) -> Result<Box<dyn ConditionEvaluator>, MaterialError> {
        self.compile_inner(registry, &mut HashSet::new())
    }

    fn compile_inner(
        &self,
        registry: &MaterialRegistry,
        active: &mut HashSet<String>,
    ) -> Result<Box<dyn ConditionEvaluator>, MaterialError> {
        let condition = match self {
            Self::Direct(condition) => condition.clone(),
            Self::Reference(id) => {
                if !active.insert(id.clone()) {
                    return Err(MaterialError::ReferenceCycle(id.clone()));
                }
                let result = registry
                    .conditions
                    .get(id)
                    .ok_or_else(|| MaterialError::UnknownHolder(id.clone()))?
                    .compile_inner(registry, active);
                active.remove(id);
                return result;
            }
        };
        if let Condition::Not { invert } = &condition {
            let mut inner = invert.compile_inner(registry, active)?;
            return Ok(Box::new(move |cx: &mut MaterialRuleContext<'_>| {
                !inner.test(cx)
            }));
        }
        let column = matches!(condition, Condition::Steep | Condition::Hole);
        let cache = !matches!(
            condition,
            Condition::Temperature
                | Condition::NoiseThreshold { .. }
                | Condition::AbovePreliminarySurface
        );
        let evaluator: Box<dyn ConditionEvaluator> =
            Box::new(move |cx: &mut MaterialRuleContext<'_>| match &condition {
                Condition::Temperature => TemperatureCondition::test(cx),
                Condition::YAbove(y) => y.test(cx),
                Condition::Biome { biome_is } => {
                    let env = cx.environment;
                    env.biome_matches(biome_is, cx.biome())
                }
                Condition::NoiseThreshold {
                    noise,
                    min_threshold,
                    max_threshold,
                    is_3d,
                } => {
                    let value = cx.noise(noise, *is_3d);
                    *min_threshold <= value && value <= *max_threshold
                }
                Condition::VerticalGradient {
                    random_name,
                    true_at_and_below,
                    false_at_and_above,
                } => vertical_gradient(
                    cx,
                    random_name,
                    cx.resolve_anchor_y(*true_at_and_below),
                    cx.resolve_anchor_y(*false_at_and_above),
                ),
                Condition::OptionallyFlatBedrock {
                    random_name,
                    true_at_and_below,
                    false_at_and_above,
                    is_roof,
                } => {
                    let mut lo = cx.resolve_anchor_y(*true_at_and_below);
                    let mut hi = cx.resolve_anchor_y(*false_at_and_above);
                    if cx.environment.flat_bedrock() {
                        lo = if *is_roof {
                            lo.max(hi).wrapping_sub(1)
                        } else {
                            lo.min(hi)
                        };
                        hi = lo;
                    }
                    vertical_gradient(cx, random_name, lo, hi)
                }
                Condition::Water {
                    offset,
                    surface_depth_multiplier,
                    add_stone_depth,
                } => {
                    cx.water_height == i32::MIN
                        || with_stone_depth(cx, *add_stone_depth)
                            >= depth_threshold(
                                cx,
                                cx.water_height.wrapping_add(*offset),
                                *surface_depth_multiplier,
                            )
                }
                Condition::Steep => cx.gradient[0] <= -4 || cx.gradient[1] >= 4,
                Condition::Hole => cx.surface_depth <= 0,
                Condition::AbovePreliminarySurface => cx.pos[1] >= cx.min_surface_level(),
                Condition::StoneDepth {
                    offset,
                    add_surface_depth,
                    secondary_depth_range,
                    surface_type,
                } => {
                    let depth = match surface_type {
                        SurfaceType::Floor => cx.stone_depth_above,
                        SurfaceType::Ceiling => cx.stone_depth_below,
                    };
                    let secondary = if *secondary_depth_range == 0 {
                        0
                    } else {
                        ((cx.surface_secondary() + 1.) / 2. * f64::from(*secondary_depth_range))
                            as i32
                    };
                    depth
                        <= depth_threshold(
                            cx,
                            1_i32.wrapping_add(*offset).wrapping_add(secondary),
                            i32::from(*add_surface_depth),
                        )
                }
                Condition::Not { .. } => unreachable!(),
            });
        Ok(if cache {
            lazy(evaluator, column)
        } else {
            evaluator
        })
    }
}

impl MaterialRule {
    pub fn compile(
        &self,
        registry: &MaterialRegistry,
        compiler: &mut DensityFunctionCompiler,
        context: &mut MaterialRuleContext<'_>,
    ) -> Result<Box<dyn RuleEvaluator>, MaterialError> {
        self.compile_inner(registry, compiler, context, &mut HashSet::new())
    }
    fn compile_inner(
        &self,
        registry: &MaterialRegistry,
        compiler: &mut DensityFunctionCompiler,
        context: &mut MaterialRuleContext<'_>,
        active: &mut HashSet<String>,
    ) -> Result<Box<dyn RuleEvaluator>, MaterialError> {
        match self {
            Self::Reference(id) => {
                if !active.insert(id.clone()) {
                    return Err(MaterialError::ReferenceCycle(id.clone()));
                }
                let result = registry
                    .rules
                    .get(id)
                    .ok_or_else(|| MaterialError::UnknownHolder(id.clone()))?
                    .compile_inner(registry, compiler, context, active);
                active.remove(id);
                result
            }
            Self::Direct(Rule::Block { result_state }) => {
                let state = result_state.clone();
                Ok(Box::new(move |_: &mut MaterialRuleContext<'_>, _| {
                    Some(state.clone())
                }))
            }
            Self::Direct(Rule::Bandlands) => Ok(Box::new(|cx: &mut MaterialRuleContext<'_>, p| {
                Some(cx.environment.band(p))
            })),
            Self::Direct(Rule::Sequence { sequence }) => {
                let mut rules = sequence
                    .iter()
                    .map(|rule| rule.compile_inner(registry, compiler, context, active))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Box::new(move |cx: &mut MaterialRuleContext<'_>, p| {
                    rules.iter_mut().find_map(|rule| rule.try_apply(cx, p))
                }))
            }
            Self::Direct(Rule::Condition { if_true, then_run }) => {
                let mut condition = if_true.compile(registry)?;
                let mut rule = then_run.compile_inner(registry, compiler, context, active)?;
                Ok(Box::new(move |cx: &mut MaterialRuleContext<'_>, p| {
                    if condition.test(cx) {
                        rule.try_apply(cx, p)
                    } else {
                        None
                    }
                }))
            }
            Self::Direct(Rule::OreVein {
                ore_block,
                raw_ore_block,
                filler_block,
                raw_ore_chance,
                density,
                richness,
                filler_gap,
            }) => {
                if !context.environment.ore_veins_enabled() {
                    return Ok(Box::new(|_: &mut MaterialRuleContext<'_>, _| None));
                }
                if !(0.0..=1.).contains(raw_ore_chance) {
                    return Err(MaterialError::InvalidOreChance);
                }
                let (ore, raw, filler, chance) = (
                    ore_block.clone(),
                    raw_ore_block.clone(),
                    filler_block.clone(),
                    *raw_ore_chance,
                );
                let density = context.densities(compiler.get_sampler(density)?, true);
                let richness = context.densities(compiler.get_sampler(richness)?, true);
                let gap = context.densities(compiler.get_sampler(filler_gap)?, false);
                Ok(Box::new(move |cx: &mut MaterialRuleContext<'_>, p| {
                    let value = density.get(cx);
                    let environment = cx.environment;
                    let random = |draw| environment.positional_random("minecraft:ore", p, draw);
                    if value <= 0. || random(0) > value {
                        return None;
                    }
                    if random(1) < richness.get(cx) && gap.get(cx) < 0. {
                        Some(if random(2) < chance {
                            raw.clone()
                        } else {
                            ore.clone()
                        })
                    } else {
                        Some(filler.clone())
                    }
                }))
            }
        }
    }
}
