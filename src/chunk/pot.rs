//! DecoratedPotBlockEntity. The template's optional sides and its single
//! hidden inventory stack are independent. Only sides are client-visible.
use super::{ChunkData, chest};
use crate::crafting::pot;
use std::sync::Arc;
pub(crate) use crate::crafting::pot::ITEM as ID;
use crate::loot::treasure::{ChestRoll, ChestTable};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

const CORRIDOR: &str = "minecraft:pots/trial_chambers/corridor";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pot {
    /// Persistent templates in back, left, right, front order.
    pub sides: [Option<Item>; 4],
    pub item: Option<Item>,
    pub(crate) roll: Option<ChestRoll>,
}

fn sides(tag: Option<&Tag>) -> io::Result<[Option<Item>; 4]> {
    match tag {
        None => Ok(Default::default()),
        Some(Tag::Compound(fields)) => {
            pot::templates(fields).ok_or_else(|| invalid("unsupported pot decorations"))
        }
        _ => Err(invalid("malformed pot decorations")),
    }
}

impl Pot {
    fn load(data: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        if data.iter().any(|(key, value)| {
            if *key == "components" {
                !matches!(value,Tag::Compound(fields) if fields.is_empty())
            } else if *key == "keepPacked" || *key == "allow_op_features" {
                !matches!(value, Tag::Byte(0))
            } else {
                ![
                    "id",
                    "x",
                    "y",
                    "z",
                    "item",
                    "sherds",
                    "LootTable",
                    "LootTableSeed",
                ]
                .into_iter()
                .any(|k| *key == k)
            }
        }) {
            return Err(invalid("unsupported decorated pot fields"));
        }
        let sides = sides(data.get("sherds"))?;
        for side in sides.iter().flatten() {
            chest::validate(side, registry)?;
        }
        let item = match data.get("item") {
            None => None,
            Some(Tag::Compound(stack))
                if stack
                    .iter()
                    .all(|(k, _)| *k == "count" || *k == "id" || *k == "components") =>
            {
                let stack = Item::parse(stack)?;
                chest::validate(&stack, registry)?;
                Some(stack)
            }
            _ => return Err(invalid("unsupported pot item")),
        };
        let roll = match (data.get("LootTable"), data.get("LootTableSeed")) {
            (None, None) => None,
            (Some(Tag::String(name)), seed) if *name == CORRIDOR && item.is_none() => {
                let table = ChestTable::all()
                    .find(|t| t.key() == CORRIDOR)
                    .ok_or_else(|| invalid("missing pot loot table"))?;
                let seed = match seed {
                    None => 0,
                    Some(&Tag::Long(value)) => value,
                    _ => return Err(invalid("invalid pot loot seed")),
                };
                Some(ChestRoll { table, seed })
            }
            _ => return Err(invalid("unsupported pot loot")),
        };
        Ok(Self { sides, item, roll })
    }

    fn save(&self, [x, y, z]: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Tag> {
        if self.roll.is_some() {
            return Err(invalid("cannot overwrite unopened pot loot"));
        }
        let mut data: Compound = [
            ("id", Tag::String(ID.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("components", Tag::Compound(Compound::new())),
            ("keepPacked", Tag::Byte(0)),
        ]
        .into_iter()
        .collect();
        let decorations = pot::decorations(self.sides.each_ref().map(Option::as_ref));
        if !decorations.is_empty() {
            data.insert("sherds", Tag::Compound(decorations));
        }
        if let Some(item) = &self.item {
            chest::validate(item, registry)?;
            data.insert("item", item.compound(None));
        }
        Ok(Tag::Compound(data))
    }

    pub(crate) fn harvest(&self, shatter: bool) -> io::Result<Vec<Item>> {
        if shatter {
            // SHERDS_DYNAMIC_DROP_ID emits left, back, front, right.
            return Ok([1, 0, 3, 2]
                .into_iter()
                .filter_map(|i| self.sides[i].clone())
                .collect());
        }
        let mut item = Item::new(ID, 1)?;
        item.set_pot_sides(self.sides.each_ref().map(Option::as_ref))?;
        Ok(vec![item])
    }
}

pub(crate) fn shatters(tool: &Item) -> bool {
    let id = tool.id.as_str();
    (matches!(id, "minecraft:trident" | "minecraft:mace")
        || ["_sword", "_axe", "_pickaxe", "_hoe", "_shovel"]
            .into_iter()
            .any(|suffix| id.ends_with(suffix)))
        && tool.enchantment("minecraft:silk_touch") == 0
}

pub(crate) fn update(fields: &Compound) -> Option<Compound> {
    let sides = sides(fields.get("sherds")).ok()?;
    if !sides.iter().flatten().all(crate::menu::supported) {
        return None;
    }
    let mut data = Compound::new();
    let decorations = pot::decorations(sides.each_ref().map(Option::as_ref));
    if !decorations.is_empty() {
        data.insert("sherds", Tag::Compound(decorations));
    }
    Some(data)
}

impl ChunkData {
    pub(crate) fn pot_update(&self, pos: [i32; 3]) -> Option<Tag> {
        let (_, fields) = self.find_block_entity(pos, ID).ok()??;
        update(fields).map(Tag::Compound)
    }

    pub(crate) fn place_pot(
        &mut self,
        pos: [i32; 3],
        item: Option<&Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.find_block_entity(pos, ID)?.is_some() {
            return Err(invalid("duplicate decorated pot"));
        }
        let sides = if let Some(stack) = item {
            if stack.id != ID
                || stack
                    .components()
                    .iter()
                    .any(|(k, _)| *k != pot::COMPONENT && *k != Item::CONTAINER)
            {
                return Err(invalid("unsupported pot components"));
            }
            chest::validate(stack, registry)?;
            if let Some(data) = stack.components().get(pot::COMPONENT) {
                sides(Some(data))?
            } else {
                let brick = Item::new("minecraft:brick", 1)?;
                std::array::from_fn(|_| Some(brick.clone()))
            }
        } else {
            Default::default()
        };
        let entity = Pot {
            sides,
            item: None,
            roll: None,
        }
        .save(pos, registry)?;
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(invalid("invalid pot list"));
        };
        entries.push(entity);
        Ok(())
    }

    fn find_pot(&self, pos: [i32; 3], registry: &RegistrySnapshot) -> io::Result<(usize, Pot)> {
        let (index, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing decorated pot"))?;
        Ok((index, Pot::load(fields, registry)?))
    }

    /// Capture the stored slot without generating loot for a detached read.
    pub fn pot(&self, pos: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Pot> {
        Ok(self.find_pot(pos, registry)?.1)
    }

    pub(crate) fn remove_pot(
        &mut self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Pot> {
        let (index, pot) = self.find_pot(pos, registry)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(pot)
    }

    pub(crate) fn set_pot(
        &mut self,
        pos: [i32; 3],
        pot: &Pot,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let (index, _) = self.find_pot(pos, registry)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries[index] = pot.save(pos, registry)?;
        Ok(())
    }
}
