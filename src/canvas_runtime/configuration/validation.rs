//! Validation rules exposed by configuration option definitions.

use super::YamlValue;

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
        let number = match value {
            YamlValue::Integer(value) => *value as f32,
            YamlValue::Float(value) => *value as f32,
            _ => return Err("expected a numeric value".into()),
        };
        let failed = match self {
            Self::GreaterThan(bound) => number <= bound,
            Self::GreaterThanOrEqual(bound) => number < bound,
            Self::LessThan(bound) => number >= bound,
            Self::LessThanOrEqual(bound) => number > bound,
            Self::Equal(bound) => number != bound,
            Self::Between(min, max) => number < min || number > max,
        };
        if failed {
            return Err(format!("{number} failed {self:?}"));
        }
        Ok(())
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
        let YamlValue::String(text) = value else {
            return Err("expected a string".into());
        };
        let valid = match self {
            Self::GreedyPhrase => true,
            Self::SingleWord => !text.is_empty() && !text.chars().any(|ch| {
                matches!(ch, '\u{0009}'..='\u{000d}' | '\u{001c}'..='\u{001f}' | ' ' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
            }),
            Self::Identifier => {
                let (namespace, path) = text.split_once(':').unwrap_or(("minecraft", text));
                !namespace.is_empty()
                    && !path.is_empty()
                    && text.encode_utf16().count() <= i16::MAX as usize
                    && namespace.bytes().all(identifier_char)
                    && path.bytes().all(|byte| identifier_char(byte) || byte == b'/')
            }
        };
        if !valid {
            return Err(format!("invalid {self:?} value {text:?}"));
        }
        Ok(())
    }
}

fn identifier_char(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-')
}
