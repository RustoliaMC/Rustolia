//! Ordinary spawner records retain their full Java spawn data and weighted pool.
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
    custom: Option<SpawnData>,
    potentials: Vec<(i32, SpawnData)>,
    total_weight: i32,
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

#[derive(Clone, Debug, Eq, PartialEq)]
struct SpawnData {
    raw: Compound,
    entity: String,
    rules: Option<LightRules>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LightRules {
    pub block: [u8; 2],
    pub sky: [u8; 2],
}

fn integer(value: &Tag) -> Option<i32> {
    match *value {
        Tag::Byte(n) => Some(i32::from(n)),
        Tag::Short(n) => Some(i32::from(n)),
        Tag::Int(n) => Some(n),
        _ => None,
    }
}

fn light_limit(tag: Option<&Tag>) -> io::Result<[u8; 2]> {
    let endpoints = match tag {
        None => return Ok([0, 15]),
        Some(Tag::List(values)) if values.len() == 2 => [integer(&values[0]), integer(&values[1])],
        Some(Tag::IntArray(values)) if values.len() == 2 => [Some(values[0]), Some(values[1])],
        Some(Tag::ByteArray(values)) if values.len() == 2 => {
            [Some(i32::from(values[0])), Some(i32::from(values[1]))]
        }
        Some(Tag::Compound(values)) => [
            values.get("min_inclusive").and_then(integer),
            values.get("max_inclusive").and_then(integer),
        ],
        Some(value) => [integer(value); 2],
    };
    match endpoints {
        [Some(min @ 0..=15), Some(max @ 0..=15)] if min <= max => Ok([min as u8, max as u8]),
        _ => Err(invalid("invalid spawner light range")),
    }
}

impl SpawnData {
    fn parse(tag: &Tag) -> io::Result<Self> {
        let Tag::Compound(raw) = tag else {
            return Err(invalid("invalid spawner data"));
        };
        let Some(Tag::Compound(entity)) = raw.get("entity") else {
            return Err(invalid("missing spawner entity data"));
        };
        let rules = match raw.get("custom_spawn_rules") {
            None => None,
            Some(Tag::Compound(rules)) => Some(LightRules {
                block: light_limit(rules.get("block_light_limit"))?,
                sky: light_limit(rules.get("sky_light_limit"))?,
            }),
            _ => return Err(invalid("invalid spawner light rules")),
        };
        let id = match entity.get("id") {
            Some(Tag::String(id)) => id.to_string_lossy(),
            _ => String::new(),
        };
        let entity = if id.is_empty() || id.contains(':') {
            id
        } else {
            format!("minecraft:{id}")
        };
        Ok(Self {
            raw: raw.clone(),
            entity,
            rules,
        })
    }

    fn entity_data(&self) -> &Compound {
        let Some(Tag::Compound(entity)) = self.raw.get("entity") else {
            unreachable!("validated spawn data");
        };
        entity
    }

