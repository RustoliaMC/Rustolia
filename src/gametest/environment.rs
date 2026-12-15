use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::Value as Json;

use crate::gamerules::{Rule, Value};

use super::{
    GameTestWorld, TestId,
    data::{invalid, map_codec, nonnegative},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EnvironmentHolder {
    Reference(TestId),
    Direct(#[serde(with = "direct_holder")] Arc<TestEnvironmentDefinition>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestEnvironmentDefinition {
    AllOf {
        definitions: Vec<EnvironmentHolder>,
    },
    ClockTime {
        clock: ClockHolder,
        time: i32,
    },
    Difficulty {
        difficulty: TestDifficulty,
    },
    Function {
        setup: Option<TestId>,
        teardown: Option<TestId>,
    },
    GameRules {
        rules: GameRuleOverrides,
    },
    TimelineAttributes {
        timelines: Vec<TestId>,
    },
    Weather {
        weather: Weather,
    },
}

/// World clocks are fixed registry holders and encode as identifiers.
pub type ClockHolder = TestId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestDifficulty {
    Peaceful,
    Easy,
    #[default]
    Normal,
    Hard,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Thunder,
}

impl Weather {
    pub fn parameters(self) -> (i32, i32, bool, bool) {
        match self {
            Self::Clear => (100_000, 0, false, false),
            Self::Rain => (0, 100_000, true, false),
            Self::Thunder => (0, 100_000, true, true),
        }
    }
}

// The dispatch key is a registry identifier, so both bare and qualified names decode.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type")]
enum DefinitionCodec {
    #[serde(rename = "minecraft:all_of")]
    AllOf { definitions: Vec<EnvironmentHolder> },
    #[serde(rename = "minecraft:clock_time")]
    ClockTime {
        clock: ClockHolder,
        #[serde(deserialize_with = "nonnegative")]
        time: i32,
    },
    #[serde(rename = "minecraft:difficulty")]
    Difficulty { difficulty: TestDifficulty },
    #[serde(rename = "minecraft:function")]
    Function {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present_id"
        )]
        setup: Option<TestId>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present_id"
        )]
        teardown: Option<TestId>,
    },
    #[serde(rename = "minecraft:game_rules")]
    GameRules { rules: GameRuleOverrides },
    #[serde(rename = "minecraft:timeline_attributes")]
    TimelineAttributes { timelines: Vec<TestId> },
    #[serde(rename = "minecraft:weather")]
    Weather { weather: Weather },
}

fn present_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<TestId>, D::Error> {
    TestId::deserialize(d).map(Some)
}

macro_rules! definition_conversion {
    ($($kind:ident { $($field:ident),+ }),+ $(,)?) => {
        impl From<DefinitionCodec> for TestEnvironmentDefinition {
            fn from(value: DefinitionCodec) -> Self {
                match value { $(DefinitionCodec::$kind { $($field),+ } => Self::$kind { $($field),+ }),+ }
            }
        }
        impl From<TestEnvironmentDefinition> for DefinitionCodec {
            fn from(value: TestEnvironmentDefinition) -> Self {
                match value { $(TestEnvironmentDefinition::$kind { $($field),+ } => Self::$kind { $($field),+ }),+ }
            }
        }
    };
}
definition_conversion! {
    AllOf { definitions }, ClockTime { clock, time }, Difficulty { difficulty },
    Function { setup, teardown }, GameRules { rules }, TimelineAttributes { timelines }, Weather { weather }
}

impl Serialize for TestEnvironmentDefinition {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        DefinitionCodec::from(self.clone()).serialize(s)
    }
}

