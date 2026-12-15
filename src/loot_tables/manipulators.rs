//! Access to item-bearing data components.

use super::{
    LootStack, LootWorld,
    codec::{holder, invalid},
    table::tag_int,
};
use crate::{
    components::{ComponentValueCodec, DataComponentType, NbtValues, builtin_type},
    nbt::{Compound, Tag},
};
use serde_json::Value;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerComponentManipulator {
    Container,
    BundleContents,
    ChargedProjectiles,
}

pub struct ContainerComponentManipulators;

impl ContainerComponentManipulators {
    pub const CONTAINER: ContainerComponentManipulator = ContainerComponentManipulator::Container;
    pub const BUNDLE_CONTENTS: ContainerComponentManipulator =
        ContainerComponentManipulator::BundleContents;
    pub const CHARGED_PROJECTILES: ContainerComponentManipulator =
        ContainerComponentManipulator::ChargedProjectiles;
    pub const ALL: &[ContainerComponentManipulator] = &[
        Self::CONTAINER,
        Self::BUNDLE_CONTENTS,
        Self::CHARGED_PROJECTILES,
    ];
}

impl ContainerComponentManipulator {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Container => "minecraft:container",
            Self::BundleContents => "minecraft:bundle_contents",
            Self::ChargedProjectiles => "minecraft:charged_projectiles",
        }
    }

    pub fn component_type(self) -> Option<DataComponentType> {
        builtin_type(self.id())
    }

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let key = holder(value, "minecraft:data_component_type", codecs)?;
        ContainerComponentManipulators::ALL
            .iter()
            .copied()
            .find(|component| component.id() == key)
            .ok_or_else(|| invalid(format!("component {key} cannot contain items")))
    }

    pub fn slots(self, stack: &LootStack, world: &dyn LootWorld) -> io::Result<Vec<LootStack>> {
        let prototype = world.item_components(&stack.id);
        let Some(value) = stack.component(&prototype, self.id()) else {
            return Ok(Vec::new());
        };
        self.decode(value)
    }

    fn decode(self, value: &Tag) -> io::Result<Vec<LootStack>> {
        let Tag::List(values) = value else {
            return Err(invalid("expected a list of items"));
        };
        let mut slots = Vec::new();
        for (index, value) in values.iter().enumerate() {
            let (index, item) = if self == Self::Container {
                let Tag::Compound(fields) = value else {
                    return Err(invalid("expected a container slot compound"));
                };
                let index = tag_int(fields.get("slot"))
                    .and_then(|v| usize::try_from(v).ok())
                    .filter(|v| *v < 256)
                    .ok_or_else(|| invalid("invalid container slot"))?;
                (
                    index,
                    fields
                        .get("item")
                        .ok_or_else(|| invalid("missing container slot item"))?,
                )
            } else {
                (index, value)
            };
            if index >= slots.len() {
                slots.resize_with(index + 1, || LootStack::new("minecraft:air", 0));
            }
            slots[index] = match item {
                Tag::Compound(item) => LootStack::from_nbt(item, &NbtValues)?,
                Tag::String(name) => LootStack::new(
                    super::codec::id(&String::from_utf16(name.as_utf16()).map_err(invalid)?)?,
                    1,
                ),
                _ => return Err(invalid("expected an item stack template")),
            };
        }
        Ok(slots)
    }

    pub fn set_contents(
        self,
        stack: &mut LootStack,
        mut slots: Vec<LootStack>,
        world: &dyn LootWorld,
    ) -> io::Result<()> {
        if self == Self::BundleContents {
            slots = pack_bundle(slots, world);
        }
        self.write_slots(stack, slots)
    }

    pub fn size(self, stack: &LootStack, world: &dyn LootWorld) -> io::Result<usize> {
        Ok(self.slots(stack, world)?.len())
    }

    pub fn modify_slots(
        self,
        stack: &mut LootStack,
        world: &dyn LootWorld,
        mut select: impl FnMut(&LootStack) -> bool,
        mut modify: impl FnMut(&LootStack) -> io::Result<LootStack>,
    ) -> io::Result<()> {
        let mut slots = self.mutable_slots(stack, world)?;
        for index in 0..slots.len() {
            if select(&slots[index]) {
                let replacement = modify(&slots[index])?;
                self.replace_slot(&mut slots, index, replacement, world);
            }
        }
        self.write_mutable_slots(stack, slots, world)
    }

    pub fn replace_slot_items(
        self,
        stack: &mut LootStack,
        world: &dyn LootWorld,
        items: impl IntoIterator<Item = LootStack>,
        mut select: impl FnMut(&LootStack) -> bool,
    ) -> io::Result<usize> {
        let mut slots = self.mutable_slots(stack, world)?;
        let mut items = items.into_iter().peekable();
        let mut replaced = 0;
        for index in 0..slots.len() {
            if items.peek().is_none() {
                break;
            }
            if select(&slots[index]) {
                if let Some(item) = items.next() {
                    replaced += usize::from(self.replace_slot(&mut slots, index, item, world));
                }
            }
        }
        let empty = LootStack::new("minecraft:air", 0);
        while items.peek().is_some() && self.can_append(&slots, world) && select(&empty) {
            let item = if self == Self::Container {
                items.next()
            } else {
                items.find(|item| !item.is_empty())
            };
            let Some(item) = item else {
                break;
            };
            if self == Self::BundleContents && !fits_bundle(&slots, None, &item, world) {
                break;
            }
            slots.push(item);
            replaced += 1;
        }
        self.write_mutable_slots(stack, slots, world)?;
        Ok(replaced)
    }

    fn mutable_slots(self, stack: &LootStack, world: &dyn LootWorld) -> io::Result<Vec<LootStack>> {
        let slots = self.slots(stack, world)?;
        if self == Self::BundleContents
            && total_bundle_weight(&slots, None, world).is_none_or(|weight| weight > 1.0)
        {
            return Ok(Vec::new());
        }
        Ok(slots)
    }

    fn can_append(self, slots: &[LootStack], world: &dyn LootWorld) -> bool {
        match self {
            Self::Container => slots.len() < 256,
            Self::ChargedProjectiles => slots.len() < 1024,
            Self::BundleContents => {
                total_bundle_weight(slots, None, world).is_some_and(|weight| weight < 1.0)
            }
        }
    }

    fn replace_slot(
        self,
        slots: &mut [LootStack],
        index: usize,
        item: LootStack,
        world: &dyn LootWorld,
    ) -> bool {
        if self == Self::BundleContents && !fits_bundle(slots, Some(index), &item, world) {
            return false;
        }
        slots[index] = item;
        true
    }

    fn write_mutable_slots(
        self,
        stack: &mut LootStack,
        mut slots: Vec<LootStack>,
        world: &dyn LootWorld,
    ) -> io::Result<()> {
        if self == Self::BundleContents {
            let mut merged: Vec<LootStack> = Vec::new();
            for item in slots.into_iter().rev().filter(|item| !item.is_empty()) {
                if item.max_stack_size(&world.item_components(&item.id)) > 1 {
                    if let Some(target) = merged
                        .iter_mut()
                        .rev()
                        .find(|target| target.id == item.id && target.components == item.components)
                    {
                        target.count += item.count;
                        continue;
                    }
                }
                merged.push(item);
            }
            merged.reverse();
            slots = merged;
        }
        self.write_slots(stack, slots)
    }

    fn write_slots(self, stack: &mut LootStack, slots: Vec<LootStack>) -> io::Result<()> {
        let mut values = Vec::new();
        for (index, item) in slots
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_empty())
        {
            let item = Tag::Compound(item.to_nbt(&NbtValues)?);
            if self == Self::Container {
                if index >= 256 {
                    return Err(invalid("container exceeds 256 slots"));
                }
                let mut slot = Compound::new();
                slot.insert("slot", Tag::Int(index as i32));
                slot.insert("item", item);
                values.push(Tag::Compound(slot));
            } else {
                values.push(item);
            }
        }
        stack.components.set(self.id(), Tag::List(values));
        Ok(())
    }

    pub fn modify_items(
        self,
        stack: &mut LootStack,
        world: &dyn LootWorld,
        mut modify: impl FnMut(LootStack) -> io::Result<LootStack>,
    ) -> io::Result<()> {
        let prototype = world.item_components(&stack.id);
        let Some(contents) = stack.component(&prototype, self.id()) else {
            return Ok(());
        };
        let mut slots = self.decode(contents)?;
        for slot in &mut slots {
            if !slot.is_empty() {
                let mut updated = modify(slot.clone())?;
                updated.count = updated
                    .count
                    .min(updated.max_stack_size(&world.item_components(&updated.id)));
                *slot = updated;
            }
        }
        self.set_contents(stack, slots, world)
    }
}

