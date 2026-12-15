//! Block entity changes made by a matching processor rule.

use std::io;

use crate::{
    nbt::{Compound, Tag},
    packs::ResourceId,
    random::RandomSource,
};

use super::codec::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleBlockEntityModifierType {
    Passthrough,
    Clear,
    AppendStatic,
    AppendLoot,
}

impl RuleBlockEntityModifierType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Passthrough => "passthrough",
            Self::Clear => "clear",
            Self::AppendStatic => "append_static",
            Self::AppendLoot => "append_loot",
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum RuleBlockEntityModifier {
    #[default]
    Passthrough,
    Clear,
    AppendStatic(Compound),
    AppendLoot(ResourceId),
}

impl RuleBlockEntityModifier {
    pub const fn kind(&self) -> RuleBlockEntityModifierType {
        match self {
            Self::Passthrough => RuleBlockEntityModifierType::Passthrough,
            Self::Clear => RuleBlockEntityModifierType::Clear,
            Self::AppendStatic(_) => RuleBlockEntityModifierType::AppendStatic,
            Self::AppendLoot(_) => RuleBlockEntityModifierType::AppendLoot,
        }
    }

    pub fn apply(
        &self,
        random: &mut impl RandomSource,
        existing: Option<Compound>,
    ) -> Option<Compound> {
        match self {
            Self::Passthrough => existing,
            Self::Clear => Some(Compound::new()),
            Self::AppendStatic(data) => {
                let mut result = existing.unwrap_or_default();
                merge(&mut result, data);
                Some(result)
            }
            Self::AppendLoot(table) => {
                let mut result = existing.unwrap_or_default();
                result.insert("LootTable", id_tag(table));
                result.insert("LootTableSeed", Tag::Long(random.next_long()));
                Some(result)
            }
        }
    }
}

fn merge(existing: &mut Compound, added: &Compound) {
    for (key, tag) in added.iter() {
        if let (Some(Tag::Compound(old)), Tag::Compound(new)) =
            (existing.get_mut_utf16(key.as_utf16()), tag)
        {
            merge(old, new);
        } else {
            existing.insert(key.clone(), tag.clone());
        }
    }
}

impl TemplateCodec for RuleBlockEntityModifier {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        Ok(match vanilla_dispatch(map, "type")?.as_str() {
            "passthrough" => Self::Passthrough,
            "clear" => Self::Clear,
            "append_static" => Self::AppendStatic(object(field(map, "data")?)?.clone()),
            "append_loot" => Self::AppendLoot(id(field(map, "loot_table")?)?),
            name => return Err(invalid(format!("unknown block entity modifier {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let mut map = tagged("type", self.kind().name());
        match self {
            Self::AppendStatic(data) => {
                map.insert("data", Tag::Compound(data.clone()));
            }
            Self::AppendLoot(table) => {
                map.insert("loot_table", id_tag(table));
            }
            Self::Clear | Self::Passthrough => {}
        }
        Ok(Tag::Compound(map))
    }
}
