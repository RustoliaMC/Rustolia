use super::Dynamic;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Default)]
struct States {
    states: HashMap<i32, &'static str>,
    defaults: HashMap<i32, i32>,
    old_names: HashMap<&'static str, i32>,
    old_states: HashMap<String, i32>,
}

fn states() -> &'static States {
    static STATES: OnceLock<States> = OnceLock::new();
    STATES.get_or_init(|| {
        let mut table = States::default();
        for line in include_str!("legacy_states.tsv").lines() {
            let mut fields = line.split('\t');
            if let (Some(id), Some(new)) = (
                fields.next().and_then(|id| id.parse::<i32>().ok()),
                fields.next(),
            ) {
                table.states.insert(id, new);
                table.defaults.entry(id >> 4).or_insert(id);
                for old in fields {
                    if let Some((name, _)) = old.split_once('|') {
                        table.old_names.entry(name).or_insert(id);
                        table.old_states.insert(old.to_owned(), id);
                    }
                }
            }
        }
        table
    })
}

pub(super) fn canonical_state_id(id: i32) -> i32 {
    let table = states();
    if !(0..4096).contains(&id) {
        return 0;
    }
    if table.states.contains_key(&id) {
        id
    } else {
        table.defaults.get(&(id >> 4)).copied().unwrap_or_default()
    }
}

fn encoded_state(id: i32) -> &'static str {
    states()
        .states
        .get(&canonical_state_id(id))
        .copied()
        .unwrap_or("minecraft:air|")
}

fn decode(state: &str) -> Dynamic {
    let (name, props) = state.split_once('|').unwrap_or((state, ""));
    let mut value = Dynamic::compound([("Name", name.into())]);
    if !props.is_empty() {
        value.set(
            "Properties",
            Dynamic::Compound(
                props
                    .split(';')
                    .filter_map(|pair| {
                        let (key, val) = pair.split_once('=')?;
                        Some((key.into(), val.into()))
                    })
                    .collect(),
            ),
        );
    }
    value
}

/// Convert a legacy state number (block ID shifted left four bits, plus metadata).
pub fn legacy_block_state(id: i32) -> Dynamic {
    decode(encoded_state(id))
}

pub fn legacy_block_name(id: i32) -> &'static str {
    encoded_state(id)
        .split_once('|')
        .map_or("minecraft:air", |(name, _)| name)
}

pub(super) fn upgrade_name(name: &str) -> &str {
    states()
        .old_names
        .get(name)
        .map_or(name, |&id| legacy_block_name(id))
}

/// Upgrade an exact legacy state tag, preserving states absent from the legacy table.
pub fn upgrade_block_state(old: &Dynamic) -> Option<Dynamic> {
    let fields = old.as_map()?;
    let name = old.get("Name")?.as_str()?;
    let props = match fields.len() {
        1 => String::new(),
        2 => {
            let props = old.get("Properties")?.as_map()?;
            if props.is_empty() {
                return None;
            }
            let mut entries = Vec::with_capacity(props.len());
            for (key, value) in props {
                let value = value.as_str()?;
                if key.contains(['=', ';']) || value.contains(['=', ';']) {
                    return None;
                }
                entries.push(format!("{key}={value}"));
            }
            entries.join(";")
        }
        _ => return None,
    };
    states()
        .old_states
        .get(&format!("{name}|{props}"))
        .map(|&id| legacy_block_state(id))
}

pub(super) fn upgrade_tag(tag: &mut Dynamic) {
    if let Some(upgraded) = upgrade_block_state(tag) {
        *tag = upgraded;
    }
}
