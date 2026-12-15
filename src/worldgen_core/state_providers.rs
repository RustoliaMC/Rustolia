//! State providers with registry-backed references and ordered predicate dispatch.

pub use super::registries::BlockStateProviderTypes;
use super::{block_codec, identifier};
use crate::{
    noise::{Noise, NoiseError, NoiseStack},
    phys::{BlockPos, Direction},
    random::{LegacyRandomSource, RandomSource, WorldgenRandom},
    registry::{BlockState, RegistrySnapshot},
    worldgen_density::synth::NoiseParameters,
    worldgen_placement::{BlockPredicate, PredicateWorld},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

pub trait ProviderWorld: PredicateWorld {
    fn current_state(&self, pos: BlockPos) -> BlockState;
    fn block_registry(&self) -> Option<&RegistrySnapshot> {
        None
    }

    fn resolve_state(&self, state: &BlockState) -> BlockState {
        let Some(registry) = self.block_registry() else {
            return state.clone();
        };
        let Some(default) = registry
            .default_block_state(&state.name)
            .and_then(|id| registry.block_state(id))
        else {
            return state.clone();
        };
        let mut resolved = default.clone();
        for (property, value) in state.pairs() {
            self.try_set_property(&mut resolved, property, value);
        }
        resolved
    }

    fn try_set_property(&self, state: &mut BlockState, property: &str, value: &str) {
        let mut pairs: Vec<_> = state.pairs().collect();
        let Some(pair) = pairs.iter_mut().find(|(key, _)| *key == property) else {
            return;
        };
        pair.1 = value;
        let Some(registry) = self.block_registry() else {
            return;
        };
        if let Some(resolved) = registry
            .block_state_id(&state.name, &pairs)
            .and_then(|id| registry.block_state(id))
        {
            *state = resolved.clone();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ProviderHolder {
    Reference(String),
    Direct(Box<BlockStateProvider>),
}

impl<'de> Deserialize<'de> for ProviderHolder {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(id) => identifier(&id)
                .map(Self::Reference)
                .ok_or_else(|| serde::de::Error::custom("invalid block state provider identifier")),
            value => serde_json::from_value(value)
                .map(Self::Direct)
                .map_err(serde::de::Error::custom),
        }
    }
}

impl ProviderHolder {
    pub fn direct(provider: BlockStateProvider) -> Self {
        Self::Direct(Box::new(provider))
    }

    fn get<'a>(
        &'a self,
        registry: &'a impl ProviderRegistry,
    ) -> Result<&'a BlockStateProvider, ProviderError> {
        match self {
            Self::Direct(provider) => Ok(provider),
            Self::Reference(id) => registry
                .lookup(id)
                .ok_or_else(|| ProviderError::MissingProvider(id.clone())),
        }
    }
}

pub trait ProviderRegistry {
    fn lookup(&self, id: &str) -> Option<&BlockStateProvider>;

    /// Dispatches to registered provider codecs outside this module.
    fn sample_external(
        &self,
        id: &str,
        _data: &Value,
        _world: &impl ProviderWorld,
        _random: &mut impl RandomSource,
        _position: BlockPos,
    ) -> Result<Option<BlockState>, ProviderError> {
        Err(ProviderError::MissingProvider(id.into()))
    }
}

