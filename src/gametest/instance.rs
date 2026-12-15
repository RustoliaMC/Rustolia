use std::{collections::BTreeMap, io, sync::Arc};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::chat::{Component, TextColor};

use super::{
    EnvironmentHolder, GameTestEnvironments, GameTestException, GameTestHelper, TestBlockMode,
    TestData, TestId, TestResult,
    data::{invalid, map_codec},
    messages::translated,
};

pub type TestFunction = Arc<dyn Fn(&mut GameTestHelper<'_>) -> TestResult + Send + Sync>;
pub type TestFunctionRegistry = BTreeMap<TestId, TestFunction>;
pub type TestInstanceRegistry = BTreeMap<TestId, Arc<GameTestInstance>>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockBasedTestInstance {
    #[serde(flatten)]
    pub data: TestData,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionGameTestInstance {
    pub function: TestId,
    #[serde(flatten)]
    pub data: TestData,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", remote = "Self")]
pub enum GameTestInstance {
    #[serde(rename = "minecraft:block_based")]
    BlockBased(BlockBasedTestInstance),
    #[serde(rename = "minecraft:function")]
    Function(FunctionGameTestInstance),
}

impl Serialize for GameTestInstance {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, s)
    }
}
impl<'de> Deserialize<'de> for GameTestInstance {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut value = serde_json::Value::deserialize(d)?;
        let kind = value
            .get_mut("type")
            .ok_or_else(|| D::Error::missing_field("type"))?;
        let id: TestId = serde_json::from_value(kind.clone()).map_err(D::Error::custom)?;
        *kind = serde_json::Value::String(id.to_string());
        Self::deserialize(value).map_err(D::Error::custom)
    }
}
map_codec!(GameTestInstance);

impl GameTestInstance {
    pub fn data(&self) -> &TestData {
        match self {
            Self::BlockBased(test) => &test.data,
            Self::Function(test) => &test.data,
        }
    }

    pub fn describe(&self) -> Component {
        fn row(key: &str, value: Component) -> Component {
            let mut row = translated(
                key,
                vec![value.with_color(TextColor::named("blue").unwrap()).into()],
            );
            row.append_text("\n");
            row
        }
        let kind = match self {
            Self::BlockBased(_) => "test_instance.type.block_based",
            Self::Function(_) => "test_instance.type.function",
        };
        let mut description = row("test_instance.description.type", translated(kind, vec![]));
        if let Self::Function(test) = self {
            description.append(row(
                "test_instance.description.function",
                Component::literal(test.function.to_string()),
            ));
        }
        let data = self.data();
        description.append(row(
            "test_instance.description.structure",
            Component::literal(data.structure.to_string()),
        ));
        let batch = match &data.environment {
            EnvironmentHolder::Reference(id) => id.as_str(),
            EnvironmentHolder::Direct(_) => "[unregistered]",
        };
        description.append(row(
            "test_instance.description.batch",
            Component::literal(batch),
        ));
        description.append(row(
            "test_instance.description.dimension",
            Component::literal(data.dimension.to_string()),
        ));
        description
    }

    pub fn run(
        &self,
        helper: &mut GameTestHelper<'_>,
        functions: &TestFunctionRegistry,
    ) -> TestResult {
        match self {
            Self::BlockBased(test) => test.run(helper),
            Self::Function(test) => test.run(helper, functions),
        }
    }
}

impl FunctionGameTestInstance {
    pub fn run(
        &self,
        helper: &mut GameTestHelper<'_>,
        functions: &TestFunctionRegistry,
    ) -> TestResult {
        let function = functions.get(&self.function).ok_or_else(|| {
            GameTestException::unknown(format!(
                "Trying to access missing test function: {}",
                self.function
            ))
        })?;
        function(helper)
    }
}

