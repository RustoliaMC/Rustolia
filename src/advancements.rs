//! Vanilla advancement trees. Java supplies positioned display bytes and
//! expands registry tags. Criteria unsupported by the runtime remain inert.
use crate::nbt::{self, Tag};
use crate::protocol::{invalid, read_string};
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::Path};

pub const VANILLA_ADVANCEMENTS: &str = "target/registry/advancements.json";

pub(crate) type Target = (usize, usize);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Event {
    Sleep,
    Consume,
    Totem,
    Spyglass,
    GhastKill,
    Summon,
    Kill,
    Breed,
    Biome,
    Place,
    Craft,
    Crafter,
    Structure,
    Enchant,
    Trade,
    Cure,
    Vault,
    Brew,
    RaidWon,
    RaidCaptain,
    KillNearCatalyst,
    AvoidVibration,
    AllayDelivery,
    AllayCake,
    Blocked,
    Death,
    Tame,
    Cat,
    Wolf,
    Fish,
    FilledBucket,
    Beacon,
    Loot,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Transition {
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Clone)]
pub struct Definition {
    pub id: String,
    pub parent: Option<String>,
    pub name: Tag,
    pub name_plain: String,
    pub criteria: Vec<String>,
    pub(crate) hidden: Option<bool>,
    pub(crate) parent_index: Option<usize>,
    pub(crate) wire: Vec<u8>,
    pub(crate) announcement: Option<String>,
    pub(crate) experience: i32,
    pub(crate) recipes: Vec<String>,
    pub(crate) loot: Vec<String>,
    pub(crate) function: Option<crate::data_core::Identifier>,
    pub(crate) attached: bool,
    requirements: Vec<Vec<usize>>,
    enabled: bool,
}

impl Definition {
    pub fn wire_definition(&self) -> &[u8] {
        &self.wire
    }

    pub fn announces(&self) -> bool {
        self.announcement.is_some()
    }

    pub(crate) fn complete(&self, progress: &[Option<i64>]) -> bool {
        self.requirements
            .iter()
            .all(|group| group.iter().any(|&index| progress[index].is_some()))
    }
}

#[derive(Clone, Default)]
pub struct Advancements {
    pub(crate) nodes: Vec<Definition>,
    pub(crate) index: HashMap<String, usize>,
    pub(crate) recipes: HashMap<String, Vec<Target>>,
    pub(crate) items: HashMap<String, Vec<(Target, usize)>>,
    pub(crate) inventory: Vec<(Target, usize, Vec<Vec<String>>)>,
    pub(crate) events: HashMap<Event, HashMap<String, Vec<Target>>>,
    pub(crate) effects: Vec<(Target, Vec<crate::effects::Kind>)>,
    pub(crate) dimensions: Vec<(Target, Transition)>,
    pub(crate) travel: Vec<(Target, f64)>,
    pub(crate) tick: Vec<Target>,
    pub(crate) water: Vec<Target>,
}

#[derive(Deserialize)]
struct File {
    format: u32,
    protocol: u32,
    data_version: u32,
    definitions: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    id: String,
    parent: Option<String>,
    wire: String,
    hidden: Option<bool>,
    name: Option<String>,
    name_plain: Option<String>,
    announcement: Option<String>,
    criteria: Vec<Criterion>,
    requirements: Vec<Vec<String>>,
    experience: i32,
    recipes: Vec<String>,
}
#[derive(Deserialize)]
struct Criterion {
    name: String,
    trigger: Option<Trigger>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Trigger {
    Effects {
        effects: Vec<String>,
    },
    Blocked {
        types: Vec<String>,
    },
    Event {
        event: Event,
        key: String,
    },
    Dimension(Transition),
    Loot {
        tables: Vec<String>,
    },
    Craft {
        recipes: Vec<String>,
    },
    Crafter {
        recipes: Vec<String>,
    },
    Travel {
        min: String,
    },
    Tick,
    Water,
    Recipe {
        recipes: Vec<String>,
    },
    Inventory {
        items: Vec<Vec<String>>,
        occupied: usize,
    },
}

fn bytes(hex: &str) -> io::Result<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || !hex.is_ascii() || hex.is_empty() {
        return Err(invalid("invalid advancement packet bytes"));
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| {
            u8::from_str_radix(&hex[at..at + 2], 16).map_err(|_| invalid("invalid advancement hex"))
        })
        .collect()
}

