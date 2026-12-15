use super::{DATA_VERSION, PIPELINE, PipelineEntry, SchemaVersion};
use crate::nbt::{Compound, Tag};
use std::collections::BTreeMap;
use std::sync::LazyLock;

mod definitions;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceRegistry {
    Entity,
    BlockEntity,
}

/// A schema expression. References and registry-backed choices resolve against
/// the schema being queried, including when the expression was inherited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeTemplate {
    Remainder,
    Int,
    String,
    NamespacedString,
    Ref(&'static str),
    List(Box<Self>),
    CompoundList(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    And(Vec<Self>),
    Optional(Box<Self>),
    Field(&'static str, Box<Self>),
    /// A group of fields with the implicit remainder or the supplied tail.
    Fields {
        optional: bool,
        fields: Vec<(&'static str, Self)>,
        tail: Option<Box<Self>>,
    },
    TaggedChoice {
        tag: &'static str,
        key: Box<Self>,
        choices: BTreeMap<&'static str, Self>,
    },
    RegistryChoice {
        tag: &'static str,
        key: Box<Self>,
        registry: ChoiceRegistry,
    },
    Hook {
        template: Box<Self>,
        before_read: SchemaHook,
        after_write: SchemaHook,
    },
}

impl TypeTemplate {
    pub fn field(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Fields { fields, .. } => fields
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, ty)| ty),
            Self::Field(key, ty) if *key == name => Some(ty),
            _ => None,
        }
    }

    pub fn fields(&self) -> Option<&[(&'static str, Self)]> {
        match self {
            Self::Fields { fields, .. } => Some(fields),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaHook {
    Identity,
    AddLegacyItemNames,
    UnpackObjectiveId,
    RepackObjectiveId,
    UnpackPlainItemId,
}

impl SchemaHook {
    /// Applies V3818_5's item stack read hook to NBT.
    pub fn unpack_plain_item_id(value: Tag) -> Tag {
        if let Tag::String(_) = value {
            let mut item = Compound::new();
            item.insert("id", value);
            item.insert("count", Tag::Int(1));
            Tag::Compound(item)
        } else {
            value
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRegistration {
    pub recursive: bool,
    pub template: TypeTemplate,
}

#[derive(Default)]
struct Changes {
    entities: BTreeMap<&'static str, Option<TypeTemplate>>,
    block_entities: BTreeMap<&'static str, Option<TypeTemplate>>,
    types: BTreeMap<&'static str, TypeRegistration>,
}

static CHANGES: LazyLock<BTreeMap<SchemaVersion, Changes>> = LazyLock::new(definitions::changes);
const BASELINE: SchemaVersion = SchemaVersion::new(2218, 0);

/// A handle into the immutable modern schema registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema {
    index: usize,
}

/// Finds the most recent schema for a version key. V2500 inherits the
/// V2218 baseline. Exact subversions are available via [Schema::exact].
pub fn schema_at(version: SchemaVersion) -> Option<Schema> {
    if version < BASELINE || version.major > DATA_VERSION {
        return None;
    }
    PIPELINE
        .partition_point(|entry| entry.version <= version)
        .checked_sub(1)
        .map(|index| Schema { index })
}

impl Schema {
    pub fn exact(version: SchemaVersion) -> Option<Self> {
        schema_at(version).filter(|schema| schema.version() == version)
    }

    pub fn version(self) -> SchemaVersion {
        self.entry().version
    }

    pub fn entry(self) -> &'static PipelineEntry {
        &PIPELINE[self.index]
    }

    pub fn parent(self) -> Option<Self> {
        // Two separate registrations at 4997 share a key and the same parent.
        let index = PIPELINE[..self.index].partition_point(|entry| entry.version < self.version());
        let parent = Self {
            index: index.checked_sub(1)?,
        };
        (parent.version() >= BASELINE).then_some(parent)
    }

    pub fn ancestors(self) -> impl Iterator<Item = Self> {
        std::iter::successors(Some(self), |schema| schema.parent())
    }

    pub fn type_registration(self, reference: &str) -> Option<&'static TypeRegistration> {
        CHANGES
            .range(..=self.version())
            .rev()
            .find_map(|(_, changes)| changes.types.get(reference))
    }

    pub fn block_name(self) -> Option<&'static TypeTemplate> {
        self.type_registration("block_name").map(|ty| &ty.template)
    }

    pub fn item_name(self) -> Option<&'static TypeTemplate> {
        self.type_registration("item_name").map(|ty| &ty.template)
    }

    pub fn components(self) -> &'static [(&'static str, TypeTemplate)] {
        self.type_registration("data_components")
            .and_then(|ty| ty.template.fields())
            .unwrap_or_default()
    }

    pub fn component(self, id: &str) -> Option<&'static TypeTemplate> {
        let id = normalize_choice_id(id);
        self.components()
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, ty)| ty)
    }

    pub fn entity(self, id: &str) -> Option<&'static TypeTemplate> {
        self.choice(ChoiceRegistry::Entity, id)
    }

    pub fn block_entity(self, id: &str) -> Option<&'static TypeTemplate> {
        self.choice(ChoiceRegistry::BlockEntity, id)
    }

    pub fn choice(self, registry: ChoiceRegistry, id: &str) -> Option<&'static TypeTemplate> {
        let id = normalize_choice_id(id);
        CHANGES
            .range(..=self.version())
            .rev()
            .find_map(|(_, changes)| changes.choices(registry).get(id.as_ref()))
            .and_then(Option::as_ref)
    }

    pub fn choices(
        self,
        registry: ChoiceRegistry,
    ) -> BTreeMap<&'static str, &'static TypeTemplate> {
        let mut result = BTreeMap::new();
        for (_, changes) in CHANGES.range(..=self.version()) {
            for (&id, template) in changes.choices(registry) {
                if let Some(template) = template {
                    result.insert(id, template);
                } else {
                    result.remove(id);
                }
            }
        }
        result
    }

    pub fn types(self) -> BTreeMap<&'static str, &'static TypeRegistration> {
        let mut result = BTreeMap::new();
        for (_, changes) in CHANGES.range(..=self.version()) {
            result.extend(
                changes
                    .types
                    .iter()
                    .map(|(&name, registration)| (name, registration)),
            );
        }
        result
    }
}

impl Changes {
    fn choices(&self, registry: ChoiceRegistry) -> &BTreeMap<&'static str, Option<TypeTemplate>> {
        match registry {
            ChoiceRegistry::Entity => &self.entities,
            ChoiceRegistry::BlockEntity => &self.block_entities,
        }
    }
}

fn normalize_choice_id(id: &str) -> std::borrow::Cow<'_, str> {
    let path = id.strip_prefix(':').unwrap_or(id);
    if path
        .bytes()
        .all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b'/'))
    {
        format!("minecraft:{path}").into()
    } else {
        id.into()
    }
}
