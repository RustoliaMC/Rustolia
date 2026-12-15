//! Registration and validation of advancements and their criteria.

use super::bootstrap::validate_cycles;
use super::{
    BootstrapContext, BootstrapContextAccess, Error, Identifier, Pack, Registry, ResourceKey,
    Result, definitions,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Requirements {
    #[default]
    All,
    Any,
    Groups(Vec<Vec<String>>),
}

#[derive(Clone, Debug, Default)]
pub struct AdvancementBuilder {
    parent: Option<Identifier>,
    display: Option<Value>,
    rewards: Option<Value>,
    criteria: Map<String, Value>,
    requirements: Requirements,
    telemetry: bool,
}

impl AdvancementBuilder {
    pub fn advancement() -> Self {
        Self {
            telemetry: true,
            ..Self::default()
        }
    }

    pub fn recipe_advancement() -> Self {
        Self::default()
    }

    pub fn parent(mut self, id: &str) -> Result<Self> {
        self.parent = Some(Identifier::parse(id)?);
        Ok(self)
    }

    pub fn display(mut self, display: Value) -> Self {
        self.display = Some(display);
        self
    }

    pub fn rewards(mut self, rewards: Value) -> Self {
        self.rewards = Some(rewards);
        self
    }

    pub fn criterion(
        mut self,
        name: &str,
        trigger: &str,
        conditions: Option<Value>,
    ) -> Result<Self> {
        if self.criteria.contains_key(name) {
            return Err(Error::data(name, "duplicate advancement criterion"));
        }
        let mut value = json!({"trigger": Identifier::parse(trigger)?.to_string()});
        if let Some(conditions) = conditions {
            value["conditions"] = conditions;
        }
        self.criteria.insert(name.to_string(), value);
        Ok(self)
    }

    pub fn requirements(mut self, requirements: Requirements) -> Self {
        self.requirements = requirements;
        self
    }

    pub fn build(self) -> Result<Value> {
        let requirements = match self.requirements {
            Requirements::All => self.criteria.keys().map(|key| vec![key.clone()]).collect(),
            Requirements::Any => vec![self.criteria.keys().cloned().collect()],
            Requirements::Groups(groups) => groups,
        };
        let mut result = json!({"criteria": self.criteria, "requirements": requirements});
        if let Some(parent) = self.parent {
            result["parent"] = parent.to_string().into();
        }
        if let Some(display) = self.display {
            result["display"] = display;
        }
        if let Some(rewards) = self.rewards {
            result["rewards"] = rewards;
        }
        if self.telemetry {
            result["sends_telemetry_event"] = true.into();
        }
        validate(&result)?;
        Ok(result)
    }

    pub fn save(self, output: &mut AdvancementOutput<'_, '_>, id: &str) -> Result<ResourceKey> {
        output.accept(id, self.build()?)
    }
}

fn validate(value: &Value) -> Result<()> {
    let criteria = value
        .get("criteria")
        .and_then(Value::as_object)
        .filter(|criteria| !criteria.is_empty())
        .ok_or_else(|| Error::data("advancement", "criteria cannot be empty"))?;
    for (name, criterion) in criteria {
        let trigger = criterion
            .get("trigger")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::data(name, "criterion must have a trigger identifier"))?;
        Identifier::parse(trigger)?;
        if criterion
            .get("conditions")
            .is_some_and(|conditions| !conditions.is_object())
        {
            return Err(Error::data(name, "criterion conditions must be an object"));
        }
    }
    if let Some(display) = value.get("display") {
        if !display.is_object()
            || ["icon", "title", "description"]
                .iter()
                .any(|field| display.get(field).is_none())
        {
            return Err(Error::data(
                "advancement display",
                "an icon, title and description are required",
            ));
        }
        if value.get("parent").is_some() && display.get("background").is_some() {
            return Err(Error::data(
                "advancement display",
                "only advancement roots can have a background",
            ));
        }
    }
    if value
        .get("rewards")
        .is_some_and(|rewards| !rewards.is_object())
    {
        return Err(Error::data("advancement", "rewards must be an object"));
    }
    if let Some(groups) = value.get("requirements") {
        let groups = groups.as_array().ok_or_else(|| {
            Error::data("advancement requirements", "expected an array of groups")
        })?;
        let mut used = BTreeSet::new();
        for group in groups {
            let group = group.as_array().ok_or_else(|| {
                Error::data(
                    "advancement requirements",
                    "expected an array of criterion names",
                )
            })?;
            for name in group {
                let name = name.as_str().ok_or_else(|| {
                    Error::data(
                        "advancement requirements",
                        "criterion names must be strings",
                    )
                })?;
                used.insert(name);
            }
        }
        let expected: BTreeSet<_> = criteria.keys().map(String::as_str).collect();
        if used != expected {
            let unknown: Vec<_> = used.difference(&expected).copied().collect();
            let missing: Vec<_> = expected.difference(&used).copied().collect();
            return Err(Error::data(
                "advancement requirements",
                format!("unknown criteria {unknown:?}; missing criteria {missing:?}"),
            ));
        }
    }
    Ok(())
}

