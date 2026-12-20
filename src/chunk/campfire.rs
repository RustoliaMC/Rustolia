//! CampfireBlockEntity shares one type between both campfire blocks.
//! Only Items is a public update tag. Keep the owner's clocks private.
use super::{BlockState, ChunkData, chest};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

type Pos = [i32; 3];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Campfire {
    pub slots: [Option<Item>; 4],
    pub progress: [i32; 4],
    pub total: [i32; 4],
    pub stopped: [bool; 4],
}

impl Campfire {
    pub const ID: &'static str = "minecraft:campfire";
    pub const SOUL: &'static str = "minecraft:soul_campfire";

    pub fn named(id: &str) -> bool {
        matches!(id, Self::ID | Self::SOUL)
    }

    pub(crate) fn block(state: &BlockState) -> bool {
        *state.name() == Self::ID || *state.name() == Self::SOUL
    }

    pub(crate) fn lit(state: &BlockState) -> bool {
        state.property("lit").is_none_or(|b| *b == "true")
    }

    pub(crate) fn douses(stack: &Item) -> bool {
        // VanillaItemTagsProvider.DOUSES_CAMPFIRES -> SHOVELS
        matches!(
            stack.id.as_str(),
            "minecraft:wooden_shovel"
                | "minecraft:stone_shovel"
                | "minecraft:copper_shovel"
                | "minecraft:iron_shovel"
                | "minecraft:golden_shovel"
                | "minecraft:diamond_shovel"
                | "minecraft:netherite_shovel"
        )
    }

    // RecipeProvider.cookRecipes(..., 600). The output is a new stack,
    // independent of the ingredient's name, lore or other components.
    pub(crate) fn recipe(input: &Item) -> Option<(&'static str, &'static str)> {
        macro_rules! output {
            ($item:literal) => {
                (
                    concat!("minecraft:", $item, "_from_campfire_cooking"),
                    concat!("minecraft:", $item),
                )
            };
        }
        Some(match input.id.as_str() {
            "minecraft:beef" => output!("cooked_beef"),
            "minecraft:chicken" => output!("cooked_chicken"),
            "minecraft:cod" => output!("cooked_cod"),
            "minecraft:kelp" => output!("dried_kelp"),
            "minecraft:salmon" => output!("cooked_salmon"),
            "minecraft:mutton" => output!("cooked_mutton"),
            "minecraft:porkchop" => output!("cooked_porkchop"),
            "minecraft:potato" => output!("baked_potato"),
            "minecraft:rabbit" => output!("cooked_rabbit"),
            _ => return None,
        })
    }

    fn read(fields: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut with_items;
        let contents = if fields.get("Items").is_none() {
            with_items = fields.clone();
            with_items.insert("Items", Tag::List(Vec::new()));
            &with_items
        } else {
            fields
        };
        let slots = chest::contents(contents, 4, registry)?
            .try_into()
            .map_err(|_| invalid("invalid campfire inventory"))?;
        let timer = |key: &str| match fields.get(key) {
            None => Ok([0; 4]),
            Some(Tag::IntArray(values)) if values.len() <= 4 => {
                let mut out = [0; 4];
                out[..values.len()].copy_from_slice(values);
                Ok(out)
            }
            _ => Err(invalid("invalid campfire timer")),
        };
        let mut stopped = [false; 4];
        match fields.get("Paper.StopCooking") {
            None => (),
            Some(Tag::ByteArray(bytes)) if bytes.len() <= 4 && bytes.iter().all(|&b| b <= 1) => {
                for (stop, &byte) in stopped.iter_mut().zip(bytes) {
                    *stop = byte == 1;
                }
            }
            _ => return Err(invalid("invalid campfire stop flags")),
        }
        Ok(Self {
            slots,
            progress: timer("CookingTimes")?,
            total: timer("CookingTotalTimes")?,
            stopped,
        })
    }

    fn items(&self) -> Tag {
        Tag::List(
            self.slots
                .iter()
                .enumerate()
                .filter_map(|(i, stack)| stack.as_ref().map(|s| s.compound(Some(i))))
                .collect(),
        )
    }

