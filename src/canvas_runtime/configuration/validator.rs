use super::{OptionDefinition, Part, Token, YamlMapping, YamlValue};
use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Declared Java field kinds reflected by the Rust schema.
pub enum FieldKind<'a> {
    Value,
    Array,
    List,
    Nested(Box<PartDescriptor<'a>>),
}

pub struct PartDescriptor<'a> {
    name: &'a str,
    part: Part<'a>,
    kinds: HashMap<&'a str, FieldKind<'a>>,
}

impl<'a> PartDescriptor<'a> {
    pub fn new(name: &'a str, part: Part<'a>) -> Self {
        Self {
            name,
            part,
            kinds: HashMap::new(),
        }
    }

    pub fn set_kind(&mut self, name: &'a str, kind: FieldKind<'a>) -> Result<&mut Self, String> {
        if !self
            .part
            .declared_fields()
            .iter()
            .any(|field| field.name == name)
        {
            return Err(format!("Target '{name}' doesn't exist"));
        }
        self.kinds.insert(name, kind);
        Ok(self)
    }

    pub fn documentation_issues(&self) -> Vec<String> {
        let mut issues = Vec::new();
        for field in self
            .part
            .declared_fields()
            .iter()
            .filter(|field| !field.is_static)
        {
            if let Some(FieldKind::Nested(part)) = self.kinds.get(field.name) {
                issues.extend(part.documentation_issues());
            } else if let Some(issue) = self.part.documentation_issue(self.name, field) {
                issues.push(issue);
            }
        }
        issues
    }

    pub fn tokens(self) -> Vec<Token> {
        let mut nested = self
            .kinds
            .into_iter()
            .filter_map(|(name, kind)| {
                if let FieldKind::Nested(part) = kind {
                    Some((name.to_owned(), part.tokens()))
                } else {
                    None
                }
            })
            .collect();
        Token::build_tree(self.part, &mut nested)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidatorError {
    NotPart(String),
    Harvest {
        class: String,
        cause: String,
    },
    FieldAccess {
        field: String,
        expected: &'static str,
    },
    Validation {
        field: String,
        cause: String,
    },
}

impl fmt::Display for ValidatorError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPart(class) => write!(out, "Object of class '{class}' does not extend Part"),
            Self::Harvest { class, .. } => write!(
                out,
                "Could not instantiate Part subclass {class}, ensure it has a public no-arg constructor"
            ),
            Self::FieldAccess { field, .. } => write!(out, "Unable to access field '{field}'"),
            Self::Validation { field, cause } => {
                write!(out, "Validation failed for field '{field}': {cause}")
            }
        }
    }
}

impl std::error::Error for ValidatorError {}

pub struct Validator;

impl Validator {
    pub fn validate_object(
        descriptor: PartDescriptor<'_>,
        object: &YamlValue,
    ) -> Result<(), ValidatorError> {
        let YamlValue::Mapping(object) = object else {
            return Err(ValidatorError::NotPart(descriptor.name.into()));
        };
        Self::validate_part(descriptor, object)
    }

    fn validate_part(
        descriptor: PartDescriptor<'_>,
        mapping: &YamlMapping,
    ) -> Result<(), ValidatorError> {
        let PartDescriptor {
            name,
            part,
            mut kinds,
        } = descriptor;
        let fields = part.declared_fields();
        let definitions = catch_unwind(AssertUnwindSafe(|| part.harvest())).map_err(|cause| {
            ValidatorError::Harvest {
                class: name.into(),
                cause: panic_message(&*cause),
            }
        })?;
        for field in fields.iter().filter(|field| !field.is_final) {
            let key = field.yaml_name();
            let value = mapping
                .0
                .iter()
                .rfind(|entry| entry.scalar_key() == Some(key.as_str()))
                .map_or(&YamlValue::Null, |entry| &entry.value);
            let kind = kinds.remove(field.name).unwrap_or(FieldKind::Value);
            let indexed = matches!(kind, FieldKind::Array | FieldKind::List);
            if let FieldKind::Nested(nested) = kind {
                match value {
                    YamlValue::Mapping(mapping) => Self::validate_part(*nested, mapping)?,
                    YamlValue::Null => {}
                    _ => return Err(access_error(field.name, "mapping")),
                }
            }
            let definition = &definitions[field.name];
            if definition.validations.is_empty() {
                continue;
            }
            if indexed {
                match value {
                    YamlValue::Sequence(elements) => {
                        for (index, item) in elements.iter().enumerate() {
                            Self::run(definition, &format!("{}[{index}]", field.name), item)?;
                        }
                    }
                    YamlValue::Null => {}
                    _ => return Err(access_error(field.name, "sequence")),
                }
            } else {
                Self::run(definition, field.name, value)?;
            }
        }
        Ok(())
    }

    fn run(
        definition: &OptionDefinition,
        field: &str,
        value: &YamlValue,
    ) -> Result<(), ValidatorError> {
        let result = catch_unwind(AssertUnwindSafe(|| definition.validate(value)))
            .unwrap_or_else(|cause| Err(panic_message(&*cause)));
        result.map_err(|cause| ValidatorError::Validation {
            field: field.into(),
            cause,
        })
    }
}

fn access_error(field: &str, expected: &'static str) -> ValidatorError {
    ValidatorError::FieldAccess {
        field: field.into(),
        expected,
    }
}

fn panic_message(cause: &(dyn Any + Send)) -> String {
    if let Some(message) = cause.downcast_ref::<String>() {
        message.clone()
    } else {
        cause
            .downcast_ref::<&str>()
            .copied()
            .unwrap_or("null")
            .into()
    }
}