pub trait AdvancementSubProvider {
    fn generate(&self, output: &mut AdvancementOutput<'_, '_>) -> Result<()>;
}

impl<F: Fn(&mut AdvancementOutput<'_, '_>) -> Result<()>> AdvancementSubProvider for F {
    fn generate(&self, output: &mut AdvancementOutput<'_, '_>) -> Result<()> {
        self(output)
    }
}

pub struct AdvancementOutput<'a, 'b> {
    context: &'a mut BootstrapContext<'b>,
    parents: &'a mut BTreeMap<ResourceKey, Vec<ResourceKey>>,
}

impl AdvancementOutput<'_, '_> {
    pub fn access(&self) -> &dyn BootstrapContextAccess {
        self.context
    }

    pub fn accept(&mut self, id: &str, value: Value) -> Result<ResourceKey> {
        let key = Registry::Advancement.key(id)?;
        validate(&value)?;
        let parent = parent_key(&value)?;
        let key = self.context.register(key, value)?;
        self.parents
            .insert(key.clone(), parent.into_iter().collect());
        Ok(key)
    }
}

fn parent_key(value: &Value) -> Result<Option<ResourceKey>> {
    value
        .get("parent")
        .map(|parent| {
            let id = parent
                .as_str()
                .ok_or_else(|| Error::data("advancement parent", "expected resource identifier"))?;
            Registry::Advancement.key(id)
        })
        .transpose()
}

pub struct AdvancementProvider<'a>(pub &'a [&'a dyn AdvancementSubProvider]);

impl AdvancementProvider<'_> {
    pub fn run(&self, context: &mut BootstrapContext<'_>) -> Result<()> {
        context.transaction(|context| {
            let registry = Identifier::parse(Registry::Advancement.path())?;
            context.declare(registry.clone());
            let mut parents = BTreeMap::new();
            for provider in self.0 {
                provider.generate(&mut AdvancementOutput {
                    context,
                    parents: &mut parents,
                })?;
            }

            let lookup = context.lookup(&registry)?;
            let mut pending: Vec<_> = parents.values().flatten().cloned().collect();
            while let Some(key) = pending.pop() {
                if parents.contains_key(&key) {
                    continue;
                }
                let parent = parent_key(lookup.get_or_err(&key.id)?)?;
                pending.extend(parent.iter().cloned());
                parents.insert(key, parent.into_iter().collect());
            }
            validate_cycles(&parents)
        })
    }
}

pub fn is_projectile() -> Value {
    json!({"tags": [{"id": "#minecraft:is_projectile", "expected": true}]})
}

pub fn vanilla(context: &mut BootstrapContext<'_>) -> Result<()> {
    // The captured stream uses the provider order The End, Husbandry, Adventure, Nether, Story.
    let provider = |output: &mut AdvancementOutput<'_, '_>| {
        for definition in definitions(Pack::Vanilla, Registry::Advancement) {
            let definition = definition?;
            output.accept(&definition.key.id.to_string(), definition.value)?;
        }
        Ok(())
    };
    AdvancementProvider(&[&provider]).run(context)
}
