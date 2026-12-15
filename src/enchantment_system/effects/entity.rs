use super::{
    super::{
        EnchantedItemInUse, LevelBasedValue,
        codec::{self, dispatch, holders, java_round, members},
    },
    AllOf,
};
pub use crate::environment_attributes::{ParticleOptions, SoundEvent};
use crate::{
    components::{ComponentValueCodec, predicates::HolderSet},
    phys::{BlockPos, Vec3},
    random::RandomSource,
    value_providers::{ConstantFloat, FloatProvider, FloatProviders, SampledFloat},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyMobEffect {
    #[serde(with = "holders")]
    pub to_apply: HolderSet,
    pub min_duration: LevelBasedValue,
    pub max_duration: LevelBasedValue,
    pub min_amplifier: LevelBasedValue,
    pub max_amplifier: LevelBasedValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyExhaustion {
    pub amount: LevelBasedValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyEntityImpulse {
    #[serde(with = "vec3")]
    pub direction: Vec3,
    #[serde(with = "vec3")]
    pub coordinate_scale: Vec3,
    pub magnitude: LevelBasedValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChangeItemDamage {
    pub amount: LevelBasedValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DamageEntity {
    pub min_damage: LevelBasedValue,
    pub max_damage: LevelBasedValue,
    #[serde(deserialize_with = "codec::deserialize_id")]
    pub damage_type: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ignite {
    pub duration: LevelBasedValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExplodeEffect {
    #[serde(default, skip_serializing_if = "is_false")]
    pub attribute_to_user: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_id"
    )]
    pub damage_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knockback_multiplier: Option<LevelBasedValue>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "optional_holders"
    )]
    pub immune_blocks: Option<HolderSet>,
    #[serde(default, skip_serializing_if = "zero_vector", with = "vec3")]
    pub offset: Vec3,
    pub radius: LevelBasedValue,
    #[serde(default, skip_serializing_if = "is_false")]
    pub create_fire: bool,
    pub block_interaction: ExplosionInteraction,
    #[serde(deserialize_with = "particle_options")]
    pub small_particle: ParticleOptions,
    #[serde(deserialize_with = "particle_options")]
    pub large_particle: ParticleOptions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_particles: Vec<WeightedExplosionParticle>,
    #[serde(deserialize_with = "sound_event")]
    pub sound: SoundEvent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplosionInteraction {
    None,
    Block,
    Mob,
    Tnt,
    Trigger,
    Standard,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeightedExplosionParticle {
    #[serde(deserialize_with = "nonnegative_weight")]
    pub weight: i32,
    #[serde(flatten)]
    pub data: ExplosionParticleInfo,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExplosionParticleInfo {
    #[serde(deserialize_with = "particle_options")]
    pub particle: ParticleOptions,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scaling: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlaySoundEffect {
    #[serde(with = "sounds")]
    pub sound: Vec<SoundEvent>,
    #[serde(
        serialize_with = "float_provider::serialize",
        deserialize_with = "volume"
    )]
    pub volume: FloatProvider,
    #[serde(
        serialize_with = "float_provider::serialize",
        deserialize_with = "pitch"
    )]
    pub pitch: FloatProvider,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunFunction {
    #[serde(deserialize_with = "codec::deserialize_id")]
    pub function: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplaceBlock {
    #[serde(default, skip_serializing_if = "zero_pos")]
    pub offset: BlockPos,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "block_predicate"
    )]
    pub predicate: Option<Value>,
    #[serde(deserialize_with = "block_state_provider")]
    pub block_state: Value,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_id"
    )]
    pub trigger_game_event: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplaceDisk {
    pub radius: LevelBasedValue,
    pub height: LevelBasedValue,
    #[serde(flatten)]
    pub replacement: ReplaceBlock,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetBlockProperties {
    pub properties: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "zero_pos")]
    pub offset: BlockPos,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_id"
    )]
    pub trigger_game_event: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpawnParticlesEffect {
    #[serde(deserialize_with = "particle_options")]
    pub particle: ParticleOptions,
    pub horizontal_position: PositionSource,
    pub vertical_position: PositionSource,
    pub horizontal_velocity: VelocitySource,
    pub vertical_velocity: VelocitySource,
    #[serde(
        default = "zero_provider",
        skip_serializing_if = "is_zero_provider",
        with = "float_provider"
    )]
    pub speed: FloatProvider,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionSourceType {
    EntityPosition,
    InBoundingBox,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PositionSource {
    #[serde(rename = "type")]
    pub source: PositionSourceType,
    #[serde(skip_serializing_if = "is_zero")]
    pub offset: f32,
    #[serde(skip_serializing_if = "is_one")]
    pub scale: f32,
}

impl<'de> Deserialize<'de> for PositionSource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Fields {
            #[serde(rename = "type")]
            source: PositionSourceType,
            #[serde(default)]
            offset: f32,
            #[serde(default = "one")]
            scale: f32,
        }
        let Fields {
            source,
            offset,
            scale,
        } = Fields::deserialize(deserializer)?;
        if scale <= 0.0 || matches!(source, PositionSourceType::EntityPosition) && scale != 1.0 {
            return Err(serde::de::Error::custom("invalid position scale"));
        }
        Ok(Self {
            source,
            offset,
            scale,
        })
    }
}

