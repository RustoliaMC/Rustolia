//! CrafterBlockEntity persists the input grid, disabled empty slots, trigger
//! latch and animation clock. Its read-only result is computed by CrafterMenu.
use super::{ChunkData, chest};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

pub(crate) const CRAFTER: &str = "minecraft:crafter";

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Crafter {
    pub slots: [Option<Item>; 9],
    pub disabled: [bool; 9],
    pub ticks: i32,
    pub triggered: bool,
}

impl Crafter {
    pub(crate) fn signal(&self) -> u8 {
        (0..9)
            .filter(|&i| self.disabled[i] || self.slots[i].is_some())
            .count() as u8
    }

    // Automatic insertion first fills enabled empty slots. Among matching
    // stacks the first smallest one wins, including repeated single inserts.
    pub(crate) fn can_place(&self, slot: usize, registry: &RegistrySnapshot) -> bool {
        if slot >= 9 || self.disabled[slot] {
            return false;
        }
        let Some(item) = &self.slots[slot] else {
            return true;
        };
        if item
            .metadata(registry)
            .is_none_or(|meta| item.count >= meta.max_stack_size)
        {
            return false;
        }
        !(slot + 1..9).any(|index| {
            !self.disabled[index]
                && self.slots[index].as_ref().is_none_or(|next| {
                    next.count < item.count
                        && next.id == item.id
                        && next.components() == item.components()
                })
        })
    }

    fn read(fields: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        if fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_str() {
                "id"
                | "x"
                | "y"
                | "z"
                | "Items"
                | "triggered"
                | "disabled_slots"
                | "crafting_ticks_remaining" => false,
                "keepPacked" => !matches!(value, Tag::Byte(0)),
                "CustomName" => super::filled::label(fields).is_err(),
                "components" => !matches!(value,Tag::Compound(fields) if fields.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("unsupported crafter data"));
        }
        let slots = match fields.get("Items") {
            None => Default::default(),
            Some(_) => chest::contents(fields, 9, registry)?
                .try_into()
                .map_err(|_| invalid("invalid crafter grid"))?,
        };
        let mut crafter = Self {
            slots,
            ticks: match fields.get("crafting_ticks_remaining") {
                None => 0,
                Some(&Tag::Int(n)) if n >= 0 => n,
                _ => return Err(invalid("invalid crafter animation")),
            },
            triggered: match fields.get("triggered") {
                None | Some(Tag::Int(0)) => false,
                Some(Tag::Int(1)) => true,
                _ => return Err(invalid("invalid crafter latch")),
            },
            ..Self::default()
        };
        if let Some(disabled) = fields.get("disabled_slots") {
            let Tag::IntArray(indices) = disabled else {
                return Err(invalid("invalid crafter disabled slots"));
            };
            for &i in indices {
                if (0..9).contains(&i) && crafter.slots[i as usize].is_none() {
                    crafter.disabled[i as usize] = true;
                }
            }
        }
        Ok(crafter)
    }

    fn write(&self, fields: &mut Compound, registry: &RegistrySnapshot) -> io::Result<()> {
        let mut disabled = Vec::new();
        let mut items = Vec::new();
        for i in 0..9 {
            if let Some(item) = &self.slots[i] {
                if self.disabled[i] || item.map_post_processing().is_some() {
                    return Err(invalid("invalid crafter input"));
                }
                chest::validate(item, registry)?;
                items.push(item.compound(Some(i)));
            } else if self.disabled[i] {
                disabled.push(i as i32);
            }
        }
        if self.ticks < 0 {
            return Err(invalid("invalid crafter clock"));
        }
        fields.insert("crafting_ticks_remaining", Tag::Int(self.ticks));
        fields.insert("Items", Tag::List(items));
        fields.insert("disabled_slots", Tag::IntArray(disabled));
        fields.insert("triggered", Tag::Int(i32::from(self.triggered)));
        Ok(())
    }
}

impl ChunkData {
    pub fn crafter(&self, pos: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Crafter> {
        let (_, fields) = self
            .find_block_entity(pos, CRAFTER)?
            .ok_or_else(|| invalid("missing crafter"))?;
        Crafter::read(fields, registry)
    }

    pub(crate) fn set_crafter(
        &mut self,
        pos: [i32; 3],
        crafter: &Crafter,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let mut encoded = Compound::new();
        crafter.write(&mut encoded, registry)?;
        let index = if let Some((index, fields)) = self.find_block_entity(pos, CRAFTER)? {
            Crafter::read(fields, registry)?;
            index
        } else {
            self.add_empty_entity(pos, CRAFTER)?;
            self.find_block_entity(pos, CRAFTER)?.unwrap().0
        };
        let Some(Tag::List(entries)) = self.fields.get_mut("block_entities") else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        for (key, value) in encoded.iter() {
            fields.insert(key.clone(), value.clone());
        }
        Ok(())
    }

    pub(crate) fn remove_crafter(
        &mut self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Crafter> {
        let (index, fields) = self
            .find_block_entity(pos, CRAFTER)?
            .ok_or_else(|| invalid("missing crafter"))?;
        let crafter = Crafter::read(fields, registry)?;
        let Some(Tag::List(entries)) = self.fields.get_mut("block_entities") else {
            unreachable!()
        };
        entries.remove(index);
        Ok(crafter)
    }
}
