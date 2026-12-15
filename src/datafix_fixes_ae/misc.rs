use super::{Dynamic as D, FixError, FixOptions, Node, UuidSource, dynamic::lookup, tables};

pub(super) fn poi(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let transform = options.records.ok_or(FixError::MissingOption("records"))?;
    if let Some(sections) = tag.get_mut("Sections").and_then(D::as_map_mut) {
        for section in sections.values_mut() {
            section.update("Records", |records| {
                if let D::List(list) = records {
                    *list = transform(std::mem::take(list));
                }
            });
        }
    }
    Ok(())
}

pub fn uuid_words(most: i64, least: i64) -> [i32; 4] {
    [
        (most >> 32) as i32,
        most as i32,
        (least >> 32) as i32,
        least as i32,
    ]
}

pub fn uuid_from_words(words: &[i32]) -> Option<(i64, i64)> {
    let &[a, b, c, d] = words else { return None };
    Some((
        (i64::from(a) << 32) | i64::from(b as u32),
        (i64::from(c) << 32) | i64::from(d as u32),
    ))
}

fn parse_uuid(value: &str) -> Option<D> {
    if value.len() > 36 {
        return None;
    }
    let mut parts = value.split('-');
    let mut number = 0u128;
    for width in [32, 16, 16, 16, 48] {
        let part = u64::from_str_radix(parts.next()?, 16).ok()?;
        number = (number << width) | u128::from(part & ((1 << width) - 1));
    }
    if parts.next().is_some() {
        return None;
    }
    Some(D::IntArray(
        uuid_words((number >> 64) as i64, number as i64).to_vec(),
    ))
}

fn uuid_longs(tag: &D, most: &str, least: &str) -> Option<D> {
    let most = tag.long(most, 0);
    let least = tag.long(least, 0);
    (most != 0 && least != 0).then(|| D::IntArray(uuid_words(most, least).to_vec()))
}

pub(super) fn replace_uuid(tag: &mut D, source: UuidSource, old: &str, new: &str) {
    let most = format!("{old}Most");
    let least = format!("{old}Least");
    let uuid = match source {
        UuidSource::String => parse_uuid(tag.string(old)),
        UuidSource::MostLeast => uuid_longs(tag, &most, &least),
        UuidSource::NestedMostLeast => tag.get(old).and_then(|value| uuid_longs(value, "M", "L")),
    };
    if let Some(uuid) = uuid {
        if source == UuidSource::MostLeast {
            tag.remove(&most);
            tag.remove(&least);
        } else {
            tag.remove(old);
        }
        tag.set(new, uuid);
    }
}

pub(super) fn uuid(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    if options.choice.is_some_and(|choice| !tag.id_is(choice)) {
        return Ok(());
    }
    let old = options.field.unwrap_or("UUID");
    replace_uuid(
        tag,
        options.uuid_source.unwrap_or(UuidSource::MostLeast),
        old,
        options.new_field.unwrap_or(old),
    );
    Ok(())
}

pub(super) fn add_field(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let field = options.field.unwrap_or("style");
    let mut remaining = options.path;
    let mut current = &*tag;
    if remaining.is_empty() && options.field.is_none() {
        remaining = &["locator_bar_icon"];
    }
    for key in remaining {
        let Some(value) = current.get(key) else {
            return Ok(());
        };
        current = value;
    }
    if current.as_map().is_some() {
        let value = options
            .field_generator
            .map_or_else(|| D::from("minecraft:default"), |f| f(current));
        let mut result = current.clone();
        result.set(field, value);
        *tag = result;
    }
    Ok(())
}

pub(super) fn add_flag(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let key = options.field.unwrap_or("has_increased_height_already");
    if tag.get(key).is_none() {
        tag.set(key, options.flag.unwrap_or(false).into());
    }
    Ok(())
}

pub(super) fn choices(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let accepted = options
        .valid_choices
        .ok_or(FixError::MissingOption("valid_choices"))?;
    if let Some(id) = tag.get("id").and_then(D::as_str)
        && !accepted.contains(&id)
    {
        return Err(FixError::UnknownChoice(id.into()));
    }
    Ok(())
}

