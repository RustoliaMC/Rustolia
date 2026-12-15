//! Resource-pack prompt subset of ComponentSerialization. Collapse unstyled
//! literals to strings and nest siblings as "extra" before writing network NBT.
use crate::nbt::{Tag, write_network};
use serde_json::Value;

pub(super) fn encode(json: &str) -> Option<Vec<u8>> {
    let value = serde_json::from_str(json).ok()?;
    write_network(&component(&value, Vec::new())?).ok()
}

fn color(name: &str) -> Option<String> {
    if let Some(digits) = name.strip_prefix('#') {
        let rgb = u32::from_str_radix(digits, 16).ok()?;
        return (rgb <= 0xffffff).then(|| format!("#{rgb:06X}"));
    }
    matches!(
        name,
        "black"
            | "dark_blue"
            | "dark_green"
            | "dark_aqua"
            | "dark_red"
            | "dark_purple"
            | "gold"
            | "gray"
            | "dark_gray"
            | "blue"
            | "green"
            | "aqua"
            | "red"
            | "light_purple"
            | "yellow"
            | "white"
    )
    .then(|| name.to_string())
}

fn components(items: &[Value]) -> Option<Vec<Tag>> {
    items
        .iter()
        .map(|item| component(item, Vec::new()))
        .collect()
}

fn argument(value: &Value) -> Option<Tag> {
    if let Some(flag) = value.as_bool() {
        return Some(Tag::Byte(i8::from(flag)));
    }
    if let Some(number) = value.as_f64() {
        // JsonOps picks the narrowest lossless representation of each
        // primitive translation argument, including mixed NBT lists.
        let integer = value.as_i64().or_else(|| {
            (number.fract() == 0. && number.abs() < i64::MAX as f64).then_some(number as i64)
        });
        return Some(if let Some(n) = integer {
            if let Ok(byte) = i8::try_from(n) {
                Tag::Byte(byte)
            } else if let Ok(short) = i16::try_from(n) {
                Tag::Short(short)
            } else if let Ok(int) = i32::try_from(n) {
                Tag::Int(int)
            } else {
                Tag::Long(n)
            }
        } else if f64::from(number as f32) == number {
            Tag::Float((number as f32).to_bits())
        } else {
            Tag::Double(number.to_bits())
        });
    }
    component(value, Vec::new())
}

fn font(id: &str) -> Option<String> {
    let (namespace, path) = id.split_once(':').unwrap_or(("", id));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let valid = |b| matches!(b, b'0'..=b'9' | b'a'..=b'z' | b'_' | b'-' | b'.');
    (namespace != ".."
        && namespace.bytes().all(valid)
        && path.bytes().all(|b| valid(b) || b == b'/'))
    .then(|| format!("{namespace}:{path}"))
}

fn shadow(value: &Value) -> Option<i32> {
    if let Some(bits) = value.as_i64() {
        return Some(bits as i32);
    }
    let [r, g, b, a] = value.as_array()?.as_slice() else {
        return None;
    };
    let channel = |c: &Value| Some((c.as_f64()? as f32 * 255.).floor() as i32);
    Some(channel(a)? << 24 | channel(r)? << 16 | channel(g)? << 8 | channel(b)?)
}

fn component(value: &Value, mut siblings: Vec<Tag>) -> Option<Tag> {
    if let Some(array) = value.as_array() {
        let (first, rest) = array.split_first()?;
        let mut extra = components(rest)?;
        extra.append(&mut siblings);
        return component(first, extra);
    }
    let mut fields = Vec::new();
    if let Some(text) = value.as_str() {
        fields.push(("text", Tag::String(text.into())));
    } else {
        let obj = value.as_object()?;
        let kind = obj.get("type").and_then(Value::as_str);
        let (key, text) = [
            ("text", "text"),
            ("translate", "translatable"),
            ("keybind", "keybind"),
        ]
        .into_iter()
        .find_map(|(key, ty)| {
            if kind.is_some_and(|name| ty != name) {
                return None;
            }
            Some((key, obj.get(key)?.as_str()?))
        })?;
        fields.push((key, Tag::String(text.into())));
        if key == "translate" {
            if let Some(fallback) = value["fallback"].as_str() {
                fields.push(("fallback", Tag::String(fallback.into())));
            }
            if let Some(args) = value["with"].as_array()
                && !args.is_empty()
                && let Some(tags) = args.iter().map(argument).collect::<Option<Vec<_>>>()
            {
                fields.push(("with", Tag::List(tags)));
            }
        }
        if let Some(items) = value["extra"].as_array()
            && let Some(mut extra) = components(items)
        {
            extra.append(&mut siblings);
            siblings = extra;
        }
    }
    if !siblings.is_empty() {
        fields.push(("extra", Tag::List(siblings)));
    }
    // DedicatedServerProperties accepts partial parse results. An invalid
    // optional style does not erase the rest of the prompt.
    if let Some(name) = value["color"].as_str().and_then(color) {
        fields.push(("color", Tag::String(name.into())));
    }
    if let Some(argb) = shadow(&value["shadow_color"]) {
        fields.push(("shadow_color", Tag::Int(argb)));
    }
    for key in [
        "bold",
        "italic",
        "underlined",
        "strikethrough",
        "obfuscated",
    ] {
        if let Some(flag) = value[key].as_bool() {
            fields.push((key, Tag::Byte(i8::from(flag))));
        }
    }
    if let Some(insertion) = value["insertion"].as_str() {
        fields.push(("insertion", Tag::String(insertion.into())));
    }
    if let Some(font) = value["font"].as_str().and_then(font) {
        fields.push(("font", Tag::String(font.into())));
    }
    if fields.len() == 1 && fields[0].0 == "text" {
        return Some(fields.remove(0).1);
    }
    // The pinned CompoundTag stores these fields in a fastutil table with
    // descending iteration order and linear probing. Preserve wire order.
    let mut slots: [_; 16] = std::array::from_fn(|_| None);
    for (key, tag) in fields {
        let hash = key
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
        let mixed = hash.wrapping_mul(0x9e37_79b9);
        let mut i = ((mixed ^ (mixed >> 16)) & 15) as usize;
        while slots[i].is_some() {
            i = (i + 1) & 15;
        }
        slots[i] = Some((key, tag));
    }
    Some(Tag::Compound(slots.into_iter().rev().flatten().collect()))
}
