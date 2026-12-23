use super::{RESOURCE_DIRECTORIES, invalid};
use crate::{
    command_exec::functions::check_command_line_length,
    data_core::{Identifier, recipes::VanillaRecipeProvider, tags::TagAppender},
    data_worldgen_loot::{Pack, Registry, definitions},
    packs::resources::ResourceFilterSection,
};
use flate2::read::GzDecoder;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::LazyLock,
};

#[derive(Debug, Default)]
pub(super) struct Layer {
    recipes: BTreeMap<Identifier, Value>,
    loot: BTreeMap<Identifier, Value>,
    predicates: BTreeMap<Identifier, Value>,
    functions: BTreeMap<Identifier, Vec<String>>,
    tags: BTreeMap<Identifier, Vec<(Identifier, TagAppender)>>,
    json: BTreeMap<String, BTreeMap<Identifier, Value>>,
}

/// Resources indexed by their server data identifiers. Lookups fall through
/// to the pinned vanilla layer, and tags retain contributions in pack order.
#[derive(Debug, Default)]
pub struct DataPackOverlay {
    below_vanilla: Layer,
    custom: Layer,
    vanilla_filters: Vec<ResourceFilterSection>,
}

static VANILLA: LazyLock<Layer> = LazyLock::new(|| {
    let recipes = VanillaRecipeProvider::recipes().expect("valid bundled recipes");
    let mut layer = Layer {
        recipes: recipes.recipes,
        json: BTreeMap::from([("minecraft:advancement".into(), recipes.advancements)]),
        ..Layer::default()
    };
    for entry in definitions(Pack::Vanilla, Registry::LootTable) {
        let entry = entry.expect("valid bundled loot table");
        let id = Identifier::parse(&entry.key.id.to_string()).expect("valid bundled identifier");
        layer.loot.insert(id, entry.value);
    }
    let mut registries: BTreeMap<String, BTreeMap<String, String>> =
        serde_json::from_reader(GzDecoder::new(
            include_bytes!(
                "../../crates/rustolia-world-models/src/data_core/data/registries.json.gz"
            )
            .as_slice(),
        ))
        .expect("valid bundled registries");
    for (path, json) in registries
        .remove("vanilla/Registries for world")
        .unwrap_or_default()
    {
        if let Some((namespace, path)) = path.strip_prefix("data/").and_then(|p| p.split_once('/'))
            && (path.starts_with("trade_set/") || path.starts_with("villager_trade/"))
        {
            layer
                .insert(namespace, path, json.as_bytes())
                .expect("valid bundled trade");
        }
    }
    let tags: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_reader(GzDecoder::new(
        include_bytes!("../../crates/rustolia-world-models/src/data_core/data/tags.json.gz")
            .as_slice(),
    ))
    .expect("valid bundled tags");
    for (provider, files) in tags {
        if !provider.starts_with("vanilla/") {
            continue;
        }
        for (path, json) in files {
            if let Some((namespace, path)) = path
                .strip_prefix("data/")
                .and_then(|path| path.split_once('/'))
            {
                layer
                    .insert(namespace, path, json.as_bytes())
                    .expect("valid bundled tag");
            }
        }
    }
    layer
});

