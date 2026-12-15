use super::Dynamic as D;
use serde_json::Value as Json;

fn json(input: &str) -> Option<Json> {
    serde_json::from_str(input).ok().or_else(|| {
        let mut reader = LenientJson(input.strip_prefix(")]}'\n").unwrap_or(input));
        let value = reader.value(0)?;
        reader.space()?;
        reader.0.is_empty().then_some(value)
    })
}

struct LenientJson<'a>(&'a str);

impl LenientJson<'_> {
    fn space(&mut self) -> Option<()> {
        loop {
            self.0 = self.0.trim_start();
            if let Some(rest) = self.0.strip_prefix("/*") {
                self.0 = rest.split_once("*/")?.1;
            } else if let Some(rest) = self
                .0
                .strip_prefix("//")
                .or_else(|| self.0.strip_prefix('#'))
            {
                self.0 = rest.find(['\r', '\n']).map_or("", |i| &rest[i..]);
            } else {
                return Some(());
            }
        }
    }

    fn eat(&mut self, c: char) -> bool {
        if let Some(rest) = self.0.strip_prefix(c) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn bare(&mut self) -> Option<&str> {
        let end = self
            .0
            .find(|c: char| c.is_whitespace() || "{}[]:,;=/\\#".contains(c))
            .unwrap_or(self.0.len());
        let (word, rest) = self.0.split_at(end);
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }

    fn quoted(&mut self) -> Option<String> {
        let quote = self.0.chars().next()?;
        self.eat(quote);
        let mut escaped = false;
        let mut raw = String::from("\"");
        for (offset, c) in self.0.char_indices() {
            if escaped {
                if c == '\'' {
                    raw.push('\'');
                } else if c == '\n' {
                    raw.push_str("\\n");
                } else {
                    raw.push('\\');
                    raw.push(c);
                }
                escaped = false;
            } else if c == quote {
                self.0 = &self.0[offset + c.len_utf8()..];
                raw.push('"');
                return serde_json::from_str(&raw).ok();
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                raw.push_str("\\\"");
            } else if c.is_control() {
                use std::fmt::Write;
                write!(raw, "\\u{:04x}", u32::from(c)).ok()?;
            } else {
                raw.push(c);
            }
        }
        None
    }

    fn value(&mut self, depth: u8) -> Option<Json> {
        if depth >= 128 {
            return None;
        }
        self.space()?;
        if self.eat('{') {
            let mut entries = serde_json::Map::new();
            self.space()?;
            if self.eat('}') {
                return Some(Json::Object(entries));
            }
            loop {
                let key = if self.0.starts_with(['"', '\'']) {
                    self.quoted()?
                } else {
                    self.bare()?.into()
                };
                self.space()?;
                if self.eat('=') {
                    self.eat('>');
                } else if !self.eat(':') {
                    return None;
                }
                entries.insert(key, self.value(depth + 1)?);
                self.space()?;
                if self.eat('}') {
                    return Some(Json::Object(entries));
                }
                if !self.eat(',') && !self.eat(';') {
                    return None;
                }
                self.space()?;
            }
        }
        if self.eat('[') {
            let mut entries = Vec::new();
            self.space()?;
            if self.eat(']') {
                return Some(Json::Array(entries));
            }
            loop {
                self.space()?;
                if self.0.starts_with([',', ';', ']']) {
                    entries.push(Json::Null);
                } else {
                    entries.push(self.value(depth + 1)?);
                }
                self.space()?;
                if self.eat(']') {
                    return Some(Json::Array(entries));
                }
                if !self.eat(',') && !self.eat(';') {
                    return None;
                }
            }
        }
        if self.0.starts_with(['"', '\'']) {
            return self.quoted().map(Json::String);
        }
        let word = self.bare()?;
        Some(if word.eq_ignore_ascii_case("null") {
            Json::Null
        } else if word.eq_ignore_ascii_case("true") {
            Json::Bool(true)
        } else if word.eq_ignore_ascii_case("false") {
            Json::Bool(false)
        } else {
            serde_json::from_str(word).unwrap_or_else(|_| Json::String(word.into()))
        })
    }
}

