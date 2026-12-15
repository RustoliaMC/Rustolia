//! Loot table generation, validation, and vanilla pack composition.

mod block;
mod entity;

pub use block::{BlockLootSubProvider, NORMAL_LEAVES_SAPLING_CHANCES};
pub use entity::{EntityLootSubProvider, EntityType};

use super::bootstrap::{RegistryEntries, validate_cycles};
use super::{
    BootstrapContext, BootstrapContextAccess, Error, Identifier, Pack, Registry, ResourceKey,
    Result, definitions,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const REQUIRED_VANILLA_TABLES: &str = include_str!("../data/required_loot.txt");

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LootTableBuilder {
    table: Map<String, Value>,
}

impl LootTableBuilder {
    pub fn from_value(value: Value) -> Result<Self> {
        match value {
            Value::Object(table) => Ok(Self { table }),
            _ => Err(Error::data("loot table", "expected an object")),
        }
    }

    pub fn with_pool(mut self, pool: Value) -> Result<Self> {
        if !pool.is_object() {
            return Err(Error::data("loot pool", "expected an object"));
        }
        let pools = self
            .table
            .entry("pools")
            .or_insert_with(|| Value::Array(Vec::new()));
        pools
            .as_array_mut()
            .ok_or_else(|| Error::data("loot table", "pools must be an array"))?
            .push(pool);
        Ok(self)
    }

    pub fn build(mut self, id: &Identifier, parameters: &Identifier) -> Result<Value> {
        if let Some(pools) = self.table.get("pools")
            && !pools
                .as_array()
                .is_some_and(|pools| pools.iter().all(Value::is_object))
        {
            return Err(Error::data(id, "pools must be an array of objects"));
        }
        self.table
            .insert("type".into(), parameters.to_string().into());
        self.table
            .insert("random_sequence".into(), id.to_string().into());
        Ok(Value::Object(self.table))
    }
}

/// Loot tables emitted by one provider all use the same context parameter set.
pub struct SubProviderEntry<'a> {
    pub parameters: Identifier,
    pub provider: &'a dyn LootTableSubProvider,
}

pub trait LootTableSubProvider {
    fn generate(&self, output: &mut LootOutput<'_, '_>) -> Result<()>;
}