impl BlockBasedTestInstance {
    pub fn run(&self, helper: &mut GameTestHelper<'_>) -> TestResult {
        let starts = Self::find_blocks(helper, TestBlockMode::Start);
        let [start] = starts.as_slice() else {
            let key = if starts.is_empty() {
                "test_block.error.missing"
            } else {
                "test_block.error.too_many"
            };
            return helper.fail(translated(
                key,
                vec![translated("test_block.mode.start", vec![]).into()],
            ));
        };
        helper.trigger_test_block(*start);
        helper.on_each_tick(|helper| {
            let accepts = Self::find_blocks(helper, TestBlockMode::Accept);
            if accepts.is_empty() {
                return helper.fail(translated(
                    "test_block.error.missing",
                    vec![translated("test_block.mode.accept", vec![]).into()],
                ));
            }
            if accepts.iter().any(|pos| {
                helper
                    .block(*pos)
                    .test_signal
                    .is_some_and(|signal| signal.triggered)
            }) {
                helper.succeed();
                return Ok(());
            }
            for pos in Self::find_blocks(helper, TestBlockMode::Fail) {
                if let Some(signal) = helper.block(pos).test_signal
                    && signal.triggered
                {
                    return helper.fail(Component::literal(signal.message));
                }
            }
            for pos in Self::find_blocks(helper, TestBlockMode::Log) {
                let mut block = helper.block(pos);
                if let Some(signal) = &mut block.test_signal
                    && signal.triggered
                {
                    helper.trigger_test_block(pos);
                    signal.triggered = false;
                    helper.set_block(pos, block);
                }
            }
            Ok(())
        });
        Ok(())
    }

    fn find_blocks(helper: &GameTestHelper<'_>, mode: TestBlockMode) -> Vec<crate::phys::BlockPos> {
        helper
            .blocks_in_structure()
            .filter(|&pos| {
                let block = helper.block(pos);
                block.id.as_str() == "minecraft:test_block"
                    && block.test_signal.is_some_and(|signal| signal.mode == mode)
            })
            .collect()
    }
}

pub trait TestFunctionLoader {
    fn load(&self, register: &mut dyn FnMut(TestId, TestFunction));

    fn run_loaders(registry: &mut TestFunctionRegistry, loaders: &[&dyn TestFunctionLoader])
    where
        Self: Sized,
    {
        for loader in loaders {
            loader.load(&mut |key, function| {
                registry.insert(key, function);
            });
        }
    }
}

pub struct BuiltinTestFunctions;
impl BuiltinTestFunctions {
    pub const ALWAYS_PASS: &'static str = "minecraft:always_pass";

    pub fn bootstrap(registry: &mut TestFunctionRegistry, loaders: &[&dyn TestFunctionLoader]) {
        Self::run_loaders(registry, loaders);
        Self::run_loaders(registry, &[&Self]);
    }
}
impl TestFunctionLoader for BuiltinTestFunctions {
    fn load(&self, register: &mut dyn FnMut(TestId, TestFunction)) {
        register(
            Self::ALWAYS_PASS.parse().unwrap(),
            Arc::new(|helper| {
                helper.succeed();
                Ok(())
            }),
        );
    }
}

pub struct GameTestInstances;
impl GameTestInstances {
    pub const ALWAYS_PASS: &'static str = "minecraft:always_pass";

    pub fn bootstrap(registry: &mut TestInstanceRegistry) {
        let data = TestData::new(
            EnvironmentHolder::Reference(GameTestEnvironments::DEFAULT_KEY.parse().unwrap()),
            "minecraft:empty".parse().unwrap(),
            1,
            1,
            false,
        );
        let instance = FunctionGameTestInstance {
            function: BuiltinTestFunctions::ALWAYS_PASS.parse().unwrap(),
            data,
        };
        registry.insert(
            Self::ALWAYS_PASS.parse().unwrap(),
            Arc::new(GameTestInstance::Function(instance)),
        );
    }
}

pub struct GeneratedTest {
    pub tests: BTreeMap<TestId, TestData<TestId>>,
    pub function_key: TestId,
    pub function: TestFunction,
}
impl GeneratedTest {
    pub fn single(id: TestId, data: TestData<TestId>, function: TestFunction) -> Self {
        Self {
            tests: BTreeMap::from([(id.clone(), data)]),
            function_key: id,
            function,
        }
    }

    pub fn register(
        self,
        tests: &mut TestInstanceRegistry,
        functions: &mut TestFunctionRegistry,
    ) -> io::Result<()> {
        if functions.contains_key(&self.function_key)
            || self.tests.keys().any(|key| tests.contains_key(key))
        {
            return Err(invalid("Duplicate generated test or test function"));
        }
        functions.insert(self.function_key.clone(), self.function);
        for (key, data) in self.tests {
            tests.insert(
                key,
                Arc::new(GameTestInstance::Function(FunctionGameTestInstance {
                    function: self.function_key.clone(),
                    data: data.map(EnvironmentHolder::Reference),
                })),
            );
        }
        Ok(())
    }
}
