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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SetBlockMode {
    #[default]
    Replace,
    Destroy,
    Keep,
    Strict,
}

/// Read a block input, including whitespace inside the property list and SNBT.
pub(super) fn input(
    text: &str,
) -> Result<(&str, Option<crate::nbt::Compound>, &str), CommandError> {
    let mut end = text.find(['[', '{', ' ']).unwrap_or(text.len());
    if text.as_bytes().get(end) == Some(&b'[') {
        end += text[end..]
            .find(']')
            .ok_or(CommandError("Expected closing ]"))?
            + 1;
    }
    let (state, tail) = text.split_at(end);
    let (data, tail) = if tail.starts_with('{') {
        let (crate::nbt::Tag::Compound(data), tail) =
            crate::nbt::snbt::prefix(tail).map_err(|_| CommandError("Invalid block entity NBT"))?
        else {
            return Err(CommandError("Expected block entity compound"));
        };
        (Some(data), tail)
    } else {
        (None, tail)
    };
    if !tail.is_empty() && !tail.starts_with(' ') {
        return Err(super::UNKNOWN);
    }
    Ok((state, data, tail.trim_start_matches(' ')))
}

pub(super) fn set(
    args: &str,
    origin: impl Into<crate::command_args::coordinates::CoordinateSource> + Copy,
    registry: &RegistrySnapshot,
) -> Result<super::Command, CommandError> {
    use super::{Command, UNKNOWN, execute::BlockPosition};
    let (pos, tail) = BlockPosition::parse(args)?;
    let pos = pos.resolve(origin)?;
    let (raw, data, tail) = input(tail)?;
    let state = parse(raw, registry)?;
    let mode = match tail {
        "" | "replace" => SetBlockMode::Replace,
        "destroy" => SetBlockMode::Destroy,
        "keep" => SetBlockMode::Keep,
        "strict" => SetBlockMode::Strict,
        _ => return Err(UNKNOWN),
    };
    if data.is_none() && mode == SetBlockMode::Replace {
        Ok(Command::SetBlock { pos, state })
    } else {
        Ok(Command::SetBlockWith {
            pos,
            state,
            mode,
            data: data.map(Box::new),
        })
    }
}

pub(crate) fn strict_fill(
    pos: [i32; 3],
    state: BlockState,
    registry: &RegistrySnapshot,
) -> Result<super::Fill, CommandError> {
    // A one-block strict fill already uses the owner's no-neighbor publication path.
    let mut request = super::fill::parse(
        &format!("0 0 0 0 0 0 {} strict", state.name().to_string_lossy()),
        registry,
    )?
    .resolve([0.; 3])?;
    request.from = pos;
    request.to = pos;
    request.state = state;
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Command;

    #[test]
    fn setblock_modes_and_snbt_payload_are_separate_arguments() {
        let registry = crate::registry::terrain_registry(&["minecraft:stone", "minecraft:barrel"]);
        for (raw, expected) in [
            ("keep", SetBlockMode::Keep),
            ("destroy", SetBlockMode::Destroy),
            ("strict", SetBlockMode::Strict),
        ] {
            assert!(matches!(
                set(&format!("~ ~1 ~-1 stone {raw}"), [-0.2, 63., 1.], &registry).unwrap(),
                Command::SetBlockWith { pos: [-1, 64, 0], mode, data: None, .. } if mode == expected
            ));
        }
        let payload = r#"0 64 0 barrel{CustomName:'{"text":"Supply Chest"}',Items:[]} replace"#;
        assert!(matches!(set(payload, [0.; 3], &registry).unwrap(),
            Command::SetBlockWith { mode: SetBlockMode::Replace, data: Some(data), .. }
                if data.get("CustomName").is_some() && data.get("Items").is_some()));
        assert!(matches!(
            set("0 64 0 stone", [0.; 3], &registry).unwrap(),
            Command::SetBlock { .. }
        ));
        for tail in ["barrel{Items:[}", "stone keep extra", "stone unknown"] {
            assert!(set(&format!("0 64 0 {tail}"), [0.; 3], &registry).is_err());
        }
    }
}
