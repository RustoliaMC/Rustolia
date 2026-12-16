use super::invalid;
use crate::{
    command_exec::functions::check_command_line_length,
    data_core::{Identifier, recipes::VanillaRecipeProvider, tags::TagAppender},
    data_worldgen_loot::{Pack, Registry, definitions},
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
    tags: BTreeMap<Identifier, TagAppender>,
}

/// Resources indexed by their server data identifiers. Lookups fall through
/// to the pinned vanilla layer, and tags retain contributions in pack order.
#[derive(Debug, Default)]
pub struct DataPackOverlay {
    custom: Layer,
}

static VANILLA: LazyLock<Layer> = LazyLock::new(|| {
    let mut layer = Layer {
        recipes: VanillaRecipeProvider::recipes()
            .expect("valid bundled recipes")
            .recipes,
        ..Layer::default()
    };
    for entry in definitions(Pack::Vanilla, Registry::LootTable) {
        let entry = entry.expect("valid bundled loot table");
        let id = Identifier::parse(&entry.key.id.to_string()).expect("valid bundled identifier");
        layer.loot.insert(id, entry.value);
    }
    let tags: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_reader(GzDecoder::new(
        include_bytes!("../data_core/data/tags.json.gz").as_slice(),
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
                self.tags.insert(id, TagAppender::decode(&json)?);
            }
            _ => return Err(invalid("invalid data pack resource kind")),
        }
        Ok(())
    }
}

impl DataPackOverlay {
    pub fn vanilla() -> Self {
        Self::default()
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "{} recipes, {} loot tables, {} tags, {} functions, {} predicates",
            self.custom.recipes.len(),
            self.custom.loot.len(),
            self.custom.tags.len(),
            self.custom.functions.len(),
            self.custom.predicates.len(),
        )
    }

    pub(super) fn apply(&mut self, layer: Layer) {
        self.custom.recipes.extend(layer.recipes);
        self.custom.loot.extend(layer.loot);
        self.custom.predicates.extend(layer.predicates);
        self.custom.functions.extend(layer.functions);
        for (id, tag) in layer.tags {
            if tag.replace {
                self.custom.tags.insert(id, tag);
            } else {
                self.custom
                    .tags
                    .entry(id)
                    .or_default()
                    .values
                    .extend(tag.values);
            }
        }
    }

    pub fn recipe_json(&self, id: &str) -> Option<&Value> {
        let id = Identifier::parse(id).ok()?;
        self.custom
            .recipes
            .get(&id)
            .or_else(|| VANILLA.recipes.get(&id))
    }

    pub fn loot_table_json(&self, id: &str) -> Option<&Value> {
        let id = Identifier::parse(id).ok()?;
        self.custom.loot.get(&id).or_else(|| VANILLA.loot.get(&id))
    }

    pub fn predicate_json(&self, id: &str) -> Option<&Value> {
        self.custom.predicates.get(&Identifier::parse(id).ok()?)
    }

    /// Logical command lines suitable for `CommandFunction::from_lines`.
    /// Macro markers are retained for the command compiler.
    pub fn function_lines(&self, id: &str) -> Option<&[String]> {
        self.custom
            .functions
            .get(&Identifier::parse(id).ok()?)
            .map(Vec::as_slice)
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
        let id = Identifier::parse(id)?;
        let mut resolution = Resolution {
            overlay: self,
            registry: registry.path(),
            contains,
            tags: BTreeMap::new(),
            elements: BTreeSet::new(),
            output: Vec::new(),
        };
        Ok(resolution.visit(&id, 0)?.then_some(resolution.output))
    }
}

struct Resolution<'a, F> {
    overlay: &'a DataPackOverlay,
    registry: &'a str,
    contains: F,
    // An entry is false on the active path, and true once fully expanded.
    tags: BTreeMap<Identifier, bool>,
    elements: BTreeSet<Identifier>,
    output: Vec<Identifier>,
}

impl<F: Fn(&Identifier) -> bool> Resolution<'_, F> {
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
        let custom = self.overlay.custom.tags.get(&key);
        let vanilla = if custom.is_some_and(|tag| tag.replace) {
            None
        } else {
            VANILLA.tags.get(&key)
        };
        if vanilla.is_none() && custom.is_none() {
            return Ok(false);
        }
        self.tags.insert(id.clone(), false);
        for entry in vanilla
            .into_iter()
            .chain(custom)
            .flat_map(|tag| &tag.values)
        {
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
