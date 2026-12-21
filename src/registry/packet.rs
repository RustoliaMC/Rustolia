//! Validate the stored configuration payloads before allowing replay.

use super::read::Reader;
use super::*;
use crate::nbt::{Limits, Tag, read_network_prefix};
use std::collections::HashSet;

type TagMembers<'a> = BTreeMap<(&'a str, &'a str), Vec<u32>>;
pub(super) type RegistryTags<'a> = BTreeMap<&'a str, BTreeMap<&'a str, Vec<u32>>>;

impl JukeboxSong {
    fn read(id: u32, tag: &Tag) -> io::Result<Self> {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid jukebox song"));
        };
        let (Some(&Tag::Float(length)), Some(&Tag::Int(signal @ 0..=15))) = (
            fields.get("length_in_seconds"),
            fields.get("comparator_output"),
        ) else {
            return Err(invalid("invalid jukebox song properties"));
        };
        let ticks = (f32::from_bits(length) * 20.).ceil();
        if !ticks.is_finite() || ticks <= 0. || ticks >= i32::MAX as f32 {
            return Err(invalid("invalid jukebox song length"));
        }
        Ok(Self {
            id,
            stop_at: ticks as i64 + 20,
            signal: signal as u8,
        })
    }
}

impl<'a> Reader<'a> {
    pub(super) fn varint(&mut self) -> io::Result<usize> {
        let mut n = 0;
        for shift in (0..=28).step_by(7) {
            let byte = self.byte()?;
            if (shift == 28 && byte > 7) || (shift != 0 && byte == 0) {
                return Err(invalid("invalid registry packet VarInt"));
            }
            n |= ((byte & 0x7f) as usize) << shift;
            if byte < 128 {
                return Ok(n);
            }
        }
        Err(invalid("overlong registry packet VarInt"))
    }

    pub(super) fn identifier(&mut self) -> io::Result<&'a str> {
        let len = self.varint()?;
        self.text(len, true)
    }

    fn registry_data(
        &mut self,
        tables: &BTreeMap<String, Table>,
        songs: &mut HashMap<String, JukeboxSong>,
    ) -> io::Result<&'a str> {
        let name = self.identifier()?;
        let table = tables
            .get(name)
            .ok_or_else(|| invalid("unknown synchronized registry"))?;
        if self.varint()? != table.entries.len() {
            return Err(invalid("synchronized registry length mismatch"));
        }
        for (id, entry) in table.entries.iter().enumerate() {
            if self.identifier()? != entry {
                return Err(invalid("missing or misordered synchronized registry entry"));
            }
            let (tag, _) = self.registry_entry()?;
            if name == "minecraft:jukebox_song" {
                songs.insert(entry.clone(), JukeboxSong::read(id as u32, &tag)?);
            }
        }
        Ok(name)
    }

    pub(super) fn registry_entry(&mut self) -> io::Result<(Tag, &'a [u8])> {
        if self.byte()? != 1 {
            return Err(invalid("missing synchronized registry entry"));
        }
        let (tag, size) = read_network_prefix(self.0, Limits::default())
            .map_err(|_| invalid("invalid synchronized registry NBT"))?;
        if tag == Tag::End {
            return Err(invalid("missing synchronized registry data"));
        }
        Ok((tag, self.take(size)?))
    }

    fn tags(
        &mut self,
        tables: &BTreeMap<String, Table>,
        requested: impl Fn(&str, &str) -> bool,
    ) -> io::Result<TagMembers<'a>> {
        Ok(self
            .registry_tags(tables, requested)?
            .into_iter()
            .flat_map(|(name, tags)| {
                tags.into_iter()
                    .map(move |(key, members)| ((name, key), members))
            })
            .collect())
    }

    pub(super) fn registry_tags(
        &mut self,
        tables: &BTreeMap<String, Table>,
        requested: impl Fn(&str, &str) -> bool,
    ) -> io::Result<RegistryTags<'a>> {
        let mut result = RegistryTags::new();
        for _ in 0..self.varint()? {
            let name = self.identifier()?;
            if result.contains_key(name) {
                return Err(invalid("duplicate tag registry"));
            }
            let table = tables
                .get(name)
                .ok_or_else(|| invalid("unknown tag registry"))?;
            let mut tags = HashSet::new();
            let mut registry = BTreeMap::new();
            for _ in 0..self.varint()? {
                let key = self.identifier()?;
                if !tags.insert(key) {
                    return Err(invalid("duplicate tag"));
                }
                let mut selected = requested(name, key).then(Vec::new);
                for _ in 0..self.varint()? {
                    let id = self.varint()?;
                    if id >= table.entries.len() {
                        return Err(invalid("unknown tag member"));
                    }
                    if let Some(members) = &mut selected {
                        members.push(id as u32);
                    }
                }
                if let Some(members) = selected {
                    registry.insert(key, members);
                }
            }
            result.insert(name, registry);
        }
        if !result.contains_key("minecraft:block") || !result.contains_key("minecraft:item") {
            return Err(invalid("missing block or item tags"));
        }
        Ok(result)
    }

    pub(super) fn configuration(
        &mut self,
        tables: &BTreeMap<String, Table>,
        songs: &mut HashMap<String, JukeboxSong>,
    ) -> io::Result<Vec<ConfigPacket>> {
        let count = self.length(256)?;
        let mut packets = Vec::new();
        for _ in 0..count {
            let id = self.number()?;
            let size = self.length((1 << 21) - 2)?;
            let payload = self.take(size)?;
            packets.push(ConfigPacket {
                id,
                payload: payload.to_vec(),
            });
        }
        validate_configuration(&packets, tables, songs)?;
        Ok(packets)
    }
}

