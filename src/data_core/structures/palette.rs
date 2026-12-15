use crate::nbt::{Compound, Tag};
use std::{cmp::Ordering, collections::BTreeMap, io};

use super::{
    as_compound, as_list, data_version, field, invalid, list, number, string, string_value,
};

pub(super) fn keys(version: i32) -> (&'static str, &'static str) {
    if version >= 5006 {
        ("id", "properties")
    } else {
        ("Name", "Properties")
    }
}

fn pack_state(tag: &Tag, version: i32) -> io::Result<String> {
    let (id, properties) = keys(version);
    let tag = as_compound(tag)?;
    let mut state = string_value(field(tag, id)?)?;
    if let Some(properties) = tag.get(properties) {
        let mut entries: Vec<_> = as_compound(properties)?.iter().collect();
        entries.sort_by(|(a, _), (b, _)| a.as_utf16().cmp(b.as_utf16()));
        state.push('{');
        for (index, (key, value)) in entries.into_iter().enumerate() {
            if index > 0 {
                state.push(',');
            }
            state.push_str(
                &String::from_utf16(key.as_utf16())
                    .map_err(|_| invalid("invalid UTF-16 palette key"))?,
            );
            state.push(':');
            state.push_str(&string_value(value)?);
        }
        state.push('}');
    }
    Ok(state)
}

fn unpack_state(state: &str, version: i32) -> io::Result<Tag> {
    let (id_key, properties_key) = keys(version);
    let (id, properties) = state
        .split_once('{')
        .map_or(Ok((state, "")), |(id, properties)| {
            Ok::<_, io::Error>((
                id,
                properties
                    .strip_suffix('}')
                    .ok_or_else(|| invalid("unclosed block properties"))?,
            ))
        })?;
    let mut tag: Compound = [(id_key, string(id))].into_iter().collect();
    let mut values = Compound::new();
    for entry in properties.split(',').filter(|entry| !entry.is_empty()) {
        let Some((key, value)) = entry.split_once(':') else {
            continue;
        };
        if !key.is_empty() && !value.is_empty() && !value.contains(':') {
            values.insert(key, string(value));
        }
    }
    if !values.is_empty() {
        tag.insert(properties_key, Tag::Compound(values));
    }
    Ok(Tag::Compound(tag))
}

pub(super) fn yxz(a: Option<[f64; 3]>, b: Option<[f64; 3]>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => [1, 0, 2]
            .into_iter()
            .map(|i| a[i].total_cmp(&b[i]))
            .find(|order| !order.is_eq())
            .unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

pub(super) fn coordinates(tag: &Compound, key: &str) -> Option<[f64; 3]> {
    let Tag::List(values) = tag.get(key)? else {
        return None;
    };
    Some(std::array::from_fn(|i| {
        values.get(i).and_then(number).unwrap_or_default()
    }))
}

fn sorted(mut tags: Vec<Compound>) -> Vec<Compound> {
    tags.sort_by(|a, b| yxz(coordinates(a, "pos"), coordinates(b, "pos")));
    tags
}

pub(super) fn pack(mut tag: Compound) -> io::Result<Compound> {
    let version = data_version(&tag, -1);
    let palettes = tag.remove("palettes");
    let primary = match &palettes {
        Some(palettes) => as_list(palettes)?
            .first()
            .map(as_list)
            .transpose()?
            .unwrap_or_default(),
        None => list(&tag, "palette")?,
    };
    let primary: Vec<_> = primary
        .iter()
        .map(|state| pack_state(state, version))
        .collect::<io::Result<_>>()?;
    if let Some(palettes) = palettes {
        let packed = as_list(&palettes)?
            .iter()
            .map(|palette| {
                let palette = as_list(palette)?;
                if palette.len() != primary.len() {
                    return Err(invalid("structure palettes have different lengths"));
                }
                let states = primary
                    .iter()
                    .zip(palette)
                    .map(|(name, state)| Ok((name.as_str(), string(pack_state(state, version)?))));
                Ok(Tag::Compound(states.collect::<io::Result<Compound>>()?))
            })
            .collect::<io::Result<_>>()?;
        tag.insert("palettes", Tag::List(packed));
    }
    if let Some(entities) = tag.remove("entities") {
        let entities = sorted(
            as_list(&entities)?
                .iter()
                .filter_map(|entry| as_compound(entry).ok().cloned())
                .collect(),
        );
        tag.insert(
            "entities",
            Tag::List(entities.into_iter().map(Tag::Compound).collect()),
        );
    }
    let mut blocks = Vec::new();
    if let Some(block_list) = tag.remove("blocks") {
        for block in as_list(&block_list)?
            .iter()
            .filter_map(|entry| as_compound(entry).ok())
        {
            let mut block = block.clone();
            let state = block.get("state").and_then(number).unwrap_or_default() as i32;
            let state = usize::try_from(state)
                .ok()
                .and_then(|index| primary.get(index))
                .ok_or_else(|| invalid(format!("missing structure palette index {state}")))?;
            block.insert("state", string(state.as_str()));
            blocks.push(block);
        }
    }
    tag.insert(
        "data",
        Tag::List(sorted(blocks).into_iter().map(Tag::Compound).collect()),
    );
    tag.insert(
        "palette",
        Tag::List(primary.into_iter().map(string).collect()),
    );
    Ok(tag)
}

pub(super) fn unpack(mut tag: Compound) -> io::Result<Compound> {
    let version = data_version(&tag, -1);
    let names = list(&tag, "palette")?
        .iter()
        .map(string_value)
        .collect::<io::Result<Vec<_>>>()?;
    let mut indices = BTreeMap::new();
    for (index, name) in names.iter().enumerate() {
        let index = i32::try_from(index).map_err(|_| invalid("structure palette is too large"))?;
        if indices.insert(name.as_str(), index).is_some() {
            return Err(invalid(format!("duplicate structure palette entry {name}")));
        }
    }
    if let Some(palettes) = tag.remove("palettes") {
        let palettes = as_list(&palettes)?
            .iter()
            .map(|palette| {
                let palette = as_compound(palette)?;
                let values = names
                    .iter()
                    .map(|key| unpack_state(&string_value(field(palette, key)?)?, version))
                    .collect::<io::Result<_>>()?;
                Ok(Tag::List(values))
            })
            .collect::<io::Result<_>>()?;
        tag.insert("palettes", Tag::List(palettes));
        tag.remove("palette");
    } else {
        tag.insert(
            "palette",
            Tag::List(
                names
                    .iter()
                    .map(|state| unpack_state(state, version))
                    .collect::<io::Result<_>>()?,
            ),
        );
    }
    if let Some(data) = tag.remove("data") {
        let blocks = as_list(&data)?
            .iter()
            .map(|block| {
                let mut block = as_compound(block)?.clone();
                let name = string_value(field(&block, "state")?)?;
                let state = indices
                    .get(name.as_str())
                    .ok_or_else(|| invalid(format!("entry {name} missing from palette")))?;
                block.insert("state", Tag::Int(*state));
                Ok(Tag::Compound(block))
            })
            .collect::<io::Result<_>>()?;
        tag.insert("blocks", Tag::List(blocks));
    }
    Ok(tag)
}
