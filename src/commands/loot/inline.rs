//! The item/empty subset of ResourceOrIdArgument. An inline table is a
//! value. It cannot execute commands, read paths or load other registries.
use super::{CommandError, Item, RegistrySnapshot, components, item, stopwatch_id};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;

const INVALID: CommandError = CommandError("Invalid or unsupported inline loot table");
const MAX_STACKS: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table {
    pub(crate) sequence: Option<String>,
    pools: Vec<Pool>,
    modifiers: Vec<item::Modifier>,
}

#[derive(Clone, Debug, PartialEq)]
struct Pool {
    min: i32,
    max: i32,
    entries: Vec<Entry>,
    total: i32,
    modifiers: Vec<item::Modifier>,
}
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    item: Option<Item>,
    weight: i32,
    modifiers: Vec<item::Modifier>,
}

fn name(tag: Tag) -> Result<String, CommandError> {
    let Tag::String(name) = tag else {
        return Err(INVALID);
    };
    stopwatch_id(&name.to_string_lossy()).ok_or(INVALID)
}
fn number(tag: Tag) -> Result<i32, CommandError> {
    match tag {
        Tag::Int(n) => Ok(n),
        _ => Err(INVALID),
    }
}
fn modifiers(fields: &mut Compound) -> Result<Vec<item::Modifier>, CommandError> {
    let Some(raw) = fields.remove("modifier") else {
        return Ok(Vec::new());
    };
    item::decode_modifiers(raw)
}
fn rolls(value: Tag) -> Result<(i32, i32), CommandError> {
    let pair = match value {
        Tag::Int(n) => (n, n),
        Tag::Compound(mut range) => {
            let kind = name(range.remove("type").ok_or(INVALID)?)?;
            let pair = match kind.as_str() {
                "minecraft:constant" => {
                    let n = number(range.remove("value").ok_or(INVALID)?)?;
                    (n, n)
                }
                "minecraft:uniform" => {
                    let min = number(range.remove("min").ok_or(INVALID)?)?;
                    let max = number(range.remove("max").ok_or(INVALID)?)?;
                    (min, max.max(min))
                }
                _ => return Err(INVALID),
            };
            if !range.is_empty() {
                return Err(INVALID);
            }
            pair
        }
        _ => return Err(INVALID),
    };
    if pair.0 < 0 || pair.1 > MAX_STACKS as i32 {
        return Err(INVALID);
    }
    Ok(pair)
}

impl Table {
    pub(super) fn parse(
        mut fields: Compound,
        registry: &RegistrySnapshot,
    ) -> Result<Self, CommandError> {
        let sequence = fields.remove("random_sequence").map(name).transpose()?;
        // The caller always creates a CHEST or FISHING loot context.
        if let Some(ty) = fields.remove("type") {
            name(ty)?;
        }
        let modifiers = modifiers(&mut fields)?;
        let pools = match fields.remove("pools") {
            Some(Tag::List(values)) => values,
            None => Vec::new(),
            _ => return Err(INVALID),
        };
        if !fields.is_empty() {
            return Err(INVALID);
        }
        let pools = pools
            .into_iter()
            .map(|tag| Pool::parse(tag, registry))
            .collect::<Result<Vec<_>, _>>()?;
        if pools.iter().map(|p| p.max as usize).sum::<usize>() > MAX_STACKS {
            return Err(INVALID);
        }
        Ok(Self {
            sequence,
            pools,
            modifiers,
        })
    }

    pub(crate) fn roll(
        &self,
        rng: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Item>> {
        let mut items = Vec::new();
        for pool in &self.pools {
            let rolls = if pool.min == pool.max {
                pool.min
            } else {
                rng.next_int_inclusive(pool.min, pool.max)
            };
            if pool.total == 0 {
                continue;
            }
            for _ in 0..rolls {
                let mut draw = if pool.entries.len() == 1 {
                    0
                } else {
                    rng.next_bounded(pool.total)
                };
                let entry = pool
                    .entries
                    .iter()
                    .find(|e| {
                        draw -= e.weight;
                        draw < 0
                    })
                    .ok_or_else(|| invalid("Invalid loot weights"))?;
                let Some(stack) = &entry.item else { continue };
                let modifiers = entry
                    .modifiers
                    .iter()
                    .chain(&pool.modifiers)
                    .chain(&self.modifiers);
                let Some((mut item, count)) = item::apply_roll(stack.clone(), modifiers, registry)?
                else {
                    continue;
                };
                let max = item
                    .metadata(registry)
                    .ok_or_else(|| invalid("Unknown loot item"))?
                    .max_stack_size as usize;
                if max == 0 || (count as usize).div_ceil(max) > MAX_STACKS - items.len() {
                    return Err(invalid("Inline loot table produces too many stacks"));
                }
                let mut remaining = count as usize;
                while remaining > 0 {
                    item.count = remaining.min(max) as u8;
                    crate::drops::stack_limit(&item, registry)?;
                    remaining -= item.count as usize;
                    items.push(item.clone());
                }
            }
        }
        Ok(items)
    }
}
impl Pool {
    fn parse(tag: Tag, registry: &RegistrySnapshot) -> Result<Self, CommandError> {
        let Tag::Compound(mut fields) = tag else {
            return Err(INVALID);
        };
        let (min, max) = rolls(fields.remove("rolls").ok_or(INVALID)?)?;
        if let Some(bonus) = fields.remove("bonus_rolls")
            && !matches!(bonus, Tag::Int(_) | Tag::Float(_) | Tag::Double(_))
        {
            return Err(INVALID);
        }
        let Some(Tag::List(list)) = fields.remove("entries") else {
            return Err(INVALID);
        };
        let modifiers = modifiers(&mut fields)?;
        if !fields.is_empty() {
            return Err(INVALID);
        }
        let mut total = 0i32;
        let mut entries = Vec::new();
        for tag in list {
            let entry = Entry::parse(tag, registry)?;
            if entry.weight > 0 {
                total = total.checked_add(entry.weight).ok_or(INVALID)?;
                entries.push(entry);
            }
        }
        Ok(Self {
            min,
            max,
            total,
            entries,
            modifiers,
        })
    }
}
impl Entry {
    fn parse(tag: Tag, registry: &RegistrySnapshot) -> Result<Self, CommandError> {
        let Tag::Compound(mut fields) = tag else {
            return Err(INVALID);
        };
        let kind = name(fields.remove("type").ok_or(INVALID)?)?;
        let weight = fields
            .remove("weight")
            .map(number)
            .transpose()?
            .unwrap_or(1);
        // Quality affects only non-zero luck.
        if let Some(q) = fields.remove("quality") {
            number(q)?;
        }
        let modifiers = modifiers(&mut fields)?;
        let item = match kind.as_str() {
            "minecraft:item" => {
                let id = name(fields.remove("name").ok_or(INVALID)?)?;
                if id == "minecraft:air" {
                    None
                } else {
                    Some(components::item(&id, &Compound::new(), registry)?)
                }
            }
            "minecraft:empty" => None,
            _ => return Err(INVALID),
        };
        if !fields.is_empty() {
            return Err(INVALID);
        }
        Ok(Self {
            item,
            weight,
            modifiers,
        })
    }
}
