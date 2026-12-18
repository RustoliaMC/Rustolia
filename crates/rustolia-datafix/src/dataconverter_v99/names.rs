//! Exact rename pairs from the Canvas version classes.
use super::{
    DataTypeId::{self, *},
    MapTag, NbtValue,
    legacy::pairs,
};

pub(super) fn lookup(table: &'static str, old: &str) -> Option<&'static str> {
    pairs(table).find_map(|(key, new)| (key == old).then_some(new))
}

pub(super) fn apply(version: i32, kind: DataTypeId, table: &'static str, value: &mut NbtValue) {
    let rename = |id: &str| {
        if version == 1510
            && matches!(kind, Entity | EntityName)
            && let Some(bred) = id.strip_prefix("minecraft:bred_")
        {
            return lookup(table, &format!("minecraft:{bred}"));
        }
        lookup(table, id)
    };
    let field = match kind {
        BlockState => Some("Name"),
        Entity | TileEntity => Some("id"),
        _ => None,
    };
    if let Some(field) = field {
        if let Some(map) = value.as_map_mut()
            && let Some(new) = rename(map.str(field))
        {
            map.set(field, new);
        }
        return;
    }
    match kind {
        Advancements => {
            if let Some(map) = value.as_map_mut() {
                rename_keys(map, rename);
            }
        }
        Objective => {
            if let Some(criteria) = value
                .as_map_mut()
                .and_then(|map| map.map_mut("CriteriaType"))
                && criteria.str("type") == "minecraft:custom"
                && let Some(new) = rename(criteria.str("id"))
            {
                criteria.set("id", new);
            }
        }
        Stats => {
            if let Some(custom) = value
                .as_map_mut()
                .and_then(|map| map.map_mut("stats"))
                .and_then(|stats| stats.map_mut("minecraft:custom"))
            {
                rename_keys(custom, rename);
            }
        }
        FlatBlockState => {
            if let Some(text) = value.as_str() {
                let end = text
                    .char_indices()
                    .find(|&(i, c)| i > 0 && matches!(c, '[' | '{'))
                    .map_or(text.len(), |(i, _)| i);
                if let Some(new) = rename(&text[..end]) {
                    *value = format!("{new}{}", &text[end..]).into();
                }
            }
        }
        _ => {
            if let Some(new) = value.as_str().and_then(rename) {
                *value = new.into();
            }
        }
    }
}

fn rename_keys(map: &mut MapTag, rename: impl Fn(&str) -> Option<&'static str>) {
    let mut renamed = Vec::new();
    for (key, value) in map.take_text_keys() {
        if let Some(new) = rename(&key) {
            renamed.push((new, value));
        } else {
            map.insert(key, value);
        }
    }
    for (key, value) in renamed {
        map.insert(key, value);
    }
}