    fn is_plain(&self) -> bool {
        let entity = self.entity_data();
        self.raw.len() == 1
            && (entity.is_empty()
                || entity.len() == 1
                    && matches!(entity.get("id"), Some(Tag::String(id)) if *id == self.entity.as_str()))
    }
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

fn network_equipment(value: &Tag) -> Option<Tag> {
    fn chance(tag: &Tag) -> Option<Tag> {
        let value = match *tag {
            Tag::Float(_) => return Some(tag.clone()),
            Tag::Double(bits) => f64::from_bits(bits) as f32,
            Tag::Long(value) => value as f32,
            _ => integer(tag)? as f32,
        };
        Some(Tag::Float(value.to_bits()))
    }

    let Tag::Compound(equipment) = value else {
        return None;
    };
    let Some(Tag::String(table)) = equipment.get("loot_table") else {
        return None;
    };
    let table = crate::attributes::identifier(&table.to_string_lossy())?;
    let mut fields = Compound::new();
    fields.insert("loot_table", Tag::String(table.into()));
    if let Some(value) = equipment.get("slot_drop_chances") {
        let chances = match value {
            Tag::Compound(slots) if slots.is_empty() => None,
            Tag::Compound(slots) => {
                let mut result = Compound::new();
                for (slot, value) in slots.iter() {
                    if !matches!(
                        slot.to_string_lossy().as_str(),
                        "mainhand" | "offhand" | "feet" | "legs" | "chest" | "head" | "body" | "saddle"
                    ) {
                        return None;
                    }
                    result.insert(slot.clone(), chance(value)?);
                }
                let first = result.iter().next().map(|(_, value)| value);
                if result.len() == 8 && result.iter().all(|(_, value)| Some(value) == first) {
                    first.cloned()
                } else {
                    Some(Tag::Compound(result))
                }
            }
            value => Some(chance(value)?),
        };
        if let Some(chances) = chances {
            fields.insert("slot_drop_chances", chances);
        }
    }
    Some(Tag::Compound(fields))
}

impl Spawner {
    pub(crate) fn parse(fields: &Compound) -> io::Result<Self> {
        if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID) {
            return Err(invalid("expected spawner block entity"));
        }
        let spawn = fields.get("SpawnData").map(SpawnData::parse).transpose()?;
        let mut potentials = Vec::new();
        let mut total_weight = 0i32;
        match fields.get("SpawnPotentials") {
            None => {
                if let Some(data) = &spawn {
                    potentials.push((1, data.clone()));
                    total_weight = 1;
                }
            }
            Some(Tag::List(list)) => {
                for entry in list {
                    let Tag::Compound(entry) = entry else {
                        return Err(invalid("invalid spawner potential"));
                    };
                    let weight = entry
                        .get("weight")
                        .and_then(integer)
                        .filter(|weight| *weight >= 0)
                        .ok_or_else(|| invalid("invalid spawner weight"))?;
                    let data = entry
                        .get("data")
                        .ok_or_else(|| invalid("missing spawner potential data"))?;
                    total_weight = total_weight
                        .checked_add(weight)
                        .ok_or_else(|| invalid("spawner weight total exceeds integer range"))?;
                    potentials.push((weight, SpawnData::parse(data)?));
                }
            }
            _ => return Err(invalid("invalid spawner potentials")),
        }
        let counter = |key, default| match fields.get(key) {
            None => Ok(default),
            Some(value) => integer(value)
                .filter(|n| i16::try_from(*n).is_ok())
                .ok_or_else(|| invalid("invalid spawner counter")),
        };
        // BaseSpawner.save caps the vanilla shorts and writes both Paper
        // bounds if either needs an int. Delay has its own independent int.
        let short_min = counter("MinSpawnDelay", 200)?;
        let short_max = counter("MaxSpawnDelay", 800)?;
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
            (_, None) => counter("Delay", 20)?,
            (Some(Tag::Short(i16::MAX)), Some(&Tag::Int(n))) if n > MAX_SHORT => n,
            _ => return Err(invalid("invalid spawner delay")),
        };
        Ok(Self {
            pos: position(fields)?,
            has_spawn_data: spawn.is_some(),
            entity: spawn
                .as_ref()
                .map(|data| data.entity.clone())
                .unwrap_or_default(),
            custom: spawn.filter(|data| !data.is_plain()),
            potentials,
            total_weight,
            delay,
            min_spawn_delay,
            max_spawn_delay,
            spawn_count: counter("SpawnCount", 4)?,
            max_nearby_entities: counter("MaxNearbyEntities", 6)?,
            required_player_range: counter("RequiredPlayerRange", 16)?,
            spawn_range: counter("SpawnRange", 4)?,
        })
    }

    pub(crate) fn choose_next(&mut self, random: &mut impl crate::random::RandomSource) {
        if self.total_weight == 0 {
            return;
        }
        let mut pick = random.next_bounded(self.total_weight);
        for (weight, data) in &self.potentials {
            pick -= weight;
            if pick < 0 {
                self.has_spawn_data = true;
                self.entity.clone_from(&data.entity);
                self.custom = (!data.is_plain()).then(|| data.clone());
                break;
            }
        }
    }

