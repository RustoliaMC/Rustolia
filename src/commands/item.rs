//! ItemCommands uses SlotSourceArgument for both sides. Literal ranges are
//! expanded before owner dispatch, but the selected slots depend on the holder.
use super::{
    Command, CommandError, RegistrySnapshot, block, data::Selector, fill::BlockPosition,
    give::components,
};
use crate::nbt::{Compound, Tag, snbt};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;

pub const USAGE: &str = "item <replace|fill|override|modify> <entity|block> <target> <slots> <with item [count]|from source slots [modifier]|modifier>";
const INVALID: CommandError = CommandError(USAGE);
const MODIFIER: CommandError = CommandError("Invalid or unsupported item modifier");
pub(super) const ACTIONS: [&str; 4] = ["replace", "fill", "override", "modify"];

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) target: Target,
    pub(crate) slots: Slots,
    pub(crate) mode: Mode,
    pub(crate) source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Replace,
    Fill,
    Override,
    Modify,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    With(Option<Item>),
    From(Target, Slots, Vec<Modifier>),
    Modify(Vec<Modifier>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Block([i32; 3]),
    Entity(Selector),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Slots {
    pub name: String,
    pub ids: Vec<u16>,
}

const GROUPS: [(&str, u16, u16); 7] = [
    ("container.", 0, 54),
    ("hotbar.", 0, 9),
    ("inventory.", 9, 27),
    ("enderchest.", 200, 27),
    ("mob.inventory.", 300, 8),
    ("horse.", 500, 15),
    ("player.crafting.", 500, 4),
];
const FIXED: &[(&str, &[u16])] = &[
    ("contents", &[0]),
    ("weapon", &[98]),
    ("weapon.mainhand", &[98]),
    ("weapon.offhand", &[99]),
    ("weapon.*", &[98, 99]),
    ("armor.head", &[103]),
    ("armor.chest", &[102]),
    ("armor.legs", &[101]),
    ("armor.feet", &[100]),
    ("armor.body", &[105]),
    ("armor.*", &[103, 102, 101, 100, 105]),
    ("saddle", &[106]),
    ("horse.chest", &[499]),
    ("player.cursor", &[499]),
];

pub(super) fn names() -> impl Iterator<Item = String> {
    FIXED
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .chain(GROUPS.into_iter().flat_map(|(prefix, _, count)| {
            (0..count)
                .map(move |n| format!("{prefix}{n}"))
                .chain([format!("{prefix}*")])
        }))
}

impl Slots {
    pub(super) fn parse(name: &str) -> Result<Self, CommandError> {
        let ids = if let Some((_, ids)) = FIXED.iter().find(|(key, _)| name == *key) {
            ids.to_vec()
        } else {
            let (prefix, first, count) = GROUPS
                .into_iter()
                .find(|(prefix, _, _)| name.starts_with(*prefix))
                .ok_or(INVALID)?;
            let n = &name[prefix.len()..];
            if n == "*" {
                (first..first + count).collect()
            } else {
                let i = n
                    .parse::<u16>()
                    .ok()
                    .filter(|v| *v < count && v.to_string() == n)
                    .ok_or(INVALID)?;
                vec![first + i]
            }
        };
        Ok(Self {
            name: name.into(),
            ids,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Modifier {
    Count(i32, bool),
    Limit(i32, i32),
    Enchantments(Vec<(String, i32)>, bool),
    Potion(String),
    Item(String),
    Lore(Vec<Tag>, Option<usize>, Option<usize>),
    Damage(f32, bool),
    Components(Compound),
    /// A loaded item modifier, resolved by the executor against the active
    /// data packs before the stack is edited.
    Reference(String),
}

fn modifier(value: Tag) -> Result<Modifier, CommandError> {
    let Tag::Compound(mut fields) = value else {
        return Err(MODIFIER);
    };
    let Some(Tag::String(function)) = fields.remove("type").or_else(|| fields.remove("function"))
    else {
        return Err(MODIFIER);
    };
    let add = |f: &mut Compound| match f.remove("add") {
        Some(Tag::Byte(1)) => Ok(true),
        None | Some(Tag::Byte(0)) => Ok(false),
        _ => Err(MODIFIER),
    };
    let function = block::qualified(&function.to_string_lossy());
    let result = match function.as_str() {
        "minecraft:set_count" => {
            let Some(Tag::Int(count)) = fields.remove("count") else {
                return Err(MODIFIER);
            };
            Modifier::Count(count, add(&mut fields)?)
        }
        "minecraft:limit_count" => {
            let (min, max) = match fields.remove("limit") {
                Some(Tag::Int(n)) => (n, n),
                Some(Tag::Compound(mut range)) => {
                    let min = match range.remove("min") {
                        Some(Tag::Int(n)) => n,
                        None => i32::MIN,
                        _ => return Err(MODIFIER),
                    };
                    let max = match range.remove("max") {
                        Some(Tag::Int(n)) => n,
                        None => i32::MAX,
                        _ => return Err(MODIFIER),
                    };
                    if min > max || !range.is_empty() {
                        return Err(MODIFIER);
                    }
                    (min, max)
                }
                _ => return Err(MODIFIER),
            };
            Modifier::Limit(min, max)
        }
        "minecraft:set_enchantments" => {
            let mut edits = Vec::new();
            if let Some(tag) = fields.remove("enchantments") {
                let Tag::Compound(levels) = tag else {
                    return Err(MODIFIER);
                };
                for (key, value) in levels.iter() {
                    let Tag::Int(n) = value else {
                        return Err(MODIFIER);
                    };
                    edits.push((block::qualified(&key.to_string_lossy()), *n));
                }
            }
            Modifier::Enchantments(edits, add(&mut fields)?)
        }
        "minecraft:set_item" | "minecraft:set_potion" => {
            let potion = function == "minecraft:set_potion";
            let Some(Tag::String(name)) = fields.remove(if potion { "id" } else { "item" }) else {
                return Err(MODIFIER);
            };
            let id = super::stopwatch_id(&name.to_string_lossy()).ok_or(MODIFIER)?;
            if potion {
                Modifier::Potion(id)
            } else {
                Modifier::Item(id)
            }
        }
        "minecraft:set_lore" => {
            let Some(Tag::List(lines)) = fields.remove("lore") else {
                return Err(MODIFIER);
            };
            if lines.len() > 256 {
                return Err(MODIFIER);
            }
            let Some(Tag::String(mode)) = fields.remove("mode") else {
                return Err(MODIFIER);
            };
            let number = |t| match t {
                None => Ok(None),
                Some(Tag::Int(n)) if n >= 0 => Ok(Some(n as usize)),
                _ => Err(MODIFIER),
            };
            let (offset, size) = match mode.to_string_lossy().as_str() {
                "append" => (None, Some(0)),
                "replace_all" => (Some(0), Some(usize::MAX)),
                "insert" => (Some(number(fields.remove("offset"))?.unwrap_or(0)), Some(0)),
                "replace_section" => (
                    Some(number(fields.remove("offset"))?.unwrap_or(0)),
                    number(fields.remove("size"))?,
                ),
                _ => return Err(MODIFIER),
            };
            Modifier::Lore(lines, offset, size)
        }
        "minecraft:set_damage" => {
            let amount = match fields.remove("damage") {
                Some(Tag::Int(n)) => n as f32,
                Some(Tag::Float(n)) => f32::from_bits(n),
                Some(Tag::Double(n)) => f64::from_bits(n) as f32,
                _ => return Err(MODIFIER),
            };
            if !amount.is_finite() {
                return Err(MODIFIER);
            }
            Modifier::Damage(amount, add(&mut fields)?)
        }
        "minecraft:set_name" | "minecraft:set_components" => {
            let values = if function == "minecraft:set_name" {
                if let Some(target) = fields.remove("target")
                    && !matches!(target,Tag::String(t) if t=="custom_name")
                {
                    return Err(MODIFIER);
                }
                let mut names = Compound::new();
                names.insert(
                    crate::anvil::CUSTOM_NAME,
                    fields.remove("name").ok_or(MODIFIER)?,
                );
                names
            } else {
                let Some(Tag::Compound(values)) = fields.remove("components") else {
                    return Err(MODIFIER);
                };
                values
            };
            let patch = components::normalize_item_components(&values).ok_or(MODIFIER)?;
            if !patch
                .iter()
                .all(|(k, _)| components::supported(&k.to_string_lossy()))
            {
                return Err(MODIFIER);
            }
            Modifier::Components(patch)
        }
        _ => return Err(MODIFIER),
    };
    if !fields.is_empty() {
        return Err(MODIFIER);
    }
    Ok(result)
}

pub(super) fn decode_modifiers(value: Tag) -> Result<Vec<Modifier>, CommandError> {
    fn append(value: Tag, depth: u8, out: &mut Vec<Modifier>) -> Result<(), CommandError> {
        if depth > 8 || out.len() >= 32 {
            return Err(MODIFIER);
        }
        let children = match value {
            Tag::List(children) => children,
            Tag::Compound(mut fields) if matches!(fields.get("type"),Some(Tag::String(id)) if *id=="sequence"||*id=="minecraft:sequence") =>
            {
                fields.remove("type");
                let Some(Tag::List(children)) = fields.remove("functions") else {
                    return Err(MODIFIER);
                };
                if !fields.is_empty() {
                    return Err(MODIFIER);
                }
                children
            }
            one => {
                out.push(modifier(one)?);
                return Ok(());
            }
        };
        for term in children {
            append(term, depth + 1, out)?;
        }
        Ok(())
    }
    let mut out = Vec::new();
    append(value, 0, &mut out)?;
    Ok(out)
}

fn modifiers(raw: &str) -> Result<Vec<Modifier>, CommandError> {
    let raw = raw.trim_start();
    if !raw.starts_with(['{', '[']) {
        // A bare resource location names a loaded item modifier.
        let id = super::stopwatch_id(raw)
            .filter(|id| !id.ends_with(':') && !raw.contains(' '))
            .ok_or(MODIFIER)?;
        return Ok(vec![Modifier::Reference(id)]);
    }
    decode_modifiers(snbt::value(raw).map_err(|_| MODIFIER)?)
}

/// Convert a data pack JSON item modifier to the tag form the inline decoder
/// accepts. Whole numbers become ints and other numbers become doubles.
pub(crate) fn modifier_tag(value: &serde_json::Value) -> Option<Tag> {
    use serde_json::Value;
    Some(match value {
        Value::Bool(flag) => Tag::Byte(i8::from(*flag)),
        Value::Number(number) => match number.as_i64().map(i32::try_from) {
            Some(Ok(whole)) => Tag::Int(whole),
            Some(Err(_)) => return None,
            None => Tag::Double(number.as_f64()?.to_bits()),
        },
        Value::String(text) => Tag::String(text.clone().into()),
        Value::Array(values) => Tag::List(
            values
                .iter()
                .map(modifier_tag)
                .collect::<Option<Vec<_>>>()?,
        ),
        Value::Object(fields) => {
            let mut compound = Compound::new();
            for (key, value) in fields {
                compound.insert(key.as_str(), modifier_tag(value)?);
            }
            Tag::Compound(compound)
        }
        Value::Null => return None,
    })
}

/// Replace every [`Modifier::Reference`] with the modifiers of the loaded
/// definition. `lookup` returns the definition as a tag.
pub(crate) fn resolve_references(
    modifiers: Vec<Modifier>,
    lookup: impl Fn(&str) -> Option<Tag>,
) -> Result<Vec<Modifier>, CommandError> {
    let mut resolved = Vec::with_capacity(modifiers.len());
    for modifier in modifiers {
        let Modifier::Reference(id) = modifier else {
            resolved.push(modifier);
            continue;
        };
        let definition = lookup(&id).ok_or(CommandError("Unknown item modifier"))?;
        resolved.extend(decode_modifiers(definition)?);
        if resolved.len() > 32 {
            return Err(MODIFIER);
        }
    }
    Ok(resolved)
}

pub(crate) fn apply(
    stack: Option<Item>,
    modifiers: &[Modifier],
    registry: &RegistrySnapshot,
) -> io::Result<Option<Item>> {
    let Some(item) = stack else { return Ok(None) };
    let Some((mut item, count)) = apply_roll(item, modifiers.iter(), registry)? else {
        return Ok(None);
    };
    // ItemCommands.applyModifier caps a single slot. LootTable.getRandomItems
    // instead uses the unbounded count to make multiple stacks.
    let limit = item
        .metadata(registry)
        .ok_or_else(|| invalid("invalid modified item components"))?
        .max_stack_size;
    item.count = count.min(i32::from(limit)) as u8;
    crate::menu::metadata(registry, &item)?;
    Ok(Some(item))
}

pub(super) fn apply_roll<'a>(
    mut item: Item,
    modifiers: impl Iterator<Item = &'a Modifier>,
    registry: &RegistrySnapshot,
) -> io::Result<Option<(Item, i32)>> {
    crate::menu::metadata(registry, &item)?;
    let mut count = i32::from(item.count);
    for m in modifiers {
        match m {
            Modifier::Count(n, add) => count = n.wrapping_add(if *add { count } else { 0 }),
            Modifier::Limit(min, max) => count = count.clamp(*min, *max),
            Modifier::Item(id) => {
                if id == "minecraft:air" {
                    return Ok(None);
                }
                item.id = id.clone();
            }
            Modifier::Potion(id) => item.set_potion(id, registry)?,
            Modifier::Enchantments(edits, add) => {
                if item.id == "minecraft:book" {
                    item.id = "minecraft:enchanted_book".into();
                }
                let book = item.id == "minecraft:enchanted_book";
                for (id, n) in edits {
                    let old = if book {
                        item.stored_enchantment(id)
                    } else {
                        item.enchantment(id)
                    };
                    let level = n
                        .wrapping_add(if *add { i32::from(old) } else { 0 })
                        .clamp(0, 255) as u8;
                    if book {
                        item.set_stored_enchantment(id, level, registry)?;
                    } else {
                        item.set_enchantment(id, level, registry)?;
                    }
                }
            }
            Modifier::Lore(add, offset, size) => {
                let mut fields = item.components().clone();
                let mut lines = match fields.remove(Item::LORE) {
                    Some(Tag::List(old)) => old,
                    None => Vec::new(),
                    _ => return Err(invalid("Invalid item lore")),
                };
                let start = offset.unwrap_or(lines.len());
                let end = start
                    .saturating_add(size.unwrap_or(add.len()))
                    .min(lines.len());
                if start > lines.len() || lines.len() - (end - start) + add.len() > 256 {
                    continue;
                }
                lines.splice(start..end, add.iter().cloned());
                if !lines.is_empty() {
                    fields.insert(Item::LORE, Tag::List(lines));
                }
                let Tag::Compound(mut data) = item.compound(None) else {
                    return Err(invalid("Invalid stack"));
                };
                data.insert("components", Tag::Compound(fields));
                item = Item::parse(&data)?;
            }
            Modifier::Damage(amount, add) if !item.unbreakable() => {
                let meta = item
                    .metadata(registry)
                    .ok_or_else(|| invalid("invalid modified item components"))?;
                if meta.max_damage == 0 {
                    continue;
                }
                let max = meta.max_damage as f32;
                let base = if *add {
                    1. - item.damage() as f32 / max
                } else {
                    0.
                };
                item.set_damage(((1. - (*amount + base).clamp(0., 1.)) * max).floor() as u32)?;
            }
            Modifier::Damage(..) => {}
            Modifier::Reference(id) => {
                return Err(io::Error::other(format!("Unresolved item modifier {id}")));
            }
            Modifier::Components(patch) => {
                let Tag::Compound(mut data) = item.compound(None) else {
                    return Err(invalid("Invalid stack"));
                };
                let mut fields = item.components().clone();
                for (key, value) in patch.iter() {
                    fields.insert(key.clone(), value.clone());
                }
                data.insert("components", Tag::Compound(fields));
                item = Item::parse(&data)?;
            }
        }
    }
    if count <= 0 {
        return Ok(None);
    }
    Ok(Some((item, count)))
}

pub(super) fn word<'a>(s: &mut &'a str) -> &'a str {
    let (first, rest) = s.split_once(' ').unwrap_or((*s, ""));
    *s = rest.trim_start_matches(' ');
    first
}

pub(super) fn target(
    input: &mut &str,
    origin: impl Into<crate::command_args::coordinates::CoordinateSource> + Copy,
) -> Result<(Target, Slots), CommandError> {
    let target = match word(input) {
        "entity" => Target::Entity(Selector::read_entities(input, true).map_err(|_| INVALID)?),
        "block" => {
            let (pos, rest) = BlockPosition::parse(input)?;
            *input = rest.trim_start_matches(' ');
            Target::Block(pos.resolve(origin)?)
        }
        _ => return Err(INVALID),
    };
    Ok((target, Slots::parse(word(input))?))
}

pub(super) fn parse(
    mut input: &str,
    origin: impl Into<crate::command_args::coordinates::CoordinateSource> + Copy,
    registry: &RegistrySnapshot,
) -> Result<Command, CommandError> {
    let mode = match word(&mut input) {
        "replace" => Mode::Replace,
        "fill" => Mode::Fill,
        "override" => Mode::Override,
        "modify" => Mode::Modify,
        _ => return Err(INVALID),
    };
    let (target, slots) = target(&mut input, origin)?;
    let source = if mode == Mode::Modify {
        Source::Modify(modifiers(input)?)
    } else {
        match word(&mut input) {
            "with" => {
                let (raw, patch, tail) = components::parse(input, registry)?;
                let count = if tail.is_empty() {
                    1
                } else {
                    let token = tail.trim_start();
                    token
                        .parse::<u8>()
                        .ok()
                        .filter(|n| !token.starts_with('+') && (1..=99).contains(n))
                        .ok_or(INVALID)?
                };
                let id = block::qualified(raw);
                if id == "minecraft:air" && patch.is_empty() {
                    Source::With(None)
                } else {
                    let mut item = components::item(&id, &patch, registry)?;
                    item.count = count;
                    crate::menu::metadata(registry, &item)
                        .map_err(|_| CommandError("Invalid item stack size"))?;
                    Source::With(Some(item))
                }
            }
            "from" => {
                let (source, slots) = self::target(&mut input, origin)?;
                Source::From(
                    source,
                    slots,
                    if input.is_empty() {
                        vec![]
                    } else {
                        modifiers(input)?
                    },
                )
            }
            _ => return Err(INVALID),
        }
    };
    Ok(Command::Item(Box::new(Request {
        target,
        slots,
        mode,
        source,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse_item(input: &str) -> Result<Request, CommandError> {
        let registry = crate::registry::terrain_registry(&[]);
        match parse(input, [0.; 3], &registry)? {
            Command::Item(request) => Ok(*request),
            other => panic!("expected an item command: {other:?}"),
        }
    }

    fn pack_definition(id: &str) -> Option<Tag> {
        let json = match id {
            "demo:grow" => json!({"function": "minecraft:set_count", "count": 3, "add": true}),
            "demo:chain" => json!([
                {"function": "minecraft:set_count", "count": 2},
                {"function": "minecraft:limit_count", "limit": {"max": 5}},
            ]),
            "demo:damage" => json!({"function": "minecraft:set_damage", "damage": 0.25}),
            _ => return None,
        };
        modifier_tag(&json)
    }

    #[test]
    fn modify_accepts_inline_modifiers_and_named_references() {
        let request = parse_item(
            "modify entity @s weapon.mainhand {function:\"minecraft:set_count\",count:4}",
        )
        .unwrap();
        assert_eq!(request.mode, Mode::Modify);
        assert_eq!(
            request.source,
            Source::Modify(vec![Modifier::Count(4, false)])
        );
        let request = parse_item("modify block 1 2 3 container.0 demo:grow").unwrap();
        assert_eq!(
            request.source,
            Source::Modify(vec![Modifier::Reference("demo:grow".into())])
        );
        let request =
            parse_item("replace entity @s container.1 from entity @s container.0 grow").unwrap();
        assert!(matches!(
            request.source,
            Source::From(_, _, modifiers)
                if modifiers == [Modifier::Reference("minecraft:grow".into())]
        ));
        for bad in [
            "modify entity @s weapon",
            "modify entity @s weapon.mainhand two words",
            "modify entity @s weapon.mainhand Bad:Id",
            "modify entity @s weapon.mainhand demo:",
            "modify entity @s weapon.mainhand {function:\"minecraft:nope\"}",
        ] {
            assert!(parse_item(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn loaded_modifiers_resolve_in_order_and_unknown_ones_fail() {
        let resolved = resolve_references(
            vec![
                Modifier::Limit(1, 9),
                Modifier::Reference("demo:chain".into()),
                Modifier::Reference("demo:grow".into()),
                Modifier::Reference("demo:damage".into()),
            ],
            pack_definition,
        )
        .unwrap();
        assert_eq!(
            resolved,
            [
                Modifier::Limit(1, 9),
                Modifier::Count(2, false),
                Modifier::Limit(i32::MIN, 5),
                Modifier::Count(3, true),
                Modifier::Damage(0.25, false),
            ]
        );
        let error = resolve_references(
            vec![Modifier::Reference("demo:missing".into())],
            pack_definition,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "Unknown item modifier");
        // Nothing is left unresolved for the stack editor.
        assert!(!resolved.iter().any(|m| matches!(m, Modifier::Reference(_))));
    }

    #[test]
    fn json_definitions_convert_to_modifier_tags() {
        assert_eq!(modifier_tag(&json!(true)), Some(Tag::Byte(1)));
        assert_eq!(modifier_tag(&json!(7)), Some(Tag::Int(7)));
        assert_eq!(
            modifier_tag(&json!(0.5)),
            Some(Tag::Double(0.5f64.to_bits()))
        );
        assert_eq!(modifier_tag(&json!(null)), None);
        assert_eq!(modifier_tag(&json!(i64::MAX)), None);
        assert_eq!(modifier_tag(&json!([1, null])), None);
    }
}
