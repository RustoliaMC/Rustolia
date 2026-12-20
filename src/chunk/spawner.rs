//! Generated and placed spawners store one plain entity. The only supported
//! weighted list is the bastion treasure room's identical magma cube entry.
use super::{ChunkData, DATA_VERSION};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::collections::HashSet;
use std::io;
use std::sync::Arc;

const ID: &str = "minecraft:mob_spawner";
const MARKER: &str = "rustolia:spawners";
const MAX_SHORT: i32 = i16::MAX as i32;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Spawner {
    pub pos: [i32; 3],
    pub entity: String,
    pub has_spawn_data: bool,
    pub single_potential: bool,
    pub delay: i32,
    pub min_spawn_delay: i32,
    pub max_spawn_delay: i32,
    pub spawn_count: i32,
    pub max_nearby_entities: i32,
    pub required_player_range: i32,
    pub spawn_range: i32,
}

fn supported(id: &str) -> bool {
    crate::mobs::Kind::from_id(id).is_some_and(|kind| kind.id() == id)
}

fn position(fields: &Compound) -> io::Result<[i32; 3]> {
    match (fields.get("x"), fields.get("y"), fields.get("z")) {
        (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) => Ok([x, y, z]),
        _ => Err(invalid("invalid block entity coordinates")),
    }
}

fn entity_id(spawn: &Tag) -> io::Result<String> {
    if let Tag::Compound(spawn) = spawn
        && spawn.len() == 1
        && let Some(Tag::Compound(entity)) = spawn.get("entity")
    {
        if entity.is_empty() {
            return Ok(String::new());
        }
        if entity.len() == 1
            && let Some(Tag::String(id)) = entity.get("id")
        {
            let id = id.to_string_lossy();
            if supported(&id) {
                return Ok(id);
            }
        }
    }
    Err(invalid("unsupported spawner entity data"))
}

fn spawn_data(id: Option<&str>) -> Tag {
    let mut entity = Compound::new();
    if let Some(id) = id {
        entity.insert("id", Tag::String(id.into()));
    }
    let mut spawn = Compound::new();
    spawn.insert("entity", Tag::Compound(entity));
    Tag::Compound(spawn)
}

impl Spawner {
    pub(crate) fn parse(fields: &Compound) -> io::Result<Self> {
        let optional = [
            "keepPacked",
            "SpawnData",
            "Paper.Delay",
            "Paper.MinSpawnDelay",
            "Paper.MaxSpawnDelay",
        ]
        .into_iter()
        .filter(|key| fields.get(key).is_some())
        .count();
        // BaseSpawner.load treats an absent SpawnPotentials as a singleton
        // list. Generated rooms call setEntityId and save an empty list.
        if fields.len() != 13 + optional
            || !matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID)
            || !matches!(fields.get("keepPacked"), None | Some(Tag::Byte(0)))
            || !matches!(fields.get("components"), Some(Tag::Compound(c)) if c.is_empty())
        {
            return Err(invalid("unsupported spawner block entity"));
        }
        let spawn = fields.get("SpawnData").map(entity_id).transpose()?;
        let single_potential = match fields.get("SpawnPotentials") {
            Some(Tag::List(list)) if list.is_empty() => false,
            Some(Tag::List(list))
                if spawn.as_deref() == Some("minecraft:magma_cube")
                    && matches!(list.as_slice(), [Tag::Compound(entry)]
                    if entry.len() == 2
                    && entry.get("weight") == Some(&Tag::Int(1))
                    && entry.get("data") == fields.get("SpawnData")) =>
            {
                true
            }
            _ => return Err(invalid("unsupported spawner potentials")),
        };
        // BaseSpawner.save casts the four non-delay counters to signed shorts.
        let counter = |key| match fields.get(key) {
            Some(&Tag::Short(n)) => Ok(i32::from(n)),
            _ => Err(invalid("invalid spawner counter")),
        };
        // BaseSpawner.save caps the vanilla shorts and writes both Paper
        // bounds if either needs an int. Delay has its own independent int.
        let short_min = counter("MinSpawnDelay")?;
        let short_max = counter("MaxSpawnDelay")?;
        if short_min < 0 || short_max < 0 {
            return Err(invalid("negative spawner delay bound"));
        }
        let (min_spawn_delay, max_spawn_delay) = match (
            fields.get("Paper.MinSpawnDelay"),
            fields.get("Paper.MaxSpawnDelay"),
        ) {
            (None, None) => (short_min, short_max),
            (Some(&Tag::Int(min)), Some(&Tag::Int(max)))
                if min.max(max) > MAX_SHORT
                    && min.min(MAX_SHORT) == short_min
                    && max.min(MAX_SHORT) == short_max =>
            {
                (min, max)
            }
            _ => return Err(invalid("invalid extended spawner delay bounds")),
        };
        let delay = match (fields.get("Delay"), fields.get("Paper.Delay")) {
            (Some(&Tag::Short(n)), None) => i32::from(n),
            (Some(Tag::Short(i16::MAX)), Some(&Tag::Int(n))) if n > MAX_SHORT => n,
            _ => return Err(invalid("invalid spawner delay")),
        };
        Ok(Self {
            pos: position(fields)?,
            has_spawn_data: spawn.is_some(),
            single_potential,
            entity: spawn.unwrap_or_default(),
            delay,
            min_spawn_delay,
            max_spawn_delay,
            spawn_count: counter("SpawnCount")?,
            max_nearby_entities: counter("MaxNearbyEntities")?,
            required_player_range: counter("RequiredPlayerRange")?,
            spawn_range: counter("SpawnRange")?,
        })
    }
}

