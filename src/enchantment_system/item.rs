use super::{EnchantmentRegistry, EquipmentSlot, HolderLookup, codec};
use crate::{
    chat::Component,
    components::{ComponentValueCodec, DataComponentGetter, predicates::HolderSet},
    enchantments::{ACTIVE, REGISTRY, STORED},
    nbt::{Compound, Tag},
    player_data::Item,
    protocol::{put_string, put_varint, read_string, varint},
    registry::RegistrySnapshot,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Enchantable(i32);

impl Enchantable {
    pub fn new(value: i32) -> io::Result<Self> {
        if value > 0 {
            Ok(Self(value))
        } else {
            Err(codec::invalid("enchantable value must be positive"))
        }
    }

    pub fn from_json(json: &Value) -> io::Result<Self> {
        Self::new(codec::integer(codec::required(json, "value")?)?)
    }

    pub fn to_json(self) -> Value {
        json!({"value": self.0})
    }

    pub fn value(self) -> i32 {
        self.0
    }

    pub fn read_stream(input: &mut impl io::Read) -> io::Result<Self> {
        Self::new(varint(input, 5)? as i32)
    }

    pub fn write_stream(self, output: &mut Vec<u8>) {
        put_varint(output, self.0 as usize);
    }

    pub fn from_components(components: &dyn DataComponentGetter) -> Option<Self> {
        let Tag::Compound(fields) = components.get("minecraft:enchantable")? else {
            return None;
        };
        match fields.get("value")? {
            Tag::Byte(n) => Self::new(i32::from(*n)).ok(),
            Tag::Short(n) => Self::new(i32::from(*n)).ok(),
            Tag::Int(n) => Self::new(*n).ok(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repairable {
    pub items: HolderSet,
}

impl Repairable {
    const REGISTRY: &'static str = "minecraft:item";

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let items = HolderSet::from_json(codec::required(value, "items")?)?;
        codec::validate_set(&items, Self::REGISTRY, codecs)?;
        Ok(Self { items })
    }

    pub fn to_json(&self) -> Value {
        json!({"items": codec::holder_json(&self.items)})
    }

    pub fn is_valid_repair_item(&self, item: &Item, tags: &impl HolderLookup) -> bool {
        self.items.contains(tags, Self::REGISTRY, &item.id)
    }

    pub fn read_stream(input: &mut &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let count = varint(input, 5)?;
        let items = if count == 0 {
            let tag = codec::identifier(read_string(input, 32767)?)?;
            registry.validate_holder(Self::REGISTRY, &tag, true)?;
            HolderSet::Tag(tag)
        } else {
            let mut ids = Vec::new();
            for _ in 1..count {
                ids.push(read_holder(input, Self::REGISTRY, registry)?);
            }
            HolderSet::Direct(ids)
        };
        Ok(Self { items })
    }

    pub fn write_stream(
        &self,
        output: &mut Vec<u8>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        codec::validate_set(&self.items, Self::REGISTRY, registry)?;
        match &self.items {
            HolderSet::Tag(tag) => {
                put_varint(output, 0);
                put_string(output, tag);
            }
            HolderSet::Direct(ids) => {
                put_varint(output, ids.len() + 1);
                for id in ids {
                    write_holder(output, id, Self::REGISTRY, registry)?;
                }
            }
        }
        Ok(())
    }
}

fn read_holder(
    input: &mut impl io::Read,
    table: &str,
    registry: &RegistrySnapshot,
) -> io::Result<String> {
    registry
        .name(table, varint(input, 5)?)
        .map(str::to_owned)
        .ok_or_else(|| codec::invalid("unknown registry holder"))
}

fn write_holder(
    output: &mut Vec<u8>,
    id: &str,
    table: &str,
    registry: &RegistrySnapshot,
) -> io::Result<()> {
    let id = registry
        .id(table, id)
        .ok_or_else(|| codec::invalid("unknown registry holder"))?;
    put_varint(output, id as usize);
    Ok(())
}

pub struct EnchantedItemInUse<'a> {
    pub item: &'a mut Item,
    pub slot: Option<EquipmentSlot>,
    pub owner: Option<u64>,
    pub on_break: &'a mut dyn FnMut(&Item),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnchantmentInstance {
    pub enchantment: String,
    pub level: i32,
}

impl EnchantmentInstance {
    pub fn weight(&self, registry: &EnchantmentRegistry) -> Option<i32> {
        registry
            .get(&self.enchantment)
            .map(|enchantment| enchantment.weight())
    }
}

/// Paper sorts holders by registered name for iteration and tooltips.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ItemEnchantments(BTreeMap<String, u8>);

impl ItemEnchantments {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let mut entries = BTreeMap::new();
        for (id, value) in codec::object(value)? {
            let id = codec::identifier(id)?;
            let level = u8::try_from(codec::integer(value)?).map_err(codec::invalid)?;
            codecs.validate_holder(REGISTRY, &id, false)?;
            if level == 0 || entries.insert(id, level).is_some() {
                return Err(codec::invalid(
                    "expected a unique enchantment with level 1..=255",
                ));
            }
        }
        Ok(Self(entries))
    }

    pub fn to_json(&self) -> io::Result<Value> {
        if self.0.values().any(|&level| level == 0) {
            return Err(codec::invalid(
                "persistent enchantments require levels 1..=255",
            ));
        }
        Ok(json!(self.0))
    }

    pub fn from_nbt(value: &Tag) -> io::Result<Self> {
        let Tag::Compound(levels) = value else {
            return Err(codec::invalid("expected enchantment map"));
        };
        let mut entries = BTreeMap::new();
        for (key, value) in levels.iter() {
            let Tag::Int(level @ 0..=255) = value else {
                return Err(codec::invalid("invalid enchantment level"));
            };
            let id = codec::identifier(&key.to_string_lossy())?;
            entries.insert(id, *level as u8);
        }
        Ok(Self(entries))
    }

    pub fn to_nbt(&self) -> Compound {
        self.iter()
            .map(|(id, level)| (id, Tag::Int(i32::from(level))))
            .collect()
    }

    pub fn read_stream(input: &mut impl io::Read, registry: &RegistrySnapshot) -> io::Result<Self> {
        let count = varint(input, 5)?;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let id = read_holder(input, REGISTRY, registry)?;
            let level = u8::try_from(varint(input, 5)?).map_err(codec::invalid)?;
            entries.insert(id, level);
        }
        Ok(Self(entries))
    }

    pub fn write_stream(
        &self,
        output: &mut Vec<u8>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        for id in self.0.keys() {
            registry.validate_holder(REGISTRY, id, false)?;
        }
        put_varint(output, self.len());
        for (id, level) in self.iter() {
            write_holder(output, id, REGISTRY, registry)?;
            put_varint(output, usize::from(level));
        }
        Ok(())
    }

    pub fn component_key(item: &Item) -> &'static str {
        if item.id == "minecraft:enchanted_book" {
            STORED
        } else {
            ACTIVE
        }
    }

    pub fn active(components: &dyn DataComponentGetter) -> io::Result<Self> {
        Self::for_component(components, ACTIVE)
    }

    pub fn for_crafting(item: &Item, components: &dyn DataComponentGetter) -> io::Result<Self> {
        Self::for_component(components, Self::component_key(item))
    }

    pub fn has_any(components: &dyn DataComponentGetter) -> io::Result<bool> {
        Ok(!Self::active(components)?.is_empty()
            || !Self::for_component(components, STORED)?.is_empty())
    }

    fn for_component(components: &dyn DataComponentGetter, key: &str) -> io::Result<Self> {
        components
            .get(key)
            .map(Self::from_nbt)
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub fn set_on(&self, item: &mut Item) {
        item.set_exact_levels(Self::component_key(item), self.to_nbt());
    }

    pub fn level(&self, id: &str) -> u8 {
        codec::identifier(id)
            .ok()
            .and_then(|id| self.0.get(&id))
            .copied()
            .unwrap_or_default()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, u8)> {
        self.0.iter().map(|(id, level)| (id.as_str(), *level))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, id: &str, level: i32) -> io::Result<()> {
        let id = codec::identifier(id)?;
        if level <= 0 {
            self.0.remove(&id);
        } else {
            self.0.insert(id, level.min(255) as u8);
        }
        Ok(())
    }

    pub fn upgrade(&mut self, id: &str, level: i32) -> io::Result<()> {
        if level > i32::from(self.level(id)) {
            self.set(id, level)?;
        }
        Ok(())
    }

    pub fn remove_if(&mut self, mut remove: impl FnMut(&str) -> bool) {
        self.0.retain(|id, _| !remove(id));
    }

    pub fn tooltip(
        &self,
        registry: &EnchantmentRegistry,
        tags: &impl HolderLookup,
    ) -> Vec<Component> {
        let order = tags.members(REGISTRY, "minecraft:tooltip_order");
        order
            .iter()
            .filter_map(|id| {
                let level = self.level(id);
                (level > 0).then_some((id.as_str(), level))
            })
            .chain(
                self.iter()
                    .filter(|(id, _)| !order.iter().any(|ordered| ordered == id)),
            )
            .filter_map(|(id, level)| {
                registry.get(id).map(|effect| {
                    effect.full_name(
                        i32::from(level),
                        tags.in_tag(REGISTRY, "minecraft:curse", id),
                    )
                })
            })
            .collect()
    }
}