pub(super) fn validate_configuration(
    packets: &[ConfigPacket],
    tables: &BTreeMap<String, Table>,
    songs: &mut HashMap<String, JukeboxSong>,
) -> io::Result<()> {
    let count = packets.len();
    let mut synced = HashSet::new();
    for (i, packet) in packets.iter().enumerate() {
        if packet.payload.len() > (1 << 21) - 2 {
            return Err(invalid("configuration packet exceeds size limit"));
        }
        let mut data = Reader(&packet.payload);
        match (i, packet.id) {
            (0, 13) if data.varint()? == 1 && data.identifier()? == "minecraft:vanilla" => {}
            (1, 15) if data.varint()? == 0 => {}
            (_, 7) if i >= 2 && i + 1 < count => {
                if !synced.insert(data.registry_data(tables, songs)?) {
                    return Err(invalid("duplicate synchronized registry"));
                }
            }
            (_, 14) if i + 1 == count => {
                data.registry_tags(tables, |_, _| false)?;
            }
            _ => return Err(invalid("unexpected configuration packet")),
        }
        if !data.0.is_empty() {
            return Err(invalid("trailing configuration packet data"));
        }
    }
    // RegistryDataLoader.SYNCHRONIZED_REGISTRIES for protocol 777.
    if synced.len() != 32
        || !synced.contains("minecraft:worldgen/biome")
        || !synced.contains("minecraft:dimension_type")
    {
        return Err(invalid("incomplete registry synchronization"));
    }
    Ok(())
}

impl RegistrySnapshot {
    /// PaintingVariant.DIRECT_CODEC is already present in the client
    /// configuration. Keep dimensions indexed by the same runtime ID as
    /// entity metadata, including variants absent from the placeable tag.
    pub(crate) fn painting_dimensions(&self) -> io::Result<Vec<[u8; 2]>> {
        const TABLE: &str = "minecraft:painting_variant";
        for packet in self.configuration_packets().iter().filter(|p| p.id == 7) {
            let mut data = Reader(&packet.payload);
            if data.identifier()? != TABLE {
                continue;
            }
            let mut dimensions = Vec::new();
            for id in 0..data.varint()? {
                if self.name(TABLE, id as u32) != Some(data.identifier()?) || data.byte()? != 1 {
                    return Err(invalid("missing painting variant"));
                }
                let (tag, size) = read_network_prefix(data.0, Limits::default())
                    .map_err(|_| invalid("malformed painting variant"))?;
                data.take(size)?;
                let Tag::Compound(fields) = tag else {
                    return Err(invalid("invalid painting variant"));
                };
                let (Some(&Tag::Int(w @ 1..=16)), Some(&Tag::Int(h @ 1..=16))) =
                    (fields.get("width"), fields.get("height"))
                else {
                    return Err(invalid("invalid painting dimensions"));
                };
                dimensions.push([w as u8, h as u8]);
            }
            return Ok(dimensions);
        }
        Ok(Vec::new())
    }

    /// Resolve a synced tag once during rules loading. Gameplay can index
    /// the resulting runtime IDs without retaining every tag in memory.
    pub fn tag_ids(&self, table: &str, tag: &str) -> io::Result<Option<Vec<u32>>> {
        Ok(self
            .selected_tag_ids(|name, key| name == table && key == tag)?
            .into_values()
            .next())
    }

    /// Cache the exact synced definitions, including replacements of
    /// built-in keys. A datapack overlay gets a fresh cache.
    pub(crate) fn damage_definition(&self, id: u32) -> Option<&DamageDefinition> {
        self.damage_types
            .get_or_init(|| self.read_damage_types().unwrap_or_default())
            .get(id as usize)
    }

