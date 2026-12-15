//! Literal slot ranges and data-driven slot sources.

use super::{
    Argument, Reader, Result,
    resources::{InlineRegistry, ResourceOrId, ResourceOrIdArgument},
};
use crate::nbt::Tag;
use std::fmt::Display;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotRange {
    pub name: String,
    pub slots: Vec<u16>,
}

const GROUPS: &[(&str, u16, u16)] = &[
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

impl SlotRange {
    pub fn by_name(name: &str) -> Option<Self> {
        let slots = if let Some((_, slots)) = FIXED.iter().find(|(id, _)| *id == name) {
            slots.to_vec()
        } else {
            let (suffix, offset, count) = GROUPS.iter().find_map(|(prefix, offset, count)| {
                name.strip_prefix(prefix)
                    .map(|suffix| (suffix, *offset, *count))
            })?;
            if suffix == "*" {
                (offset..offset + count).collect()
            } else {
                let n = suffix.parse::<u16>().ok()?;
                if n >= count || n.to_string() != suffix {
                    return None;
                }
                vec![offset + n]
            }
        };
        Some(Self {
            name: name.into(),
            slots,
        })
    }

    pub fn names(single: bool) -> impl Iterator<Item = String> {
        FIXED
            .iter()
            .filter(move |(_, ids)| !single || ids.len() == 1)
            .map(|(name, _)| (*name).to_owned())
            .chain(GROUPS.iter().flat_map(move |(prefix, _, count)| {
                (0..*count)
                    .map(move |n| format!("{prefix}{n}"))
                    .chain((!single).then(|| format!("{prefix}*")))
            }))
    }
}

pub struct SlotArgument;
pub struct SlotsArgument;

impl Argument for SlotArgument {
    type Output = u16;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<u16> {
        let range = SlotsArgument.parse(reader)?;
        match range.slots.as_slice() {
            &[slot] => Ok(slot),
            _ => Err(reader.error("slot.only_single_allowed", vec![range.name])),
        }
    }
}

impl Argument for SlotsArgument {
    type Output = SlotRange;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<SlotRange> {
        let name = reader.take_while(|ch| ch != ' ');
        SlotRange::by_name(name).ok_or_else(|| reader.error("slot.unknown", vec![name.into()]))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlotSource<T> {
    Literal(SlotRange),
    Registered(T),
    Inline(T),
}

pub struct SlotSourceArgument<R, D> {
    holder: ResourceOrIdArgument<R, D>,
}

impl<R, D> SlotSourceArgument<R, D> {
    pub fn new(lookup: R, decode: D) -> Self {
        Self {
            holder: ResourceOrIdArgument {
                kind: InlineRegistry::SlotSource,
                lookup: Some(lookup),
                decode,
            },
        }
    }
}

impl<T, E: Display, R: Fn(&str) -> Option<T>, D: Fn(&Tag) -> std::result::Result<T, E>> Argument
    for SlotSourceArgument<R, D>
{
    type Output = SlotSource<T>;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Self::Output> {
        let start = reader.offset();
        let name = reader.take_while(|ch| ch != ' ');
        if let Some(range) = SlotRange::by_name(name) {
            return Ok(SlotSource::Literal(range));
        }
        reader.reset(start);
        match self.holder.parse(reader)? {
            Some(ResourceOrId::Reference(value)) => Ok(SlotSource::Registered(value)),
            Some(ResourceOrId::Inline(value)) => Ok(SlotSource::Inline(value)),
            None => unreachable!("slot source supplies a registry lookup"),
        }
    }
}