    pub(crate) fn custom_entity(&self) -> Option<&Compound> {
        self.custom
            .as_ref()
            .map(SpawnData::entity_data)
            .filter(|entity| entity.len() > 1)
    }

    pub(crate) fn light_rules(&self) -> Option<LightRules> {
        self.custom.as_ref()?.rules
    }

    pub(crate) fn network_spawn_data(&self) -> Tag {
        let id = crate::attributes::identifier(&self.entity);
        let Some(data) = &self.custom else {
            return spawn_data(id.as_deref());
        };
        let mut entity = data.entity_data().clone();
        if let Some(id) = id {
            entity.insert("id", Tag::String(id.into()));
        } else {
            entity.remove("id");
        }
        let mut spawn = Compound::new();
        spawn.insert("entity", Tag::Compound(entity));
        if let Some(rules) = data.rules {
            let mut limits = Compound::new();
            for (key, [min, max]) in [
                ("block_light_limit", rules.block),
                ("sky_light_limit", rules.sky),
            ] {
                if [min, max] != [0, 15] {
                    let min = i32::from(min);
                    let max = i32::from(max);
                    limits.insert(key, if min == max {
                        Tag::Int(min)
                    } else {
                        Tag::List(vec![Tag::Int(min), Tag::Int(max)])
                    });
                }
            }
            spawn.insert("custom_spawn_rules", Tag::Compound(limits));
        }
        if let Some(equipment) = data.raw.get("equipment").and_then(network_equipment) {
            spawn.insert("equipment", equipment);
        }
        Tag::Compound(spawn)
    }

