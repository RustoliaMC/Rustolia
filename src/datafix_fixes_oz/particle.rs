use super::dynamic::namespaced;
use super::{
    Dynamic as D, MapTag,
    snbt::{self, Reader},
};

pub(super) fn unflatten(tag: &mut D) {
    let Some(input) = tag.as_str() else { return };
    let (id, contents) = input
        .split_once(' ')
        .map_or((input, None), |(id, args)| (id, Some(args)));
    let id = namespaced(id);
    let mut result = D::compound([("type", id.as_ref().into())]);
    if let Some(contents) = contents {
        match id.as_ref() {
            "minecraft:item" => result.set("item", item(contents)),
            "minecraft:block"
            | "minecraft:block_marker"
            | "minecraft:falling_dust"
            | "minecraft:dust_pillar" => {
                result.set("block_state", block(contents));
            }
            _ => {
                numeric_options(&id, contents, &mut result);
            }
        }
    }
    *tag = result;
}

fn item(input: &str) -> D {
    let split = input.find('{').unwrap_or(input.len());
    let (id, tag) = input.split_at(split);
    let mut item = D::compound([("id", namespaced(id).as_ref().into()), ("Count", D::Int(1))]);
    if let Some(tag) = snbt::parse(tag) {
        item.set("tag", tag);
    }
    item
}

fn block(input: &str) -> D {
    let split = input.find('[').unwrap_or(input.len());
    let (name, properties) = input.split_at(split);
    let mut state = D::compound([("Name", namespaced(name).as_ref().into())]);
    if let Some(properties) = properties_map(properties).filter(|p| !p.is_empty()) {
        state.set("Properties", D::Compound(properties));
    }
    state
}

fn properties_map(input: &str) -> Option<MapTag> {
    let mut reader = Reader::new(input);
    if !reader.eat('[') {
        return None;
    }
    reader.space();
    let mut result = MapTag::new();
    while !reader.eat(']') {
        let key = reader.brigadier_string()?;
        reader.space();
        if !reader.eat('=') {
            return None;
        }
        reader.space();
        let value = reader.brigadier_string()?;
        result.insert(key, value.into());
        reader.space();
        if reader.eat(']') {
            break;
        }
        if !reader.eat(',') {
            return None;
        }
        reader.space();
    }
    Some(result)
}

fn number<T: std::str::FromStr>(reader: &mut Reader<'_>) -> Option<T> {
    let end = reader
        .rest
        .bytes()
        .take_while(|c| c.is_ascii_digit() || b".-".contains(c))
        .count();
    let (word, rest) = reader.rest.split_at(end);
    reader.rest = rest;
    word.parse().ok()
}

fn vector<T: std::str::FromStr>(reader: &mut Reader<'_>) -> Option<[T; 3]> {
    let x = number(reader)?;
    reader.eat(' ').then_some(())?;
    let y = number(reader)?;
    reader.eat(' ').then_some(())?;
    Some([x, y, number(reader)?])
}

fn floats(vector: [f32; 3]) -> D {
    D::List(vector.into_iter().map(D::Float).collect())
}

fn numeric_options(id: &str, input: &str, result: &mut D) -> Option<()> {
    let mut reader = Reader::new(input);
    match id {
        "minecraft:dust" | "minecraft:dust_color_transition" => {
            let from = vector(&mut reader)?;
            reader.eat(' ').then_some(())?;
            let scale = number(&mut reader)?;
            if id == "minecraft:dust" {
                result.set("color", floats(from));
            } else {
                reader.eat(' ').then_some(())?;
                let to = vector(&mut reader)?;
                result.set("from_color", floats(from));
                result.set("to_color", floats(to));
            }
            result.set("scale", D::Float(scale));
        }
        "minecraft:sculk_charge" => result.set("roll", D::Float(number(&mut reader)?)),
        "minecraft:shriek" => result.set("delay", D::Int(number(&mut reader)?)),
        "minecraft:vibration" => {
            let xyz = vector::<f64>(&mut reader)?;
            reader.eat(' ').then_some(())?;
            let arrival = number(&mut reader)?;
            let pos = xyz.into_iter().map(|n| (n as f32).floor() as i32).collect();
            result.set(
                "destination",
                D::compound([
                    ("type", "minecraft:block".into()),
                    ("pos", D::IntArray(pos)),
                ]),
            );
            result.set("arrival_in_ticks", D::Int(arrival));
        }
        _ => {}
    }
    Some(())
}
