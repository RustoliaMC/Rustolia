//! DamageResistant uses HolderSetCodec. Named sets retain their identity in
//! component patches. A direct empty set overrides even a fireproof prototype.
use super::{Compound, Item, Tag, invalid, valid_identifier};
use crate::registry::RegistrySnapshot;
use std::{io, sync::Arc};

impl Item {
    pub(crate) const DAMAGE_RESISTANT: &str = "minecraft:damage_resistant";
    pub(crate) const DAMAGE_TABLE: &str = "minecraft:damage_type";
    pub(crate) const MAX_DAMAGE_TYPES: usize = 256;

    pub(crate) fn fireproof_default(&self) -> bool {
        self.id == "minecraft:ancient_debris"
            || (self.id.starts_with("minecraft:netherite_")
                && self.id != "minecraft:netherite_upgrade_smithing_template")
    }

    pub(super) fn normalize_resistance(&mut self) {
        let Some(Tag::Compound(fields)) = self.components.get(Self::DAMAGE_RESISTANT) else {
            return;
        };
        if fields.len() == 1
            && let Some(Tag::String(tag)) = fields.get("types")
            && ((*tag == "#minecraft:is_fire" && self.fireproof_default())
                || (*tag == "#minecraft:is_explosion" && self.id == "minecraft:nether_star"))
        {
            self.components.remove(Self::DAMAGE_RESISTANT);
        }
    }

    pub(crate) fn set_resistance(
        &mut self,
        types: Tag,
        template: bool,
        registry: &RegistrySnapshot,
    ) -> bool {
        let mut fields = Compound::new();
        fields.insert("types", types);
        self.components
            .insert(Self::DAMAGE_RESISTANT, Tag::Compound(fields));
        if !self.valid_resistance(Some(registry)) {
            return false;
        }
        if !template {
            self.normalize_resistance();
        }
        true
    }

    pub(crate) fn valid_resistance(&self, registry: Option<&RegistrySnapshot>) -> bool {
        let Some(Tag::Compound(fields)) = self.components.get(Self::DAMAGE_RESISTANT) else {
            return false;
        };
        let valid = |tag: &Tag, allow_tag: bool| {
            let Tag::String(name) = tag else { return false };
            let Ok(name) = String::from_utf16(name.as_utf16()) else {
                return false;
            };
            let group = name.strip_prefix('#');
            let id = group.unwrap_or(&name);
            id.split_once(':')
                .is_some_and(|(ns, path)| valid_identifier(ns, path))
                && if group.is_some() {
                    allow_tag && registry.is_none_or(|r| r.damage_tag(id).is_some())
                } else {
                    registry.is_none_or(|r| r.id(Self::DAMAGE_TABLE, id).is_some())
                }
        };
        fields.len() == 1
            && match fields.get("types") {
                Some(Tag::List(entries)) => {
                    entries.len() <= Self::MAX_DAMAGE_TYPES
                        && entries.iter().all(|t| valid(t, false))
                }
                Some(tag) => valid(tag, true),
                None => false,
            }
    }

    // Resolve once per change of ground stack. The environmental contact
    // paths use damage resource keys, independent of the order of registries.
    pub(crate) fn resolved_resistance(
        &self,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Arc<[String]>>> {
        let Some(Tag::Compound(fields)) = self.components.get(Self::DAMAGE_RESISTANT) else {
            return Ok(None);
        };
        let malformed = || invalid("invalid damage resistance types");
        let keys = match fields.get("types") {
            Some(Tag::String(name)) => {
                let key = name.to_string_lossy();
                if let Some(tag) = key.strip_prefix('#') {
                    registry
                        .damage_tag(tag)
                        .ok_or_else(malformed)?
                        .iter()
                        .map(|&id| {
                            registry
                                .name(Self::DAMAGE_TABLE, id)
                                .map(str::to_owned)
                                .ok_or_else(malformed)
                        })
                        .collect::<io::Result<Vec<_>>>()?
                } else {
                    vec![key]
                }
            }
            Some(Tag::List(entries)) => entries
                .iter()
                .map(|entry| match entry {
                    Tag::String(name) => Ok(name.to_string_lossy()),
                    _ => Err(malformed()),
                })
                .collect::<io::Result<Vec<_>>>()?,
            _ => return Err(malformed()),
        };
        Ok(Some(keys.into()))
    }
}
