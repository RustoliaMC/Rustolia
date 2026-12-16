//! Canvas field rules adapted to the runtime YAML node types.

use super::YamlValue;
use crate::config::{
    NumberComparison as CanvasNumber, StringType, StringValidation as CanvasString, Type,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NumberComparison {
    GreaterThan(f32),
    GreaterThanOrEqual(f32),
    LessThan(f32),
    LessThanOrEqual(f32),
    Equal(f32),
    Between(f32, f32),
}

impl NumberComparison {
    pub fn validate(self, value: &YamlValue) -> Result<(), String> {
        let value = match value {
            YamlValue::Integer(value) => Some(*value as f32),
            YamlValue::Float(value) => Some(*value as f32),
            YamlValue::Null => None,
            _ => return Err("expected a numeric value".into()),
        };
        match self {
            Self::Between(min, max) => {
                CanvasNumber::new(Type::Between, &[min, max]).validate(value)
            }
            _ => {
                let (kind, bound) = match self {
                    Self::GreaterThan(bound) => (Type::GreaterThan, bound),
                    Self::GreaterThanOrEqual(bound) => (Type::GreaterThanOrEqualTo, bound),
                    Self::LessThan(bound) => (Type::LessThan, bound),
                    Self::LessThanOrEqual(bound) => (Type::LessThanOrEqualTo, bound),
                    Self::Equal(bound) => (Type::Equal, bound),
                    Self::Between(..) => unreachable!(),
                };
                CanvasNumber::new(kind, &[bound]).validate(value)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringValidation {
    SingleWord,
    GreedyPhrase,
    Identifier,
}

impl StringValidation {
    pub fn validate(self, value: &YamlValue) -> Result<(), String> {
        let value = match value {
            YamlValue::String(text) => Some(text.as_str()),
            YamlValue::Null => None,
            _ => return Err("expected a string".into()),
        };
        let kind = match self {
            Self::SingleWord => StringType::SingleWord,
            Self::GreedyPhrase => StringType::GreedyPhrase,
            Self::Identifier => StringType::Identifier,
        };
        CanvasString::new(kind).validate(value)
    }
}

pub(super) fn java_whitespace(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\u{1c}'..=' ' | '\u{1680}' | '\u{2000}'..='\u{2006}'
        | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}