impl<'de> Deserialize<'de> for TestEnvironmentDefinition {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut value = Json::deserialize(d)?;
        let kind = value
            .get_mut("type")
            .ok_or_else(|| D::Error::missing_field("type"))?;
        let id: TestId = serde_json::from_value(kind.clone()).map_err(D::Error::custom)?;
        *kind = Json::String(id.to_string());
        serde_json::from_value::<DefinitionCodec>(value)
            .map(Self::from)
            .map_err(D::Error::custom)
    }
}
map_codec!(TestEnvironmentDefinition);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameRuleOverrides(BTreeMap<TestId, GameRuleValue>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GameRuleValue {
    Bool(bool),
    Int(i32),
}

impl GameRuleOverrides {
    pub fn iter(&self) -> impl Iterator<Item = (&TestId, GameRuleValue)> {
        self.0.iter().map(|(key, value)| (key, *value))
    }

    pub fn insert(&mut self, key: TestId, value: GameRuleValue) -> io::Result<()> {
        let valid = if let Some(rule) = Rule::by_id(key.as_str()) {
            rule.accepts(match value {
                GameRuleValue::Bool(value) => Value::Bool(value),
                GameRuleValue::Int(value) => Value::Int(value),
            })
        } else {
            key.as_str() == "minecraft:max_minecart_speed"
                && matches!(value, GameRuleValue::Int(1..=1000))
        };
        if !valid {
            return Err(invalid(format!("Invalid value for game rule {key}")));
        }
        self.0.insert(key, value);
        Ok(())
    }

    pub(crate) fn is_boolean(key: &str) -> bool {
        Rule::by_id(key).is_some_and(|rule| rule.bounds().is_none())
    }
}

impl Serialize for GameRuleOverrides {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for GameRuleOverrides {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut result = Self::default();
        for (key, value) in BTreeMap::<TestId, GameRuleValue>::deserialize(d)? {
            result.insert(key, value).map_err(D::Error::custom)?;
        }
        Ok(result)
    }
}

pub type EnvironmentRegistry = BTreeMap<TestId, TestEnvironmentDefinition>;

pub struct GameTestEnvironments;
impl GameTestEnvironments {
    pub const DEFAULT: &'static str = "default";
    pub const DEFAULT_KEY: &'static str = "minecraft:default";

    pub fn bootstrap(registry: &mut EnvironmentRegistry) {
        registry.insert(
            Self::DEFAULT_KEY.parse().unwrap(),
            TestEnvironmentDefinition::AllOf {
                definitions: Vec::new(),
            },
        );
    }
}

pub struct GameTestDimensions;
impl GameTestDimensions {
    pub const DEFAULT: &'static str = "default";
    pub const NETHER: &'static str = "nether";
    pub const END: &'static str = "end";
}

enum Restore {
    Clock(ClockHolder, i64),
    Difficulty(TestDifficulty),
    Function(TestId),
    Rule(TestId, Option<GameRuleValue>),
    Timelines(Vec<TestId>),
    Weather(Weather),
}

pub struct EnvironmentActivation {
    dimension: TestId,
    restore: Vec<Restore>,
}

impl EnvironmentActivation {
    pub fn activate(
        holder: &EnvironmentHolder,
        dimension: TestId,
        registry: &EnvironmentRegistry,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<Self> {
        let mut activation = Self {
            dimension,
            restore: Vec::new(),
        };
        if let Err(error) = activation.setup(holder, registry, world, &mut BTreeSet::new()) {
            activation.teardown(world);
            return Err(error);
        }
        Ok(activation)
    }

    fn setup(
        &mut self,
        holder: &EnvironmentHolder,
        registry: &EnvironmentRegistry,
        world: &mut dyn GameTestWorld,
        visiting: &mut BTreeSet<TestId>,
    ) -> io::Result<()> {
        if let EnvironmentHolder::Reference(id) = holder {
            if !visiting.insert(id.clone()) {
                return Err(invalid(format!("Cyclic test environment {id}")));
            }
            let definition = registry
                .get(id)
                .ok_or_else(|| invalid(format!("Unknown test environment {id}")))?;
            let result = self.setup_definition(definition, registry, world, visiting);
            visiting.remove(id);
            return result;
        }
        let EnvironmentHolder::Direct(definition) = holder else {
            unreachable!()
        };
        self.setup_definition(definition, registry, world, visiting)
    }

    fn setup_definition(
        &mut self,
        definition: &TestEnvironmentDefinition,
        registry: &EnvironmentRegistry,
        world: &mut dyn GameTestWorld,
        visiting: &mut BTreeSet<TestId>,
    ) -> io::Result<()> {
        let dimension = &self.dimension;
        match definition {
            TestEnvironmentDefinition::AllOf { definitions } => {
                for definition in definitions {
                    self.setup(definition, registry, world, visiting)?;
                }
            }
            TestEnvironmentDefinition::ClockTime { clock, time } => {
                self.restore.push(Restore::Clock(
                    clock.clone(),
                    world.set_clock(dimension, clock, i64::from(*time)),
                ));
            }
            TestEnvironmentDefinition::Difficulty { difficulty } => {
                self.restore.push(Restore::Difficulty(
                    world.set_difficulty(dimension, *difficulty),
                ));
            }
            TestEnvironmentDefinition::Function { setup, teardown } => {
                if let Some(id) = setup {
                    world.run_environment_function(dimension, id);
                }
                if let Some(id) = teardown {
                    self.restore.push(Restore::Function(id.clone()));
                }
            }
            TestEnvironmentDefinition::GameRules { rules } => {
                for (key, value) in rules.iter() {
                    self.restore.push(Restore::Rule(
                        key.clone(),
                        world.set_game_rule(dimension, key, Some(value)),
                    ));
                }
            }
            TestEnvironmentDefinition::TimelineAttributes { timelines } => {
                self.restore.push(Restore::Timelines(
                    world.set_timelines(dimension, timelines.clone()),
                ));
            }
            TestEnvironmentDefinition::Weather { weather } => {
                self.restore
                    .push(Restore::Weather(world.set_weather(dimension, *weather)));
            }
        }
        Ok(())
    }

    pub fn teardown(self, world: &mut dyn GameTestWorld) {
        let dimension = &self.dimension;
        for saved in self.restore.into_iter().rev() {
            match saved {
                Restore::Clock(clock, time) => {
                    world.set_clock(dimension, &clock, time);
                }
                Restore::Difficulty(value) => {
                    world.set_difficulty(dimension, value);
                }
                Restore::Function(id) => world.run_environment_function(dimension, &id),
                Restore::Rule(key, value) => {
                    world.set_game_rule(dimension, &key, value);
                }
                Restore::Timelines(value) => {
                    world.set_timelines(dimension, value);
                }
                Restore::Weather(value) => {
                    world.reset_weather_cycle(dimension);
                    world.set_weather(dimension, value);
                }
            }
        }
    }
}

mod direct_holder {
    use super::*;

    pub fn serialize<S: Serializer>(
        holder: &TestEnvironmentDefinition,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        holder.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<TestEnvironmentDefinition>, D::Error> {
        TestEnvironmentDefinition::deserialize(deserializer).map(Arc::new)
    }
}