impl Advancements {
    #[cfg(test)]
    pub(crate) fn single_test_definition() -> Self {
        let id = "test:advancement";
        Self {
            nodes: vec![Definition {
                id: id.into(),
                parent: None,
                name: Tag::String(id.into()),
                name_plain: id.into(),
                criteria: vec!["criterion".into()],
                hidden: Some(false),
                parent_index: None,
                wire: Vec::new(),
                announcement: None,
                experience: 0,
                recipes: Vec::new(),
                loot: Vec::new(),
                function: None,
                attached: true,
                requirements: vec![vec![0]],
                enabled: true,
            }],
            index: HashMap::from([(id.into(), 0)]),
            ..Self::default()
        }
    }

    pub fn definitions(&self) -> impl Iterator<Item = &Definition> {
        self.nodes.iter().filter(|entry| entry.enabled)
    }

    pub fn get(&self, id: &str) -> Option<&Definition> {
        self.index.get(id).map(|&index| &self.nodes[index])
    }

    pub(crate) fn disable(&mut self, disabled: &[String]) {
        for index in 0..self.nodes.len() {
            let node = &self.nodes[index];
            let namespace = node.id.split_once(':').unwrap().0;
            let enabled = !disabled
                .iter()
                .any(|key| key == "*" || key == namespace || key == &node.id);
            let attached = enabled
                && node
                    .parent_index
                    .is_none_or(|parent| self.nodes[parent].attached);
            if !enabled {
                self.index.remove(&node.id);
            }
            self.nodes[index].enabled = enabled;
            self.nodes[index].attached = attached;
        }
    }

    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let path = path.as_ref();
        if fs::metadata(path)?.len() > 16 * 1024 * 1024 {
            return Err(invalid("advancement snapshot too large"));
        }
        let file: File = serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)?;
        if file.format != 8
            || file.protocol != registry.protocol_version()
            || file.data_version != registry.data_version()
            || file.definitions.is_empty()
        {
            return Err(invalid("incompatible advancement snapshot"));
        }
        let mut tree = Self::default();
        for row in file.definitions {
            let node = tree.nodes.len();
            let parent_index = row
                .parent
                .as_ref()
                .map(|parent| {
                    tree.index
                        .get(parent)
                        .copied()
                        .ok_or_else(|| invalid("missing advancement parent"))
                })
                .transpose()?;
            let wire = bytes(&row.wire)?;
            if !row.id.starts_with("minecraft:")
                || read_string(&mut wire.as_slice(), 32767)? != row.id
                || tree.index.insert(row.id.clone(), node).is_some()
                || row.requirements.is_empty()
            {
                return Err(invalid("invalid advancement definition"));
            }
            let name = match (&row.name, row.hidden) {
                (Some(data), Some(_)) => nbt::read_network(&bytes(data)?, nbt::Limits::default())
                    .map_err(io::Error::other)?,
                (None, None) if row.announcement.is_none() => Tag::String(row.id.clone().into()),
                _ => return Err(invalid("invalid advancement display")),
            };
            let mut criteria = Vec::new();
            for criterion in row.criteria {
                let target = (node, criteria.len());
                if criterion.name.is_empty() || criteria.contains(&criterion.name) {
                    return Err(invalid("invalid advancement criterion"));
                }
                criteria.push(criterion.name);
                match criterion.trigger {
                    Some(Trigger::Effects { effects }) => {
                        let Some(required) = effects
                            .iter()
                            .map(|name| crate::effects::Kind::lookup(name))
                            .collect::<Option<Vec<_>>>()
                        else {
                            // Never weaken an effect predicate by dropping
                            // an unsupported member of its required set.
                            continue;
                        };
                        if required.is_empty() {
                            return Err(invalid("empty advancement effect predicate"));
                        }
                        tree.effects.push((target, required));
                    }
                    Some(Trigger::Blocked { types }) => {
                        let events = tree.events.entry(Event::Blocked).or_default();
                        for damage in types {
                            let key = damage.strip_prefix("minecraft:").unwrap_or(&damage);
                            events.entry(key.to_owned()).or_default().push(target);
                        }
                    }
                    Some(Trigger::Event { event, key }) => tree
                        .events
                        .entry(event)
                        .or_default()
                        .entry(key)
                        .or_default()
                        .push(target),
                    Some(Trigger::Loot { tables }) => {
                        let events = tree.events.entry(Event::Loot).or_default();
                        for id in tables {
                            events.entry(id).or_default().push(target);
                        }
                    }
                    Some(Trigger::Crafter { recipes }) => {
                        let events = tree.events.entry(Event::Crafter).or_default();
                        for id in recipes {
                            events.entry(id).or_default().push(target);
                        }
                    }
                    Some(Trigger::Craft { recipes }) => {
                        let events = tree.events.entry(Event::Craft).or_default();
                        for id in recipes {
                            events.entry(id).or_default().push(target);
                        }
                    }
                    Some(Trigger::Dimension(condition)) => {
                        tree.dimensions.push((target, condition))
                    }
                    Some(Trigger::Travel { min }) => {
                        let min = min
                            .parse::<f64>()
                            .map_err(|_| invalid("invalid travel distance"))?;
                        if !min.is_finite() || min < 0. {
                            return Err(invalid("invalid travel distance"));
                        }
                        tree.travel.push((target, min * min));
                    }
                    Some(Trigger::Tick) => tree.tick.push(target),
                    Some(Trigger::Water) => tree.water.push(target),
                    Some(Trigger::Recipe { recipes }) => {
                        for recipe in recipes {
                            tree.recipes.entry(recipe).or_default().push(target);
                        }
                    }
                    Some(Trigger::Inventory {
                        mut items,
                        occupied,
                    }) => {
                        if items
                            .iter()
                            .flatten()
                            .any(|id| registry.id("minecraft:item", id).is_none())
                        {
                            return Err(invalid("unknown advancement item"));
                        }
                        // One predicate matches the changed stack only. Multiple
                        // predicates may be satisfied by any slots, including the same one.
                        if items.len() == 1 {
                            for id in items.pop().unwrap() {
                                tree.items.entry(id).or_default().push((target, occupied));
                            }
                        } else {
                            tree.inventory.push((target, occupied, items));
                        }
                    }
                    None => {}
                }
            }
            let mut requirements = Vec::new();
            let mut used = vec![false; criteria.len()];
            for group in row.requirements {
                let mut members = Vec::new();
                for key in group {
                    let index = criteria
                        .iter()
                        .position(|id| id == &key)
                        .ok_or_else(|| invalid("unknown advancement criterion"))?;
                    used[index] = true;
                    members.push(index);
                }
                if members.is_empty() {
                    return Err(invalid("empty advancement requirement"));
                }
                requirements.push(members);
            }
            if used.contains(&false) {
                return Err(invalid("unused advancement criterion"));
            }
            tree.nodes.push(Definition {
                name_plain: row.name_plain.unwrap_or_else(|| row.id.clone()),
                id: row.id,
                parent: row.parent,
                parent_index,
                wire,
                hidden: row.hidden,
                name,
                announcement: row.announcement,
                experience: row.experience,
                recipes: row.recipes,
                loot: Vec::new(),
                function: None,
                enabled: true,
                attached: true,
                criteria,
                requirements,
            });
        }
        Ok(tree)
    }
}

