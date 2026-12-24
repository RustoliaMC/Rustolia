//! BrushableBlockEntity saves either the unrevealed table or the revealed
//! item. Stroke timing and the first hit face belong to the loaded entity.
use super::{BlockState, ChunkData};
use crate::loot::archaeology::TABLES;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub(crate) const ID: &str = "minecraft:brushable_block";
pub(crate) const SAND: &str = "minecraft:suspicious_sand";
pub(crate) const GRAVEL: &str = "minecraft:suspicious_gravel";
type Pos = [i32; 3];

pub(crate) fn is_brushable(state: &BlockState) -> bool {
    *state.name() == SAND || *state.name() == GRAVEL
}

pub(crate) struct Brushable {
    pub loot: Option<(&'static str, i64)>,
    pub item: Option<Item>,
}

impl Brushable {
    pub(crate) fn update(&self, direction: Option<u8>) -> Tag {
        let mut data = Compound::new();
        if let Some(face) = direction {
            data.insert("hit_direction", Tag::Byte(face as i8));
        }
        if let Some(item) = &self.item {
            data.insert("item", item.compound(None));
        }
        Tag::Compound(data)
    }

    fn parse(fields: &Compound) -> io::Result<Self> {
        let bad = || invalid("unsupported brushable block data");
        if fields
            .iter()
            .any(|(k, t)| match k.to_string_lossy().as_str() {
                "id" | "x" | "y" | "z" | "keepPacked" | "LootTable" | "LootTableSeed" | "item" => {
                    false
                }
                "components" => !matches!(t,Tag::Compound(c) if c.is_empty()),
                _ => true,
            })
        {
            return Err(bad());
        }
        let loot = match (fields.get("LootTable"), fields.get("LootTableSeed")) {
            (None, None) => None,
            (Some(Tag::String(id)), seed) => {
                let table = TABLES.into_iter().find(|s| *id == *s).ok_or_else(bad)?;
                let seed = match seed {
                    None => 0,
                    Some(&Tag::Long(value)) => value,
                    _ => return Err(bad()),
                };
                Some((table, seed))
            }
            _ => return Err(bad()),
        };
        let item = match fields.get("item") {
            None => None,
            Some(tag @ Tag::Compound(data)) if loot.is_none() => {
                let stack = Item::parse(data)?;
                if stack.count != 1
                    || !crate::menu::supported(&stack)
                    || &stack.compound(None) != tag
                    || (stack.has_components() && stack.id != "minecraft:suspicious_stew")
                {
                    return Err(bad());
                }
                Some(stack)
            }
            _ => return Err(bad()),
        };
        Ok(Self { loot, item })
    }
}

impl ChunkData {
    pub(crate) fn brush_face(&self, pos: Pos) -> Option<u8> {
        self.brush_faces.as_ref()?.get(&pos).copied()
    }

    pub(crate) fn set_brush_face(&mut self, pos: Pos, face: Option<u8>) {
        if let Some(face) = face {
            Arc::make_mut(self.brush_faces.get_or_insert_with(Default::default)).insert(pos, face);
        } else if let Some(faces) = &mut self.brush_faces
            && faces.contains_key(&pos)
        {
            Arc::make_mut(faces).remove(&pos);
            if faces.is_empty() {
                self.brush_faces = None;
            }
        }
    }

    fn brush_record(&self, pos @ [x, y, z]: Pos) -> io::Result<(usize, Brushable)> {
        if !self.block(x, y, z).is_some_and(is_brushable) {
            return Err(invalid("not a brushable block"));
        }
        let (index, fields) = self
            .find_block_entity_id(pos, ID)?
            .ok_or_else(|| invalid("missing brushable block entity"))?;
        Ok((index, Brushable::parse(fields)?))
    }

    pub(crate) fn brushable(&self, pos: Pos) -> io::Result<Brushable> {
        self.brush_record(pos).map(|(_, value)| value)
    }

    pub(crate) fn add_brushable(&mut self, pos @ [x, y, z]: Pos) -> io::Result<bool> {
        if !self.block(x, y, z).is_some_and(is_brushable)
            || self.find_block_entity_id(pos, ID)?.is_some()
        {
            return Ok(false);
        }
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(invalid("invalid brushable block entity list"));
        };
        entries.push(Tag::Compound(
            [
                ("components", Tag::Compound(Compound::new())),
                ("id", Tag::String(ID.into())),
                ("x", Tag::Int(x)),
                ("y", Tag::Int(y)),
                ("z", Tag::Int(z)),
                ("keepPacked", Tag::Byte(0)),
            ]
            .into_iter()
            .collect(),
        ));
        Ok(true)
    }

    pub(crate) fn reveal_brushable(&mut self, pos: Pos, item: &Item) -> io::Result<()> {
        let (index, brush) = self.brush_record(pos)?;
        if brush.loot.is_none() {
            return Err(invalid("brushable block already unpacked"));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        fields.remove("LootTable");
        fields.remove("LootTableSeed");
        fields.insert("item", item.compound(None));
        Ok(())
    }

    pub(crate) fn remove_brushable(&mut self, pos: Pos) -> io::Result<()> {
        let (index, _) = self.brush_record(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        self.set_brush_face(pos, None);
        Ok(())
    }
}
