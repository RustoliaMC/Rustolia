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
                enabled: true,
                attached: true,
                criteria,
                requirements,
            });
        }
        Ok(tree)
    }
}