    fn spawn_tag(&self) -> Tag {
        self.custom.as_ref().map_or_else(
            || spawn_data((!self.entity.is_empty()).then_some(self.entity.as_str())),
            |data| Tag::Compound(data.raw.clone()),
        )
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
            && (self.has_spawner_profile()
                || self.fields.get(MARKER) == Some(&Tag::Byte(1))
                || self.block_entities().is_ok_and(|entries| {
                    entries.iter().any(|entry| {
                        matches!(entry, Tag::Compound(fields) if
                        matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID)
                        && position(fields).is_ok_and(|pos| self.spawner_block(pos)))
                    })
                }))
    }

    fn spawner_block(&self, [x, y, z]: [i32; 3]) -> bool {
        x >> 4 == self.pos().x
            && z >> 4 == self.pos().z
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

    fn locate_spawner_record(&self, pos: [i32; 3]) -> io::Result<Option<(usize, &Compound)>> {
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
                if found.is_some()
                    || !matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID)
                {
                    return Err(invalid("duplicate or foreign spawner block entity"));
                }
                found = Some((i, fields));
            }
        }
        Ok(found)
    }

    fn locate_spawner(&self, pos: [i32; 3]) -> io::Result<Option<(usize, Spawner)>> {
        self.locate_spawner_record(pos)?
            .map(|(index, fields)| Ok((index, Spawner::parse(fields)?)))
            .transpose()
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
        Ok(self.spawner_record_mut(index))
    }

    fn spawner_record_mut(&mut self, index: usize) -> &mut Compound {
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        fields
    }

    pub(crate) fn save_spawner_tick(
        &mut self,
        spawner: &Spawner,
        update_data: bool,
    ) -> io::Result<()> {
        let delay = spawner.delay;
        let short = i16::try_from(delay.min(MAX_SHORT))
            .map_err(|_| invalid("spawner delay below short minimum"))?;
        let (index, _) = self
            .locate_spawner_record(spawner.pos)?
            .ok_or_else(|| invalid("missing spawner block entity"))?;
        let fields = self.spawner_record_mut(index);
        if update_data && spawner.has_spawn_data {
            fields.insert("SpawnData", spawner.spawn_tag());
        }
        fields.insert("Delay", Tag::Short(short));
        if delay > MAX_SHORT {
            fields.insert("Paper.Delay", Tag::Int(delay));
        } else {
            fields.remove("Paper.Delay");
        }
        Ok(())
    }

    #[cfg(test)]
    fn set_spawner_delay(&mut self, pos: [i32; 3], delay: i32) -> io::Result<()> {
        let mut spawner = self.spawner(pos)?;
        let initialize = !spawner.has_spawn_data && matches!(spawner.delay, -1 | 0);
        spawner.delay = delay;
        spawner.has_spawn_data |= initialize;
        self.save_spawner_tick(&spawner, initialize)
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
    fn monster_room_spawner_rejects_malformed_and_duplicate_records_before_edits() {
        let mut chunk = fixture();
        Arc::make_mut(&mut chunk.fields)
            .insert("rustolia:terrain", Tag::String("monster_rooms".into()));
        let mut original = spawner_nbt(POS, "minecraft:spider");
        original.insert("Delay", Tag::Short(-1));
        let mut weighted = original.clone();
        weighted.insert(
            "SpawnPotentials",
            Tag::List(vec![spawn_data(Some("minecraft:pig"))]),
        );
        for entries in [vec![weighted], vec![original.clone(), original.clone()]] {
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

    #[test]
    fn ordinary_spawner_round_trips_weighted_java_data() -> io::Result<()> {
        use crate::random::{LegacyRandomSource, RandomSource};

        let mut chunk = fixture();
        let pos = POS;
        let mut entity = Compound::new();
        entity.insert("id", Tag::String("minecraft:pig".into()));
        entity.insert("NoAI", Tag::Byte(1));
        entity.insert("fixture:unknown", Tag::Long(41));
        let mut rules = Compound::new();
        rules.insert("block_light_limit", Tag::IntArray(vec![0, 7]));
        rules.insert("sky_light_limit", Tag::Int(15));
        let mut custom = Compound::new();
        custom.insert("entity", Tag::Compound(entity.clone()));
        custom.insert("custom_spawn_rules", Tag::Compound(rules));
        custom.insert("fixture:future_data", Tag::String("preserve".into()));
        let entry = |weight, data| {
            let mut entry = Compound::new();
            entry.insert("weight", Tag::Int(weight));
            entry.insert("data", data);
            Tag::Compound(entry)
        };
        let pool = Tag::List(vec![
            entry(1, spawn_data(Some("minecraft:spider"))),
            entry(4, Tag::Compound(custom.clone())),
        ]);
        let mut fields = crate::terrain::structure::spawner_nbt(pos, "minecraft:spider");
        fields.insert("SpawnPotentials", pool.clone());
        fields.insert("fixture:future_block_entity", Tag::Byte(1));
        Arc::make_mut(&mut chunk.fields)
            .insert("block_entities", Tag::List(vec![Tag::Compound(fields)]));
        let mut spawner = chunk.spawner(pos)?;
        let mut random = LegacyRandomSource::new(904);
        let mut expected = random.clone();
        let mut seen = [false, false];
        for _ in 0..32 {
            let pig = expected.next_bounded(5) > 0;
            spawner.choose_next(&mut random);
            assert_eq!(
                spawner.entity,
                if pig {
                    "minecraft:pig"
                } else {
                    "minecraft:spider"
                }
            );
            seen[usize::from(pig)] = true;
        }
        assert_eq!(seen, [true, true]);
        while spawner.entity != "minecraft:pig" {
            spawner.choose_next(&mut random);
        }
        assert_eq!(spawner.custom_entity(), Some(&entity));
        assert_eq!(
            spawner.light_rules(),
            Some(LightRules {
                block: [0, 7],
                sky: [15, 15]
            })
        );
        spawner.delay = 42;
        chunk.save_spawner_tick(&spawner, true)?;
        let chunk = ChunkData::from_nbt(chunk.into_nbt()).map_err(io::Error::other)?;
        assert_eq!(chunk.spawner(pos)?, spawner);
        let [Tag::Compound(saved)] = chunk.block_entities().map_err(io::Error::other)? else {
            panic!("expected one spawner record");
        };
        assert_eq!(saved.get("SpawnData"), Some(&Tag::Compound(custom)));
        assert_eq!(saved.get("SpawnPotentials"), Some(&pool));
        assert_eq!(
            saved.get("fixture:future_block_entity"),
            Some(&Tag::Byte(1))
        );
        Ok(())
    }
}