fn stable_json(mut value: Json) -> String {
    fn sort(value: &mut Json) {
        match value {
            Json::Object(map) => {
                let mut entries: Vec<_> = std::mem::take(map).into_iter().collect();
                entries.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
                for (key, mut child) in entries {
                    sort(&mut child);
                    map.insert(key, child);
                }
            }
            Json::Array(list) => list.iter_mut().for_each(sort),
            _ => {}
        }
    }
    sort(&mut value);
    value
        .to_string()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn component(field: &str, value: &str) -> D {
    let mut object = serde_json::Map::new();
    object.insert(field.into(), Json::String(value.into()));
    stable_json(Json::Object(object)).into()
}

fn lenient_component(tag: &mut D) {
    let Some(text) = tag.as_str() else { return };
    *tag = match text {
        "" | "null" => component("text", ""),
        _ => {
            let delimited = [('"', '"'), ('{', '}'), ('[', ']')]
                .iter()
                .any(|&(first, last)| text.starts_with(first) && text.ends_with(last));
            match delimited.then(|| json(text)).flatten() {
                Some(Json::String(text)) => component("text", &text),
                Some(value) => stable_json(value).into(),
                None => component("text", text),
            }
        }
    };
}

pub(super) fn sign_strict(tag: &mut D) {
    if tag.string("id") == "Sign" {
        for line in ["Text1", "Text2", "Text3", "Text4"] {
            tag.update(line, lenient_component);
        }
    }
}

pub(super) fn book_strict(tag: &mut D) {
    if tag.id_is("minecraft:written_book") {
        tag.update("tag", |data| {
            data.update("pages", |pages| pages.each(lenient_component))
        });
    }
}

pub(super) fn scoreboard_name(tag: &mut D) {
    tag.update("DisplayName", |name| {
        if let Some(text) = name.as_str() {
            *name = component("text", text);
        }
    });
}

fn rename_ominous(v: &mut D) {
    v.edit_string(|s| {
        s.replace(
            "\"translate\":\"block.minecraft.illager_banner\"",
            "\"translate\":\"block.minecraft.ominous_banner\"",
        )
    });
}

pub(super) fn banner_block(tag: &mut D) {
    if tag.id_is("minecraft:banner") {
        tag.update("CustomName", rename_ominous);
    }
}

pub(super) fn banner_item(tag: &mut D) {
    if tag.id_is("minecraft:white_banner") {
        tag.update("tag", |data| {
            data.update("display", |display| display.update("Name", rename_ominous))
        });
    }
}

pub(super) fn banner_rarity(tag: &mut D, expected: &str) {
    if !tag.id_is(expected) {
        return;
    }
    tag.update("components", |data| {
        let ominous = data
            .get("minecraft:item_name")
            .and_then(D::as_str)
            .and_then(json)
            .and_then(|c| c.get("translate").cloned())
            .and_then(|v| v.as_str().map(str::to_owned))
            .as_deref()
            == Some("block.minecraft.ominous_banner");
        if ominous {
            data.set(
                "minecraft:item_name",
                component("translate", "block.minecraft.ominous_banner"),
            );
            data.set("minecraft:rarity", "uncommon".into());
        }
    });
}

pub(super) fn buried_map(tag: &mut D) {
    if tag.id_is("minecraft:map") {
        tag.update("components", |data| {
            data.update("minecraft:item_name", |name| {
                if name.as_map().is_some_and(|m| m.len() == 1)
                    && name.string("translate") == "filled_map.buried_treasure"
                {
                    name.set("translate", "item.minecraft.buried_treasure_map".into());
                }
            })
        });
    }
}

pub(super) fn unflatten(tag: &mut D) {
    if let Some(value) = tag.as_str().and_then(json).and_then(json_to_nbt) {
        *tag = value;
    }
}

fn json_to_nbt(value: Json) -> Option<D> {
    Some(match value {
        Json::Null => return None,
        Json::Bool(b) => b.into(),
        Json::String(s) => s.into(),
        Json::Number(n) => {
            if let Some(n) = n.as_i64().or_else(|| {
                n.as_f64()
                    .filter(|v| {
                        v.fract() == 0.0 && *v >= i64::MIN as f64 && *v < -(i64::MIN as f64)
                    })
                    .map(|v| v as i64)
            }) {
                if let Ok(n) = i8::try_from(n) {
                    D::Byte(n)
                } else if let Ok(n) = i16::try_from(n) {
                    D::Short(n)
                } else if let Ok(n) = i32::try_from(n) {
                    D::Int(n)
                } else {
                    D::Long(n)
                }
            } else {
                let v = n.as_f64()?;
                if f64::from(v as f32) == v {
                    D::Float(v as f32)
                } else {
                    D::Double(v)
                }
            }
        }
        Json::Array(list) => D::List(list.into_iter().filter_map(json_to_nbt).collect()),
        Json::Object(map) => D::Compound(
            map.into_iter()
                .filter_map(|(key, v)| Some((key, json_to_nbt(v)?)))
                .collect(),
        ),
    })
}

pub(super) fn flags(tag: &mut D) {
    visit_components(tag, false, |value| {
        for key in [
            "bold",
            "italic",
            "underlined",
            "strikethrough",
            "obfuscated",
        ] {
            value.update(key, |flag| {
                if let Some(s) = flag.as_str() {
                    *flag = s.eq_ignore_ascii_case("true").into();
                }
            });
        }
    });
}

pub(super) fn events(tag: &mut D) {
    visit_components(tag, true, |value| {
        value.rename_with("hoverEvent", "hover_event", hover);
        if let Some(mut old) = value.remove("clickEvent")
            && click(&mut old)
        {
            value.set("click_event", old);
        }
    });
}

fn visit_components(tag: &mut D, renamed: bool, update: impl Fn(&mut D)) {
    let mut pending = vec![tag];
    while let Some(next) = pending.pop() {
        update(next);
        match next {
            D::List(list) => pending.extend(list),
            D::Compound(map) => {
                for (key, value) in map {
                    match key.as_str() {
                        "extra" | "separator" => pending.push(value),
                        // Nested hover components were explicitly represented in the old schema.
                        "hoverEvent" if !renamed => match value.string("action") {
                            "show_text" => {
                                if let Some(v) = value.get_mut("contents") {
                                    pending.push(v);
                                }
                            }
                            "show_entity" => {
                                if let Some(v) = value.get_mut("name") {
                                    pending.push(v);
                                }
                            }
                            _ => {}
                        },
                        "hover_event" if renamed => {
                            let field = match value.string("action") {
                                "show_text" => "value",
                                "show_entity" => "name",
                                _ => continue,
                            };
                            if let Some(v) = value.get_mut(field) {
                                pending.push(v);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn hover(event: &mut D) {
    match event.string("action") {
        "show_text" => event.rename("contents", "value"),
        "show_item" | "show_entity" => {
            let is_item = event.string("action") == "show_item";
            if let Some(D::Compound(mut contents)) = event.remove("contents") {
                let fields = if is_item {
                    ["id", "count", "components"]
                } else {
                    ["id", "type", "name"]
                };
                for field in fields {
                    if let Some(value) = contents.remove(field) {
                        event.set(field, value);
                    }
                }
            }
            if !is_item {
                event.rename_fields(&[("id", "uuid"), ("type", "id")]);
            }
        }
        _ => {}
    }
}

fn click(event: &mut D) -> bool {
    let value = event.string("value");
    match event.string("action") {
        "open_url" => {
            if !http_uri(value) {
                return false;
            }
            event.rename("value", "url");
        }
        "open_file" => event.rename("value", "path"),
        "run_command" | "suggest_command" => {
            if value
                .chars()
                .any(|c| c < ' ' || matches!(c, '\u{a7}' | '\u{7f}'))
            {
                return false;
            }
            event.rename("value", "command");
        }
        "change_page" => {
            let Some(page) = event
                .get("value")
                .and_then(|v| v.as_i32().or_else(|| v.as_str()?.parse().ok()))
            else {
                return false;
            };
            event.remove("value");
            event.set("page", D::Int(page.max(1)));
        }
        _ => {}
    }
    true
}

fn http_uri(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once(':') else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.is_empty()
    {
        return false;
    }
    if rest
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "<>\"{}|\\^`".contains(c))
    {
        return false;
    }
    let (location, _) = rest.split_once('#').unwrap_or((rest, ""));
    if rest.matches('#').count() > 1 {
        return false;
    }
    if let Some(authority_and_path) = location.strip_prefix("//") {
        if authority_and_path.is_empty() && !rest.contains('#') {
            return false;
        }
        let authority = authority_and_path
            .split(['/', '?'])
            .next()
            .unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        if host.contains(['[', ']']) {
            let Some((ip, port)) = host.strip_prefix('[').and_then(|h| h.split_once(']')) else {
                return false;
            };
            let address = ip.split_once('%').map_or(ip, |(addr, _)| addr);
            if address.parse::<std::net::Ipv6Addr>().is_err()
                || !port.is_empty()
                    && !port
                        .strip_prefix(':')
                        .is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))
            {
                return false;
            }
        }
    }
    rest.bytes().enumerate().all(|(i, c)| {
        c != b'%'
            || rest
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

pub(super) fn swing(tag: &mut D) {
    if let Some(value) = tag.remove("minecraft:swing_animation") {
        tag.set("minecraft:attack_animation", value.clone());
        tag.set("minecraft:interact_animation", value);
    }
}

pub(super) fn tooltip(tag: &mut D) {
    let mut hidden = Vec::new();
    for key in ["minecraft:can_place_on", "minecraft:can_break"] {
        tag.update(key, |value| {
            if let Some(predicates) = value.remove("predicates") {
                if !value.boolean("show_in_tooltip", true) {
                    hidden.push(key);
                }
                *value = predicates;
            }
        });
    }
    for (key, field) in [
        ("minecraft:trim", ""),
        ("minecraft:unbreakable", ""),
        ("minecraft:dyed_color", "rgb"),
        ("minecraft:attribute_modifiers", "modifiers"),
        ("minecraft:enchantments", "levels"),
        ("minecraft:stored_enchantments", "levels"),
        ("minecraft:jukebox_playable", "song"),
    ] {
        tag.update(key, |value| {
            if !value.boolean("show_in_tooltip", true) {
                hidden.push(key);
            }
            value.remove("show_in_tooltip");
            if !field.is_empty()
                && let Some(inner) = value.remove(field)
            {
                *value = inner;
            }
        });
    }
    let hide = tag.remove("minecraft:hide_tooltip").is_some();
    if tag.remove("minecraft:hide_additional_tooltip").is_some() {
        for key in [
            "minecraft:banner_patterns",
            "minecraft:bees",
            "minecraft:block_entity_data",
            "minecraft:block_state",
            "minecraft:bundle_contents",
            "minecraft:charged_projectiles",
            "minecraft:container",
            "minecraft:container_loot",
            "minecraft:firework_explosion",
            "minecraft:fireworks",
            "minecraft:instrument",
            "minecraft:map_id",
            "minecraft:painting/variant",
            "minecraft:pot_decorations",
            "minecraft:potion_contents",
            "minecraft:tropical_fish/pattern",
            "minecraft:written_book_content",
        ] {
            if tag.get(key).is_some() {
                hidden.push(key);
            }
        }
    }
    if hide || !hidden.is_empty() {
        // Preserve the order emitted by the Java HashSet in this fix.
        let mut buckets = 16;
        while hidden.len() > buckets * 3 / 4 {
            buckets *= 2;
        }
        hidden.sort_by_key(|key| {
            let hash = key.bytes().fold(0u32, |hash, b| {
                hash.wrapping_mul(31).wrapping_add(u32::from(b))
            });
            ((hash ^ (hash >> 16)) as usize) & (buckets - 1)
        });
        tag.set(
            "minecraft:tooltip_display",
            D::compound([
                ("hide_tooltip", hide.into()),
                (
                    "hidden_components",
                    D::List(hidden.into_iter().map(D::from).collect()),
                ),
            ]),
        );
    }
}
