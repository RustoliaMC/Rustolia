use super::{BlockState, CommandError, RegistrySnapshot};
use std::collections::BTreeSet;

pub(super) fn qualified(name: &str) -> String {
    if let Some(path) = name.strip_prefix(':') {
        format!("minecraft:{path}")
    } else if name.contains(':') {
        name.into()
    } else {
        format!("minecraft:{name}")
    }
}

pub(super) fn unquote(s: &str) -> &str {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with(['\'', '"']) && s.as_bytes().first() == s.as_bytes().last() {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

pub(super) fn parse(text: &str, registry: &RegistrySnapshot) -> Result<BlockState, CommandError> {
    let (name, properties) = if let Some((name, rest)) = text.split_once('[') {
        (
            name,
            rest.strip_suffix(']')
                .ok_or(CommandError("Expected closing ]"))?,
        )
    } else {
        (text, "")
    };
    let name = qualified(name);
    let default = registry
        .default_block_state(&name)
        .and_then(|id| registry.block_state(id))
        .ok_or(CommandError("Unknown block"))?;
    let mut pairs = default.pairs().collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    for prop in properties.trim().split_terminator(',') {
        let (key, value) = prop
            .split_once('=')
            .ok_or(CommandError("Expected property=value"))?;
        let key = unquote(key);
        if !seen.insert(key) {
            return Err(CommandError("Duplicate block property"));
        }
        let (_, slot) = pairs
            .iter_mut()
            .find(|(k, _)| *k == key)
            .ok_or(CommandError("Unknown block property"))?;
        *slot = unquote(value);
    }
    if registry.block_state_id(&name, &pairs).is_none() {
        return Err(CommandError("Invalid block property value"));
    }
    Ok(pairs
        .into_iter()
        .fold(BlockState::new(name), |state, (key, value)| {
            state.with_property(key, value)
        }))
}
