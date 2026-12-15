use super::*;
use crate::components::{boolean, compound, integer, json_tag, list, string};
use crate::nbt::{Compound, NbtString};

#[derive(Clone, Debug, Default)]
pub struct WritableBookPredicate {
    pub pages: Option<CollectionPredicate<NbtString>>,
}

impl WritableBookPredicate {
    pub(super) fn parse(value: &Value, _: &impl ComponentValueCodec) -> io::Result<Self> {
        Ok(Self {
            pages: optional(object(value)?, "pages", |value| {
                CollectionPredicate::from_json(value, |page| text(page).map(NbtString::from))
            })?,
        })
    }

    pub fn matches(&self, components: &dyn DataComponentGetter, _: &dyn PredicateContext) -> bool {
        component_matches(components, "minecraft:writable_book_content", |value| {
            self.pages.as_ref().is_none_or(|test| {
                test.matches(pages(value), |expected, page| {
                matches!(raw(page), Some(Tag::String(actual)) if expected == actual)
            })
            })
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct WrittenBookPredicate {
    pub pages: Option<CollectionPredicate<Tag>>,
    pub author: Option<String>,
    pub title: Option<String>,
    pub generation: Bounds<i32>,
    pub resolved: Option<bool>,
}

impl WrittenBookPredicate {
    pub(super) fn parse(value: &Value, _: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            pages: optional(fields, "pages", |value| {
                CollectionPredicate::from_json(value, |value| {
                    normalize_text(&json_tag(value)?)
                        .ok_or_else(|| invalid("invalid written book page component"))
                })
            })?,
            author: optional(fields, "author", decode)?,
            title: optional(fields, "title", decode)?,
            generation: optional(fields, "generation", Bounds::from_json)?.unwrap_or_default(),
            resolved: optional(fields, "resolved", decode)?,
        })
    }

    pub fn matches(&self, components: &dyn DataComponentGetter, _: &dyn PredicateContext) -> bool {
        component_matches(components, "minecraft:written_book_content", |value| {
            let Some(fields) = compound(value) else {
                return false;
            };
            self.author.as_ref().is_none_or(|expected| {
                fields.get("author").and_then(string).as_ref() == Some(expected)
            }) && self.title.as_ref().is_none_or(|expected| {
                fields.get("title").and_then(raw).and_then(string).as_ref() == Some(expected)
            }) && self
                .generation
                .matches(fields.get("generation").and_then(integer).unwrap_or(0))
                && self.resolved.is_none_or(|expected| {
                    fields.get("resolved").and_then(boolean).unwrap_or(false) == expected
                })
                && self.pages.as_ref().is_none_or(|test| {
                    test.matches(pages(value), |expected, page| {
                        raw(page).and_then(normalize_text).as_ref() == Some(expected)
                    })
                })
        })
    }
}

fn pages(value: &Tag) -> &[Tag] {
    compound(value)
        .and_then(|fields| fields.get("pages"))
        .and_then(list)
        .unwrap_or_default()
}

fn raw(value: &Tag) -> Option<&Tag> {
    Some(
        compound(value)
            .and_then(|fields| fields.get("raw"))
            .unwrap_or(value),
    )
}

/// Decode the shorthand component forms into the same structure used for
/// object components. Siblings in an array append to those on its first item.
pub(crate) fn normalize_text(value: &Tag) -> Option<Tag> {
    const CONTENTS: &[(&str, &str, &[&str])] = &[
        ("text", "text", &["text"]),
        (
            "translatable",
            "translate",
            &["translate", "fallback", "with"],
        ),
        ("keybind", "keybind", &["keybind"]),
        ("score", "score", &["score"]),
        ("selector", "selector", &["selector", "separator"]),
        (
            "nbt",
            "nbt",
            &[
                "nbt",
                "interpret",
                "plain",
                "separator",
                "block",
                "entity",
                "storage",
            ],
        ),
        (
            "object",
            "object",
            &["object", "atlas", "sprite", "player", "hat", "fallback"],
        ),
    ];
    const STYLE: &[&str] = &[
        "color",
        "shadow_color",
        "bold",
        "italic",
        "underlined",
        "strikethrough",
        "obfuscated",
        "insertion",
        "font",
        "click_event",
        "hover_event",
    ];
    let fields = match value {
        Tag::String(_) => [("text", value.clone())].into_iter().collect(),
        Tag::List(values) => {
            let (first, siblings) = values.split_first()?;
            let Tag::Compound(mut result) = normalize_text(first)? else {
                return None;
            };
            let mut extra = result
                .remove("extra")
                .and_then(|value| match value {
                    Tag::List(values) => Some(values),
                    _ => None,
                })
                .unwrap_or_default();
            extra.extend(
                siblings
                    .iter()
                    .map(normalize_text)
                    .collect::<Option<Vec<_>>>()?,
            );
            if !extra.is_empty() {
                result.insert("extra", Tag::List(extra));
            }
            result
        }
        Tag::Compound(source) => {
            let kind = source.get("type").and_then(string);
            let (kind, _, keys) = CONTENTS.iter().copied().find(|(name, required, _)| {
                kind.as_deref().is_none_or(|kind| kind == *name)
                    && (source.get(required).is_some()
                        || *name == "object"
                            && (source.get("sprite").is_some() || source.get("player").is_some()))
            })?;
            let mut result = Compound::new();
            for &key in keys.iter().chain(STYLE) {
                if let Some(value) = source.get(key) {
                    let value = match key {
                        "text" | "translate" | "keybind" | "selector" | "nbt" | "insertion" => {
                            Tag::String(string(value)?.into())
                        }
                        "fallback" if kind == "object" => normalize_text(value)?,
                        "fallback" => {
                            let Some(value) = string(value) else { continue };
                            Tag::String(value.into())
                        }
                        "bold" | "italic" | "underlined" | "strikethrough" | "obfuscated"
                        | "interpret" | "plain" | "hat" => Tag::Byte(boolean(value)?.into()),
                        "separator" => normalize_text(value)?,
                        "font" | "storage" | "atlas" | "sprite" => {
                            Tag::String(identifier(&string(value)?).ok()?.into())
                        }
                        "color" => Tag::String(text_color(&string(value)?)?.into()),
                        "shadow_color" if integer(value).is_some() => Tag::Int(integer(value)?),
                        "with" => {
                            let arguments = list(value)?;
                            if arguments.is_empty() {
                                continue;
                            }
                            Tag::List(
                                arguments
                                    .iter()
                                    .map(|entry| {
                                        if matches!(entry, Tag::Compound(_) | Tag::List(_)) {
                                            normalize_text(entry)
                                        } else {
                                            Some(entry.clone())
                                        }
                                    })
                                    .collect::<Option<_>>()?,
                            )
                        }
                        _ => value.clone(),
                    };
                    result.insert(key, value);
                }
            }
            if kind == "object" {
                let object = source.get("object").and_then(string);
                match object.as_deref() {
                    Some("atlas") | None if result.get("sprite").is_some() => {
                        result.remove("player");
                        result.remove("hat");
                        if result.get("atlas") == Some(&Tag::String("minecraft:blocks".into())) {
                            result.remove("atlas");
                        }
                    }
                    Some("player") | None if result.get("player").is_some() => {
                        result.remove("sprite");
                        result.remove("atlas");
                        if result.get("hat") == Some(&Tag::Byte(1)) {
                            result.remove("hat");
                        }
                    }
                    _ => return None,
                }
                result.remove("object");
            }
            if kind == "nbt" {
                for flag in ["interpret", "plain"] {
                    if result.get(flag) == Some(&Tag::Byte(0)) {
                        result.remove(flag);
                    }
                }
            }
            if let Some(extra) = source.get("extra") {
                let extra = list(extra)?;
                if extra.is_empty() {
                    return None;
                }
                result.insert(
                    "extra",
                    Tag::List(extra.iter().map(normalize_text).collect::<Option<_>>()?),
                );
            }
            result
        }
        _ => return None,
    };
    Some(Tag::Compound(fields))
}

fn text_color(value: &str) -> Option<String> {
    let rgb = if let Some(hex) = value.strip_prefix('#') {
        u32::from_str_radix(hex.strip_prefix('+').unwrap_or(hex), 16)
            .ok()
            .filter(|rgb| *rgb <= 0xff_ffff)?
    } else {
        match value {
            "black" => 0x000000,
            "dark_blue" => 0x0000aa,
            "dark_green" => 0x00aa00,
            "dark_aqua" => 0x00aaaa,
            "dark_red" => 0xaa0000,
            "dark_purple" => 0xaa00aa,
            "gold" => 0xffaa00,
            "gray" => 0xaaaaaa,
            "dark_gray" => 0x555555,
            "blue" => 0x5555ff,
            "green" => 0x55ff55,
            "aqua" => 0x55ffff,
            "red" => 0xff5555,
            "light_purple" => 0xff55ff,
            "yellow" => 0xffff55,
            "white" => 0xffffff,
            _ => return None,
        }
    };
    Some(format!("#{rgb:06X}"))
}