impl Advancements {
    pub fn with_datapacks(
        &self,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) -> Self {
        use crate::data_core::Identifier;
        use std::collections::{BTreeMap, VecDeque};
        let custom = overlay.registry_entries("minecraft:advancement", |id| {
            self.index.contains_key(&id.to_string()) && !overlay.filters_vanilla("advancement", id)
        });
        let mut pending = BTreeMap::new();
        let mut roots = VecDeque::new();
        let mut children = HashMap::<String, Vec<String>>::new();
        let mut register = |definition: Definition, old: Option<usize>, raw| {
            if let Some(parent) = &definition.parent {
                children
                    .entry(parent.clone())
                    .or_default()
                    .push(definition.id.clone());
            } else {
                roots.push_back(definition.id.clone());
            }
            pending.insert(definition.id.clone(), (definition, old, raw));
        };
        for (index, definition) in self.nodes.iter().enumerate() {
            if Identifier::parse(&definition.id).is_ok_and(|id| {
                !custom.contains_key(&id) && !overlay.filters_vanilla("advancement", &id)
            }) {
                register(definition.clone(), Some(index), None);
            }
        }
        for (id, raw) in custom {
            match pack_definition(id, raw, registry) {
                Ok(node) => register(node, None, Some(raw)),
                Err(error) => eprintln!("Ignoring advancement {id}: {error}"),
            }
        }
        let mut tree = Self::default();
        let mut remap = HashMap::new();
        let mut positions = Vec::<(f32, f32)>::new();
        let mut rows = HashMap::<(usize, u32), f32>::new();
        let mut root_indices = Vec::new();
        while let Some(id) = roots.pop_front() {
            let Some((mut node, old, raw)) = pending.remove(&id) else {
                continue;
            };
            node.parent_index = node
                .parent
                .as_ref()
                .and_then(|parent| tree.index.get(parent))
                .copied();
            let index = tree.nodes.len();
            let root = node
                .parent_index
                .map_or(index, |parent| root_indices[parent]);
            root_indices.push(root);
            let position = if old.is_some() {
                let size = node.wire.len();
                let value = |start| {
                    node.wire
                        .get(start..start + 4)
                        .and_then(|bytes| bytes.try_into().ok())
                        .map(f32::from_be_bytes)
                        .unwrap_or_default()
                };
                (value(size.saturating_sub(8)), value(size.saturating_sub(4)))
            } else if let Some(parent) = node.parent_index {
                let (x, y) = positions[parent];
                let x = x + f32::from(tree.nodes[parent].hidden.is_some());
                let row = rows.entry((root, x.to_bits())).or_insert(y);
                let y = *row;
                *row += 1.0;
                (x, y)
            } else {
                (0.0, 0.0)
            };
            positions.push(position);
            if let Some(old) = old {
                remap.insert(old, index);
            }
            if let Some(raw) = raw {
                let size = node.wire.len();
                node.wire[size - 8..size - 4].copy_from_slice(&position.0.to_be_bytes());
                node.wire[size - 4..].copy_from_slice(&position.1.to_be_bytes());
                tree.add_datapack_triggers(index, &node, raw, overlay, registry);
            }
            tree.index.insert(id.clone(), index);
            tree.nodes.push(node);
            roots.extend(children.remove(&id).into_iter().flatten());
        }
        for id in pending.keys() {
            eprintln!("Ignoring advancement {id}: missing or cyclic parent");
        }

        let target = |(node, criterion): Target| Some((*remap.get(&node)?, criterion));
        for (key, values) in &self.recipes {
            tree.recipes
                .entry(key.clone())
                .or_default()
                .extend(values.iter().copied().filter_map(target));
        }
        for (key, values) in &self.items {
            tree.items
                .entry(key.clone())
                .or_default()
                .extend(values.iter().filter_map(|(id, n)| Some((target(*id)?, *n))));
        }
        for (event, by_key) in &self.events {
            let by_event = tree.events.entry(*event).or_default();
            for (key, values) in by_key {
                by_event
                    .entry(key.clone())
                    .or_default()
                    .extend(values.iter().copied().filter_map(target));
            }
        }
        tree.tick
            .extend(self.tick.iter().copied().filter_map(target));
        tree.water
            .extend(self.water.iter().copied().filter_map(target));
        tree.effects.extend(
            self.effects
                .iter()
                .filter_map(|(id, v)| Some((target(*id)?, v.clone()))),
        );
        tree.dimensions.extend(
            self.dimensions
                .iter()
                .filter_map(|(id, v)| Some((target(*id)?, v.clone()))),
        );
        tree.travel.extend(
            self.travel
                .iter()
                .filter_map(|(id, v)| Some((target(*id)?, *v))),
        );
        tree.inventory.extend(
            self.inventory
                .iter()
                .filter_map(|(id, n, v)| Some((target(*id)?, *n, v.clone()))),
        );
        tree
    }