fn total_bundle_weight(
    slots: &[LootStack],
    skip: Option<usize>,
    world: &dyn LootWorld,
) -> Option<f64> {
    slots
        .iter()
        .enumerate()
        .filter(|(index, item)| Some(*index) != skip && !item.is_empty())
        .try_fold(0.0, |weight, (_, item)| {
            Some(weight + bundle_weight(item, world, 0)? * f64::from(item.count))
        })
}

fn fits_bundle(
    slots: &[LootStack],
    skip: Option<usize>,
    item: &LootStack,
    world: &dyn LootWorld,
) -> bool {
    if item.is_empty() {
        return true;
    }
    if !world.can_fit_in_container(&item.id) {
        return false;
    }
    let Some(added) = bundle_weight(item, world, 0) else {
        return false;
    };
    total_bundle_weight(slots, skip, world)
        .is_some_and(|weight| weight + added * f64::from(item.count) <= 1.0 + 1e-10)
}

fn pack_bundle(slots: Vec<LootStack>, world: &dyn LootWorld) -> Vec<LootStack> {
    let mut result: Vec<LootStack> = Vec::new();
    let mut remaining = 1.0;
    for mut item in slots
        .into_iter()
        .filter(|item| !item.is_empty() && world.can_fit_in_container(&item.id))
    {
        let Some(weight) = bundle_weight(&item, world, 0) else {
            continue;
        };
        if weight <= 0.0 {
            continue;
        }
        item.count = item.count.min((remaining / weight + 1e-10).floor() as i32);
        if item.count <= 0 {
            continue;
        }
        remaining -= weight * f64::from(item.count);
        if item.max_stack_size(&world.item_components(&item.id)) > 1 {
            if let Some(index) = result
                .iter()
                .position(|stack| stack.id == item.id && stack.components == item.components)
            {
                item.count += result.remove(index).count;
            }
        }
        result.insert(0, item);
    }
    result
}

fn bundle_weight(item: &LootStack, world: &dyn LootWorld, depth: usize) -> Option<f64> {
    if depth >= crate::nbt::MAX_DEPTH {
        return None;
    }
    let prototype = world.item_components(&item.id);
    if let Some(bundle) = item.component(&prototype, "minecraft:bundle_contents") {
        let mut weight = 1.0 / 16.0;
        for item in ContainerComponentManipulator::BundleContents
            .decode(bundle)
            .ok()?
        {
            weight += bundle_weight(&item, world, depth + 1)? * f64::from(item.count);
        }
        return (weight <= 1.0).then_some(weight);
    }
    if let Some(Tag::List(bees)) = item.component(&prototype, "minecraft:bees") {
        if !bees.is_empty() {
            return Some(1.0);
        }
    }
    Some(1.0 / f64::from(item.max_stack_size(&prototype)))
}