impl<F: Fn(&mut LootOutput<'_, '_>) -> Result<()>> LootTableSubProvider for F {
    fn generate(&self, output: &mut LootOutput<'_, '_>) -> Result<()> {
        self(output)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedCollision {
    pub first: Identifier,
    pub second: Identifier,
}

#[derive(Default)]
pub struct LootTableProvider {
    pub required_tables: BTreeSet<Identifier>,
}

impl LootTableProvider {
    /// Validates the required tables and referenced tables after all subproviders run.
    /// Canvas reports sequence hash collisions without aborting successful generation.
    pub fn run(
        &self,
        context: &mut BootstrapContext<'_>,
        subproviders: &[SubProviderEntry<'_>],
    ) -> Result<Vec<SeedCollision>> {
        context.transaction(|output| {
            let registry = Identifier::parse(Registry::LootTable.path())?;
            output.declare(registry.clone());
            let mut emitted = Emitted::default();
            for entry in subproviders {
                entry.provider.generate(&mut LootOutput {
                    output,
                    parameters: &entry.parameters,
                    emitted: &mut emitted,
                })?;
            }

            let lookup = output.lookup(&registry)?;
            let missing: Vec<_> = self
                .required_tables
                .iter()
                .filter(|id| lookup.get(id).is_none())
                .map(|id| ResourceKey {
                    registry: registry.clone(),
                    id: id.clone(),
                })
                .collect();
            if !missing.is_empty() {
                return Err(Error::Unbound(missing));
            }
            let mut pending: Vec<_> = emitted.tables.iter().cloned().collect();
            let mut graph = BTreeMap::new();
            while let Some(key) = pending.pop() {
                if graph.contains_key(&key) {
                    continue;
                }
                let value = lookup.get_or_err(&key.id)?;
                let mut targets = Vec::new();
                find_table_references(value, &mut targets)?;
                pending.extend(targets.iter().cloned());
                graph.insert(key, targets);
            }
            validate_cycles(&graph)?;
            Ok(emitted.collisions)
        })
    }
}

#[derive(Default)]
struct Emitted {
    tables: BTreeSet<ResourceKey>,
    seeds: BTreeMap<[u8; 16], Identifier>,
    collisions: Vec<SeedCollision>,
}

pub struct LootOutput<'a, 'b> {
    output: &'a mut BootstrapContext<'b>,
    parameters: &'a Identifier,
    emitted: &'a mut Emitted,
}

impl LootOutput<'_, '_> {
    pub fn access(&self) -> &dyn BootstrapContextAccess {
        self.output
    }

    pub fn accept(&mut self, id: &str, table: LootTableBuilder) -> Result<ResourceKey> {
        let key = Registry::LootTable.key(id)?;
        let table = table.build(&key.id, self.parameters)?;
        let key = self.output.register(key, table)?;
        let seed = md5::compute(key.id.to_string()).0;
        if let Some(first) = self.emitted.seeds.insert(seed, key.id.clone()) {
            self.emitted.collisions.push(SeedCollision {
                first,
                second: key.id.clone(),
            });
        }
        self.emitted.tables.insert(key.clone());
        Ok(key)
    }

    pub fn list_context_elements(&self, registry: &Identifier) -> Result<&RegistryEntries> {
        self.output.list_context_elements(registry)
    }
}

fn find_table_references(value: &Value, references: &mut Vec<ResourceKey>) -> Result<()> {
    match value {
        Value::Object(object) => {
            if object.get("type").and_then(Value::as_str) == Some("minecraft:loot_table")
                && let Some(id) = object.get("value").and_then(Value::as_str)
            {
                references.push(Registry::LootTable.key(id)?);
            }
            for value in object.values() {
                find_table_references(value, references)?;
            }
        }
        Value::Array(values) => {
            for child in values {
                find_table_references(child, references)?;
            }
        }
        _ => {}
    }
    Ok(())
}

struct StaticProvider(Vec<(Identifier, Value)>);

impl LootTableSubProvider for StaticProvider {
    fn generate(&self, output: &mut LootOutput<'_, '_>) -> Result<()> {
        for (id, value) in &self.0 {
            output.accept(
                &id.to_string(),
                LootTableBuilder::from_value(value.clone())?,
            )?;
        }
        Ok(())
    }
}

const VANILLA_PROVIDERS: [(&str, &str); 12] = [
    ("VanillaFishingLoot", "fishing"),
    ("VanillaChestLoot", "chest"),
    ("VanillaEntityLoot", "entity"),
    ("VanillaEquipmentLoot", "equipment"),
    ("VanillaBlockLoot", "block"),
    ("VanillaPiglinBarterLoot", "barter"),
    ("VanillaGiftLoot", "gift"),
    ("VanillaArchaeologyLoot", "archaeology"),
    ("VanillaShearingLoot", "shearing"),
    ("VanillaEntityInteractLoot", "entity_interact"),
    ("VanillaBlockInteractLoot", "block_interact"),
    ("VanillaChargedCreeperExplosionLoot", "entity"),
];

pub fn vanilla(context: &mut BootstrapContext<'_>) -> Result<Vec<SeedCollision>> {
    let required = REQUIRED_VANILLA_TABLES
        .lines()
        .map(Identifier::parse)
        .collect::<Result<_>>()?;
    generate_pack(context, Pack::Vanilla, &VANILLA_PROVIDERS, required)
}

pub fn trade_rebalance(context: &mut BootstrapContext<'_>) -> Result<Vec<SeedCollision>> {
    generate_pack(
        context,
        Pack::TradeRebalance,
        &[("TradeRebalanceChestLoot", "chest")],
        BTreeSet::new(),
    )
}

fn generate_pack(
    context: &mut BootstrapContext<'_>,
    pack: Pack,
    sources: &[(&str, &str)],
    required_tables: BTreeSet<Identifier>,
) -> Result<Vec<SeedCollision>> {
    let mut providers = BTreeMap::new();
    for (source, _) in sources {
        providers.insert(format!("loot.packs.{source}"), StaticProvider(Vec::new()));
    }
    for definition in definitions(pack, Registry::LootTable) {
        let definition = definition?;
        let provider = definition
            .sources
            .iter()
            .find_map(|class| providers.get_key_value(class).map(|(key, _)| key.clone()));
        let target = provider
            .and_then(|key| providers.get_mut(&key))
            .ok_or_else(|| Error::data(&definition.key, "missing loot subprovider"))?;
        target.0.push((definition.key.id, definition.value));
    }
    let entries = sources
        .iter()
        .map(|(source, parameters)| {
            let subprovider = providers
                .get(&format!("loot.packs.{source}"))
                .ok_or_else(|| Error::data(source, "missing loot subprovider"))?;
            let parameters = Identifier::parse(parameters)?;
            let expected = parameters.to_string();
            for (id, value) in &subprovider.0 {
                if value["type"].as_str() != Some(&expected)
                    || value["random_sequence"].as_str() != Some(&id.to_string())
                {
                    return Err(Error::data(
                        id,
                        "loot parameters or sequence differ from the Java provider",
                    ));
                }
            }
            Ok(SubProviderEntry {
                parameters,
                provider: subprovider,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    LootTableProvider { required_tables }.run(context, &entries)
}

pub fn item(id: &str) -> Result<Value> {
    Ok(json!({"type": "minecraft:item", "name": Identifier::parse(id)?.to_string()}))
}

pub fn table_reference(id: &str) -> Result<Value> {
    Ok(json!({"type": "minecraft:loot_table", "value": Identifier::parse(id)?.to_string()}))
}

pub fn alternatives(children: impl IntoIterator<Item = Value>) -> Value {
    json!({"type": "minecraft:alternatives", "children": children.into_iter().collect::<Vec<_>>()})
}

pub fn single_roll(entries: impl IntoIterator<Item = Value>) -> Value {
    json!({"rolls": 1, "entries": entries.into_iter().collect::<Vec<_>>()})
}
