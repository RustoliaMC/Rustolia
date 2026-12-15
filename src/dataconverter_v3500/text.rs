use super::*;
use DataTypeId::*;

pub(super) const EMPTY: &str = r#"{"text":""}"#;

pub(super) fn register(r: &mut VersionRegistry) {
    register!(r, 4290 {
        0 Converter TextComponent => decode;
        1 Walker TextComponent => |v, c| walk(v, c, false);
    });
    register!(r, 4291 {
        0 Converter TextComponent => on_map!(d, {
            for key in ["bold", "italic", "underlined", "strikethrough", "obfuscated", "interpret"] {
                if let Some(s) = d.get(key).and_then(NbtValue::as_str) { d.set(key, s.eq_ignore_ascii_case("true")); }
            }
        });
    });
    register!(r, 4292 {
        0 Converter TextComponent => on_map!(d, { events(d); });
        0 Walker TextComponent => |v, c| walk(v, c, true);
    });
}

pub(super) fn translation(raw: &str) -> Option<String> {
    let parsed = parse::json(raw)?;
    let v = parsed.as_map()?.get("translate")?;
    v.as_str().map(str::to_owned).or_else(|| numeric_string(v))
}

pub(super) fn translatable(key: &str) -> String {
    let mut json = String::from(r#"{"translate":""#);
    for c in key.chars() {
        match c {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\n' => json.push_str("\\n"),
            '\r' => json.push_str("\\r"),
            '\t' => json.push_str("\\t"),
            c if c <= '\u{1f}' => json.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => json.push(c),
        }
    }
    json.push_str(r#""}"#);
    json
}

fn numeric_string(v: &NbtValue) -> Option<String> {
    match v {
        NbtValue::Float(bits) => Some(java_float(f32::from_bits(*bits).to_string())),
        NbtValue::Double(bits) => Some(java_float(f64::from_bits(*bits).to_string())),
        _ => v.as_i64().map(|n| n.to_string()),
    }
}

fn java_float(mut s: String) -> String {
    if !s.contains(['.', 'e', 'E']) && s.as_bytes().last().is_some_and(u8::is_ascii_digit) {
        s.push_str(".0");
    }
    s
}

fn decode(v: &mut NbtValue, c: Context<'_>) {
    if let Some(raw) = v.as_str() {
        if let Some(mut parsed) = parse::json(raw).filter(|v| *v != NbtValue::End) {
            if raw.trim() == "true" || raw.trim() == "false" {
                parsed = raw.trim().into();
            } else if let Some(s) = numeric_string(&parsed) {
                parsed = s.into();
            }
            normalize_hover(&mut parsed, c, 0);
            *v = parsed;
        }
    } else if let Some(s) = numeric_string(v) {
        *v = s.into();
    }
}

fn normalize_hover(v: &mut NbtValue, c: Context<'_>, depth: usize) {
    if depth >= 256 {
        return;
    }
    match v {
        NbtValue::List(list) => {
            for v in list {
                normalize_hover(v, c, depth + 1);
            }
        }
        NbtValue::Compound(root) => {
            if let Some(h) = root.map_mut("hoverEvent") {
                match h.str("action") {
                    "show_text" => {
                        h.rename("value", "contents");
                        if let Some(v) = h.get_mut("contents") {
                            normalize_hover(v, c, depth + 1);
                        }
                    }
                    "show_item" => {
                        if let Some(raw) = h.remove("value") {
                            if let Some(item) = raw.as_str().and_then(parse::snbt) {
                                h.set("contents", item);
                            }
                        }
                        let kind = if h.get("contents").and_then(NbtValue::as_str).is_some() {
                            ItemName
                        } else {
                            ItemStack
                        };
                        c.field(kind, h, "contents");
                    }
                    "show_entity" => {
                        if let Some(raw) = h.remove("value") {
                            if let Some(mut e) = raw.as_str().and_then(parse::snbt) {
                                e.retain(|k, v| {
                                    ["name", "type", "id"].contains(&k.as_str())
                                        && v.as_str().is_some()
                                });
                                h.set("contents", e);
                            }
                        }
                        c.field(EntityName, h, "type");
                        if let Some(v) = h.get_mut("name") {
                            normalize_hover(v, c, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(extra) = root.list_mut("extra") {
                for e in extra {
                    normalize_hover(e, c, depth + 1);
                }
            }
            if let Some(separator) = root.get_mut("separator") {
                normalize_hover(separator, c, depth + 1);
            }
            if let Some(click) = root.map_mut("clickEvent") {
                if matches!(click.str("action"), "run_command" | "suggest_command") {
                    c.field(Command, click, "value");
                }
            }
        }
        _ => {}
    }
}

fn events(root: &mut MapTag) {
    root.rename("hoverEvent", "hover_event");
    if let Some(h) = root.map_mut("hover_event") {
        match h.str("action") {
            "show_text" => h.rename("contents", "value"),
            "show_item" => {
                if h.get("contents").and_then(NbtValue::as_str).is_some() {
                    h.rename("contents", "id");
                } else if let Some(NbtValue::Compound(mut contents)) = h.remove("contents") {
                    h.extend(components::take(
                        &mut contents,
                        &[
                            ("id", "id"),
                            ("count", "count"),
                            ("components", "components"),
                        ],
                    ));
                }
            }
            "show_entity" => {
                if let Some(NbtValue::Compound(mut contents)) = h.remove("contents") {
                    h.extend(components::take(
                        &mut contents,
                        &[("id", "uuid"), ("type", "id"), ("name", "name")],
                    ));
                }
            }
            _ => {}
        }
    }
    root.rename("clickEvent", "click_event");
    let Some(click) = root.map_mut("click_event") else {
        return;
    };
    let value = click.str("value");
    match click.str("action") {
        "open_url" => {
            if is_web_url(value) {
                click.rename("value", "url");
            } else {
                root.remove("click_event");
            }
        }
        "open_file" => click.rename("value", "path"),
        "run_command" | "suggest_command" => {
            if value.chars().any(|c| c < ' ' || c == '\u{7f}' || c == '§') {
                root.remove("click_event");
            } else {
                click.rename("value", "command");
            }
        }
        "change_page" => {
            let page = click.get("value").and_then(|v| {
                if let Some(s) = v.as_str() {
                    s.parse().ok()
                } else {
                    v.as_i64().map(|n| n as i32)
                }
            });
            if let Some(page) = page {
                click.remove("value");
                click.set("page", page.max(1));
            } else {
                root.remove("click_event");
            }
        }
        _ => {}
    }
}

fn is_web_url(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once(':') else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.is_empty()
        || rest == "//"
        || rest.starts_with('#')
        || rest
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>\"{}|^\\`".contains(c))
    {
        return false;
    }
    let bytes = rest.as_bytes();
    if bytes.iter().enumerate().any(|(i, &b)| {
        b == b'%'
            && !bytes
                .get(i + 1..i + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    }) {
        return false;
    }
    let (head, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    if fragment.contains('#') {
        return false;
    }
    let path = head.split_once('?').map_or(head, |(path, _)| path);
    if let Some(relative) = path.strip_prefix("//") {
        let (authority, tail) = relative.split_once('/').unwrap_or((relative, ""));
        if authority.contains(['[', ']']) {
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host);
            let Some((address, suffix)) =
                host.strip_prefix('[').and_then(|host| host.split_once(']'))
            else {
                return false;
            };
            let address = address
                .split_once('%')
                .map_or(address, |(address, _)| address);
            if address.parse::<std::net::Ipv6Addr>().is_err()
                || !suffix.is_empty()
                    && !suffix
                        .strip_prefix(':')
                        .is_some_and(|port| port.bytes().all(|b| b.is_ascii_digit()))
            {
                return false;
            }
        }
        return !tail.contains(['[', ']']);
    }
    !path.starts_with('/') || !path.contains(['[', ']'])
}

fn walk(v: &mut NbtValue, c: Context<'_>, modern: bool) {
    match v {
        NbtValue::List(list) => {
            for v in list {
                c.convert(TextComponent, v);
            }
        }
        NbtValue::Compound(root) => {
            c.list(TextComponent, root, "extra");
            c.field(TextComponent, root, "separator");
            if let Some(click) = root.map_mut("clickEvent") {
                if modern {
                    c.field(Command, click, "command");
                } else if matches!(click.str("action"), "run_command" | "suggest_command") {
                    c.field(Command, click, "value");
                }
            }
            let hover_key = if modern { "hover_event" } else { "hoverEvent" };
            let Some(h) = root.map_mut(hover_key) else {
                return;
            };
            match h.str("action") {
                "show_text" => c.field(TextComponent, h, if modern { "value" } else { "contents" }),
                "show_item" if modern => c.field(ItemStack, root, hover_key),
                "show_item" => {
                    let kind = if h.get("contents").and_then(NbtValue::as_str).is_some() {
                        ItemName
                    } else {
                        ItemStack
                    };
                    c.field(kind, h, "contents");
                }
                "show_entity" => {
                    c.field(EntityName, h, if modern { "id" } else { "type" });
                    c.field(TextComponent, h, "name");
                }
                _ => {}
            }
        }
        _ => {}
    }
}
