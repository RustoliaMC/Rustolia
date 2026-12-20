//! The hive item component and both block variants share the same
//! BeehiveBlockEntity.Occupant list. The flower belongs to the block only.
use super::*;
use crate::protocol::invalid;
use std::io;

const ID: &str = "minecraft:beehive";
type Pos = [i32; 3];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Occupant {
    pub entity: Compound,
    pub ticks: i32,
    pub minimum: i32,
}

impl Occupant {
    pub(crate) fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid hive occupant"));
        };
        let (Some(Tag::Compound(entity)), Some(&Tag::Int(ticks)), Some(&Tag::Int(minimum))) = (
            fields.get("entity_data"),
            fields.get("ticks_in_hive"),
            fields.get("min_ticks_in_hive"),
        ) else {
            return Err(invalid("missing hive occupant fields"));
        };
        let bee = Self {
            entity: entity.clone(),
            ticks,
            minimum,
        };
        if fields.len() != 3 || !bee.supported() {
            return Err(invalid("unsupported hive occupant"));
        }
        Ok(bee)
    }

    pub(crate) fn to_nbt(&self) -> Tag {
        let mut entry = Compound::new();
        entry.insert("entity_data", Tag::Compound(self.entity.clone()));
        entry.insert("ticks_in_hive", Tag::Int(self.ticks));
        entry.insert("min_ticks_in_hive", Tag::Int(self.minimum));
        Tag::Compound(entry)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hive {
    pub bees: Vec<Occupant>,
    pub flower: Option<Pos>,
}

impl Hive {
    pub(crate) fn is_hive(id: &str) -> bool {
        matches!(id, "minecraft:bee_nest" | ID)
    }

    fn read(fields: &Compound) -> io::Result<Self> {
        for (key, value) in fields.iter() {
            match key.to_string_lossy().as_ref() {
                "x" | "y" | "z" | "id" | "keepPacked" | "flower_pos" | "bees" => {}
                "Bukkit.MaxEntities" if matches!(value, Tag::Int(3)) => {}
                "components" if matches!(value,Tag::Compound(c) if c.is_empty()) => {}
                _ => return Err(invalid("unsupported beehive metadata")),
            }
        }
        let bees = match fields.get("bees") {
            None => Vec::new(),
            Some(Tag::List(values)) if values.len() <= 3 => values
                .iter()
                .map(Occupant::from_nbt)
                .collect::<io::Result<_>>()?,
            _ => return Err(invalid("invalid beehive occupants")),
        };
        let flower = match fields.get("flower_pos") {
            None => None,
            Some(Tag::IntArray(pos))
                if pos.len() == 3 && pos.iter().all(|v| v.unsigned_abs() < 30_000_000) =>
            {
                Some([pos[0], pos[1], pos[2]])
            }
            _ => return Err(invalid("invalid hive flower")),
        };
        Ok(Self { bees, flower })
    }

    fn write(&self, [x, y, z]: Pos) -> io::Result<Compound> {
        if self.bees.len() > 3 || self.bees.iter().any(|bee| !bee.supported()) {
            return Err(invalid("invalid hive residents"));
        }
        let mut fields = Compound::new();
        fields.insert("id", Tag::String(ID.into()));
        fields.insert("x", Tag::Int(x));
        fields.insert("y", Tag::Int(y));
        fields.insert("z", Tag::Int(z));
        fields.insert("keepPacked", Tag::Byte(0));
        fields.insert("components", Tag::Compound(Compound::new()));
        fields.insert(
            "bees",
            Tag::List(self.bees.iter().map(Occupant::to_nbt).collect()),
        );
        if let Some(pos) = self.flower {
            fields.insert("flower_pos", Tag::IntArray(pos.to_vec()));
        }
        fields.insert("Bukkit.MaxEntities", Tag::Int(3));
        Ok(fields)
    }
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing hive")
}

impl ChunkData {
    fn find_hive(&self, pos @ [x, y, z]: Pos) -> io::Result<Option<(usize, &Compound)>> {
        if !self
            .block(x, y, z)
            .is_some_and(|b| Hive::is_hive(&b.name().to_string_lossy()))
        {
            return Err(invalid("no hive block at position"));
        }
        self.find_block_entity_id(pos, ID)
    }
    pub(crate) fn hive(&self, x: i32, y: i32, z: i32) -> io::Result<Hive> {
        Hive::read(self.find_hive([x, y, z])?.ok_or_else(missing)?.1)
    }
    pub(crate) fn set_hive(&mut self, pos: Pos, hive: &Hive) -> io::Result<()> {
        let old = self
            .find_hive(pos)?
            .map(|(index, fields)| Hive::read(fields).map(|_| index))
            .transpose()?;
        let value = Tag::Compound(hive.write(pos)?);
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        if let Some(index) = old {
            entities[index] = value;
        } else {
            entities.push(value);
        }
        Ok(())
    }
    pub(crate) fn remove_hive(&mut self, pos: Pos) -> io::Result<Hive> {
        let (index, fields) = self.find_hive(pos)?.ok_or_else(missing)?;
        let hive = Hive::read(fields)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.remove(index);
        Ok(hive)
    }

    /// No new residents or metadata, so a running hive only dirties its
    /// elapsed integers instead of rebuilding the entire occupant list.
    pub(crate) fn hive_clocks(&mut self, pos: Pos, bees: &[Occupant]) -> io::Result<()> {
        let (index, _) = self.find_hive(pos)?.ok_or_else(missing)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entities[index] else {
            unreachable!()
        };
        let Some(Tag::List(residents)) = fields.get_mut("bees") else {
            return Err(missing());
        };
        if residents.len() != bees.len() {
            return Err(invalid("stale hive timers"));
        }
        for (entry, bee) in residents.iter_mut().zip(bees) {
            let Tag::Compound(data) = entry else {
                return Err(missing());
            };
            let Some(Tag::Int(ticks)) = data.get_mut("ticks_in_hive") else {
                return Err(missing());
            };
            *ticks = bee.ticks;
        }
        Ok(())
    }
}