impl Layer {
    pub(super) fn insert(&mut self, namespace: &str, path: &str, bytes: &[u8]) -> io::Result<()> {
        if namespace.len() + path.len() > 1024 {
            return Err(invalid("data pack resource path exceeds identifier limit"));
        }
        let (kind, path) = path
            .split_once('/')
            .ok_or_else(|| invalid("missing resource kind"))?;
        let extension = if kind == "function" {
            ".mcfunction"
        } else {
            ".json"
        };
        let path = path
            .strip_suffix(extension)
            .ok_or_else(|| invalid("invalid resource extension"))?;
        if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Err(invalid("invalid resource path"));
        }
        let id = Identifier::parse(&format!("{namespace}:{path}"))?;
        if kind == "function" {
            let text = std::str::from_utf8(bytes).map_err(|_| invalid("function is not UTF-8"))?;
            self.functions.insert(id, parse_function(text)?);
            return Ok(());
        }
        let json = serde_json::from_slice(bytes)?;
        match kind {
            "recipe" => {
                self.recipes.insert(id, json);
            }
            "loot_table" => {
                self.loot.insert(id, json);
            }
            "predicate" => {
                self.predicates.insert(id, json);
            }
            "tags" if path.contains('/') => {
                let (registry, entry) = if let Some(path) = path.strip_prefix("worldgen/") {
                    let (registry, entry) = path
                        .split_once('/')
                        .ok_or_else(|| invalid("missing tag path"))?;
                    let registry = if registry == "biomes" {
                        "biome"
                    } else {
                        registry
                    };
                    (format!("worldgen/{registry}"), entry)
                } else {
                    let (registry, entry) = path.split_once('/').unwrap();
                    (tag_registry(registry).to_owned(), entry)
                };
                let key = id.with_path(&format!("{registry}/{entry}"))?;
                self.tags
                    .entry(key)
                    .or_default()
                    .push((id, TagAppender::decode(&json)?));
            }
            "tags" => return Err(invalid("missing tag registry")),
            "worldgen" => {
                let (registry, entry) = path
                    .split_once('/')
                    .ok_or_else(|| invalid("missing worldgen registry"))?;
                self.json
                    .entry(format!("minecraft:worldgen/{registry}"))
                    .or_default()
                    .insert(id.with_path(entry)?, json);
            }
            _ => {
                self.json
                    .entry(format!("minecraft:{kind}"))
                    .or_default()
                    .insert(id, json);
            }
        }
        Ok(())
    }

    fn filter(&mut self, filter: &ResourceFilterSection) {
        self.recipes
            .retain(|id, _| !blocked(filter, "recipe", id, ".json"));
        self.loot
            .retain(|id, _| !blocked(filter, "loot_table", id, ".json"));
        self.predicates
            .retain(|id, _| !blocked(filter, "predicate", id, ".json"));
        self.functions
            .retain(|id, _| !blocked(filter, "function", id, ".mcfunction"));
        self.tags.retain(|_, stack| {
            stack.retain(|(raw, _)| !blocked(filter, "tags", raw, ".json"));
            !stack.is_empty()
        });
        for (registry, entries) in &mut self.json {
            let path = registry.strip_prefix("minecraft:").unwrap_or(registry);
            entries.retain(|id, _| !blocked(filter, path, id, ".json"));
        }
    }
}

fn blocked(
    filter: &ResourceFilterSection,
    directory: &str,
    id: &Identifier,
    extension: &str,
) -> bool {
    filter.is_namespace_filtered(id.namespace())
        && filter.is_path_filtered(&format!("{directory}/{}{extension}", id.path()))
}

fn tag_registry(path: &str) -> &str {
    match path {
        "blocks" => "block",
        "items" => "item",
        "entity_types" => "entity_type",
        "fluids" => "fluid",
        "game_events" => "game_event",
        "functions" => "function",
        "biome" | "biomes" | "worldgen/biomes" => "worldgen/biome",
        _ => path
            .strip_suffix('s')
            .filter(|singular| RESOURCE_DIRECTORIES.contains(singular))
            .unwrap_or(path),
    }
}

impl DataPackOverlay {
    pub fn vanilla() -> Self {
        Self::default()
    }

    pub(super) fn summary(&self) -> String {
        let [lower, upper] = [&self.below_vanilla, &self.custom];
        format!(
            "{} recipes, {} loot tables, {} tags, {} functions, {} predicates, {} other JSON resources",
            lower.recipes.len() + upper.recipes.len(),
            lower.loot.len() + upper.loot.len(),
            lower.tags.len() + upper.tags.len(),
            lower.functions.len() + upper.functions.len(),
            lower.predicates.len() + upper.predicates.len(),
            [lower, upper]
                .into_iter()
                .flat_map(|layer| layer.json.values())
                .map(BTreeMap::len)
                .sum::<usize>()
        )
    }

    pub(super) fn apply(
        &mut self,
        layer: Layer,
        filter: ResourceFilterSection,
        after_vanilla: bool,
    ) {
        if !filter.block.is_empty() {
            self.below_vanilla.filter(&filter);
            self.custom.filter(&filter);
            if after_vanilla {
                self.vanilla_filters.push(filter);
            }
        }
        let target = if after_vanilla {
            &mut self.custom
        } else {
            &mut self.below_vanilla
        };
        target.recipes.extend(layer.recipes);
        target.loot.extend(layer.loot);
        target.predicates.extend(layer.predicates);
        target.functions.extend(layer.functions);
        for (id, tags) in layer.tags {
            target.tags.entry(id).or_default().extend(tags);
        }
        for (registry, entries) in layer.json {
            target.json.entry(registry).or_default().extend(entries);
        }
    }