pub(super) fn rename_id(tag: &mut D, pairs: &[(&str, &str)]) {
    tag.update("id", |id| rename_value(id, pairs));
}

pub(super) fn rename_value(value: &mut D, pairs: &[(&str, &str)]) {
    if let Some(id) = value.as_str() {
        let renamed = lookup(id, pairs);
        if renamed != id {
            *value = renamed.into();
        }
    }
}

fn rename_keys(tag: &mut D, pairs: &[(&str, &str)]) {
    if let Some(fields) = tag.as_map_mut() {
        *fields = std::mem::take(fields)
            .into_iter()
            .map(|(id, value)| (lookup(&id, pairs).into(), value))
            .collect();
    }
}

pub(super) fn advancements(tag: &mut D) {
    rename_keys(tag, tables::ADVANCEMENTS);
}
pub(super) fn advancement_rename(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    rename_keys(tag, options.renames);
    Ok(())
}
pub(super) fn criteria(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    tag.update(
        options
            .choice
            .unwrap_or("minecraft:husbandry/complete_catalogue"),
        |advancement| {
            advancement.update("criteria", |criteria| {
                rename_keys(criteria, options.renames)
            })
        },
    );
    Ok(())
}
pub(super) fn biomes(tag: &mut D) {
    rename_value(tag, tables::BIOMES);
}
pub(super) fn cliffs(tag: &mut D) {
    rename_value(tag, tables::CLIFFS);
}
pub(super) fn dye(node: Node, tag: &mut D) {
    if node == Node::ItemName {
        rename_value(tag, tables::DYES);
    } else {
        rename_id(tag, tables::DYES);
    }
}

pub(super) fn custom_model(tag: &mut D) {
    tag.update("minecraft:custom_model_data", |value| {
        *value = D::compound([(
            "floats",
            D::List(vec![D::Float(value.as_f64().unwrap_or_default() as f32)]),
        )]);
    });
}

pub(super) fn component(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let field = options.field.ok_or(FixError::MissingOption("field"))?;
    let transform = options
        .component
        .ok_or(FixError::MissingOption("component"))?;
    if let Some(value) = tag.remove(field).and_then(transform) {
        tag.set(options.new_field.unwrap_or(field), value);
    }
    Ok(())
}

pub(super) fn clock(tag: &mut D) {
    let time = tag.long("DayTime", tag.long("Time", 0));
    tag.remove("DayTime");
    tag.set(
        "world_clocks",
        D::compound([(
            "minecraft:overworld",
            D::compound([("total_ticks", D::Long(time)), ("paused", false.into())]),
        )]),
    );
}

pub(super) fn looking_at(tag: &mut D) {
    if let Some(custom) = tag.get_mut("custom").and_then(D::as_map_mut) {
        for (old, new) in [
            (
                "minecraft:looking_at_block",
                "minecraft:looking_at_block_state",
            ),
            (
                "minecraft:looking_at_fluid",
                "minecraft:looking_at_fluid_state",
            ),
        ] {
            if let Some(value) = custom.remove(old) {
                custom.entry(new.into()).or_insert(value);
            }
        }
    }
}

pub(super) fn overlay(tag: &mut D) {
    if let Some(custom) = tag.get_mut("custom").and_then(D::as_map_mut) {
        for value in custom.values_mut() {
            if value.as_str() == Some("inF3") {
                *value = "inOverlay".into();
            }
        }
    }
}

pub(super) fn debug_rename(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    tag.update("custom", |custom| {
        custom.rename(
            options.field.unwrap_or("minecraft:post_effect"),
            options.new_field.unwrap_or("minecraft:post_effects"),
        )
    });
    Ok(())
}

pub(super) fn text_component(text: &str) -> D {
    use std::fmt::Write;
    let mut json = String::from("{\"text\":\"");
    for c in text.chars() {
        match c {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\n' => json.push_str("\\n"),
            '\r' => json.push_str("\\r"),
            '\t' => json.push_str("\\t"),
            '\u{8}' => json.push_str("\\b"),
            '\u{c}' => json.push_str("\\f"),
            '\u{0}'..='\u{1f}' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(json, "\\u{:04x}", u32::from(c));
            }
            _ => json.push(c),
        }
    }
    json.push_str("\"}");
    json.into()
}