impl ProviderRegistry for std::collections::HashMap<String, BlockStateProvider> {
    fn lookup(&self, id: &str) -> Option<&BlockStateProvider> {
        self.get(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    MissingProvider(String),
    RecursiveProvider,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockStateProvider {
    Simple(BlockState),
    Noise(Box<NoiseProvider>),
    Rotated(RotatedBlockProvider),
    RuleBased(RuleBasedStateProvider),
    External { id: String, data: Value },
}

impl BlockStateProvider {
    fn to_json(&self) -> serde_json::Result<Value> {
        #[derive(Serialize)]
        struct Encoded<'a> {
            id: &'a str,
            #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
            properties: std::collections::BTreeMap<&'a str, &'a str>,
        }
        fn typed(id: &str, mut data: Value) -> Value {
            data["type"] = json!(id);
            data
        }
        Ok(match self {
            Self::Simple(state) => serde_json::to_value(Encoded {
                id: &state.name,
                properties: state.pairs().collect(),
            })?,
            Self::Noise(provider) => typed("minecraft:noise", serde_json::to_value(provider)?),
            Self::Rotated(provider) => typed("minecraft:rotated", serde_json::to_value(provider)?),
            Self::RuleBased(provider) => {
                typed("minecraft:rule_based", serde_json::to_value(provider)?)
            }
            Self::External { id, data } => typed(id, data.clone()),
        })
    }

    pub fn state(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
    ) -> Result<BlockState, ProviderError> {
        Ok(self
            .optional_state(world, registry, random, pos)?
            .unwrap_or_else(|| world.current_state(pos)))
    }

    pub fn optional_state(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
    ) -> Result<Option<BlockState>, ProviderError> {
        self.sample(world, registry, random, pos, 0)
    }

    fn sample(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
        depth: usize,
    ) -> Result<Option<BlockState>, ProviderError> {
        if depth >= 256 {
            return Err(ProviderError::RecursiveProvider);
        }
        Ok(match self {
            Self::Simple(state) => Some(world.resolve_state(state)),
            Self::Noise(provider) => Some(world.resolve_state(provider.state(pos))),
            Self::Rotated(provider) => {
                Some(provider.sample(world, registry, random, pos, depth + 1)?)
            }
            Self::RuleBased(provider) => {
                provider.sample(world, registry, random, pos, depth + 1)?
            }
            Self::External { id, data } => {
                registry.sample_external(id, data, world, random, pos)?
            }
        })
    }
}

impl Serialize for BlockStateProvider {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_json()
            .map_err(serde::ser::Error::custom)?
            .serialize(s)
    }
}

impl<'de> Deserialize<'de> for BlockStateProvider {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Simple {
            #[serde(with = "block_codec")]
            state: BlockState,
        }
        let mut value = Value::deserialize(d)?;
        if !value.is_object() {
            return Err(serde::de::Error::custom(
                "expected a block state or provider object",
            ));
        }
        let Some(kind) = value.get("type") else {
            let simple: Simple =
                serde_json::from_value(json!({"state":value})).map_err(serde::de::Error::custom)?;
            return Ok(Self::Simple(simple.state));
        };
        let id = kind
            .as_str()
            .and_then(identifier)
            .ok_or_else(|| serde::de::Error::custom("invalid state provider type"))?;
        value.as_object_mut().unwrap().remove("type");
        match id.as_str() {
            "minecraft:simple" => {
                serde_json::from_value::<Simple>(value).map(|v| Self::Simple(v.state))
            }
            "minecraft:noise" => serde_json::from_value(value).map(Self::Noise),
            "minecraft:rotated" => serde_json::from_value(value).map(Self::Rotated),
            "minecraft:rule_based" => serde_json::from_value(value).map(Self::RuleBased),
            _ => return Ok(Self::External { id, data: value }),
        }
        .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone)]
pub struct NoiseProvider {
    fields: NoiseFields,
    sampler: NoiseStack,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct NoiseFields {
    seed: i64,
    noise: NoiseParameters,
    scale: f32,
    #[serde(with = "state_list_codec")]
    states: Vec<BlockState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseProviderError {
    Noise(NoiseError),
    InvalidScale,
    EmptyStates,
}

impl std::fmt::Display for NoiseProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Noise(error) => error.fmt(f),
            Self::InvalidScale => f.write_str("noise provider scale must be positive"),
            Self::EmptyStates => f.write_str("noise provider must have at least one state"),
        }
    }
}

impl std::error::Error for NoiseProviderError {}

impl std::fmt::Debug for NoiseProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NoiseProvider").field(&self.fields).finish()
    }
}

impl PartialEq for NoiseProvider {
    fn eq(&self, other: &Self) -> bool {
        self.fields == other.fields
    }
}

impl NoiseProvider {
    pub fn new(
        seed: i64,
        noise: NoiseParameters,
        scale: f32,
        states: Vec<BlockState>,
    ) -> Result<Self, NoiseProviderError> {
        if scale <= 0.0 || scale.is_nan() {
            return Err(NoiseProviderError::InvalidScale);
        }
        if states.is_empty() {
            return Err(NoiseProviderError::EmptyStates);
        }
        let sampler = noise
            .build()
            .map_err(NoiseProviderError::Noise)?
            .create(&mut WorldgenRandom::new(LegacyRandomSource::new(seed)));
        Ok(Self {
            fields: NoiseFields {
                seed,
                noise,
                scale,
                states,
            },
            sampler,
        })
    }

    pub fn state(&self, pos: BlockPos) -> &BlockState {
        let [x, y, z] = pos.map(|coordinate| f64::from(coordinate) * f64::from(self.fields.scale));
        self.state_for_noise(self.sampler.get(x, y, z))
    }

    pub fn state_for_noise(&self, noise: f32) -> &BlockState {
        let placement = ((1.0 + noise) / 2.0).clamp(0.0, 0.9999);
        &self.fields.states[(placement * self.fields.states.len() as f32) as usize]
    }
}

