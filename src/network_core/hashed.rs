use super::{Identifier, NetworkError, PacketReader, PacketWriter, Result, codec::StreamCodec};
use crate::{
    components::{DataComponentPatch, PatchEntry},
    nbt::Tag,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

const COMPONENT_REGISTRY: &str = "minecraft:data_component_type";
const ITEM_REGISTRY: &str = "minecraft:item";

pub trait HashGenerator {
    fn hash_component(&self, component: &str, value: &Tag) -> i32;
}

impl<F: Fn(&str, &Tag) -> i32> HashGenerator for F {
    fn hash_component(&self, component: &str, value: &Tag) -> i32 {
        self(component, value)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HashedPatchMap {
    pub added_components: BTreeMap<Identifier, i32>,
    pub removed_components: BTreeSet<Identifier>,
}

impl HashedPatchMap {
    pub const MAX_COMPONENTS: usize = 256;

    pub fn create(patch: &DataComponentPatch, hasher: &impl HashGenerator) -> Result<Self> {
        let mut hashes = Self::default();
        for (id, entry) in normalized_patch(patch)? {
            match entry {
                PatchEntry::Set(value) => {
                    let hash = hasher.hash_component(id.as_str(), value);
                    hashes.added_components.insert(id, hash);
                }
                PatchEntry::Remove(_) => {
                    hashes.removed_components.insert(id);
                }
            }
        }
        Ok(hashes)
    }

    pub fn matches(&self, patch: &DataComponentPatch, hasher: &impl HashGenerator) -> bool {
        let Ok(entries) = normalized_patch(patch) else {
            return false;
        };
        let mut added = Vec::new();
        let mut removed_count = 0;
        for (id, entry) in entries {
            match entry {
                PatchEntry::Set(value) => added.push((id, value)),
                PatchEntry::Remove(_) => {
                    if !self.removed_components.contains(&id) {
                        return false;
                    }
                    removed_count += 1;
                }
            }
        }
        if removed_count != self.removed_components.len()
            || added.len() != self.added_components.len()
        {
            return false;
        }
        for (id, value) in added {
            let Some(expected) = self.added_components.get(&id) else {
                return false;
            };
            if hasher.hash_component(id.as_str(), value) != *expected {
                return false;
            }
        }
        true
    }

    pub fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        let mut patch = Self::default();
        for _ in 0..input.read_count("added components", Self::MAX_COMPONENTS)? {
            let component = input.read_registry_entry(COMPONENT_REGISTRY)?;
            patch.added_components.insert(component, input.read_i32()?);
        }
        for _ in 0..input.read_count("removed components", Self::MAX_COMPONENTS)? {
            patch
                .removed_components
                .insert(input.read_registry_entry(COMPONENT_REGISTRY)?);
        }
        Ok(patch)
    }

    pub fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        NetworkError::check_limit(
            "removed components",
            self.removed_components.len(),
            Self::MAX_COMPONENTS,
        )?;
        output.write_count(
            "added components",
            self.added_components.len(),
            Self::MAX_COMPONENTS,
        )?;
        for (component, hash) in &self.added_components {
            output.write_registry_entry(COMPONENT_REGISTRY, component)?;
            output.write_i32(*hash);
        }
        output.write_count(
            "removed components",
            self.removed_components.len(),
            Self::MAX_COMPONENTS,
        )?;
        for component in &self.removed_components {
            output.write_registry_entry(COMPONENT_REGISTRY, component)?;
        }
        Ok(())
    }

    pub fn stream_codec() -> StreamCodec<Self> {
        StreamCodec::new(
            |input| Self::read(input),
            |output, value: &Self| value.write(output),
        )
    }
}

fn normalized_patch(patch: &DataComponentPatch) -> Result<BTreeMap<Identifier, &PatchEntry>> {
    patch
        .iter()
        .map(|(id, entry)| Identifier::parse(id).map(|id| (id, entry)))
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub struct ItemStackRef<'a> {
    pub item: &'a Identifier,
    pub count: i32,
    pub components: &'a DataComponentPatch,
}

impl ItemStackRef<'_> {
    pub fn is_empty(self) -> bool {
        self.count <= 0 || self.item.as_str() == "minecraft:air"
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActualItem {
    pub item: Identifier,
    pub count: i32,
    pub components: HashedPatchMap,
}

impl ActualItem {
    pub fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        Ok(Self {
            item: input.read_registry_entry(ITEM_REGISTRY)?,
            count: input.read_var_i32()?,
            components: HashedPatchMap::read(input)?,
        })
    }

    pub fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_registry_entry(ITEM_REGISTRY, &self.item)?;
        output.write_var_i32(self.count);
        self.components.write(output)
    }

    pub fn stream_codec() -> StreamCodec<Self> {
        StreamCodec::new(
            |input| Self::read(input),
            |output, value: &Self| value.write(output),
        )
    }

    pub fn matches(&self, stack: ItemStackRef<'_>, hasher: &impl HashGenerator) -> bool {
        // ItemStack exposes air and a zero count when empty.
        if stack.is_empty() {
            return self.count == 0
                && self.item.as_str() == "minecraft:air"
                && self.components == HashedPatchMap::default();
        }
        self.count == stack.count
            && &self.item == stack.item
            && self.components.matches(stack.components, hasher)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum HashedStack {
    #[default]
    Empty,
    ActualItem(ActualItem),
}

impl HashedStack {
    pub const EMPTY: Self = Self::Empty;

    pub fn create(stack: ItemStackRef<'_>, hasher: &impl HashGenerator) -> Result<Self> {
        if stack.is_empty() {
            return Ok(Self::Empty);
        }
        Ok(Self::ActualItem(ActualItem {
            item: stack.item.clone(),
            count: stack.count,
            components: HashedPatchMap::create(stack.components, hasher)?,
        }))
    }

    pub fn matches(&self, stack: ItemStackRef<'_>, hasher: &impl HashGenerator) -> bool {
        match self {
            Self::Empty => stack.is_empty(),
            Self::ActualItem(item) => item.matches(stack, hasher),
        }
    }

    pub fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        Ok(input
            .read_nullable(ActualItem::read)?
            .map_or(Self::Empty, Self::ActualItem))
    }

    pub fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        let item = match self {
            Self::Empty => None,
            Self::ActualItem(item) => Some(item),
        };
        output.write_nullable(item, |output, item| item.write(output))
    }

    pub fn stream_codec() -> StreamCodec<Self> {
        StreamCodec::new(
            |input| Self::read(input),
            |output, value: &Self| value.write(output),
        )
    }
}

impl fmt::Display for HashedStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("<empty>"),
            Self::ActualItem(item) => {
                write!(f, "{} x{} {:?}", item.item, item.count, item.components)
            }
        }
    }
}