    pub(crate) fn filters_vanilla(&self, directory: &str, id: &Identifier) -> bool {
        self.vanilla_filters
            .iter()
            .any(|filter| blocked(filter, directory, id, ".json"))
    }

    pub(crate) fn custom_recipes(&self) -> BTreeMap<&Identifier, &Value> {
        self.below_vanilla
            .recipes
            .iter()
            .filter(|(id, _)| {
                self.filters_vanilla("recipe", id) || !VANILLA.recipes.contains_key(id)
            })
            .chain(&self.custom.recipes)
            .collect()
    }

    /// One resource per key, in registry order, including overrides of
    /// vanilla definitions and lower-priority resources exposed by filters.
    pub(crate) fn active_recipes(&self) -> BTreeMap<&Identifier, &Value> {
        self.below_vanilla
            .recipes
            .iter()
            .chain(
                VANILLA.recipes.iter().filter(|(id, _)| !self.filters_vanilla("recipe", id)),
            )
            .chain(&self.custom.recipes)
            .collect()
    }

    /// The registry export contains only flattened memberships. Restore the
    /// source edges when resolving tags that depend on other item tags.
    pub(crate) fn vanilla_item_parents(
        &self,
        custom: &BTreeSet<String>,
    ) -> BTreeMap<Identifier, &'static TagAppender> {
        let mut affected = custom.clone();
        let mut parents = BTreeMap::new();
        for (key, stack) in &VANILLA.tags {
            let Some(path) = key.path().strip_prefix("item/") else { continue };
            let name = format!("{}:{path}", key.namespace());
            if self.filters_vanilla("tags", key) {
                affected.insert(name);
            } else if let Some((_, tag)) = stack.last()
                && tag.values.iter().any(|entry| entry.is_tag)
            {
                parents.insert(key, (name, tag));
            }
        }
        loop {
            let previous = affected.len();
            for (name, tag) in parents.values() {
                if tag.values.iter().any(|entry| {
                    entry.is_tag && affected.contains(&entry.id.to_string())
                }) {
                    affected.insert(name.clone());
                }
            }
            if previous == affected.len() {
                break;
            }
        }
        parents.into_iter()
            .filter(|(_, (name, _))| affected.contains(name))
            .map(|(key, (_, tag))| (key.clone(), tag))
            .collect()
    }

    pub(crate) fn recipe_advancements(&self) -> BTreeMap<&Identifier, &Value> {
        self.trade_entries("advancement")
    }

    pub(crate) fn campfire_recipes(&self) -> BTreeMap<&Identifier, &Value> {
        let mut recipes = self.custom_recipes();
        for (id, recipe) in &VANILLA.recipes {
            if recipe["type"] == "minecraft:campfire_cooking" && !self.filters_vanilla("recipe", id)
            {
                recipes.entry(id).or_insert(recipe);
            }
        }
        recipes.retain(|_, recipe| recipe["type"] == "minecraft:campfire_cooking");
        recipes
    }

    pub(crate) fn custom_loot_tables(&self) -> BTreeMap<&Identifier, &Value> {
        self.below_vanilla
            .loot
            .iter()
            .filter(|(id, _)| {
                self.filters_vanilla("loot_table", id) || !VANILLA.loot.contains_key(id)
            })
            .chain(&self.custom.loot)
            .collect()
    }

    pub(crate) fn custom_predicates(
        &self,
        vanilla_has: impl Fn(&Identifier) -> bool,
    ) -> BTreeMap<&Identifier, &Value> {
        self.below_vanilla
            .predicates
            .iter()
            .filter(|(id, _)| self.filters_vanilla("predicate", id) || !vanilla_has(id))
            .chain(&self.custom.predicates)
            .collect()
    }

    pub(crate) fn function_ids(&self) -> BTreeSet<&Identifier> {
        self.below_vanilla
            .functions
            .keys()
            .chain(self.custom.functions.keys())
            .collect()
    }

    pub fn recipe_json(&self, id: &str) -> Option<&Value> {
        let id = Identifier::parse(id).ok()?;
        self.custom
            .recipes
            .get(&id)
            .or_else(|| {
                (!self.filters_vanilla("recipe", &id))
                    .then(|| VANILLA.recipes.get(&id))
                    .flatten()
            })
            .or_else(|| self.below_vanilla.recipes.get(&id))
    }

    pub(crate) fn custom_loot_table_json(&self, id: &str) -> Option<&Value> {
        let id = Identifier::parse(id).ok()?;
        self.custom.loot.get(&id).or_else(|| {
            (self.filters_vanilla("loot_table", &id) || !VANILLA.loot.contains_key(&id))
                .then(|| self.below_vanilla.loot.get(&id))
                .flatten()
        })
    }

    pub fn loot_table_json(&self, id: &str) -> Option<&Value> {
        let id = Identifier::parse(id).ok()?;
        self.custom
            .loot
            .get(&id)
            .or_else(|| {
                (!self.filters_vanilla("loot_table", &id))
                    .then(|| VANILLA.loot.get(&id))
                    .flatten()
            })
            .or_else(|| self.below_vanilla.loot.get(&id))
    }

    pub fn predicate_json(&self, id: &str) -> Option<&Value> {
        let id = Identifier::parse(id).ok()?;
        self.custom
            .predicates
            .get(&id)
            .or_else(|| self.below_vanilla.predicates.get(&id))
    }

    /// Logical command lines suitable for `CommandFunction::from_lines`.
    /// Macro markers are retained for the command compiler.
    pub fn function_lines(&self, id: &str) -> Option<&[String]> {
        let id = Identifier::parse(id).ok()?;
        self.custom
            .functions
            .get(&id)
            .or_else(|| self.below_vanilla.functions.get(&id))
            .map(Vec::as_slice)
    }

    pub fn resource_json(&self, registry: &str, id: &str) -> Option<&Value> {
        let registry = Identifier::parse(registry).ok()?.to_string();
        match registry.as_str() {
            "minecraft:recipe" => return self.recipe_json(id),
            "minecraft:loot_table" => return self.loot_table_json(id),
            "minecraft:predicate" => return self.predicate_json(id),
            _ => {}
        }
        let id = Identifier::parse(id).ok()?;
        self.custom
            .json
            .get(&registry)
            .and_then(|entries| entries.get(&id))
            .or_else(|| self.below_vanilla.json.get(&registry)?.get(&id))
    }

    pub(crate) fn trade_entries(&self, directory: &str) -> BTreeMap<&Identifier, &Value> {
        let kind = format!("minecraft:{directory}");
        self.below_vanilla
            .json
            .get(&kind)
            .into_iter()
            .flatten()
            .chain(
                VANILLA
                    .json
                    .get(&kind)
                    .into_iter()
                    .flatten()
                    .filter(|(id, _)| !self.filters_vanilla(directory, id)),
            )
            .chain(self.custom.json.get(&kind).into_iter().flatten())
            .collect()
    }

    pub(crate) fn registry_entries<'a>(
        &'a self,
        registry: &str,
        has_vanilla: impl Fn(&Identifier) -> bool,
    ) -> BTreeMap<&'a Identifier, &'a Value> {
        self.below_vanilla
            .json
            .get(registry)
            .into_iter()
            .flatten()
            .filter(|(id, _)| !has_vanilla(id))
            .chain(self.custom.json.get(registry).into_iter().flatten())
            .collect()
    }

    pub(crate) fn tag_keys(&self) -> impl Iterator<Item = &Identifier> {
        self.below_vanilla
            .tags
            .keys()
            .chain(self.custom.tags.keys())
    }

    pub(crate) fn has_tag_changes(&self) -> bool {
        self.tag_keys().next().is_some() || !self.vanilla_filters.is_empty()
    }

    /// Expand tag references in first-occurrence order, deduplicating elements.
    /// Use `resolve_tag_with` when the target registry is available.
    pub fn resolve_tag(&self, registry: &str, id: &str) -> io::Result<Option<Vec<Identifier>>> {
        self.resolve_tag_with(registry, id, |_| true)
    }

    pub fn resolve_tag_with(
        &self,
        registry: &str,
        id: &str,
        contains: impl Fn(&Identifier) -> bool,
    ) -> io::Result<Option<Vec<Identifier>>> {
        let registry = Identifier::parse(registry)?;
        self.resolve_tag_from(
            tag_registry(registry.path()),
            &Identifier::parse(id)?,
            contains,
            |key| VANILLA.tags.get(key).and_then(|stack| stack.last()),
        )
    }

    pub(crate) fn resolve_tag_from<'a>(
        &'a self,
        registry: &'a str,
        id: &Identifier,
        contains: impl Fn(&Identifier) -> bool,
        base: impl Fn(&Identifier) -> Option<&'a (Identifier, TagAppender)>,
    ) -> io::Result<Option<Vec<Identifier>>> {
        let mut resolution = Resolution {
            overlay: self,
            registry,
            contains,
            base,
            tags: BTreeMap::new(),
            elements: BTreeSet::new(),
            output: Vec::new(),
        };
        Ok(resolution.visit(id, 0)?.then_some(resolution.output))
    }
}