    pub(crate) fn update(&self) -> Tag {
        Tag::Compound([("Items", self.items())].into_iter().collect())
    }

    fn write(&self, fields: &mut Compound) {
        fields.insert("Items", self.items());
        fields.insert("CookingTimes", Tag::IntArray(self.progress.to_vec()));
        fields.insert("CookingTotalTimes", Tag::IntArray(self.total.to_vec()));
        fields.insert(
            "Paper.StopCooking",
            Tag::ByteArray(self.stopped.map(u8::from).to_vec()),
        );
    }
}

impl ChunkData {
    fn find_campfire(&self, pos @ [x, y, z]: Pos) -> io::Result<(usize, &Compound)> {
        if !self.block(x, y, z).is_some_and(Campfire::block) {
            return Err(invalid("expected campfire"));
        }
        self.find_block_entity_id(pos, Campfire::ID)?
            .ok_or_else(|| invalid("missing campfire entity"))
    }

    pub fn campfire(&self, pos: Pos, registry: &RegistrySnapshot) -> io::Result<Campfire> {
        Campfire::read(self.find_campfire(pos)?.1, registry)
    }

    pub(crate) fn add_campfire(&mut self, pos @ [x, y, z]: Pos) -> io::Result<bool> {
        if !self.block(x, y, z).is_some_and(Campfire::block)
            || !self.add_empty_entity_id(pos, Campfire::ID)?
        {
            return Ok(false);
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Some(Tag::Compound(fields)) = entries.last_mut() else {
            unreachable!()
        };
        Campfire::default().write(fields);
        Ok(true)
    }

    pub(crate) fn set_campfire(&mut self, pos: Pos, campfire: &Campfire) -> io::Result<()> {
        let (index, _) = self.find_campfire(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        campfire.write(fields);
        self.block_revision = self.block_revision.wrapping_add(1);
        Ok(())
    }

    pub(crate) fn remove_campfire(
        &mut self,
        pos: Pos,
        registry: &RegistrySnapshot,
    ) -> io::Result<Campfire> {
        let (index, fields) = self.find_campfire(pos)?;
        if fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_str() {
                "Items" | "id" | "x" | "y" | "z" | "CookingTimes" | "CookingTotalTimes"
                | "Paper.StopCooking" => false,
                "keepPacked" => !matches!(value, Tag::Byte(0)),
                "components" => !matches!(value,Tag::Compound(c) if c.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("unsupported campfire fields"));
        }
        let fire = Campfire::read(fields, registry)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(fire)
    }

    /// Cache positions, not entity references. A new block, fuel state or
    /// inventory publication wakes its owner. Empty cold hearths sleep.
    pub(crate) fn active_campfires(&self) -> Vec<Pos> {
        let mut out = Vec::new();
        if let Ok(entries) = self.block_entities() {
            for entry in entries {
                let Tag::Compound(fields) = entry else {
                    continue;
                };
                if !matches!(fields.get("id"),Some(Tag::String(name)) if *name==Campfire::ID) {
                    continue;
                }
                let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                else {
                    continue;
                };
                if self.pos() != crate::region::ChunkPos::new(x >> 4, z >> 4) {
                    continue;
                }
                let Some(state) = self.block(x, y, z).filter(|state| Campfire::block(state)) else {
                    continue;
                };
                let active = if Campfire::lit(state) {
                    matches!(fields.get("Items"),Some(Tag::List(items)) if !items.is_empty())
                } else {
                    matches!(fields.get("CookingTimes"),Some(Tag::IntArray(times)) if times.iter().any(|&t|t>0))
                };
                if active {
                    out.push([x, y, z]);
                }
            }
        }
        out
    }

    // The ordinary progress-only path doesn't invalidate block watchers.
    pub(crate) fn campfire_progress(&mut self, pos: Pos, progress: [i32; 4]) -> io::Result<()> {
        let (index, _) = self.find_campfire(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        if let Some(Tag::IntArray(values)) = fields.get_mut("CookingTimes")
            && values.len() == 4
        {
            values.copy_from_slice(&progress);
        } else {
            fields.insert("CookingTimes", Tag::IntArray(progress.to_vec()));
        }
        Ok(())
    }
}
