use super::super::Error;
use super::{
    Identifier, LootOutput, LootTableBuilder, Registry, ResourceKey, Result, alternatives,
    single_roll, table_reference,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

#[derive(Clone, Debug)]
pub struct EntityType {
    pub id: Identifier,
    pub default_table: Option<Identifier>,
    /// Whether the type is enabled by the provider's allowed features.
    pub allowed: bool,
    /// Whether the type is enabled by the provider's required features.
    pub required: bool,
}

#[derive(Default)]
pub struct EntityLootSubProvider {
    tables: BTreeMap<Identifier, BTreeMap<Identifier, LootTableBuilder>>,
}

impl EntityLootSubProvider {
    pub fn add_default(&mut self, entity: &EntityType, builder: LootTableBuilder) -> Result<()> {
        let table = entity
            .default_table
            .as_ref()
            .ok_or_else(|| Error::data(&entity.id, "entity has no default loot table"))?;
        self.add(&entity.id, table.clone(), builder)
    }

    pub fn add(
        &mut self,
        entity: &Identifier,
        id: Identifier,
        builder: LootTableBuilder,
    ) -> Result<()> {
        match self.tables.entry(entity.clone()).or_default().entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(builder);
                Ok(())
            }
            Entry::Occupied(entry) => Err(Error::Duplicate(
                Registry::LootTable.key(&entry.key().to_string())?,
            )),
        }
    }

    pub fn emit(&self, entities: &[EntityType], output: &mut LootOutput<'_, '_>) -> Result<()> {
        let mut seen = BTreeSet::new();
        let mut examined = BTreeSet::new();
        let mut emitted = Vec::new();
        for entity in entities.iter().filter(|entry| entry.allowed) {
            let tables = self.tables.get(&entity.id);
            examined.insert(&entity.id);
            match &entity.default_table {
                None if tables.is_some() => {
                    return Err(Error::data(
                        &entity.id,
                        "entity does not support loot tables",
                    ));
                }
                Some(default)
                    if entity.required
                        && tables.is_none_or(|tables| !tables.contains_key(default)) =>
                {
                    return Err(Error::MissingEntry(
                        Registry::LootTable.key(&default.to_string())?,
                    ));
                }
                _ => {}
            }
            if let Some(tables) = tables {
                for (id, table) in tables {
                    if !seen.insert(id) {
                        return Err(Error::Duplicate(Registry::LootTable.key(&id.to_string())?));
                    }
                    emitted.push((id, table));
                }
            }
        }
        let unused: Vec<ResourceKey> = self
            .tables
            .iter()
            .filter(|(id, _)| !examined.contains(id))
            .flat_map(|(_, tables)| tables.keys())
            .map(|id| Registry::LootTable.key(&id.to_string()))
            .collect::<Result<_>>()?;
        if !unused.is_empty() {
            return Err(Error::Unreferenced(unused));
        }
        for (id, table) in emitted {
            output.accept(&id.to_string(), table.clone())?;
        }
        Ok(())
    }

    pub fn projectile_damage() -> Value {
        super::super::advancements::is_projectile()
    }

    pub fn should_smelt_loot() -> Value {
        json!({
            "type": "minecraft:any_of",
            "terms": [
                {"type": "minecraft:entity_properties", "entity": "this",
                 "predicate": {"minecraft:flags": {"is_on_fire": true}}},
                {"type": "minecraft:entity_properties", "entity": "direct_attacker",
                 "predicate": {"minecraft:equipment": {"mainhand": {"predicates": {
                    "minecraft:enchantments": [{"enchantments": "#minecraft:smelts_loot"}]
                 }}}}}
            ]
        })
    }

    pub fn killed_by_frog(variant: Option<&str>) -> Result<Value> {
        let mut source = json!({"minecraft:entity_type": "minecraft:frog"});
        if let Some(variant) = variant {
            source["minecraft:components"] =
                json!({"minecraft:frog/variant": Identifier::parse(variant)?.to_string()});
        }
        Ok(
            json!({"type": "minecraft:damage_source_properties", "predicate": {"source_entity": source}}),
        )
    }

    pub fn sheep_dispatch(tables: &BTreeMap<&str, &str>) -> Result<Value> {
        const COLORS: [&str; 16] = [
            "white",
            "orange",
            "magenta",
            "light_blue",
            "yellow",
            "lime",
            "pink",
            "gray",
            "light_gray",
            "cyan",
            "purple",
            "blue",
            "brown",
            "green",
            "red",
            "black",
        ];
        let children = COLORS
            .iter()
            .map(|color| {
                let id = tables.get(color).ok_or_else(|| {
                    Error::data("sheep dispatch", format!("missing table for {color}"))
                })?;
                let mut entry = table_reference(id)?;
                entry["condition"] = json!({
                    "type": "minecraft:entity_properties", "entity": "this",
                    "predicate": {
                        "minecraft:components": {"minecraft:sheep/color": color},
                        "minecraft:type_specific/sheep": {"sheared": false}
                    }
                });
                Ok(entry)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(single_roll([alternatives(children)]))
    }
}
