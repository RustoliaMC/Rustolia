use super::{
    Dynamic as D, FixError, FixOptions, Node,
    dynamic::{lookup, namespaced},
    misc::uuid_from_words,
    tables,
};

fn transform_names(node: Node, tag: &mut D, old_format: bool, rename: impl Fn(&str) -> String) {
    let update = |tag: &mut D, field| {
        tag.update(field, |value| {
            if let Some(name) = value.as_str() {
                *value = rename(name).into();
            }
        });
    };
    if node == Node::Components {
        tag.update("minecraft:attribute_modifiers", |modifiers| {
            if old_format {
                modifiers.update("modifiers", |list| list.each(|m| update(m, "type")));
            } else {
                modifiers.each(|m| update(m, "type"));
            }
        });
    } else {
        tag.update("attributes", |list| list.each(|a| update(a, "id")));
    }
}

pub(super) fn prefix(node: Node, tag: &mut D) {
    transform_names(node, tag, true, |id| {
        let name = namespaced(id);
        for prefix in [
            "minecraft:generic.",
            "minecraft:horse.",
            "minecraft:player.",
            "minecraft:zombie.",
        ] {
            if let Some(path) = name.strip_prefix(prefix) {
                return format!("minecraft:{path}");
            }
        }
        id.into()
    });
}

pub(super) fn rename(node: Node, tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    transform_names(node, tag, options.old_component_format, |id| {
        lookup(id, options.renames).into()
    });
    Ok(())
}

pub(super) fn rename_legacy(
    node: Node,
    tag: &mut D,
    options: &FixOptions<'_>,
) -> Result<(), FixError> {
    let update = |value: &mut D| {
        if let Some(name) = value.as_str() {
            let next = if options.renames.is_empty() {
                lookup(name, tables::LEGACY_ATTRIBUTES)
            } else {
                lookup(name, options.renames)
            };
            if next != name {
                *value = next.into();
            }
        }
    };
    if node == Node::ItemStack {
        tag.update("tag", |tag| {
            tag.update("AttributeModifiers", |list| {
                list.each(|item| item.update("AttributeName", update))
            })
        });
    } else {
        tag.update("Attributes", |list| {
            list.each(|item| item.update("Name", update))
        });
    }
    Ok(())
}

fn convert_modifiers(input: &mut D, entity: bool) {
    let D::List(list) = input else { return };
    let mut converted: Vec<(String, D)> = Vec::new();
    for mut modifier in std::mem::take(list) {
        if entity {
            modifier.rename_fields(&[("UUID", "uuid"), ("Name", "name"), ("Amount", "amount")]);
            modifier.rename_with("Operation", "operation", |op| {
                *op = match op.as_i32().unwrap_or_default() {
                    0 => "add_value",
                    1 => "add_multiplied_base",
                    2 => "add_multiplied_total",
                    _ => "invalid",
                }
                .into();
            });
        }
        let words: Vec<_> = match modifier.get("uuid") {
            Some(D::IntArray(words)) => words.clone(),
            Some(D::List(words)) => words.iter().filter_map(D::as_i32).collect(),
            _ => Vec::new(),
        };
        let uuid = uuid_from_words(&words)
            .map(|(most, least)| (u128::from(most as u64) << 64) | u128::from(least as u64));
        let known = uuid.and_then(|id| {
            tables::MODIFIER_UUIDS
                .iter()
                .find_map(|&(key, name)| (key == id).then_some(name))
        });
        let raw_name = modifier.string("name");
        let named = lookup(
            raw_name,
            &[
                ("Random spawn bonus", "minecraft:random_spawn_bonus"),
                (
                    "Random zombie-spawn bonus",
                    "minecraft:zombie_random_spawn_bonus",
                ),
                ("Leader zombie bonus", "minecraft:leader_zombie_bonus"),
                (
                    "Zombie reinforcement callee charge",
                    "minecraft:reinforcement_callee_charge",
                ),
                (
                    "Zombie reinforcement caller charge",
                    "minecraft:reinforcement_caller_charge",
                ),
            ],
        );
        let merge = known.is_none() && named != raw_name;
        let id = if let Some(known) = known {
            known.into()
        } else if merge {
            named.into()
        } else if let Some(uuid) = uuid {
            format!(
                "minecraft:{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
                uuid >> 96,
                (uuid >> 80) as u16,
                (uuid >> 64) as u16,
                (uuid >> 48) as u16,
                uuid & 0xffff_ffff_ffff
            )
        } else {
            "minecraft:unknown".into()
        };
        modifier.remove("uuid");
        modifier.remove("name");
        modifier.set("id", D::String(id.clone()));
        if let Some((_, old)) = converted.iter_mut().find(|(key, _)| *key == id) {
            if merge {
                let sum = old.number("amount").unwrap_or_default()
                    + modifier.number("amount").unwrap_or_default();
                old.set("amount", D::Double(sum));
            } else {
                *old = modifier;
            }
        } else {
            converted.push((id, modifier));
        }
    }
    *list = converted
        .into_iter()
        .map(|(_, modifier)| modifier)
        .collect();
}

pub(super) fn modifier_ids(node: Node, tag: &mut D) {
    if node == Node::ItemStack {
        tag.update("components", |tag| {
            tag.update("minecraft:attribute_modifiers", |attrs| {
                attrs.update("modifiers", |m| convert_modifiers(m, false))
            })
        });
    } else {
        tag.rename_with("Attributes", "attributes", |list| {
            list.each(|attribute| {
                attribute.rename_fields(&[("Name", "id"), ("Base", "base")]);
                attribute.rename_with("Modifiers", "modifiers", |m| convert_modifiers(m, true));
            })
        });
    }
}

pub(super) fn base_value(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    if options.choice.is_some_and(|choice| !tag.id_is(choice)) {
        return Ok(());
    }
    let (from, to) = match tag.string("id").trim_start_matches("minecraft:") {
        "villager" | "bee" | "allay" => (48.0, 16.0),
        "llama" => (40.0, 16.0),
        "piglin_brute" => (16.0, 12.0),
        "warden" => (16.0, 24.0),
        _ if options.base_value.is_none() => return Ok(()),
        _ => (0.0, 0.0),
    };
    tag.update("attributes", |list| {
        list.each(|attribute| {
            if namespaced(attribute.string("id"))
                == options.field.unwrap_or("minecraft:follow_range")
            {
                let value = attribute.number("base").unwrap_or_default();
                let new = options
                    .base_value
                    .map_or_else(|| if value == from { to } else { value }, |f| f(value));
                attribute.set("base", D::Double(new));
            }
        })
    });
    Ok(())
}
