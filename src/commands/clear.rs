//! Parse the optional ClearInventoryCommands predicate and item limit.
use super::{Command, CommandError, RegistrySnapshot, UNKNOWN, block};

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

pub(crate) fn read_predicate<'a>(
    input: &'a str,
    registry: &RegistrySnapshot,
) -> Result<(crate::command_args::item::ItemPredicate, &'a str), CommandError> {
    use crate::command_args::{Argument, Reader, item::ItemPredicateArgument};

    let mut reader = Reader::new(input);
    let item = ItemPredicateArgument { registry }
        .parse(&mut reader)
        .map_err(|_| CommandError("Invalid item predicate"))?;
    let tail = reader.remaining();
    if !tail.is_empty() && !tail.starts_with(' ') {
        return Err(UNKNOWN);
    }
    Ok((item, tail))
}

pub(super) fn parse(args: &str, registry: &RegistrySnapshot) -> Result<Command, CommandError> {
    let args = if args.is_empty() { "@s" } else { args };
    let (target, tail) = super::PlayerSelector::prefix(args, true)?;
    let next = (!tail.is_empty()).then_some(tail);
    let (item, count) = if let Some(input) = next {
        let (_, tail) = read_predicate(input, registry)?;
        let raw = &input[..input.len() - tail.len()];
        let item = if raw.contains('[') {
            Some(raw.to_owned())
        } else {
            predicate(raw.trim_start(), registry)?
        };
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

#[test]
fn clear_reads_tag_predicates_before_the_item_limit() -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = crate::registry::component_test_registry();
    registry.set_test_item_tags("example:filter", &[0]);
    let Command::Clear { item: Some(item), max_count: 0, .. } =
        parse("@s #example:filter[ count~{min: 1, max: 3}, !damage ] 0", &registry)?
    else {
        panic!("tag predicate and count must survive dispatch");
    };
    let (filter, tail) = read_predicate(&item, &registry)?;
    assert!(tail.is_empty());
    assert!(filter.matches_stack(&crate::player_data::Item::new("stone", 2)?, &registry, None));
    assert!(!filter.matches_stack(&crate::player_data::Item::new("stone", 4)?, &registry, None));
    assert!(!filter.matches_stack(&crate::player_data::Item::new("diamond_sword", 1)?, &registry, None));
    for input in [
        "@s #example:absent[count=1] 0",
        "@s *[unknown_component] 0",
        "@s *[count~{min:3,max:2}] 0",
        "@s *[count=1]0",
    ] {
        assert!(parse(input, &registry).is_err(), "{input}");
    }
    Ok(())
}
