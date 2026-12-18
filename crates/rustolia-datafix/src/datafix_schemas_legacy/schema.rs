use super::{ChoiceRegistry, TypeRegistration, TypeTemplate, definitions, ensure_namespaced};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

/// A Canvas data version and its schema subversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaVersion {
    pub major: u16,
    pub minor: u8,
}

impl SchemaVersion {
    pub const fn new(major: u16, minor: u8) -> Self {
        Self { major, minor }
    }
}

/// Controls normalization when looking up a choice by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceKeyPolicy {
    Raw,
    NamespacedBlockEntity,
    Namespaced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemaDefinition {
    pub version: SchemaVersion,
    /// Java source file that supplies this schema's constructor.
    pub source: &'static str,
    pub choice_keys: ChoiceKeyPolicy,
}

pub use definitions::LEGACY_SCHEMAS;

#[derive(Clone, Default)]
pub(super) struct Registrations {
    pub entities: BTreeMap<&'static str, TypeTemplate>,
    pub block_entities: BTreeMap<&'static str, TypeTemplate>,
    pub types: BTreeMap<&'static str, TypeRegistration>,
}

impl Registrations {
    pub fn register(&mut self, name: &'static str, recursive: bool, template: TypeTemplate) {
        self.types.insert(
            name,
            TypeRegistration {
                recursive,
                template,
            },
        );
    }

    pub fn register_many(
        &mut self,
        names: &[&'static str],
        recursive: bool,
        template: TypeTemplate,
    ) {
        self.types.extend(names.iter().map(|&name| {
            (
                name,
                TypeRegistration {
                    recursive,
                    template: template.clone(),
                },
            )
        }));
    }
}

static REGISTRATIONS: LazyLock<Vec<Arc<Registrations>>> = LazyLock::new(|| {
    let mut current = Arc::new(Registrations::default());
    LEGACY_SCHEMAS
        .iter()
        .map(|definition| {
            if let Some(register) = definitions::registrar(definition.version) {
                register(Arc::make_mut(&mut current));
            }
            Arc::clone(&current)
        })
        .collect()
});

/// A handle into the legacy schema chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema {
    index: usize,
}

/// Finds the latest registered schema at or before a legacy version.
pub fn schema_at(version: SchemaVersion) -> Option<Schema> {
    if version.major >= 2500 || version.minor >= 10 {
        return None;
    }
    LEGACY_SCHEMAS
        .partition_point(|definition| definition.version <= version)
        .checked_sub(1)
        .map(|index| Schema { index })
}

impl Schema {
    /// Finds a schema registered at exactly this version and subversion.
    pub fn exact(version: SchemaVersion) -> Option<Self> {
        schema_at(version).filter(|schema| schema.version() == version)
    }

    pub fn definition(self) -> &'static SchemaDefinition {
        &LEGACY_SCHEMAS[self.index]
    }

    pub fn version(self) -> SchemaVersion {
        self.definition().version
    }

    pub fn parent(self) -> Option<Self> {
        self.index.checked_sub(1).map(|index| Self { index })
    }

    pub fn ancestors(self) -> impl Iterator<Item = Self> {
        std::iter::successors(Some(self), |schema| schema.parent())
    }

    pub fn types(self) -> &'static BTreeMap<&'static str, TypeRegistration> {
        &REGISTRATIONS[self.index].types
    }

    pub fn type_registration(self, reference: &str) -> Option<&'static TypeRegistration> {
        self.types().get(reference)
    }

    /// Returns the registry with its original Canvas keys.
    pub fn choices(
        self,
        registry: ChoiceRegistry,
    ) -> &'static BTreeMap<&'static str, TypeTemplate> {
        let registrations = &REGISTRATIONS[self.index];
        match registry {
            ChoiceRegistry::Entity => &registrations.entities,
            ChoiceRegistry::BlockEntity => &registrations.block_entities,
        }
    }

    pub fn choice(self, registry: ChoiceRegistry, id: &str) -> Option<&'static TypeTemplate> {
        let choices = self.choices(registry);
        match (self.definition().choice_keys, registry) {
            (ChoiceKeyPolicy::Namespaced, _)
            | (ChoiceKeyPolicy::NamespacedBlockEntity, ChoiceRegistry::BlockEntity) => {
                choices.get(ensure_namespaced(id).as_ref())
            }
            _ => choices.get(id),
        }
    }

    pub fn entity(self, id: &str) -> Option<&'static TypeTemplate> {
        self.choice(ChoiceRegistry::Entity, id)
    }

    pub fn block_entity(self, id: &str) -> Option<&'static TypeTemplate> {
        self.choice(ChoiceRegistry::BlockEntity, id)
    }
}