impl ChunkData {
    /// The generated Nether uses the cumulative bastions stage. A fortress
    /// piece can own a spawner several chunks from its structure start.
    fn has_spawner_profile(&self) -> bool {
        if self.has_monster_room_profile() {
            return true;
        }
        if self.min_y == 0
            && matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s)) if *s == "fortresses" || *s == "bastions")
            && let Some(Tag::Compound(structures)) = self.fields.get("structures")
            && let Some(Tag::Compound(refs)) = structures.get("References")
        {
            return ["minecraft:fortress", "minecraft:bastion_remnant"]
                .iter()
                .any(|id| matches!(refs.get(id), Some(Tag::LongArray(ids)) if !ids.is_empty()));
        }
        false
    }

    pub(crate) fn supports_spawners(&self) -> bool {
        self.data_version() == DATA_VERSION
            && (self.has_spawner_profile() || self.fields.get(MARKER) == Some(&Tag::Byte(1)))
    }

    fn spawner_block(&self, [x, y, z]: [i32; 3]) -> bool {
        (-64..320).contains(&y)
            && self
                .block(x, y, z)
                .is_some_and(|state| *state.name() == "minecraft:spawner")
    }

    /// Preserve block entity order. A duplicate position is ambiguous even
    /// when only one record at that position has the spawner type.
    pub(crate) fn spawners(&self) -> Vec<Spawner> {
        if !self.supports_spawners() {
            return Vec::new();
        }
        let mut result = Vec::new();
        let mut seen = HashSet::new();
        let mut duplicates = HashSet::new();
        for entry in self.block_entities().unwrap_or_default() {
            let Tag::Compound(fields) = entry else {
                return Vec::new();
            };
            let Ok(pos) = position(fields) else {
                return Vec::new();
            };
            if !seen.insert(pos) {
                duplicates.insert(pos);
            } else if matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID)
                && self.spawner_block(pos)
                && let Ok(spawner) = Spawner::parse(fields)
            {
                result.push(spawner);
            }
        }
        result.retain(|spawner| !duplicates.contains(&spawner.pos));
        result
    }

    fn locate_spawner(&self, pos: [i32; 3]) -> io::Result<Option<(usize, Spawner)>> {
        if self.data_version() != DATA_VERSION || !self.spawner_block(pos) {
            return Err(invalid("expected a spawner block"));
        }
        let mut found = None;
        for (i, entry) in self
            .block_entities()
            .map_err(io::Error::other)?
            .iter()
            .enumerate()
        {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid block entity"));
            };
            if position(fields)? == pos {
                if found.is_some() || !self.supports_spawners() {
                    return Err(invalid("duplicate or foreign spawner block entity"));
                }
                found = Some((i, Spawner::parse(fields)?));
            }
        }
        Ok(found)
    }

    fn find_spawner(&self, pos: [i32; 3]) -> io::Result<(usize, Spawner)> {
        self.locate_spawner(pos)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing spawner block entity"))
    }

    pub(crate) fn spawner(&self, pos: [i32; 3]) -> io::Result<Spawner> {
        Ok(self.find_spawner(pos)?.1)
    }

    /// Called on an editable chunk after replacing the block. Record native
    /// placement on flat worlds without changing their terrain profile.
    pub(crate) fn place_spawner(
        &mut self,
        pos: [i32; 3],
        settings: &crate::config::Spawner,
    ) -> io::Result<()> {
        if self.locate_spawner(pos)?.is_some()
            || !matches!(self.fields.get(MARKER), None | Some(Tag::Byte(1)))
        {
            return Err(invalid("cannot replace existing spawner data"));
        }
        let fields = crate::terrain::structure::spawner_nbt_with_defaults(pos, None, settings);
        Spawner::parse(&fields)?;
        if !self.has_spawner_profile() {
            Arc::make_mut(&mut self.fields).insert(MARKER, Tag::Byte(1));
        }
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.push(Tag::Compound(fields));
        Ok(())
    }

    fn spawner_fields(&mut self, pos: [i32; 3]) -> io::Result<&mut Compound> {
        let (index, _) = self.find_spawner(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        Ok(fields)
    }

    pub(crate) fn set_spawner_delay(&mut self, pos: [i32; 3], delay: i32) -> io::Result<()> {
        let short = i16::try_from(delay.min(MAX_SHORT))
            .map_err(|_| invalid("spawner delay below short minimum"))?;
        let fields = self.spawner_fields(pos)?;
        // With Paper's default tick rate, the first attempt at 0 or -1
        // materializes an empty entity before rescheduling an empty spawner.
        if fields.get("SpawnData").is_none()
            && matches!(fields.get("Delay"), Some(Tag::Short(-1 | 0)))
        {
            fields.insert("SpawnData", spawn_data(None));
        }
        fields.insert("Delay", Tag::Short(short));
        if delay > MAX_SHORT {
            fields.insert("Paper.Delay", Tag::Int(delay));
        } else {
            fields.remove("Paper.Delay");
        }
        Ok(())
    }

    /// CraftBukkit's BaseSpawner.setEntityId keeps the current delay and
    /// clears SpawnPotentials so an egg also overrides the next cycle.
    pub(crate) fn set_spawner_entity(&mut self, pos: [i32; 3], entity: &str) -> io::Result<()> {
        if !supported(entity) {
            return Err(invalid("unsupported spawner entity type"));
        }
        let fields = self.spawner_fields(pos)?;
        fields.insert("SpawnData", spawn_data(Some(entity)));
        fields.insert("SpawnPotentials", Tag::List(Vec::new()));
        Ok(())
    }

    pub(crate) fn remove_spawner(&mut self, pos: [i32; 3]) -> io::Result<()> {
        let (index, _) = self.find_spawner(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::BlockState;
    use crate::region::ChunkPos;
    use crate::terrain::structure::spawner_nbt;

    const POS: [i32; 3] = [-3, 64, 7];

    fn fixture() -> ChunkData {
        let mut chunk = crate::storage::flat_chunk(ChunkPos::new(-1, 0));
        let [x, y, z] = POS;
        chunk
            .set_block(x, y, z, BlockState::new("minecraft:spawner"))
            .unwrap();
        chunk
    }

    #[test]
    fn placed_spawner_retains_settings_and_empty_activation_across_reload() {
        let mut chunk = fixture();
        let settings = crate::config::Spawner {
            min_spawn_delay: 500,
            max_spawn_delay: 90_000,
            spawn_count: 2,
            ..Default::default()
        };
        assert!(!chunk.supports_spawners());
        chunk.place_spawner(POS, &settings).unwrap();
        assert!(chunk.place_spawner(POS, &settings).is_err());
        assert!(chunk.fields.get("rustolia:terrain").is_none());
        let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
        let initial = chunk.spawner(POS).unwrap();
        assert!(!initial.has_spawn_data && initial.entity.is_empty());
        assert_eq!(initial.delay, 20);
        assert_eq!(initial.spawn_count, 2);
        assert_eq!(
            (initial.min_spawn_delay, initial.max_spawn_delay),
            (500, 90_000)
        );
        chunk.set_spawner_delay(POS, 0).unwrap();
        assert!(!chunk.spawner(POS).unwrap().has_spawn_data);
        chunk.set_spawner_delay(POS, 45_000).unwrap();
        let activated = chunk.spawner(POS).unwrap();
        assert!(activated.has_spawn_data && activated.entity.is_empty());
        assert_eq!(activated.delay, 45_000);
        chunk.set_spawner_entity(POS, "minecraft:pig").unwrap();
        let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
        assert_eq!(
            chunk.spawners(),
            [Spawner {
                entity: "minecraft:pig".into(),
                ..activated
            }]
        );
        chunk.set_spawner_delay(POS, MAX_SHORT).unwrap();
        assert!(
            chunk
                .spawner_fields(POS)
                .unwrap()
                .get("Paper.Delay")
                .is_none()
        );
        chunk.remove_spawner(POS).unwrap();
        assert!(chunk.block_entities().unwrap().is_empty());
    }

    #[test]
    fn monster_room_spawner_rejects_custom_and_duplicate_records_before_edits() {
        let mut chunk = fixture();
        Arc::make_mut(&mut chunk.fields)
            .insert("rustolia:terrain", Tag::String("monster_rooms".into()));
        let mut original = spawner_nbt(POS, "minecraft:spider");
        original.insert("Delay", Tag::Short(-1));
        let mut custom = original.clone();
        let Some(Tag::Compound(spawn)) = custom.get_mut("SpawnData") else {
            unreachable!()
        };
        spawn.insert("equipment", Tag::Compound(Compound::new()));
        let mut weighted = original.clone();
        weighted.insert(
            "SpawnPotentials",
            Tag::List(vec![spawn_data(Some("minecraft:pig"))]),
        );
        let mut unknown = original.clone();
        unknown.insert("custom", Tag::Long(17));
        for entries in [
            vec![custom],
            vec![weighted],
            vec![unknown],
            vec![original.clone(), original.clone()],
        ] {
            Arc::make_mut(&mut chunk.fields).insert(
                "block_entities",
                Tag::List(entries.into_iter().map(Tag::Compound).collect()),
            );
            let before = chunk.to_nbt();
            assert!(chunk.spawners().is_empty());
            assert!(chunk.set_spawner_delay(POS, 99).is_err());
            assert!(chunk.set_spawner_entity(POS, "minecraft:pig").is_err());
            assert!(chunk.remove_spawner(POS).is_err());
            assert_eq!(chunk.to_nbt(), before);
        }
        Arc::make_mut(&mut chunk.fields).insert(
            "block_entities",
            Tag::List(vec![Tag::Compound(original.clone())]),
        );
        let before = chunk.to_nbt();
        assert!(chunk.set_spawner_entity(POS, "minecraft:player").is_err());
        assert_eq!(chunk.to_nbt(), before);
        chunk
            .set_spawner_entity(POS, "minecraft:cave_spider")
            .unwrap();
        assert_eq!(chunk.spawner(POS).unwrap().entity, "minecraft:cave_spider");
        chunk.set_spawner_entity(POS, "minecraft:skeleton").unwrap();
        original.insert("SpawnData", spawn_data(Some("minecraft:skeleton")));
        assert_eq!(chunk.block_entities().unwrap(), [Tag::Compound(original)]);
    }
}
