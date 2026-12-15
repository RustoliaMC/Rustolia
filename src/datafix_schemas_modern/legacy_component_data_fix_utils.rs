//! Conversions for legacy components stored as JSON strings.

mod json;

use crate::nbt::{NbtString, Tag};
use json::Json;

pub const EMPTY_CONTENTS: &str = r#"{"text":""}"#;

pub fn create_text_component_json(text: &str) -> String {
    component_json("text", &text.encode_utf16().collect::<Vec<_>>()).to_string_lossy()
}

pub fn create_translatable_component_json(key: &str) -> String {
    component_json("translate", &key.encode_utf16().collect::<Vec<_>>()).to_string_lossy()
}

pub fn create_plain_text_component(text: impl Into<NbtString>) -> Tag {
    Tag::String(component_json("text", text.into().as_utf16()))
}

pub fn create_translatable_component(key: impl Into<NbtString>) -> Tag {
    Tag::String(component_json("translate", key.into().as_utf16()))
}

pub fn create_empty_component() -> Tag {
    Tag::String(EMPTY_CONTENTS.into())
}

fn component_json(field: &str, text: &[u16]) -> NbtString {
    let mut out = format!("{{\"{field}\":").encode_utf16().collect::<Vec<_>>();
    json::quote(text, &mut out);
    out.push(u16::from(b'}'));
    NbtString::from_utf16(&out)
}

pub fn rewrite_from_lenient(input: &str) -> String {
    let input = NbtString::from(input);
    let rewritten = rewrite_from_lenient_nbt(&input);
    let mut result = String::new();
    for unit in char::decode_utf16(rewritten.as_utf16().iter().copied()) {
        match unit {
            Ok(c) => result.push(c),
            Err(err) => {
                use std::fmt::Write;
                let _ = write!(result, "\\u{:04x}", err.unpaired_surrogate());
            }
        }
    }
    result
}

/// Preserves Java strings containing isolated UTF-16 surrogates.
pub fn rewrite_from_lenient_nbt(input: &NbtString) -> NbtString {
    let text = input.as_utf16();
    if text.is_empty() || input == &"null" {
        return EMPTY_CONTENTS.into();
    }
    if matches!(
        (text.first(), text.last()),
        (Some(34), Some(34)) | (Some(123), Some(125)) | (Some(91), Some(93))
    ) && let Some(parsed) = json::parse(text, true)
    {
        if let Some(primitive) = parsed.primitive_string() {
            return component_json("text", &primitive);
        }
        let mut out = Vec::new();
        parsed.write(&mut out);
        return NbtString::from_utf16(&out);
    }
    component_json("text", text)
}

pub fn is_strictly_valid_json(component: &Tag) -> bool {
    matches!(component, Tag::String(text) if json::parse(text.as_utf16(), false).is_some())
}

pub fn is_strict_json(text: &str) -> bool {
    is_strictly_valid_json(&Tag::String(text.into()))
}

pub fn extract_translation_string(component: &str) -> Option<String> {
    extract_translation_string_nbt(&NbtString::from(component)).map(|key| key.to_string_lossy())
}

pub fn extract_translation_string_nbt(component: &NbtString) -> Option<NbtString> {
    let Json::Object(fields) = json::parse(component.as_utf16(), true)? else {
        return None;
    };
    let field: Vec<u16> = "translate".encode_utf16().collect();
    fields
        .get(&field)?
        .primitive_string()
        .map(|value| NbtString::from_utf16(&value))
}