struct Resolution<'a, F, B> {
    overlay: &'a DataPackOverlay,
    registry: &'a str,
    contains: F,
    base: B,
    // An entry is false on the active path, and true once fully expanded.
    tags: BTreeMap<Identifier, bool>,
    elements: BTreeSet<Identifier>,
    output: Vec<Identifier>,
}

impl<'a, F, B> Resolution<'a, F, B>
where
    F: Fn(&Identifier) -> bool,
    B: Fn(&Identifier) -> Option<&'a (Identifier, TagAppender)>,
{
    fn visit(&mut self, id: &Identifier, depth: usize) -> io::Result<bool> {
        if let Some(complete) = self.tags.get(id) {
            return if *complete {
                Ok(true)
            } else {
                Err(invalid(format!("cyclic tag reference #{id}")))
            };
        }
        if depth >= 128 {
            return Err(invalid("data pack tag reference depth exceeded"));
        }
        let key = id.with_path(&format!("{}/{}", self.registry, id.path()))?;
        let vanilla =
            (self.base)(&key).filter(|(raw, _)| !self.overlay.filters_vanilla("tags", raw));
        let stack = self
            .overlay
            .below_vanilla
            .tags
            .get(&key)
            .into_iter()
            .flatten()
            .chain(vanilla)
            .chain(self.overlay.custom.tags.get(&key).into_iter().flatten())
            .map(|(_, tag)| tag);
        if stack.clone().next().is_none() {
            return Ok(false);
        }
        let start = stack
            .clone()
            .enumerate()
            .filter(|(_, tag)| tag.replace)
            .map(|(index, _)| index)
            .last()
            .unwrap_or(0);
        self.tags.insert(id.clone(), false);
        for entry in stack.skip(start).flat_map(|tag| &tag.values) {
            let found = if entry.is_tag {
                self.visit(&entry.id, depth + 1)?
            } else {
                let found = (self.contains)(&entry.id);
                if found && self.elements.insert(entry.id.clone()) {
                    self.output.push(entry.id.clone());
                }
                found
            };
            if !found && entry.required {
                return Err(invalid(format!(
                    "missing required entry {} in tag #{id}",
                    entry.id
                )));
            }
        }
        self.tags.insert(id.clone(), true);
        Ok(true)
    }
}

fn parse_function(text: &str) -> io::Result<Vec<String>> {
    let mut lines = text.split_inclusive(['\r', '\n']).peekable();
    let mut lines = std::iter::from_fn(move || {
        let line = lines.next()?;
        if line.ends_with('\r') && lines.peek() == Some(&"\n") {
            lines.next();
        }
        Some(line.trim_matches(|character| character <= ' '))
    });
    let mut commands = Vec::new();
    while let Some(line) = lines.next() {
        let mut command = line.to_owned();
        check_command_line_length(&command).map_err(io::Error::other)?;
        while command.ends_with('\\') {
            command.pop();
            let next = lines
                .next()
                .ok_or_else(|| invalid("unfinished function line continuation"))?;
            command.push_str(next);
            check_command_line_length(&command).map_err(io::Error::other)?;
        }
        if !command.is_empty() && !command.starts_with('#') {
            commands.push(command);
        }
    }
    Ok(commands)
}