impl PositionSource {
    pub fn coordinate(
        &self,
        position: f64,
        center: f64,
        span: f32,
        random: &mut impl RandomSource,
    ) -> f64 {
        let coordinate = match self.source {
            PositionSourceType::EntityPosition => position,
            PositionSourceType::InBoundingBox => {
                center + (random.next_double() - 0.5) * f64::from(span * self.scale)
            }
        };
        coordinate + f64::from(self.offset)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct VelocitySource {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub movement_scale: f32,
    #[serde(
        default = "zero_provider",
        skip_serializing_if = "is_zero_provider",
        with = "float_provider"
    )]
    pub base: FloatProvider,
}

impl VelocitySource {
    pub fn velocity(&self, movement: f64, random: &mut impl RandomSource) -> f64 {
        movement * f64::from(self.movement_scale) + f64::from(self.base.sample(random))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SummonEntityEffect {
    #[serde(rename = "entity", with = "holders")]
    pub entity_types: HolderSet,
    #[serde(default, skip_serializing_if = "is_false")]
    pub join_team: bool,
}

dispatch! {
    pub enum EnchantmentEntityEffect {
        AllOf(AllOf<Self>) => "minecraft:all_of",
        ApplyMobEffect(ApplyMobEffect) => "minecraft:apply_mob_effect",
        ChangeItemDamage(ChangeItemDamage) => "minecraft:change_item_damage",
        DamageEntity(DamageEntity) => "minecraft:damage_entity",
        Explode(ExplodeEffect) => "minecraft:explode",
        Ignite(Ignite) => "minecraft:ignite",
        ApplyImpulse(ApplyEntityImpulse) => "minecraft:apply_impulse",
        ApplyExhaustion(ApplyExhaustion) => "minecraft:apply_exhaustion",
        PlaySound(PlaySoundEffect) => "minecraft:play_sound",
        ReplaceBlock(ReplaceBlock) => "minecraft:replace_block",
        ReplaceDisk(ReplaceDisk) => "minecraft:replace_disk",
        RunFunction(RunFunction) => "minecraft:run_function",
        SetBlockProperties(SetBlockProperties) => "minecraft:set_block_properties",
        SpawnParticles(SpawnParticlesEffect) => "minecraft:spawn_particles",
        SummonEntity(SummonEntityEffect) => "minecraft:summon_entity",
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EffectEntity {
    pub id: u64,
    pub position: Vec3,
    pub living: bool,
    pub player: bool,
    pub server_player: bool,
    pub silent: bool,
    pub width: f32,
    pub height: f32,
    pub movement: Vec3,
}

#[derive(Debug)]
pub enum EntityAction<'a> {
    ApplyMobEffect {
        effect: &'a str,
        ticks: i32,
        amplifier: i32,
    },
    ApplyExhaustion(f32),
    ApplyImpulse {
        delta: Vec3,
        send_motion_packet: bool,
        sync_velocity: bool,
        grace_ticks: u8,
    },
    Damage {
        damage_type: &'a str,
        amount: f32,
        owner: Option<u64>,
    },
    Ignite {
        seconds: f32,
        owner: Option<u64>,
    },
    Explode {
        effect: &'a ExplodeEffect,
        position: Vec3,
        radius: f32,
        knockback: Option<f32>,
        source: Option<u64>,
    },
    PlaySound {
        sound: &'a SoundEvent,
        position: Vec3,
        volume: f32,
        pitch: f32,
    },
    RunFunction {
        function: &'a str,
        position: Vec3,
    },
    SpawnParticles {
        particle: &'a ParticleOptions,
        position: Vec3,
        velocity: Vec3,
        speed: f32,
    },
    SummonEntity {
        entity_type: &'a str,
        position: Vec3,
        owner: Option<u64>,
        join_team: bool,
        trident: bool,
    },
}

/// Executes effects on the owning world and entities. World operations handle
/// plugin events, block state providers, packets and entity lifecycle hooks.
pub trait EffectRuntime {
    type Random: RandomSource;
    type Holders: codec::HolderLookup;

    fn holders(&self) -> &Self::Holders;
    fn entity(&self, id: u64) -> EffectEntity;
    fn entity_random(&mut self, id: u64) -> &mut Self::Random;
    fn world_random(&mut self) -> &mut Self::Random;
    fn rotate_by_look(&self, entity: u64, direction: Vec3) -> Vec3;
    fn action(&mut self, entity: u64, action: EntityAction<'_>);
    fn is_damageable(&self, item: &EnchantedItemInUse<'_>) -> bool;
    fn change_item_damage(&mut self, item: &mut EnchantedItemInUse<'_>, amount: i32);
    fn block_matches(&self, pos: BlockPos, predicate: &Value) -> bool;
    fn form_block(&mut self, entity: u64, pos: BlockPos, provider: &Value) -> bool;
    fn set_block_properties(
        &mut self,
        pos: BlockPos,
        properties: &BTreeMap<String, String>,
    ) -> bool;
    fn game_event(&mut self, entity: u64, pos: BlockPos, event: &str);
    fn attribute(&mut self, entity: u64, modifier: super::AttributeModifier<'_>, add: bool);
}

impl EnchantmentEntityEffect {
    pub fn validate(&self, codecs: &impl ComponentValueCodec) -> io::Result<()> {
        match self {
            Self::AllOf(list) => {
                for effect in &list.effects {
                    effect.validate(codecs)?;
                }
            }
            Self::ApplyMobEffect(effect) => {
                codec::validate_set(&effect.to_apply, "minecraft:mob_effect", codecs)?
            }
            Self::DamageEntity(effect) => {
                codecs.validate_holder("minecraft:damage_type", &effect.damage_type, false)?
            }
            Self::Explode(effect) => {
                validate_optional_id(&effect.damage_type, "minecraft:damage_type", codecs)?;
                if let Some(blocks) = &effect.immune_blocks {
                    codec::validate_set(blocks, "minecraft:block", codecs)?;
                }
                validate_sound(&effect.sound, codecs)?;
                validate_particle(&effect.small_particle, codecs)?;
                validate_particle(&effect.large_particle, codecs)?;
                for particle in &effect.block_particles {
                    validate_particle(&particle.data.particle, codecs)?;
                }
            }
            Self::PlaySound(effect) => {
                for sound in &effect.sound {
                    validate_sound(sound, codecs)?;
                }
            }
            Self::ReplaceBlock(effect) => effect.validate(codecs)?,
            Self::ReplaceDisk(effect) => effect.replacement.validate(codecs)?,
            Self::SetBlockProperties(effect) => {
                validate_optional_id(&effect.trigger_game_event, "minecraft:game_event", codecs)?
            }
            Self::SpawnParticles(effect) => validate_particle(&effect.particle, codecs)?,
            Self::SummonEntity(effect) => {
                codec::validate_set(&effect.entity_types, "minecraft:entity_type", codecs)?
            }
            _ => {}
        }
        Ok(())
    }

    pub fn apply(
        &self,
        level: i32,
        item: &mut EnchantedItemInUse<'_>,
        entity: u64,
        position: Vec3,
        world: &mut impl EffectRuntime,
    ) {
        let target = world.entity(entity);
        let action = match self {
            Self::AllOf(list) => {
                for effect in &list.effects {
                    effect.apply(level, item, entity, position, world);
                }
                return;
            }
            Self::ApplyMobEffect(effect) if target.living => {
                let set = members(&effect.to_apply, "minecraft:mob_effect", world.holders());
                let random = world.entity_random(entity);
                let Some(effect_id) = pick(&set, random) else {
                    return;
                };
                let ticks = java_round(
                    between(random, &effect.min_duration, &effect.max_duration, level) * 20.0,
                );
                let amplifier = java_round(between(
                    random,
                    &effect.min_amplifier,
                    &effect.max_amplifier,
                    level,
                ))
                .max(0);
                world.action(
                    entity,
                    EntityAction::ApplyMobEffect {
                        effect: effect_id,
                        ticks,
                        amplifier,
                    },
                );
                return;
            }
            Self::ApplyExhaustion(effect) if target.player => {
                EntityAction::ApplyExhaustion(effect.amount.calculate(level))
            }
            Self::ApplyImpulse(effect) => EntityAction::ApplyImpulse {
                delta: world
                    .rotate_by_look(entity, effect.direction)
                    .multiply(effect.coordinate_scale)
                    .scale(f64::from(effect.magnitude.calculate(level))),
                send_motion_packet: target.server_player,
                sync_velocity: !target.server_player,
                grace_ticks: if target.living { 10 } else { 0 },
            },
            Self::ChangeItemDamage(effect) => {
                if world.is_damageable(item) {
                    world.change_item_damage(item, effect.amount.calculate(level) as i32);
                }
                return;
            }
            Self::DamageEntity(effect) => EntityAction::Damage {
                damage_type: &effect.damage_type,
                amount: between(
                    world.entity_random(entity),
                    &effect.min_damage,
                    &effect.max_damage,
                    level,
                ),
                owner: item.owner,
            },
            Self::Ignite(effect) => EntityAction::Ignite {
                seconds: effect.duration.calculate(level),
                owner: item.owner,
            },
            Self::Explode(effect) => {
                let radius = effect.radius.calculate(level);
                EntityAction::Explode {
                    effect,
                    position: position + effect.offset,
                    radius: if radius <= 0.0 { 0.0 } else { radius },
                    knockback: effect
                        .knockback_multiplier
                        .as_ref()
                        .map(|value| value.calculate(level)),
                    source: effect.attribute_to_user.then_some(entity),
                }
            }
            Self::PlaySound(effect) if !target.silent => {
                let index = (level.wrapping_sub(1).max(0) as usize)
                    .min(effect.sound.len().saturating_sub(1));
                let sound = &effect.sound[index];
                let random = world.entity_random(entity);
                EntityAction::PlaySound {
                    sound,
                    position,
                    volume: effect.volume.sample(random),
                    pitch: effect.pitch.sample(random),
                }
            }
            Self::RunFunction(effect) => EntityAction::RunFunction {
                function: &effect.function,
                position,
            },
            Self::ReplaceBlock(effect) => {
                effect.replace(
                    world,
                    entity,
                    offset(block_position(position), effect.offset),
                );
                return;
            }
            Self::ReplaceDisk(effect) => {
                effect.apply(world, entity, position, level);
                return;
            }
            Self::SetBlockProperties(effect) => {
                let pos = offset(block_position(position), effect.offset);
                if world.set_block_properties(pos, &effect.properties) {
                    event(world, entity, pos, &effect.trigger_game_event);
                }
                return;
            }
            Self::SpawnParticles(effect) => {
                effect.action(position, target, world.entity_random(entity))
            }
            Self::SummonEntity(effect) if spawnable(block_position(position)) => {
                let set = members(
                    &effect.entity_types,
                    "minecraft:entity_type",
                    world.holders(),
                );
                if let Some(entity_type) = pick(&set, world.world_random()) {
                    world.action(
                        entity,
                        EntityAction::SummonEntity {
                            entity_type,
                            position,
                            owner: item.owner,
                            join_team: effect.join_team,
                            trident: item.item.id == "minecraft:trident",
                        },
                    );
                }
                return;
            }
            _ => return,
        };
        world.action(entity, action);
    }
}

fn validate_particle(
    particle: &ParticleOptions,
    codecs: &impl ComponentValueCodec,
) -> io::Result<()> {
    codecs.validate_holder("minecraft:particle_type", &particle.particle_type, false)
}

pub(crate) fn validate_sound(
    sound: &SoundEvent,
    codecs: &impl ComponentValueCodec,
) -> io::Result<()> {
    if let SoundEvent::Reference(id) = sound {
        codecs.validate_holder("minecraft:sound_event", id, false)?;
    }
    Ok(())
}

fn particle_options<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ParticleOptions, D::Error> {
    let mut options = ParticleOptions::deserialize(deserializer)?;
    options.particle_type =
        codec::identifier(&options.particle_type).map_err(serde::de::Error::custom)?;
    Ok(options)
}

pub(crate) fn decode_sound(value: &Value) -> io::Result<SoundEvent> {
    if value.is_string() {
        return codec::id(value).map(SoundEvent::Reference);
    }
    let sound_id = codec::id(codec::required(value, "sound_id")?)?;
    let range = value.get("range").map(codec::decode).transpose()?;
    Ok(SoundEvent::Direct { sound_id, range })
}

fn sound_event<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SoundEvent, D::Error> {
    decode_sound(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

pub(crate) fn optional_sound_event<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<SoundEvent>, D::Error> {
    sound_event(deserializer).map(Some)
}

impl ReplaceBlock {
    fn validate(&self, codecs: &impl ComponentValueCodec) -> io::Result<()> {
        validate_optional_id(&self.trigger_game_event, "minecraft:game_event", codecs)?;
        if let Some(predicate) = &self.predicate {
            super::block_codec::predicate(predicate, codecs)?;
        }
        super::block_codec::provider(&self.block_state, codecs)
    }

    fn replace(&self, world: &mut impl EffectRuntime, entity: u64, pos: BlockPos) {
        if self
            .predicate
            .as_ref()
            .is_none_or(|predicate| world.block_matches(pos, predicate))
            && world.form_block(entity, pos, &self.block_state)
        {
            event(world, entity, pos, &self.trigger_game_event);
        }
    }
}

impl ReplaceDisk {
    fn apply(&self, world: &mut impl EffectRuntime, entity: u64, position: Vec3, level: i32) {
        let center = offset(block_position(position), self.replacement.offset);
        let distance = self.radius.calculate(level) as i32;
        let height = self.height.calculate(level) as i32;
        let first = offset(
            center,
            [distance.wrapping_neg(), 0, distance.wrapping_neg()],
        );
        let last = offset(center, [distance, height.wrapping_sub(1).min(0), distance]);
        let radius_squared = f64::from(distance.wrapping_mul(distance));
        for z in first[2].min(last[2])..=first[2].max(last[2]) {
            for y in last[1].min(first[1])..=last[1].max(first[1]) {
                for x in first[0].min(last[0])..=first[0].max(last[0]) {
                    let dx = f64::from(x) + 0.5 - position.x;
                    let dz = f64::from(z) + 0.5 - position.z;
                    if dx * dx + dz * dz < radius_squared {
                        self.replacement.replace(world, entity, [x, y, z]);
                    }
                }
            }
        }
    }
}

impl SpawnParticlesEffect {
    fn action(
        &self,
        pos: Vec3,
        target: EffectEntity,
        random: &mut impl RandomSource,
    ) -> EntityAction<'_> {
        EntityAction::SpawnParticles {
            particle: &self.particle,
            position: Vec3::new(
                self.horizontal_position
                    .coordinate(pos.x, pos.x, target.width, random),
                self.vertical_position.coordinate(
                    pos.y,
                    pos.y + f64::from(target.height / 2.0),
                    target.height,
                    random,
                ),
                self.horizontal_position
                    .coordinate(pos.z, pos.z, target.width, random),
            ),
            velocity: Vec3::new(
                self.horizontal_velocity.velocity(target.movement.x, random),
                self.vertical_velocity.velocity(target.movement.y, random),
                self.horizontal_velocity.velocity(target.movement.z, random),
            ),
            speed: self.speed.sample(random),
        }
    }
}

fn event(world: &mut impl EffectRuntime, entity: u64, pos: BlockPos, event: &Option<String>) {
    if let Some(event) = event {
        world.game_event(entity, pos, event);
    }
}

fn offset(pos: BlockPos, offset: BlockPos) -> BlockPos {
    std::array::from_fn(|i| pos[i].wrapping_add(offset[i]))
}

fn block_position(position: Vec3) -> BlockPos {
    position
        .to_array()
        .map(|coordinate| coordinate.floor() as i32)
}

fn spawnable([x, y, z]: BlockPos) -> bool {
    (-30_000_000..30_000_000).contains(&x)
        && (-20_000_000..20_000_000).contains(&y)
        && (-30_000_000..30_000_000).contains(&z)
}

fn pick<'a>(set: &'a [String], random: &mut impl RandomSource) -> Option<&'a str> {
    if set.is_empty() {
        None
    } else {
        Some(&set[random.next_bounded(set.len() as i32) as usize])
    }
}

fn between(
    random: &mut impl RandomSource,
    min: &LevelBasedValue,
    max: &LevelBasedValue,
    level: i32,
) -> f32 {
    let (min, max) = (min.calculate(level), max.calculate(level));
    random.next_float() * (max - min) + min
}

fn zero_pos(value: &BlockPos) -> bool {
    *value == [0; 3]
}
fn zero_vector(value: &Vec3) -> bool {
    value.to_array() == [0.0; 3]
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn is_zero(value: &f32) -> bool {
    *value == 0.0
}
fn is_one(value: &f32) -> bool {
    *value == 1.0
}
fn one() -> f32 {
    1.0
}
fn zero_provider() -> FloatProvider {
    FloatProvider::Constant(ConstantFloat::ZERO)
}
fn is_zero_provider(provider: &FloatProvider) -> bool {
    matches!(provider, FloatProvider::Constant(value) if value.value() == 0.0)
}

fn optional_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    codec::id(&value)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

fn validate_optional_id(
    id: &Option<String>,
    registry: &str,
    codecs: &impl ComponentValueCodec,
) -> io::Result<()> {
    if let Some(id) = id {
        codecs.validate_holder(registry, id, false)?;
    }
    Ok(())
}

fn block_predicate<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    super::block_codec::predicate(&value, &crate::components::NbtValues)
        .map_err(serde::de::Error::custom)?;
    Ok(Some(value))
}

fn block_state_provider<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Value, D::Error> {
    let value = Value::deserialize(deserializer)?;
    super::block_codec::provider(&value, &crate::components::NbtValues)
        .map_err(serde::de::Error::custom)?;
    if value.is_string() {
        codec::id(&value)
            .map(Value::String)
            .map_err(serde::de::Error::custom)
    } else {
        Ok(value)
    }
}

fn nonnegative_weight<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    let weight = codec::deserialize_int(deserializer)?;
    if weight < 0 {
        return Err(serde::de::Error::custom("expected nonnegative weight"));
    }
    Ok(weight)
}

fn volume<'de, D: Deserializer<'de>>(deserializer: D) -> Result<FloatProvider, D::Error> {
    FloatProviders::from_json_in_range(&Value::deserialize(deserializer)?, 1.0e-5, 10.0)
        .map_err(serde::de::Error::custom)
}

fn pitch<'de, D: Deserializer<'de>>(deserializer: D) -> Result<FloatProvider, D::Error> {
    FloatProviders::from_json_in_range(&Value::deserialize(deserializer)?, 1.0e-5, 2.0)
        .map_err(serde::de::Error::custom)
}

mod vec3 {
    use super::*;
    pub fn serialize<S: Serializer>(value: &Vec3, serializer: S) -> Result<S::Ok, S::Error> {
        value.to_array().serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec3, D::Error> {
        let [x, y, z] = <[f64; 3]>::deserialize(deserializer)?;
        Ok(Vec3::new(x, y, z))
    }
}

mod optional_holders {
    use super::*;
    pub fn serialize<S: Serializer>(
        set: &Option<HolderSet>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        set.as_ref().map(codec::holder_json).serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<HolderSet>, D::Error> {
        holders::deserialize(deserializer).map(Some)
    }
}

mod float_provider {
    use super::*;
    pub fn serialize<S: Serializer>(
        value: &FloatProvider,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        FloatProviders::to_json(*value).serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<FloatProvider, D::Error> {
        FloatProviders::from_json(&Value::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

mod sounds {
    use super::*;
    pub fn serialize<S: Serializer>(
        sounds: &[SoundEvent],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if let [sound] = sounds {
            sound.serialize(serializer)
        } else {
            sounds.serialize(serializer)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<SoundEvent>, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if let Value::Array(sounds) = &value {
            if sounds.len() > 255 {
                return Err(serde::de::Error::custom("sound list exceeds 255 entries"));
            }
            return sounds
                .iter()
                .map(decode_sound)
                .collect::<io::Result<_>>()
                .map_err(serde::de::Error::custom);
        }
        decode_sound(&value)
            .map(|sound| vec![sound])
            .map_err(serde::de::Error::custom)
    }
}
