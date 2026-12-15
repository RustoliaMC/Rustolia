//! Convert the legacy particle command string to its structured form.

use super::{
    super::{
        hooks::correct_namespace,
        types::{MapType, Value},
    },
    legacy::{block_state, parse_state},
};

pub(super) fn properties(input: &str) -> Option<MapType> {
    let inner = input.strip_prefix('[')?;
    let mut map = MapType::new();
    let mut rest = inner.trim_start();
    while !rest.starts_with(']') {
        let (key, next) = read_string(rest)?;
        let (value, next) = read_string(next.trim_start().strip_prefix('=')?.trim_start())?;
        map.insert(key, value.into());
        rest = next.trim_start();
        if rest.starts_with(']') {
            break;
        }
        rest = rest.strip_prefix(',')?.trim_start();
    }
    Some(map)
}

fn read_string(input: &str) -> Option<(String, &str)> {
    if let Some(quote @ ('"' | '\'')) = input.chars().next() {
        let mut escaped = false;
        let mut value = String::new();
        for (offset, ch) in input.char_indices().skip(1) {
            if escaped {
                if ch != quote && ch != '\\' {
                    return None;
                }
                value.push(ch);
                escaped = false;
            } else if ch == quote {
                return Some((value, &input[offset + 1..]));
            } else if ch == '\\' {
                escaped = true;
            } else {
                value.push(ch);
            }
        }
        return None;
    }
    let count = input
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+'))
        .count();
    Some((input[..count].into(), &input[count..]))
}

fn read_number<T: std::str::FromStr>(text: &mut &str) -> Option<T> {
    let end = text
        .bytes()
        .take_while(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.'))
        .count();
    let (number, rest) = text.split_at(end);
    *text = rest;
    number.parse().ok()
}

fn next(text: &mut &str) -> Option<()> {
    *text = text.strip_prefix(' ')?;
    Some(())
}

fn color(text: &mut &str) -> Option<Value> {
    let red = read_number(text)?;
    next(text)?;
    let green = read_number(text)?;
    next(text)?;
    let blue = read_number(text)?;
    Some(Value::List(
        [red, green, blue].into_iter().map(Value::float).collect(),
    ))
}

fn extra(map: &mut MapType, kind: &str, mut args: &str) -> Option<()> {
    match kind {
        "minecraft:item" => {
            let (name, tag) = args.find('{').map_or((args, None), |offset| {
                (&args[..offset], parse_state(&args[offset..]))
            });
            let mut item: MapType = [
                ("id", correct_namespace(name).into_owned().into()),
                ("Count", Value::Int(1)),
            ]
            .into_iter()
            .collect();
            if let Some(tag) = tag {
                item.insert("tag", Value::Map(tag));
            }
            map.insert("item", Value::Map(item));
        }
        "minecraft:block"
        | "minecraft:block_marker"
        | "minecraft:falling_dust"
        | "minecraft:dust_pillar" => {
            let (name, props) = args.find('[').map_or((args, None), |offset| {
                (&args[..offset], properties(&args[offset..]))
            });
            let mut block = block_state(&correct_namespace(name), &[]);
            if let Some(props) = props.filter(|props| !props.is_empty()) {
                block.insert("Properties", Value::Map(props));
            }
            map.insert("block_state", Value::Map(block));
        }
        "minecraft:dust" => {
            let rgb = color(&mut args)?;
            next(&mut args)?;
            let scale = read_number(&mut args)?;
            map.insert("color", rgb);
            map.insert("scale", Value::float(scale));
        }
        "minecraft:dust_color_transition" => {
            let from = color(&mut args)?;
            next(&mut args)?;
            let scale = read_number(&mut args)?;
            next(&mut args)?;
            let to = color(&mut args)?;
            map.insert("from_color", from);
            map.insert("scale", Value::float(scale));
            map.insert("to_color", to);
        }
        "minecraft:sculk_charge" => {
            map.insert("roll", Value::float(read_number(&mut args)?));
        }
        "minecraft:shriek" => {
            map.insert("delay", Value::Int(read_number(&mut args)?));
        }
        "minecraft:vibration" => {
            let x: f64 = read_number(&mut args)?;
            next(&mut args)?;
            let y: f64 = read_number(&mut args)?;
            next(&mut args)?;
            let z: f64 = read_number(&mut args)?;
            next(&mut args)?;
            let ticks = read_number(&mut args)?;
            let pos = Value::List(
                [x, y, z]
                    .into_iter()
                    .map(|coord| Value::Int(coord.floor() as i32))
                    .collect(),
            );
            let destination = [("type", "minecraft:block".into()), ("pos", pos)]
                .into_iter()
                .collect();
            map.insert("arrival_in_ticks", Value::Int(ticks));
            map.insert("destination", Value::Map(destination));
        }
        _ => {}
    }
    Some(())
}

pub fn convert_particle(flat: &str) -> MapType {
    let (kind, args) = flat
        .split_once(' ')
        .map_or((flat, None), |(kind, args)| (kind, Some(args)));
    let kind = correct_namespace(kind);
    let mut particle: MapType = [("type", kind.as_ref().into())].into_iter().collect();
    if let Some(args) = args {
        extra(&mut particle, &kind, args);
    }
    particle
}