    fn add_datapack_triggers(
        &mut self,
        index: usize,
        node: &Definition,
        raw: &serde_json::Value,
        overlay: &crate::datapack::DataPackOverlay,
        registry: &RegistrySnapshot,
    ) {
        use crate::data_core::Identifier;
        for (criterion, key) in node.criteria.iter().enumerate() {
            let raw = &raw["criteria"][key];
            let conditions = &raw["conditions"];
            let target = (index, criterion);
            let keys_match = |allowed: &[&str]| {
                conditions.is_null()
                    || conditions.as_object().is_some_and(|fields| {
                        fields.keys().all(|key| allowed.contains(&key.as_str()))
                    })
            };
            let id = |field: &str| {
                Identifier::parse(conditions[field].as_str()?)
                    .ok()
                    .map(|id| id.to_string())
            };
            match raw["trigger"]
                .as_str()
                .map(|v| v.strip_prefix("minecraft:").unwrap_or(v))
            {
                Some("tick") if keys_match(&[]) => self.tick.push(target),
                Some("recipe_unlocked") if keys_match(&["recipe"]) => {
                    if let Some(id) = id("recipe") {
                        self.recipes.entry(id).or_default().push(target);
                    }
                }
                Some("recipe_crafted" | "crafter_recipe_crafted") if keys_match(&["recipe_id"]) => {
                    if let Some(id) = id("recipe_id") {
                        let event = if raw["trigger"]
                            .as_str()
                            .is_some_and(|kind| kind.ends_with("crafter_recipe_crafted"))
                        {
                            Event::Crafter
                        } else {
                            Event::Craft
                        };
                        self.events
                            .entry(event)
                            .or_default()
                            .entry(id)
                            .or_default()
                            .push(target);
                    }
                }
                Some("player_generates_container_loot") if keys_match(&["loot_table"]) => {
                    if let Some(id) = id("loot_table") {
                        self.events
                            .entry(Event::Loot)
                            .or_default()
                            .entry(id)
                            .or_default()
                            .push(target);
                    }
                }
                Some("changed_dimension") if keys_match(&["from", "to"]) => {
                    let optional_id = |key| {
                        conditions
                            .get(key)
                            .map_or(Some(None), |_| id(key).map(Some))
                    };
                    if let (Some(from), Some(to)) = (optional_id("from"), optional_id("to")) {
                        self.dimensions.push((target, Transition { from, to }));
                    }
                }
                Some("inventory_changed") if keys_match(&["items"]) => {
                    let Some(items) = conditions["items"].as_array() else {
                        continue;
                    };
                    let matches = items
                        .iter()
                        .map(|entry| {
                            let fields = entry.as_object()?;
                            if fields.len() != 1 {
                                return None;
                            }
                            crate::crafting::ingredient_names(
                                fields.get("items")?,
                                overlay,
                                registry,
                            )
                            .ok()
                        })
                        .collect::<Option<Vec<_>>>();
                    match matches.as_deref() {
                        Some([names]) => {
                            for id in names {
                                self.items.entry(id.clone()).or_default().push((target, 0));
                            }
                        }
                        Some(names) if !names.is_empty() => {
                            self.inventory.push((target, 0, names.to_vec()))
                        }
                        _ => {}
                    }
                }
                Some("sleep_in_bed" | "used_totem") if keys_match(&[]) => {
                    let event = if raw["trigger"]
                        .as_str()
                        .is_some_and(|kind| kind.ends_with("sleep_in_bed"))
                    {
                        Event::Sleep
                    } else {
                        Event::Totem
                    };
                    self.events
                        .entry(event)
                        .or_default()
                        .entry(String::new())
                        .or_default()
                        .push(target);
                }
                _ => {}
            }
        }
    }
}

