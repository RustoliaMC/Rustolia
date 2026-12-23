use super::*;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dump {
    format: u32,
    protocol: u32,
    data_version: u32,
    item_tags: HashMap<String, Vec<String>>,
    recipes: Vec<Value>,
    #[serde(default)]
    station_displays: Vec<Value>,
}

#[derive(Deserialize)]
struct StationHeader {
    display_id: u16,
    show_notification: Option<bool>,
    unlock: Unlock,
}

impl RecipeBook {
    /// Load a local export of RecipeManager and its resolved vanilla tags.
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        const MAX_BYTES: u64 = 4 * 1024 * 1024;
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("crafting snapshot too large"));
        }
        let dump: Dump = serde_json::from_slice(&bytes)?;
        if dump.format != 1
            || dump.protocol != registry.protocol_version()
            || dump.data_version != registry.data_version()
        {
            return Err(invalid("incompatible crafting snapshot"));
        }
        if dump.recipes.is_empty()
            || dump.recipes.len() > 8192
            || dump.station_displays.len() > 2048
        {
            return Err(invalid("invalid crafting recipe count"));
        }
        let mut parser = Parser {
            registry,
            tags: HashMap::new(),
            overlay: None,
            predicate: None,
        };
        for (name, items) in dump.item_tags {
            let tag = name
                .strip_prefix('#')
                .ok_or_else(|| invalid("invalid crafting tag name"))?;
            let value = parser.choices(items.iter().map(String::as_str), Some(tag))?;
            parser.tags.insert(name, value);
        }
        let mut book = Self {
            recipes: Vec::new(),
            generation: 0,
            live: None,
            by_count: Default::default(),
            unavailable: Vec::new(),
            displays: Default::default(),
            unlocks: Default::default(),
            stations: Default::default(),
            station_unlocks: Default::default(),
        };
        let mut seen = HashSet::new();
        for raw in &dump.recipes {
            let id = text(&raw["recipe"])?;
            if !seen.insert(id) || !id.starts_with("minecraft:") || id.len() <= 10 {
                return Err(invalid("duplicate or invalid crafting recipe id"));
            }
            if let Some(rule) = parser.recipe(raw)? {
                book.displays.add(registry, id, &rule, raw)?;
                if let Some(data) = raw.get("unlock") {
                    if book.displays_for(id).is_empty() {
                        return Err(invalid("recipe trigger has no display"));
                    }
                    book.unlocks.add(id, Unlock::deserialize(data)?, registry)?;
                }
                for count in rule.counts() {
                    book.by_count[count].push(book.recipes.len());
                }
                book.recipes.push(Recipe {
                    name: id.to_owned(),
                    rule,
                });
            } else {
                book.unavailable.push(id.to_owned());
            }
        }
        for raw in &dump.station_displays {
            let name = text(&raw["recipe"])?;
            let header = StationHeader::deserialize(raw)?;
            let id = u32::from(header.display_id);
            if !seen.insert(name)
                || registry.id("minecraft:recipe", name).is_none()
                || book.display(id).is_some()
            {
                return Err(invalid("duplicate or unknown station recipe"));
            }
            book.stations.add_station(
                registry,
                name,
                id,
                header.show_notification.unwrap_or(true),
                &parser.station(raw)?,
                None,
            )?;
            book.station_unlocks.add(name, header.unlock, registry)?;
        }
        if book.is_empty() {
            return Err(invalid("no supported crafting recipes"));
        }
        Ok(book)
    }
}

pub(super) struct Parser<'a> {
    pub(super) registry: &'a RegistrySnapshot,
    pub(super) tags: HashMap<String, Ingredient>,
    pub(super) overlay: Option<&'a crate::datapack::DataPackOverlay>,
    pub(super) predicate: Option<&'a RecipePredicate>,
}

fn text(value: &Value) -> io::Result<&str> {
    value
        .as_str()
        .ok_or_else(|| invalid("expected string in crafting snapshot"))
}

fn array(value: &Value) -> io::Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("expected crafting array"))
}

fn count(value: &Value) -> io::Result<u8> {
    value
        .as_u64()
        .filter(|n| (1..=99).contains(n))
        .map(|n| n as u8)
        .ok_or_else(|| invalid("invalid crafting count"))
}

