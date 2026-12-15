use super::SchemaHook;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceRegistry {
    Entity,
    BlockEntity,
}

/// A Canvas schema expression. References and registry-backed choices resolve
/// in the schema that contains the expression, including inherited expressions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeTemplate {
    Remainder,
    Int,
    String,
    NamespacedString,
    Ref(&'static str),
    List(Box<Self>),
    /// Typed entries in a compound, with a remainder for other entries.
    CompoundList(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    And(Vec<Self>),
    Optional(Box<Self>),
    Field(&'static str, Box<Self>),
    /// A group of fields followed by the supplied tail or an implicit remainder.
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
    /// Looks up a field in this field or field group.
    pub fn field(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Fields { fields, .. } => fields
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, template)| template),
            Self::Field(key, template) if *key == name => Some(template),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRegistration {
    pub recursive: bool,
    pub template: TypeTemplate,
}
