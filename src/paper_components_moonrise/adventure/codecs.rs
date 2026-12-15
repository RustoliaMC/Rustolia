use super::*;
use crate::chat::{ComponentSerialization, TranslationArg};
use crate::nbt::{Compound, Tag};
use serde_json::{Map, Value, json};

pub struct AdventureCodecs;

impl AdventureCodecs {
    pub fn to_json(component: &Component) -> Result<Value, AdventureError> {
        let (component, marker) = prepare_for_native_codec(component)?;
        let mut json = ComponentSerialization::to_json(&component)?;
        json_fields(&mut json, &mut |fields| {
            if let Some(Value::Object(event)) = fields.get_mut("click_event")
                && event.get("id").and_then(Value::as_str) == Some(&marker)
            {
                let path = event.shift_remove("payload").unwrap_or(Value::Null);
                *event =
                    Map::from_iter([("action".into(), json!("open_file")), ("path".into(), path)]);
            }
        });
        Ok(json)
    }

    pub fn from_json(json: &Value) -> Result<Component, AdventureError> {
        let marker = fresh_marker(|marker| contains_json_marker(json, marker));
        let mut json = json.clone();
        json_fields(&mut json, &mut |fields| {
            if let Some(Value::Object(event)) = fields.get_mut("click_event")
                && event.get("action").and_then(Value::as_str) == Some("open_file")
                && let Some(path @ Value::String(_)) = event.shift_remove("path")
            {
                *event = Map::from_iter([
                    ("action".into(), json!("custom")),
                    ("id".into(), json!(marker)),
                    ("payload".into(), path),
                ]);
            }
        });
        restore_open_file(ComponentSerialization::from_json(&json)?, &marker)
    }

    pub fn to_nbt(component: &Component) -> Result<Tag, AdventureError> {
        let (component, marker) = prepare_for_native_codec(component)?;
        let mut tag = ComponentSerialization::to_nbt(&component)?;
        nbt_fields(&mut tag, &mut |fields| {
            if let Some(Tag::Compound(event)) = fields.get_mut("click_event")
                && nbt_string_is(event.get("id"), &marker)
            {
                let path = event.remove("payload");
                *event = Compound::new();
                event.insert("action", Tag::String("open_file".into()));
                if let Some(path) = path {
                    event.insert("path", path);
                }
            }
        });
        Ok(tag)
    }

    pub fn from_nbt(tag: &Tag) -> Result<Component, AdventureError> {
        let marker = fresh_marker(|marker| contains_nbt_marker(tag, marker));
        let mut tag = tag.clone();
        nbt_fields(&mut tag, &mut |fields| {
            if let Some(Tag::Compound(event)) = fields.get_mut("click_event")
                && nbt_string_is(event.get("action"), "open_file")
                && let Some(Tag::String(path)) = event.remove("path")
            {
                *event = Compound::new();
                event.insert("action", Tag::String("custom".into()));
                event.insert("id", Tag::String(marker.as_str().into()));
                event.insert("payload", Tag::String(path));
            }
        });
        restore_open_file(ComponentSerialization::from_nbt(&tag)?, &marker)
    }

    pub fn style_to_json(style: &Style) -> Result<Map<String, Value>, AdventureError> {
        let mut component = Component::empty();
        component.style = style.clone();
        match Self::to_json(&component)? {
            Value::Object(mut fields) => {
                fields.shift_remove("text");
                fields.shift_remove("type");
                Ok(fields)
            }
            _ => Ok(Map::new()),
        }
    }

    pub fn style_from_json(mut style: Map<String, Value>) -> Result<Style, AdventureError> {
        style.insert("text".into(), Value::String(String::new()));
        Ok(Self::from_json(&Value::Object(style))?.style)
    }

    pub fn write_network(component: &Component) -> Result<Vec<u8>, AdventureError> {
        crate::nbt::write_network(&Self::to_nbt(component)?)
            .map_err(|error| AdventureError(error.to_string()))
    }