impl Serialize for NoiseProvider {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(s)
    }
}

impl<'de> Deserialize<'de> for NoiseProvider {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let NoiseFields {
            seed,
            noise,
            scale,
            states,
        } = NoiseFields::deserialize(d)?;
        Self::new(seed, noise, scale, states).map_err(serde::de::Error::custom)
    }
}

mod state_list_codec {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct State(#[serde(with = "block_codec")] BlockState);

    pub fn serialize<S: Serializer>(states: &[BlockState], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(states.iter().cloned().map(State))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<BlockState>, D::Error> {
        Ok(Vec::<State>::deserialize(d)?
            .into_iter()
            .map(|State(state)| state)
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotatedBlockProvider {
    pub state: ProviderHolder,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "direction_codec"
    )]
    pub direction: Option<Direction>,
}

const DIRECTION_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

mod direction_codec {
    use super::*;

    pub fn serialize<S: Serializer>(
        direction: &Option<Direction>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        direction
            .map(|dir| DIRECTION_NAMES[dir as usize])
            .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Direction>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|name| {
                DIRECTION_NAMES
                    .iter()
                    .position(|&key| key == name)
                    .map(|index| Direction::ALL[index])
                    .ok_or_else(|| serde::de::Error::custom("unknown direction"))
            })
            .transpose()
    }
}

impl RotatedBlockProvider {
    pub fn state(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
    ) -> Result<BlockState, ProviderError> {
        self.sample(world, registry, random, pos, 0)
    }

    fn sample(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
        depth: usize,
    ) -> Result<BlockState, ProviderError> {
        let direction = self
            .direction
            .unwrap_or_else(|| Direction::ALL[random.next_bounded(6) as usize]);
        let mut state = self
            .state
            .get(registry)?
            .sample(world, registry, random, pos, depth)?
            .unwrap_or_else(|| world.current_state(pos));
        let axis = direction.axis();
        let name = DIRECTION_NAMES[direction as usize];
        world.try_set_property(&mut state, "axis", ["x", "y", "z"][axis.index()]);
        // Both facing properties serialize to the same key. The registry
        // rejects vertical values for blocks with horizontal-only facing.
        world.try_set_property(&mut state, "facing", name);
        Ok(state)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateRule {
    #[serde(with = "block_predicate_codec")]
    pub if_true: BlockPredicate,
    pub then: ProviderHolder,
}

mod block_predicate_codec {
    use super::*;

    pub fn serialize<S: Serializer>(value: &BlockPredicate, s: S) -> Result<S::Ok, S::Error> {
        value.to_json().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BlockPredicate, D::Error> {
        BlockPredicate::from_json(&Value::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleBasedStateProvider {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<ProviderHolder>,
    pub rules: Vec<StateRule>,
}

impl RuleBasedStateProvider {
    pub fn builder(fallback: Option<ProviderHolder>) -> RuleBasedStateProviderBuilder {
        RuleBasedStateProviderBuilder(Self {
            fallback,
            rules: Vec::new(),
        })
    }

    pub fn state(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
    ) -> Result<BlockState, ProviderError> {
        Ok(self
            .optional_state(world, registry, random, pos)?
            .unwrap_or_else(|| world.current_state(pos)))
    }

    pub fn optional_state(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
    ) -> Result<Option<BlockState>, ProviderError> {
        self.sample(world, registry, random, pos, 0)
    }

    fn sample(
        &self,
        world: &impl ProviderWorld,
        registry: &impl ProviderRegistry,
        random: &mut impl RandomSource,
        pos: BlockPos,
        depth: usize,
    ) -> Result<Option<BlockState>, ProviderError> {
        for rule in &self.rules {
            if rule.if_true.test(world, pos)
                && let Some(state) = rule
                    .then
                    .get(registry)?
                    .sample(world, registry, random, pos, depth)?
            {
                return Ok(Some(state));
            }
        }
        match &self.fallback {
            Some(provider) => provider
                .get(registry)?
                .sample(world, registry, random, pos, depth),
            None => Ok(None),
        }
    }
}

pub struct RuleBasedStateProviderBuilder(RuleBasedStateProvider);

impl RuleBasedStateProviderBuilder {
    pub fn if_true_then_provide(mut self, if_true: BlockPredicate, then: ProviderHolder) -> Self {
        self.0.rules.push(StateRule { if_true, then });
        self
    }

    pub fn build(self) -> RuleBasedStateProvider {
        self.0
    }
}