impl Parser<'_> {
    pub(super) fn choices<'a>(
        &self,
        items: impl Iterator<Item = &'a str>,
        tag: Option<&str>,
    ) -> io::Result<Ingredient> {
        let mut ids = Vec::new();
        for name in items {
            if name == "minecraft:air" {
                return Err(invalid("air in crafting ingredient"));
            }
            ids.push(
                self.registry
                    .id(ITEMS, name)
                    .ok_or_else(|| invalid("unknown crafting ingredient"))?,
            );
        }
        if ids.is_empty() {
            return Err(invalid("empty crafting ingredient"));
        }
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        Ok(Ingredient(Arc::new(Choices {
            ids,
            sorted,
            tag: tag.map(str::to_owned),
            exact: Vec::new(),
            constraint: None,
        })))
    }

    fn ingredient(&self, value: &Value) -> io::Result<Ingredient> {
        if let Some(choice) = StackChoice::read(value, self.registry, self.predicate)? {
            let mut ingredient = self.choices(choice.examples.iter().map(|stack| stack.id.as_str()), None)?;
            let entries = Arc::make_mut(&mut ingredient.0);
            entries.exact = choice.examples.to_vec();
            entries.constraint = Some(choice);
            return Ok(ingredient);
        }
        if let Some(overlay) = self.overlay {
            let names = datapack::ingredient_names(value, overlay, self.registry)?;
            let tag = datapack::ingredient_tag(value)?;
            return self.choices(names.iter().map(String::as_str), tag.as_deref());
        }
        if let Some(name) = value.as_str() {
            if name.starts_with('#') {
                return self
                    .tags
                    .get(name)
                    .cloned()
                    .ok_or_else(|| invalid("missing crafting tag"));
            }
            return self.choices(std::iter::once(name), None);
        }
        let names = array(value)?
            .iter()
            .map(text)
            .collect::<io::Result<Vec<_>>>()?;
        self.choices(names.into_iter(), None)
    }

    pub(super) fn station(&self, raw: &Value) -> io::Result<display::Station> {
        use display::Station;
        let result = || -> io::Result<Item> {
            let output = raw["result"]
                .as_object()
                .ok_or_else(|| invalid("missing station result"))?;
            if output
                .keys()
                .any(|key| !matches!(key.as_str(), "id" | "count" | "components"))
            {
                return Err(invalid("unsupported station result fields"));
            }
            let amount = output.get("count").map(count).transpose()?.unwrap_or(1);
            let id = text(&raw["result"]["id"])?;
            Item::new(id, amount)?;
            // The shared reader applies any component patch and validates
            // the stack against the registry.
            datapack::recipe_result(&raw["result"], self.registry)
        };
        let smithing = || -> io::Result<[Ingredient; 3]> {
            let transform = raw["type"] == "minecraft:smithing_transform";
            let optional = |field| {
                if transform && raw.get(field).is_none_or(Value::is_null) {
                    Ok(Ingredient(Arc::new(Choices {
                        ids: Vec::new(), sorted: Vec::new(), tag: None, exact: Vec::new(), constraint: None,
                    })))
                } else {
                    self.ingredient(&raw[field])
                }
            };
            Ok([optional("template")?, self.ingredient(&raw["base"])?, optional("addition")?])
        };
        match text(&raw["type"])? {
            "minecraft:stonecutting" => Ok(Station::Stonecut(
                self.ingredient(&raw["ingredient"])?,
                result()?,
            )),
            "minecraft:smithing_transform" => Ok(Station::Upgrade(smithing()?, result()?)),
            "minecraft:smithing_trim" => {
                let pattern = crate::data_core::Identifier::parse(text(&raw["pattern"])?)?;
                let pattern = self
                    .registry
                    .id(crate::smithing::PATTERN, &pattern.to_string())
                    .ok_or_else(|| invalid("unknown smithing trim pattern"))?;
                Ok(Station::Trim(smithing()?, pattern))
            }
            _ => Err(invalid("unknown station recipe type")),
        }
    }

    fn pattern(&self, raw: &Value) -> io::Result<Pattern> {
        let rows = array(&raw["pattern"])?;
        if !(1..=3).contains(&rows.len()) {
            return Err(invalid("invalid crafting pattern height"));
        }
        let mut symbols = HashMap::new();
        let keys = raw["key"]
            .as_object()
            .ok_or_else(|| invalid("missing crafting pattern key"))?;
        for (name, value) in keys {
            let mut chars = name.chars();
            let Some(key) = chars.next() else {
                return Err(invalid("empty crafting symbol"));
            };
            if key == ' ' || chars.next().is_some() {
                return Err(invalid("invalid crafting pattern symbol"));
            }
            symbols.insert(key, self.ingredient(value)?);
        }
        let width = text(&rows[0])?.chars().count();
        if !(1..=3).contains(&width) {
            return Err(invalid("invalid crafting pattern width"));
        }
        let mut cells = Vec::new();
        let (mut left, mut top, mut right, mut bottom) = (width, rows.len(), 0, 0);
        let mut used = HashSet::new();
        for (y, row) in rows.iter().enumerate() {
            let row = text(row)?;
            if row.chars().count() != width {
                return Err(invalid("ragged crafting pattern"));
            }
            for (x, key) in row.chars().enumerate() {
                if key == ' ' {
                    cells.push(None);
                    continue;
                }
                let entry = symbols
                    .get(&key)
                    .ok_or_else(|| invalid("unknown crafting pattern symbol"))?;
                used.insert(key);
                cells.push(Some(entry.clone()));
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        if used.is_empty() || used.len() != symbols.len() {
            return Err(invalid("unused crafting key or empty pattern"));
        }
        let mut slots = Vec::new();
        for y in top..bottom {
            slots.extend_from_slice(&cells[y * width + left..y * width + right]);
        }
        Ok(Pattern {
            width: right - left,
            height: bottom - top,
            slots,
        })
    }

    pub(super) fn recipe(&self, raw: &Value) -> io::Result<Option<Rule>> {
        let kind = text(&raw["type"])?;
        if kind == "minecraft:crafting_special_repairitem" {
            return Ok(Some(Rule::Repair));
        }
        let output = raw["result"]
            .as_object()
            .ok_or_else(|| invalid("missing recipe result"))?;
        if output
            .keys()
            .any(|k| !matches!(k.as_str(), "id" | "count" | "components"))
        {
            return Err(invalid("unknown recipe result fields"));
        }
        let amount = output.get("count").map(count).transpose()?.unwrap_or(1);
        let target = output.get("id")
            .map(|v| crate::data_core::Identifier::parse(text(v)?).map(|id| id.to_string()))
            .transpose()?;
        if matches!(kind, "minecraft:crafting_special_mapextending" | "minecraft:crafting_transmute") {
            let extending = kind == "minecraft:crafting_special_mapextending";
            let input = self.ingredient(&raw[if extending { "map" } else { "input" }])?;
            let material = self.ingredient(&raw["material"])?;
            let mut template = raw["result"].clone();
            if target.is_none() {
                let name = self.registry.name(ITEMS, input.0.ids[0])
                    .ok_or_else(|| invalid("unknown transmute source"))?;
                template["id"] = name.into();
            }
            let item = datapack::recipe_result(&template, self.registry)?;
            let result = TransmuteResult {
                target,
                count: amount,
                patch: (!item.components().is_empty()).then_some(item),
            };
            if extending {
                return Ok(Some(Rule::ExtendMap { map: input, material, result }));
            }
            let (min, max) = match raw.get("material_count") {
                None => (1, 1),
                Some(n) if n.is_number() => (count(n)?, count(n)?),
                Some(range) => (count(&range["min"])?, count(&range["max"])?),
            };
            if min > max || max > 8 {
                return Err(invalid("invalid crafting material count"));
            }
            let add_material = match raw.get("add_material_count_to_result") {
                None => false,
                Some(flag) => flag.as_bool().ok_or_else(|| invalid("invalid material count flag"))?,
            };
            return Ok(Some(Rule::Transmute {
                input, material, result, add_material,
                min: usize::from(min),
                max: usize::from(max),
            }));
        }
        let target = target.as_deref();
        let mut result = target.map(|name| Item::new(name, amount)).transpose()?;
        if let Some(patch) = output.get("components") {
            let fields = patch
                .as_object()
                .ok_or_else(|| invalid("invalid recipe components"))?;
            if fields.len() == 1
                && fields.contains_key(stew::COMPONENT)
                && kind == "minecraft:crafting_shapeless"
            {
                let effect = stew::StewEffect::recipe(&fields[stew::COMPONENT])?;
                result
                    .as_mut()
                    .ok_or_else(|| invalid("missing stew result"))?
                    .set_stew_effect(effect)?;
            } else if fields.is_empty() {
                // An empty patch leaves the result unchanged.
            } else {
                let Some(name) = target else {
                    return Ok(None);
                };
                // Component patches the generic codec cannot decode keep the
                // recipe unavailable instead of crafting an unpatched result.
                let Ok(patched) = datapack::recipe_result(&raw["result"], self.registry) else {
                    return Ok(None);
                };
                if patched.id != name {
                    return Ok(None);
                }
                result = Some(patched);
            }
        }
        if let Some(item) = &result {
            metadata(self.registry, item)?;
        }
        let result = result.ok_or_else(|| invalid("missing crafting result id"))?;
        let rule = match kind {
            "minecraft:crafting_shaped" => Rule::Shaped {
                pattern: self.pattern(raw)?,
                result,
            },
            "minecraft:crafting_shapeless" => {
                let entries = array(&raw["ingredients"])?;
                if !(1..=9).contains(&entries.len()) {
                    return Err(invalid("invalid shapeless ingredient count"));
                }
                Rule::Shapeless {
                    ingredients: entries
                        .iter()
                        .map(|entry| self.ingredient(entry))
                        .collect::<io::Result<_>>()?,
                    result,
                    runtime: raw["rustolia_runtime"].as_bool().unwrap_or(false),
                }
            }
            "minecraft:crafting_dye" => Rule::Dye {
                target: self.ingredient(&raw["target"])?,
                dye: self.ingredient(&raw["dye"])?,
                result,
            },
            "minecraft:crafting_special_bookcloning" => {
                if result.id != crate::books::WRITTEN {
                    return Ok(None);
                }
                Rule::BookCloning {
                    source: self.ingredient(&raw["source"])?,
                    material: self.ingredient(&raw["material"])?,
                    allowed: books::generations(raw.get("allowed_generations"))?,
                    result,
                }
            }
            "minecraft:crafting_special_bannerduplicate" => {
                if !crate::player_data::is_banner(&result.id) {
                    return Ok(None);
                }
                Rule::BannerDuplicate {
                    banner: self.ingredient(&raw["banner"])?,
                    result,
                }
            }
            "minecraft:crafting_special_shielddecoration" => {
                if result.id != "minecraft:shield" {
                    return Ok(None);
                }
                Rule::ShieldDecoration {
                    banner: self.ingredient(&raw["banner"])?,
                    target: self.ingredient(&raw["target"])?,
                    result,
                }
            }
            "minecraft:crafting_special_firework_star" => {
                if result.id != fireworks::STAR {
                    return Ok(None);
                }
                let entries = raw["shapes"]
                    .as_object()
                    .ok_or_else(|| invalid("missing firework star shapes"))?;
                let mut shapes = Vec::with_capacity(entries.len());
                for (name, value) in entries {
                    let shape = fireworks::shape_id(name)
                        .ok_or_else(|| invalid("unknown firework star shape"))?;
                    shapes.push((shape, self.ingredient(value)?));
                }
                Rule::Star(firework_recipe::Star {
                    shapes,
                    trail: self.ingredient(&raw["trail"])?,
                    twinkle: self.ingredient(&raw["twinkle"])?,
                    fuel: self.ingredient(&raw["fuel"])?,
                    dye: self.ingredient(&raw["dye"])?,
                    result,
                })
            }
            "minecraft:crafting_special_firework_star_fade" => {
                if result.id != fireworks::STAR {
                    return Ok(None);
                }
                Rule::Fade {
                    target: self.ingredient(&raw["target"])?,
                    dye: self.ingredient(&raw["dye"])?,
                    result,
                }
            }
            "minecraft:crafting_special_firework_rocket" => {
                if result.id != fireworks::ROCKET {
                    return Ok(None);
                }
                Rule::Rocket {
                    shell: self.ingredient(&raw["shell"])?,
                    fuel: self.ingredient(&raw["fuel"])?,
                    star: self.ingredient(&raw["star"])?,
                    result,
                }
            }
            "minecraft:crafting_decorated_pot" => {
                if result.id != pot::ITEM {
                    return Ok(None);
                }
                let [back, left, right, front] = pot::SIDES.map(|name| self.ingredient(&raw[name]));
                Rule::Pot {
                    sides: [back?, left?, right?, front?],
                    result,
                }
            }
            "minecraft:crafting_imbue" => Rule::Imbue {
                source: self.ingredient(&raw["source"])?,
                material: self.ingredient(&raw["material"])?,
                result,
            },
            _ => return Err(invalid("unsupported recipe serializer")),
        };
        Ok(Some(rule))
    }
}


impl StackChoice {
    pub(crate) fn read(
        value: &Value,
        registry: &RegistrySnapshot,
        callback: Option<&RecipePredicate>,
    ) -> io::Result<Option<Self>> {
        let (stacks, predicate) = if let Some(id) = value.get("rustolia_predicate") {
            let id = id.as_u64().filter(|&id| id > 0).ok_or_else(|| invalid("invalid recipe predicate"))?;
            let test = callback.ok_or_else(|| invalid("recipe predicate bridge is unavailable"))?;
            (std::slice::from_ref(&value["example"]), Some((id, test.clone())))
        } else if let Some(stacks) = value.get("rustolia_exact") {
            (array(stacks)?, None)
        } else {
            return Ok(None);
        };
        let examples = stacks.iter().map(|stack| datapack::recipe_result(stack, registry))
            .collect::<io::Result<Vec<_>>>()?;
        if examples.is_empty() || examples.iter().any(|item| item.id == "minecraft:air") {
            return Err(invalid("empty stack-sensitive recipe ingredient"));
        }
        Ok(Some(Self { examples: examples.into(), predicate }))
    }

    pub(crate) fn input_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for item in self.examples.iter() {
            if !names.contains(&item.id) {
                names.push(item.id.clone());
            }
        }
        names
    }
}
