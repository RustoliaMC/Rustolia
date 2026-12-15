//! ClearInventoryCommands accepts a wildcard, an item tag or a known item.
//! Exact component assignments require a concrete item so they can be
//! validated before dispatch. Unknown predicates never widen to a match.
use super::{Command, CommandError, RegistrySnapshot, UNKNOWN, block, give};

pub(super) const ITEMS: &str = "minecraft:item";

pub(super) fn enabled(registry: &RegistrySnapshot, id: u32) -> bool {
    registry.item_metadata(id).is_some_and(|item| item.enabled)
}

pub(super) fn predicate(
    raw: &str,
    registry: &RegistrySnapshot,
) -> Result<Option<String>, CommandError> {
    if raw == "*" {
        return Ok(None);
    }
    if let Some(raw) = raw.strip_prefix('#') {
        let tag = block::qualified(raw);
        registry
            .tag_ids(ITEMS, &tag)
            .map_err(|_| CommandError("Invalid item tags"))?
            .ok_or(CommandError("Unknown item tag"))?;
        return Ok(Some(format!("#{tag}")));
    }
    let name = block::qualified(raw);
    if !registry
        .id(ITEMS, &name)
        .is_some_and(|id| enabled(registry, id))
    {
        return Err(CommandError("Unknown or disabled item"));
    }
    Ok(Some(name))
}

pub(crate) fn component_target(
    input: &str,
    registry: &RegistrySnapshot,
) -> Result<crate::player_data::Item, CommandError> {
    let (name, fields, tail) = give::components::parse(input, registry)?;
    if fields.is_empty() || !tail.is_empty() {
        return Err(UNKNOWN);
    }
    let stack = give::components::item(name, &fields, registry)?;
    if stack.components().len() != fields.len() {
        return Err(CommandError("Unsupported default component predicate"));
    }
    Ok(stack)
}

pub(super) fn parse(args: &str, registry: &RegistrySnapshot) -> Result<Command, CommandError> {
    let args = if args.is_empty() { "@s" } else { args };
    let (target, next) = args
        .split_once(' ')
        .map_or((args, None), |(t, n)| (t, Some(n)));
    if !give::target_name(target) {
        return Err(CommandError("Expected a player name or @s"));
    }
    let (item, count) = if let Some(input) = next {
        let (raw, fields, tail) = give::components::parse(input, registry)?;
        let mut item = predicate(raw, registry)?;
        if !fields.is_empty() {
            let id = item
                .as_ref()
                .filter(|id| !id.starts_with('#'))
                .ok_or(UNKNOWN)?;
            let bracket = &input[raw.len()..input.len() - tail.len()];
            let qualified = format!("{id}{bracket}");
            component_target(&qualified, registry)?;
            item = Some(qualified);
        }
        (item, tail.strip_prefix(' '))
    } else {
        (None, None)
    };
    let max_count = if let Some(value) = count {
        value
            .parse::<i32>()
            .ok()
            .filter(|&n| n >= 0 && !value.starts_with('+'))
            .ok_or(CommandError("Expected a non-negative item count"))?
    } else {
        -1
    };
    Ok(Command::Clear {
        target: target.to_owned(),
        item,
        max_count,
    })
}
