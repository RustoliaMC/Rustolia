use super::{Command, CommandError, RegistrySnapshot, block};
use crate::player_data::Item;

pub(crate) mod components;

// Legacy player arguments accept a single name or the invoking player.
pub(super) fn target_name(value: &str) -> bool {
    value == "@s"
        || ((1..=16).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

/// A valid item and integer can fail GiveCommand's pre-execution cap.
/// Preserve those arguments for feedback without reparsing the command.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DispatchError<'a> {
    Syntax(CommandError),
    GiveLimit {
        target: &'a str,
        item: u32,
        maximum: i32,
    },
}

impl From<CommandError> for DispatchError<'_> {
    fn from(error: CommandError) -> Self {
        Self::Syntax(error)
    }
}

impl DispatchError<'_> {
    pub(crate) fn plain(self) -> CommandError {
        match self {
            Self::Syntax(error) => error,
            Self::GiveLimit { .. } => CommandError("Cannot give more than 100 stacks"),
        }
    }
}

pub(super) fn parse<'a>(
    args: &'a str,
    registry: &RegistrySnapshot,
) -> Result<Command, DispatchError<'a>> {
    let (target, rest) = super::PlayerSelector::prefix(args, true)?;
    let (raw, patch, tail) = components::parse(rest, registry)?;
    let amount = tail.strip_prefix(' ').unwrap_or("1");
    let name = block::qualified(raw);
    let id = registry
        .id("minecraft:item", &name)
        .ok_or(CommandError("Unknown or disabled item"))?;
    let meta = registry
        .item_metadata(id)
        .filter(|meta| meta.enabled)
        .ok_or(CommandError("Unknown or disabled item"))?;
    let count = amount
        .parse::<i32>()
        .ok()
        .filter(|&n| n > 0 && !amount.starts_with('+'))
        .map(|n| n as u32)
        .ok_or(CommandError("Expected a positive item count"))?;
    // GiveCommand caps the count against ItemInput.createItemStack(1).
    // An empty stack has no MAX_STACK_SIZE component and defaults to one.
    let (item, limit) = if name == "minecraft:air" {
        if !patch.is_empty() {
            return Err(CommandError("An empty stack cannot hold components").into());
        }
        (None, 1)
    } else {
        let item = components::item(&name, &patch, registry)?;
        let limit = item
            .stack_size(meta.max_stack_size)
            .ok_or(CommandError("Invalid stack size"))?;
        (Some(item), limit)
    };
    let maximum = i32::from(limit) * 100;
    if count > maximum as u32 {
        return Err(DispatchError::GiveLimit {
            target,
            item: id,
            maximum,
        });
    }
    Ok(Command::Give {
        target: target.to_owned(),
        item,
        count,
    })
}

#[test]
fn give_requires_a_player_selector_before_reading_the_item() {
    let registry = crate::registry::heightmap_registry();
    for target in [
        "@e",
        "@n",
        "@e[type=!minecraft:pig]",
        "@e[type=minecraft:pig]",
    ] {
        assert!(
            matches!(
                parse(&format!("{target} stone 1"), &registry),
                Err(DispatchError::Syntax(CommandError(
                    "Only players may be affected by this command"
                )))
            ),
            "{target}"
        );
    }
    for target in [
        "@a",
        "@p",
        "@r",
        "@s",
        "Alex",
        r#"@e[type=minecraft:player,name="Alex Example"]"#,
    ] {
        assert!(
            matches!(
                parse(&format!("{target} stone 1"), &registry),
                Ok(Command::Give { target: selected, item: Some(item), count: 1 })
                    if selected == target && item.id == "minecraft:stone"
            ),
            "{target}"
        );
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn give_all_parses_a_validated_item() -> std::io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    assert!(matches!(parse("@a diamond 1", &registry).unwrap(),
        Command::Give { target, item: Some(item), count: 1 }
            if target == "@a" && item.id == "minecraft:diamond"));
    Ok(())
}