    pub fn read_network(
        input: &mut &[u8],
        limits: crate::nbt::Limits,
    ) -> Result<Component, AdventureError> {
        let (tag, count) = crate::nbt::read_network_prefix(input, limits)
            .map_err(|error| AdventureError(error.to_string()))?;
        let component = Self::from_nbt(&tag)?;
        *input = &input[count..];
        Ok(component)
    }
}

// The native codec excludes open_file. Use an unused custom action key
// during conversion, and restore the Adventure-only action before returning.
fn fresh_marker(mut is_used: impl FnMut(&str) -> bool) -> String {
    for index in 0u64.. {
        let marker = format!("paper:open_file/{index}");
        if !is_used(&marker) {
            return marker;
        }
    }
    unreachable!("a component cannot contain every marker")
}

fn prepare_for_native_codec(component: &Component) -> Result<(Component, String), AdventureError> {
    let mut component = component.clone();
    let mut custom_keys = std::collections::HashSet::new();
    walk(
        &mut component,
        &mut |part| {
            if let Some(ClickEvent::Custom { id, .. }) = &part.style.click_event {
                custom_keys.insert(id.clone());
            }
        },
        0,
    )?;
    let marker = fresh_marker(|marker| custom_keys.contains(marker));
    walk(
        &mut component,
        &mut |part| match &mut part.style.click_event {
            Some(ClickEvent::OpenUrl(url)) if !url.contains("://") => {
                *url = format!("https://{url}")
            }
            Some(ClickEvent::OpenFile(path)) => {
                part.style.click_event = Some(ClickEvent::Custom {
                    id: marker.clone(),
                    payload: Some(Tag::String(path.as_str().into())),
                });
            }
            _ => {}
        },
        0,
    )?;
    Ok((component, marker))
}

fn restore_open_file(mut component: Component, marker: &str) -> Result<Component, AdventureError> {
    walk(
        &mut component,
        &mut |part| {
            if let Some(ClickEvent::Custom {
                id,
                payload: Some(Tag::String(path)),
            }) = &part.style.click_event
                && id == marker
            {
                part.style.click_event = Some(ClickEvent::OpenFile(path.to_string_lossy()));
            }
        },
        0,
    )?;
    Ok(component)
}

fn contains_json_marker(value: &Value, marker: &str) -> bool {
    match value {
        Value::String(text) => text == marker,
        Value::Array(list) => list.iter().any(|entry| contains_json_marker(entry, marker)),
        Value::Object(map) => map
            .values()
            .any(|entry| contains_json_marker(entry, marker)),
        _ => false,
    }
}

fn contains_nbt_marker(tag: &Tag, marker: &str) -> bool {
    match tag {
        Tag::String(text) => text == &marker,
        Tag::List(list) => list.iter().any(|entry| contains_nbt_marker(entry, marker)),
        Tag::Compound(map) => map
            .iter()
            .any(|(_, entry)| contains_nbt_marker(entry, marker)),
        _ => false,
    }
}

fn nbt_string_is(tag: Option<&Tag>, expected: &str) -> bool {
    matches!(tag, Some(Tag::String(value)) if value == &expected)
}

fn json_fields(value: &mut Value, visit: &mut impl FnMut(&mut Map<String, Value>)) {
    match value {
        Value::Array(components) => {
            for component in components {
                json_fields(component, visit);
            }
        }
        Value::Object(fields) => {
            visit(fields);
            for key in ["with", "separator", "fallback"] {
                if let Some(child) = fields.get_mut(key) {
                    json_fields(child, visit);
                }
            }
            if let Some(Value::Object(hover)) = fields.get_mut("hover_event") {
                let key = match hover.get("action").and_then(Value::as_str) {
                    Some("show_text") => Some("value"),
                    Some("show_entity") => Some("name"),
                    _ => None,
                };
                if let Some(child) = key.and_then(|key| hover.get_mut(key)) {
                    json_fields(child, visit);
                }
            }
            if let Some(extra) = fields.get_mut("extra") {
                json_fields(extra, visit);
            }
        }
        _ => {}
    }
}