    fn read_damage_types(&self) -> io::Result<Vec<DamageDefinition>> {
        for packet in self
            .configuration_packets()
            .iter()
            .filter(|packet| packet.id == 7)
        {
            let mut reader = Reader(&packet.payload);
            if reader.identifier()? != "minecraft:damage_type" {
                continue;
            }
            return (0..reader.varint()?)
                .map(|_| {
                    reader.identifier()?;
                    let (Tag::Compound(fields), _) = reader.registry_entry()? else {
                        return Err(invalid("invalid damage type"));
                    };
                    let string = |field: &str| match fields.get(field) {
                        Some(Tag::String(s)) => s.to_string_lossy(),
                        _ => String::new(),
                    };
                    Ok(DamageDefinition {
                        exhaustion: match fields.get("exhaustion") {
                            Some(Tag::Float(bits)) => f32::from_bits(*bits),
                            _ => 0.,
                        },
                        scaling: string("scaling"),
                        message_id: string("message_id"),
                        fall_message: string("death_message_type") == "fall_variants",
                    })
                })
                .collect();
        }
        Ok(Vec::new())
    }

    /// Component validation also runs during item ticks. Keep the synced
    /// damage tags for this registry rather than rescanning UPDATE_TAGS.
    pub(crate) fn damage_tag(&self, name: &str) -> Option<&[u32]> {
        self.damage_tags
            .get_or_init(|| {
                self.selected_tag_ids(|registry, _| registry == "minecraft:damage_type")
                    .unwrap_or_default()
                    .into_iter()
                    .map(|((_, name), ids)| (name.to_owned(), ids))
                    .collect()
            })
            .get(name)
            .map(Vec::as_slice)
    }

    /// Scan UPDATE_TAGS once, validating all entries but retaining only
    /// requested members in wire order. Keys borrow the packet payload.
    pub(crate) fn selected_tag_ids(
        &self,
        requested: impl Fn(&str, &str) -> bool,
    ) -> io::Result<TagMembers<'_>> {
        let packet = self
            .packets
            .last()
            .filter(|p| p.id == 14)
            .ok_or_else(|| invalid("missing registry tags"))?;
        Reader(&packet.payload).tags(&self.tables, requested)
    }
}

#[test]
fn selected_tags_keep_empty_tags_and_validate_skipped_members() -> io::Result<()> {
    use crate::protocol::put_string;
    let mut items = Table::default();
    items
        .entries
        .extend(["test:a".to_owned(), "test:b".to_owned()]);
    let tables = BTreeMap::from([
        ("minecraft:block".into(), Table::default()),
        ("minecraft:item".into(), items),
    ]);
    let mut packet = vec![2];
    put_string(&mut packet, "minecraft:block");
    packet.push(1);
    put_string(&mut packet, "test:keep");
    packet.push(0);
    put_string(&mut packet, "minecraft:item");
    packet.push(2);
    put_string(&mut packet, "test:keep");
    packet.extend([3, 1, 0, 1]);
    put_string(&mut packet, "test:skip");
    packet.extend([1, 0]);

    let keep = |_: &str, key: &str| key == "test:keep";
    let tags = Reader(&packet).tags(&tables, keep)?;
    assert_eq!(tags.len(), 2);
    assert!(tags[&("minecraft:block", "test:keep")].is_empty());
    assert_eq!(tags[&("minecraft:item", "test:keep")], [1, 0, 1]);
    *packet.last_mut().unwrap() = 2;
    assert!(Reader(&packet).tags(&tables, keep).is_err());
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn banner_pattern_runtime_ids_follow_canvas_configuration() -> io::Result<()> {
    const KEY: &str = "minecraft:banner_pattern";
    let snapshot = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let mut found = false;
    for packet in snapshot
        .configuration_packets()
        .iter()
        .filter(|p| p.id == 7)
    {
        let mut data = Reader(&packet.payload);
        if data.identifier()? != KEY {
            continue;
        }
        assert!(!found);
        found = true;
        let count = data.varint()?;
        assert_eq!(count, 43);
        assert_eq!(snapshot.entries(KEY).unwrap().len(), count);
        for id in 0..count as u32 {
            let name = data.identifier()?;
            assert_eq!(snapshot.id(KEY, name), Some(id));
            assert_eq!(snapshot.name(KEY, id), Some(name));
            assert_eq!(data.byte()?, 1);
            let (tag, size) = read_network_prefix(data.0, Limits::default()).unwrap();
            data.take(size)?;
            let Tag::Compound(fields) = tag else {
                panic!("expected BannerPattern.DIRECT_CODEC record");
            };
            assert_eq!(fields.get("asset_id"), Some(&Tag::String(name.into())));
        }
        assert!(data.0.is_empty());
    }
    assert!(found);
    // ByteBufCodecs.holder adds one on the wire. Registry IDs start at zero.
    assert_eq!(snapshot.id(KEY, "minecraft:base"), Some(0));
    assert_eq!(snapshot.id(KEY, "minecraft:stripe_center"), Some(32));
    assert_eq!(snapshot.name(KEY, 42), Some("minecraft:triangles_top"));
    assert_eq!(snapshot.id(KEY, "base"), None);
    assert_eq!(snapshot.name(KEY, 43), None);
    Ok(())
}