fn pack_definition(
    id: &crate::data_core::Identifier,
    raw: &serde_json::Value,
    registry: &RegistrySnapshot,
) -> io::Result<Definition> {
    use crate::chat::ComponentSerialization;
    use crate::data_core::Identifier;
    use crate::protocol_game::{
        Advancement, AdvancementDisplay, AdvancementType, ItemStackTemplate, PacketWriter,
        PositionedAdvancement, StackData, WireCodec,
    };
    let id = id.to_string();
    let parse_id = |value: &serde_json::Value| {
        Identifier::parse(
            value
                .as_str()
                .ok_or_else(|| invalid("expected resource ID"))?,
        )
    };
    let parent = raw
        .get("parent")
        .map(parse_id)
        .transpose()?
        .map(|id| id.to_string());
    let mut criteria = Vec::new();
    for (name, value) in raw["criteria"]
        .as_object()
        .ok_or_else(|| invalid("missing criteria"))?
    {
        if name.is_empty() || name.len() > 32767 {
            return Err(invalid("invalid criterion name"));
        }
        parse_id(&value["trigger"])?;
        criteria.push(name.clone());
    }
    if criteria.is_empty() {
        return Err(invalid("empty criteria"));
    }
    let requirements = raw
        .get("requirements")
        .map(|value| serde_json::from_value::<Vec<Vec<String>>>(value.clone()))
        .transpose()?
        .unwrap_or_else(|| criteria.iter().map(|id| vec![id.clone()]).collect());
    let indexed = requirements
        .iter()
        .map(|group| {
            if group.is_empty() {
                return Err(invalid("empty requirement group"));
            }
            group
                .iter()
                .map(|name| {
                    criteria
                        .binary_search(name)
                        .map_err(|_| invalid("unknown required criterion"))
                })
                .collect::<io::Result<Vec<_>>>()
        })
        .collect::<io::Result<Vec<_>>>()?;
    let used: std::collections::HashSet<_> = indexed.iter().flatten().collect();
    if used.len() != criteria.len() {
        return Err(invalid("unused advancement criterion"));
    }
    let flag = |value: &serde_json::Value, name, default| {
        value
            .get(name)
            .map_or(Some(default), serde_json::Value::as_bool)
            .ok_or_else(|| invalid("invalid advancement flag"))
    };
    let mut title = crate::chat::Component::literal(&id);
    let mut announcement = None;
    let display = if let Some(display) = raw.get("display") {
        title = ComponentSerialization::from_json(&display["title"]).map_err(io::Error::other)?;
        let description =
            ComponentSerialization::from_json(&display["description"]).map_err(io::Error::other)?;
        let icon = crate::crafting::recipe_result(&display["icon"], registry)?;
        let frame = match display
            .get("frame")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("task")
        {
            "task" => AdvancementType::Task,
            "challenge" => AdvancementType::Challenge,
            "goal" => AdvancementType::Goal,
            _ => return Err(invalid("invalid advancement frame")),
        };
        if flag(display, "announce_to_chat", true)? {
            announcement = Some(display["frame"].as_str().unwrap_or("task").to_owned());
        }
        Some(AdvancementDisplay {
            title: title.clone(),
            description,
            icon: ItemStackTemplate(StackData {
                item_id: registry
                    .id("minecraft:item", &icon.id)
                    .ok_or_else(|| invalid("unknown advancement icon"))?,
                count: i32::from(icon.count),
                components: Default::default(),
            }),
            frame,
            background: display
                .get("background")
                .map(|value| parse_id(value)?.to_string().parse())
                .transpose()?,
            show_toast: flag(display, "show_toast", true)?,
            hidden: flag(display, "hidden", false)?,
        })
    } else {
        None
    };
    let hidden = display.as_ref().map(|display| display.hidden);
    let mut wire = PacketWriter::new();
    PositionedAdvancement {
        id: id.parse()?,
        advancement: Advancement {
            parent: parent.as_ref().map(|id| id.parse()).transpose()?,
            display,
            requirements,
            sends_telemetry_event: flag(raw, "sends_telemetry_event", false)?,
        },
        x: 0.0,
        y: 0.0,
    }
    .write(&mut wire)?;
    let rewards = &raw["rewards"];
    let reward_ids = |key: &str| -> io::Result<Vec<String>> {
        let Some(value) = rewards.get(key) else {
            return Ok(Vec::new());
        };
        value
            .as_array()
            .ok_or_else(|| invalid("invalid rewards"))?
            .iter()
            .map(|value| parse_id(value).map(|id| id.to_string()))
            .collect()
    };
    Ok(Definition {
        id,
        parent,
        name: ComponentSerialization::to_nbt(&title).map_err(io::Error::other)?,
        name_plain: title.get_string(),
        criteria,
        hidden,
        parent_index: None,
        wire: wire.finish(),
        announcement,
        experience: rewards
            .get("experience")
            .map_or(Some(0), serde_json::Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .filter(|value| *value >= 0)
            .ok_or_else(|| invalid("invalid advancement experience"))?,
        recipes: reward_ids("recipes")?,
        loot: reward_ids("loot")?,
        function: rewards.get("function").map(parse_id).transpose()?,
        attached: true,
        requirements: indexed,
        enabled: true,
    })
}