fn nbt_fields(tag: &mut Tag, visit: &mut impl FnMut(&mut Compound)) {
    match tag {
        Tag::List(components) => {
            for component in components {
                nbt_fields(component, visit);
            }
        }
        Tag::Compound(fields) => {
            visit(fields);
            for key in ["extra", "with", "separator", "fallback", ""] {
                if let Some(child) = fields.get_mut(key) {
                    nbt_fields(child, visit);
                }
            }
            if let Some(Tag::Compound(hover)) = fields.get_mut("hover_event") {
                let key = if nbt_string_is(hover.get("action"), "show_text") {
                    "value"
                } else if nbt_string_is(hover.get("action"), "show_entity") {
                    "name"
                } else {
                    return;
                };
                if let Some(child) = hover.get_mut(key) {
                    nbt_fields(child, visit);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn walk(
    component: &mut Component,
    visit: &mut impl FnMut(&mut Component),
    depth: usize,
) -> Result<(), AdventureError> {
    if depth > crate::nbt::MAX_DEPTH {
        return Err(AdventureError("component exceeds its nesting limit".into()));
    }
    visit(component);
    match &mut component.contents {
        ComponentContents::Translatable(text) => {
            for arg in &mut text.args {
                if let TranslationArg::Component(component) = arg {
                    walk(component, visit, depth + 1)?;
                }
            }
        }
        ComponentContents::Object(object) => {
            if let Some(component) = &mut object.fallback {
                walk(component, visit, depth + 1)?;
            }
        }
        ComponentContents::Selector(selector) => {
            if let Some(component) = &mut selector.separator {
                walk(component, visit, depth + 1)?;
            }
        }
        ComponentContents::Nbt(nbt) => {
            if let Some(component) = &mut nbt.separator {
                walk(component, visit, depth + 1)?;
            }
        }
        _ => {}
    }
    match component.style.hover_event.as_deref_mut() {
        Some(HoverEvent::ShowText(text)) => walk(text, visit, depth + 1)?,
        Some(HoverEvent::ShowEntity(entity)) => {
            if let Some(name) = &mut entity.name {
                walk(name, visit, depth + 1)?;
            }
        }
        _ => {}
    }
    for child in &mut component.siblings {
        walk(child, visit, depth + 1)?;
    }
    Ok(())
}

pub struct GsonComponentSerializer;

impl GsonComponentSerializer {
    pub fn serialize(component: &Component) -> Result<String, AdventureError> {
        Self::serialize_with_rgb(component, true)
    }

    pub fn serialize_legacy(component: &Component) -> Result<String, AdventureError> {
        Self::serialize_with_rgb(component, false)
    }

    fn serialize_with_rgb(component: &Component, emit_rgb: bool) -> Result<String, AdventureError> {
        let mut value = AdventureCodecs::to_json(component)?;
        let mut original = component.clone();
        let mut custom_payloads = std::collections::VecDeque::new();
        walk(
            &mut original,
            &mut |part| {
                if let Some(ClickEvent::Custom { payload, .. }) = &part.style.click_event {
                    custom_payloads.push_back(payload.clone());
                }
            },
            0,
        )?;
        let mut error = None;
        json_fields(&mut value, &mut |fields| {
            if let Some(Value::Object(event)) = fields.get_mut("click_event")
                && event.get("action").and_then(Value::as_str) == Some("custom")
                && let Some(Some(payload)) = custom_payloads.pop_front()
            {
                match NbtCodec::encode(&payload) {
                    Ok(payload) => {
                        event.insert("payload".into(), json!(payload));
                    }
                    Err(cause) => error = Some(cause),
                }
            }
        });
        if let Some(error) = error {
            return Err(error);
        }
        groom_json(&mut value, emit_rgb);
        Ok(gson_string(&value))
    }

    pub fn deserialize(input: &str) -> Result<Component, AdventureError> {
        let mut json = serde_json::from_str(input)?;
        normalize_json(&mut json)?;
        let mut component = AdventureCodecs::from_json(&json)?;
        let mut error = None;
        walk(
            &mut component,
            &mut |part| {
                if let Some(ClickEvent::Custom {
                    payload: Some(payload),
                    ..
                }) = &mut part.style.click_event
                    && let Tag::String(snbt) = payload
                {
                    match NbtCodec::decode(&snbt.to_string_lossy()) {
                        Ok(decoded) => *payload = decoded,
                        Err(cause) => error = Some(cause),
                    }
                }
            },
            0,
        )?;
        if let Some(error) = error {
            Err(error)
        } else {
            Ok(component)
        }
    }
}

fn groom_json(value: &mut Value, emit_rgb: bool) {
    match value {
        Value::Array(list) => {
            for item in list {
                groom_json(item, emit_rgb);
            }
        }
        Value::Object(map) => {
            map.shift_remove("type");
            if let Some(Value::Object(event)) = map.get_mut("click_event")
                && let Some("open_file" | "show_dialog") =
                    event.get("action").and_then(Value::as_str)
            {
                event.retain(|key, _| key == "action");
            }
            if !emit_rgb
                && let Some(Value::String(color)) = map.get_mut("color")
                && color.starts_with('#')
                && let Ok(parsed) = color.parse::<TextColor>()
            {
                *color = super::legacy::nearest_color(parsed).1.to_string();
            }
            for key in ["extra", "with", "separator", "fallback"] {
                if let Some(child) = map.get_mut(key) {
                    groom_json(child, emit_rgb);
                }
            }
            if let Some(Value::Object(hover)) = map.get_mut("hover_event") {
                match hover.get("action").and_then(Value::as_str) {
                    Some("show_text") => {
                        if let Some(text) = hover.get_mut("value") {
                            groom_json(text, emit_rgb);
                        }
                    }
                    Some("show_entity") => {
                        if let Some(text) = hover.get_mut("name") {
                            groom_json(text, emit_rgb);
                        }
                    }
                    Some("show_item") => {
                        hover.entry("count").or_insert(json!(1));
                    }
                    _ => {}
                }
            }
            let mut ordered = Map::new();
            for key in [
                "bold",
                "italic",
                "underlined",
                "strikethrough",
                "obfuscated",
                "color",
                "shadow_color",
                "insertion",
                "click_event",
                "hover_event",
                "font",
                "extra",
            ] {
                if let Some(value) = map.shift_remove(key) {
                    ordered.insert(key.into(), value);
                }
            }
            ordered.append(map);
            *map = ordered;
        }
        _ => {}
    }
}

fn gson_string(value: &Value) -> String {
    let mut text = value.to_string();
    for (from, to) in [('\u{2028}', "\\u2028"), ('\u{2029}', "\\u2029")] {
        text = text.replace(from, to);
    }
    text
}

fn normalize_json(value: &mut Value) -> Result<(), AdventureError> {
    if value.is_boolean() || value.is_number() {
        *value = Value::String(value.to_string());
        return Ok(());
    }
    match value {
        Value::Array(list) => {
            for item in list {
                normalize_json(item)?;
            }
        }
        Value::Object(map) => {
            for key in ["extra", "with", "separator", "fallback"] {
                if let Some(child) = map.get_mut(key) {
                    if key == "with" {
                        if let Value::Array(arguments) = child {
                            for argument in arguments
                                .iter_mut()
                                .filter(|arg| arg.is_object() || arg.is_array())
                            {
                                normalize_json(argument)?;
                            }
                        }
                    } else {
                        normalize_json(child)?;
                    }
                }
            }
            if let Some(mut click) = map.shift_remove("clickEvent") {
                if let Some(event) = click.as_object_mut() {
                    let action = event
                        .get("action")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let argument = match action {
                        "open_url" => "url",
                        "open_file" => "path",
                        "run_command" | "suggest_command" => "command",
                        "change_page" => "page",
                        _ => "value",
                    };
                    if argument != "value"
                        && let Some(mut value) = event.shift_remove("value")
                    {
                        if argument == "page"
                            && let Some(page) =
                                value.as_str().and_then(|value| value.parse::<i32>().ok())
                        {
                            value = json!(page);
                        }
                        event.insert(argument.into(), value);
                    }
                }
                map.entry("click_event").or_insert(click);
            }
            if let Some(hover) = map.shift_remove("hoverEvent") {
                map.entry("hover_event").or_insert(hover);
            }
            if let Some(Value::Object(hover)) = map.get_mut("hover_event") {
                normalize_hover(hover)?;
            }
            if map
                .get("click_event")
                .and_then(|event| event.get("action"))
                .and_then(Value::as_str)
                .is_some_and(|action| matches!(action, "open_file" | "show_dialog"))
            {
                map.shift_remove("click_event");
            }
            if let Some(Value::Object(event)) = map.get_mut("click_event")
                && event.get("action").and_then(Value::as_str) == Some("open_url")
                && let Some(Value::String(url)) = event.get_mut("url")
                && !url.contains("://")
            {
                *url = format!("https://{url}");
            }
        }
        _ => {}
    }
    Ok(())
}

fn normalize_hover(hover: &mut Map<String, Value>) -> Result<(), AdventureError> {
    let action = hover
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let contents = hover.shift_remove("contents");
    match action.as_str() {
        "show_text" => {
            if let Some(text) = contents {
                hover.entry("value").or_insert(text);
            }
            if let Some(text) = hover.get_mut("value") {
                normalize_json(text)?;
            }
        }
        "show_item" | "show_entity" => {
            if let Some(Value::Object(contents)) = contents {
                hover.extend(contents);
            } else if let Some(legacy) = hover.shift_remove("value") {
                let mut legacy = legacy;
                normalize_json(&mut legacy)?;
                let text =
                    PlainTextComponentSerializer::serialize(&AdventureCodecs::from_json(&legacy)?)?;
                let decoded = if action == "show_item" {
                    NbtLegacyHoverEventSerializer::deserialize_item(&text)?
                } else {
                    NbtLegacyHoverEventSerializer::deserialize_entity(&text)?
                };
                if let Value::Object(event) = AdventureCodecs::style_to_json(&Style {
                    hover_event: Some(Box::new(decoded)),
                    ..Style::EMPTY
                })?
                .remove("hover_event")
                .unwrap_or(Value::Null)
                {
                    hover.extend(event);
                }
            }
            if action == "show_entity" {
                if let Some(entity_type) = hover.shift_remove("type")
                    && let Some(uuid) = hover.insert("id".into(), entity_type)
                {
                    hover.entry("uuid").or_insert(uuid);
                }
                if let Some(name) = hover.get_mut("name") {
                    normalize_json(name)?;
                }
            } else if let Some(Value::String(data)) = hover.shift_remove("tag") {
                let Tag::Compound(tag) = NbtCodec::decode(&data)? else {
                    return Err(AdventureError(
                        "legacy item hover tag must be a compound".into(),
                    ));
                };
                let values = hover
                    .entry("components")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(fields) = values {
                    fields
                        .entry("minecraft:custom_data")
                        .or_insert(tag_as_json(&Tag::Compound(tag)));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub struct NbtLegacyHoverEventSerializer;

impl NbtLegacyHoverEventSerializer {
    pub fn deserialize_item(input: &str) -> Result<HoverEvent, AdventureError> {
        let Tag::Compound(tag) = NbtCodec::decode(input)? else {
            return Err(AdventureError("expected a legacy item compound".into()));
        };
        let id = required_string(&tag, "id")?;
        let count = match tag.get("Count") {
            Some(Tag::Byte(count)) => i32::from(*count),
            Some(Tag::Int(count)) => i32::from(*count as i8),
            _ => 1,
        };
        let mut components = Compound::new();
        if let Some(Tag::Compound(tag)) = tag
            .get("tag")
            .filter(|tag| matches!(tag, Tag::Compound(map) if !map.is_empty()))
        {
            components.insert("minecraft:custom_data", Tag::Compound(tag.clone()));
        }
        Ok(HoverEvent::ShowItem(ItemTooltip {
            id,
            count,
            components,
        }))
    }

    pub fn serialize_item(item: &ItemTooltip) -> Result<String, AdventureError> {
        let mut tag = Compound::new();
        tag.insert("id", Tag::String(item.id.as_str().into()));
        tag.insert("Count", Tag::Byte(item.count as i8));
        if let Some(Tag::Compound(data)) = item.components.get("minecraft:custom_data") {
            tag.insert("tag", Tag::Compound(data.clone()));
        }
        NbtCodec::encode(&Tag::Compound(tag))
    }

    pub fn deserialize_entity(input: &str) -> Result<HoverEvent, AdventureError> {
        let Tag::Compound(tag) = NbtCodec::decode(input)? else {
            return Err(AdventureError("expected a legacy entity compound".into()));
        };
        let id = required_string(&tag, "type")?;
        let uuid = required_string(&tag, "id")?;
        let words = super::super::components::profile_uuid(&uuid)
            .ok_or_else(|| AdventureError("invalid entity UUID".into()))?;
        let mut uuid = [0u8; 16];
        for (chunk, word) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        let name = tag
            .get("name")
            .map(|_| required_string(&tag, "name"))
            .transpose()?
            .map(|name| GsonComponentSerializer::deserialize(&name))
            .transpose()?;
        Ok(HoverEvent::ShowEntity(EntityTooltipInfo { id, uuid, name }))
    }

    pub fn serialize_entity(entity: &EntityTooltipInfo) -> Result<String, AdventureError> {
        let mut tag = Compound::new();
        let uuid = u128::from_be_bytes(entity.uuid);
        let uuid = format!("{uuid:032x}");
        let uuid = format!(
            "{}-{}-{}-{}-{}",
            &uuid[..8],
            &uuid[8..12],
            &uuid[12..16],
            &uuid[16..20],
            &uuid[20..]
        );
        tag.insert("id", Tag::String(uuid.into()));
        tag.insert("type", Tag::String(entity.id.as_str().into()));
        if let Some(name) = &entity.name {
            tag.insert(
                "name",
                Tag::String(GsonComponentSerializer::serialize(name)?.into()),
            );
        }
        NbtCodec::encode(&Tag::Compound(tag))
    }
}

fn required_string(tag: &Compound, key: &str) -> Result<String, AdventureError> {
    match tag.get(key) {
        Some(Tag::String(text)) => Ok(text.to_string_lossy()),
        _ => Err(AdventureError(format!("missing string field {key}"))),
    }
}

pub fn tag_as_json(tag: &Tag) -> Value {
    match tag {
        Tag::End => Value::Null,
        Tag::Byte(n) => json!(n),
        Tag::Short(n) => json!(n),
        Tag::Int(n) => json!(n),
        Tag::Long(n) => json!(n),
        Tag::Float(bits) => json!(f32::from_bits(*bits)),
        Tag::Double(bits) => json!(f64::from_bits(*bits)),
        Tag::String(s) => json!(s.to_string_lossy()),
        Tag::ByteArray(values) => Value::Array(values.iter().map(|&n| json!(n as i8)).collect()),
        Tag::IntArray(values) => json!(values),
        Tag::LongArray(values) => json!(values),
        Tag::List(values) => Value::Array(values.iter().map(tag_as_json).collect()),
        Tag::Compound(compound) => Value::Object(
            compound
                .iter()
                .map(|(name, value)| (name.to_string_lossy(), tag_as_json(value)))
                .collect(),
        ),
    }
}
