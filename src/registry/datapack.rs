use super::{RegistrySnapshot, Table, invalid, packet, read::Reader};
use crate::{
    components::{ComponentValueCodec, NbtValues},
    data_core::{Identifier, tags::TagAppender},
    datapack::DataPackOverlay,
    enchantment_system::{Enchantment, EnchantmentRegistry},
    enchantments::REGISTRY as ENCHANTMENTS,
    nbt::{self, Compound, Tag},
    protocol::{put_string, put_varint},
};
use serde_json::{Number, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

impl RegistrySnapshot {
    /// Apply world data to the configuration captured from Canvas. Existing
    /// runtime IDs stay in place, including IDs used by the static snapshot.
    pub fn with_datapacks(&self, overlay: &DataPackOverlay) -> io::Result<Self> {
        let mut next = self.clone();
        next.damage_types = Default::default();
        let mut synchronized = BTreeSet::new();
        for packet in next.packets.iter_mut().filter(|packet| packet.id == 7) {
            let mut reader = Reader(&packet.payload);
            let registry = reader.identifier()?;
            synchronized.insert(registry.to_owned());
            let entries = overlay
                .registry_entries(registry, |id| self.id(registry, &id.to_string()).is_some());
            if entries.is_empty() {
                continue;
            }
            let registry = registry.to_owned();
            let table = Arc::make_mut(&mut next.tables)
                .get_mut(&registry)
                .ok_or_else(|| invalid("unknown synchronized registry"))?;
            packet.payload = merge_registry(&registry, reader, table, entries)?;
        }

        if overlay.has_tag_changes() {
            let tags = next
                .packets
                .last_mut()
                .filter(|packet| packet.id == 14)
                .ok_or_else(|| invalid("missing registry tags"))?;
            let base = Reader(&tags.payload).registry_tags(&self.tables, |_, _| true)?;
            if let Some(payload) = merge_tags(&next.tables, &synchronized, &base, overlay)? {
                tags.payload = payload;
                next.damage_tags = Default::default();
            }
        }
        next.songs.clear();
        packet::validate_configuration(&next.packets, &next.tables, &mut next.songs)?;
        let codecs = PackCodecs {
            registry: &next,
            overlay,
        };
        for (id, value) in overlay.registry_entries(ENCHANTMENTS, |id| {
            self.id(ENCHANTMENTS, &id.to_string()).is_some()
        }) {
            Enchantment::from_json(value, &codecs).map_err(|error| {
                io::Error::new(error.kind(), format!("enchantment {id}: {error}"))
            })?;
        }
        Ok(next)
    }

    pub(crate) fn enchantment_packet(&self) -> Option<&[u8]> {
        self.configuration_packets()
            .iter()
            .filter(|packet| packet.id == 7)
            .find_map(|packet| {
                let mut reader = Reader(&packet.payload);
                (reader.identifier().ok()? == ENCHANTMENTS).then_some(reader.0)
            })
    }

    pub(crate) fn enchantment_json(&self) -> io::Result<Vec<(&str, Value)>> {
        let Some(payload) = self.enchantment_packet() else {
            return Ok(Vec::new());
        };
        let mut reader = Reader(payload);
        (0..reader.varint()?)
            .map(|_| {
                let id = reader.identifier()?;
                let (tag, _) = reader.registry_entry()?;
                Ok((id, enchantment_json(&tag)))
            })
            .collect()
    }

    pub fn enchantment_definitions(&self) -> io::Result<EnchantmentRegistry> {
        let mut registry = EnchantmentRegistry::default();
        for (id, value) in self.enchantment_json()? {
            let enchantment = Enchantment::from_json(&value, &NbtValues).map_err(|error| {
                io::Error::new(error.kind(), format!("enchantment {id}: {error}"))
            })?;
            registry.register(id, enchantment)?;
        }
        Ok(registry)
    }
}

struct PackCodecs<'a> {
    registry: &'a RegistrySnapshot,
    overlay: &'a DataPackOverlay,
}

impl ComponentValueCodec for PackCodecs<'_> {
    fn validate_holder(&self, registry: &str, id: &str, tag: bool) -> io::Result<()> {
        if !tag && self.overlay.resource_json(registry, id).is_some()
            || tag && self.overlay.resolve_tag(registry, id)?.is_some()
        {
            return Ok(());
        }
        self.registry.validate_holder(registry, id, tag)
    }
}

fn enchantment_json(tag: &Tag) -> Value {
    match tag {
        Tag::Compound(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.to_string_lossy(), enchantment_json(value)))
                .collect(),
        ),
        Tag::String(value) => Value::String(value.to_string_lossy()),
        Tag::List(values) => Value::Array(values.iter().map(enchantment_json).collect()),
        Tag::ByteArray(values) => Value::Array(values.iter().copied().map(Value::from).collect()),
        Tag::IntArray(values) => Value::Array(values.iter().copied().map(Value::from).collect()),
        Tag::LongArray(values) => Value::Array(values.iter().copied().map(Value::from).collect()),
        Tag::Byte(value @ (0 | 1)) => Value::Bool(*value == 1),
        Tag::Byte(value) => (*value).into(),
        Tag::Short(value) => (*value).into(),
        Tag::Int(value) => (*value).into(),
        Tag::Long(value) => (*value).into(),
        Tag::Float(value) => f32::from_bits(*value).into(),
        Tag::Double(value) => f64::from_bits(*value).into(),
        Tag::End => Value::Null,
    }
}

fn merge_registry(
    registry: &str,
    mut reader: Reader<'_>,
    table: &mut Table,
    entries: BTreeMap<&Identifier, &Value>,
) -> io::Result<Vec<u8>> {
    let mut additions = BTreeMap::new();
    for (id, json) in entries {
        let tag = registry_tag(registry, json).map_err(|error| {
            io::Error::new(error.kind(), format!("{registry} entry {id}: {error}"))
        })?;
        let bytes = nbt::write_network(&tag).map_err(io::Error::other)?;
        additions.insert(id.to_string(), bytes);
    }

    let count = reader.varint()?;
    if count != table.entries.len() {
        return Err(invalid("synchronized registry length mismatch"));
    }
    let mut payload = Vec::new();
    put_string(&mut payload, registry);
    put_varint(
        &mut payload,
        count
            + additions
                .keys()
                .filter(|id| !table.ids.contains_key(*id))
                .count(),
    );
    for name in &table.entries {
        if reader.identifier()? != name {
            return Err(invalid("misordered synchronized registry entry"));
        }
        let (_, base) = reader.registry_entry()?;
        let replacement = additions.remove(name);
        write_entry(&mut payload, name, replacement.as_deref().unwrap_or(base));
    }
    for (name, bytes) in additions {
        write_entry(&mut payload, &name, &bytes);
        table.ids.insert(name.clone(), table.entries.len() as u32);
        table.entries.push(name);
    }
    Ok(payload)
}

fn write_entry(payload: &mut Vec<u8>, id: &str, bytes: &[u8]) {
    put_string(payload, id);
    payload.push(1);
    payload.extend_from_slice(bytes);
}

type Tags = BTreeMap<String, BTreeMap<String, Vec<u32>>>;

fn merge_tags(
    tables: &BTreeMap<String, Table>,
    synchronized: &BTreeSet<String>,
    base: &packet::RegistryTags<'_>,
    overlay: &DataPackOverlay,
) -> io::Result<Option<Vec<u8>>> {
    let keys: BTreeSet<_> = overlay.tag_keys().collect();
    let mut output = Tags::new();
    let mut changed = false;
    for (registry, table) in tables {
        let vanilla = base.get(registry.as_str());
        if vanilla.is_none() && !synchronized.contains(registry) {
            continue;
        }
        let path = registry.strip_prefix("minecraft:").unwrap_or(registry);
        let prefix = format!("{path}/");
        let mut custom: BTreeSet<_> = keys
            .iter()
            .filter_map(|key| {
                let entry = key.path().strip_prefix(&prefix)?;
                Some(format!("{}:{entry}", key.namespace()))
            })
            .collect();
        if vanilla.is_none() && custom.is_empty() {
            continue;
        }

        let parents = if path == "item" {
            overlay.vanilla_item_parents(&custom)
        } else {
            BTreeMap::new()
        };
        let mut raw = BTreeMap::new();
        let mut members = BTreeMap::new();
        for (&name, ids) in vanilla.into_iter().flatten() {
            let name = Identifier::parse(name)?;
            let key = name.with_path(&format!("{path}/{}", name.path()))?;
            if overlay.filters_vanilla("tags", &key) {
                changed = true;
            } else {
                members.insert(name.to_string(), ids.clone());
            }
            if let Some(&tag) = parents.get(&key) {
                custom.insert(name.to_string());
                raw.insert(key.clone(), (key, tag.clone()));
            } else if !custom.is_empty() || !parents.is_empty() {
                let mut tag = TagAppender::default();
                for &id in ids {
                    tag.add(Identifier::parse(&table.entries[id as usize])?);
                }
                raw.insert(key.clone(), (key, tag));
            }
        }
        for name in custom {
            let ids = overlay
                .resolve_tag_from(
                    path,
                    &Identifier::parse(&name)?,
                    |id| table.ids.contains_key(&id.to_string()),
                    |key| raw.get(key),
                )?
                .unwrap_or_default()
                .iter()
                .map(|id| table.ids[&id.to_string()])
                .collect::<Vec<_>>();
            changed |= members.get(&name) != Some(&ids);
            members.insert(name, ids);
        }
        output.insert(registry.clone(), members);
    }
    Ok(changed.then(|| encode_tags(&output)))
}

fn encode_tags(tags: &Tags) -> Vec<u8> {
    let mut payload = Vec::new();
    put_varint(&mut payload, tags.len());
    for (registry, tags) in tags {
        put_string(&mut payload, registry);
        put_varint(&mut payload, tags.len());
        for (name, members) in tags {
            put_string(&mut payload, name);
            put_varint(&mut payload, members.len());
            for &id in members {
                put_varint(&mut payload, id as usize);
            }
        }
    }
    payload
}

fn registry_tag(registry: &str, value: &Value) -> io::Result<Tag> {
    let Value::Object(fields) = value else {
        return json_to_nbt(registry, "", value);
    };
    let mut compound = Compound::new();
    for (key, value) in fields {
        let server_only = match registry {
            "minecraft:worldgen/biome" => matches!(key.as_str(), "carvers" | "features"),
            "minecraft:wolf_variant"
            | "minecraft:pig_variant"
            | "minecraft:cow_variant"
            | "minecraft:cat_variant"
            | "minecraft:chicken_variant"
            | "minecraft:frog_variant"
            | "minecraft:zombie_nautilus_variant" => key == "spawn_conditions",
            _ => false,
        };
        if !server_only && !value.is_null() {
            compound.insert(key.as_str(), json_to_nbt(registry, key, value)?);
        }
    }
    Ok(Tag::Compound(compound))
}

fn json_to_nbt(registry: &str, key: &str, value: &Value) -> io::Result<Tag> {
    Ok(match value {
        Value::Bool(value) => Tag::Byte(i8::from(*value)),
        Value::Number(value) => number_to_nbt(registry, key, value)?,
        Value::String(value) => Tag::String(value.as_str().into()),
        // The NBT writer wraps mixed lists using the empty-key compound
        // representation used by Minecraft's ListTag.
        Value::Array(values) => Tag::List(
            values
                .iter()
                .map(|value| json_to_nbt(registry, key, value))
                .collect::<io::Result<_>>()?,
        ),
        Value::Object(fields) => {
            let mut compound = Compound::new();
            for (key, value) in fields.iter().filter(|(_, value)| !value.is_null()) {
                compound.insert(key.as_str(), json_to_nbt(registry, key, value)?);
            }
            Tag::Compound(compound)
        }
        Value::Null => return Err(invalid("null has no network NBT representation")),
    })
}

fn number_to_nbt(registry: &str, key: &str, value: &Number) -> io::Result<Tag> {
    let float = match (registry, key) {
        ("minecraft:jukebox_song", "length_in_seconds")
        | ("minecraft:damage_type", "exhaustion")
        | ("minecraft:worldgen/biome", "temperature" | "downfall")
        | ("minecraft:dimension_type", "ambient_light")
        | ("minecraft:instrument", "use_duration" | "range") => true,
        // SoundEvent.fixedRange and variant SoundEvent wrappers.
        (_, "range")
            if registry.ends_with("_sound_variant") || registry == "minecraft:jukebox_song" =>
        {
            true
        }
        (_, "weight") if value.is_f64() => true,
        _ => false,
    };
    let double = registry == "minecraft:dimension_type" && key == "coordinate_scale";
    if !float && !double {
        if let Some(n) = value.as_i64() {
            return Ok(i32::try_from(n).map(Tag::Int).unwrap_or(Tag::Long(n)));
        }
        if !value.to_string().contains(['.', 'e', 'E']) {
            return Err(invalid("registry integer exceeds signed NBT range"));
        }
    }
    let n = value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| invalid("invalid registry number"))?;
    if float {
        let n = n as f32;
        if !n.is_finite() {
            return Err(invalid("registry float exceeds NBT range"));
        }
        Ok(Tag::Float(n.to_bits()))
    } else {
        Ok(Tag::Double(n.to_bits()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{datapack::tests::write_pack, registry::VANILLA_SNAPSHOT};
    use serde_json::json;

    fn table(names: &[&str]) -> Table {
        Table {
            entries: names.iter().map(|&name| name.to_owned()).collect(),
            ids: names
                .iter()
                .enumerate()
                .map(|(id, &name)| (name.to_owned(), id as u32))
                .collect(),
        }
    }

    #[test]
    fn registry_packet_round_trips_overrides_and_sorted_additions() -> io::Result<()> {
        let registry = "minecraft:damage_type";
        let mut table = table(&["minecraft:base", "minecraft:retained"]);
        let mut payload = vec![2];
        for name in &table.entries {
            write_entry(
                &mut payload,
                name,
                &nbt::write_network(&Tag::Int(7)).unwrap(),
            );
        }
        let ids = ["demo:z", "demo:a", "minecraft:base"].map(|id| Identifier::parse(id).unwrap());
        let json = json!({
            "exhaustion": 1,
            "message_id": "test",
            "mixed": [true, 2147483648i64, 0.25, "stone", {"count": 1}]
        });
        let payload = merge_registry(
            registry,
            Reader(&payload),
            &mut table,
            ids.iter().map(|id| (id, &json)).collect(),
        )?;
        let mut reader = Reader(&payload);
        assert_eq!(reader.identifier()?, registry);
        assert_eq!(reader.varint()?, 4);
        assert_eq!(
            table.entries,
            ["minecraft:base", "minecraft:retained", "demo:a", "demo:z"]
        );
        assert_eq!(table.ids["minecraft:base"], 0);
        assert_eq!(table.ids["demo:a"], 2);
        for expected in &table.entries {
            assert_eq!(reader.identifier()?, expected);
            let (tag, _) = reader.registry_entry()?;
            if expected == "minecraft:retained" {
                assert_eq!(tag, Tag::Int(7));
            } else {
                let Tag::Compound(fields) = tag else {
                    panic!("missing compound")
                };
                assert_eq!(fields.get("exhaustion"), Some(&Tag::Float(1f32.to_bits())));
                let Tag::List(mixed) = fields.get("mixed").unwrap() else {
                    panic!("missing list")
                };
                assert_eq!(
                    &mixed[..4],
                    &[
                        Tag::Byte(1),
                        Tag::Long(2147483648),
                        Tag::Double(0.25f64.to_bits()),
                        Tag::String("stone".into())
                    ]
                );
                assert_eq!(
                    mixed[4],
                    Tag::Compound([("count", Tag::Int(1))].into_iter().collect())
                );
            }
        }
        assert!(reader.0.is_empty());
        Ok(())
    }

    #[test]
    fn tag_packet_round_trips_replacement_nested_refs_and_optional_ids() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        write_pack(
            world.path(),
            "a",
            None,
            &[
                (
                    "minecraft/tags/item/base.json",
                    r#"{"replace":false,"values":["minecraft:dirt"]}"#,
                ),
                (
                    "demo/tags/items/more.json",
                    r##"{"values":["#minecraft:base","minecraft:stone",{"id":"demo:missing","required":false}]}"##,
                ),
                (
                    "demo/tags/item/nested.json",
                    r##"{"values":["#demo:more",{"id":"#demo:unknown","required":false}]}"##,
                ),
                (
                    "minecraft/tags/item/replace.json",
                    r#"{"values":["minecraft:sand"]}"#,
                ),
            ],
        )?;
        write_pack(
            world.path(),
            "b",
            None,
            &[(
                "minecraft/tags/item/replace.json",
                r#"{"replace":true,"values":["minecraft:dirt"]}"#,
            )],
        )?;
        let load = DataPackOverlay::discover(world.path(), &[], &[])?;
        assert!(load.diagnostics.is_empty(), "{:?}", load.diagnostics);
        let tables = BTreeMap::from([
            ("minecraft:block".into(), table(&["minecraft:stone"])),
            (
                "minecraft:item".into(),
                table(&["minecraft:stone", "minecraft:dirt", "minecraft:sand"]),
            ),
        ]);
        let bytes = encode_tags(&BTreeMap::from([
            ("minecraft:block".into(), BTreeMap::new()),
            (
                "minecraft:item".into(),
                BTreeMap::from([
                    ("minecraft:base".into(), vec![0]),
                    ("minecraft:replace".into(), vec![0]),
                ]),
            ),
        ]));
        let base = Reader(&bytes).registry_tags(&tables, |_, _| true)?;
        let bytes = merge_tags(&tables, &BTreeSet::new(), &base, &load.overlay)?.unwrap();
        let mut reader = Reader(&bytes);
        let result = reader.registry_tags(&tables, |_, _| true)?;
        assert!(reader.0.is_empty());
        assert!(result["minecraft:block"].is_empty());
        let items = &result["minecraft:item"];
        assert_eq!(items["minecraft:base"], [0, 1]);
        assert_eq!(items["minecraft:replace"], [1]);
        assert_eq!(items["demo:nested"], [0, 1]);

        write_pack(
            world.path(),
            "cycle",
            None,
            &[
                ("demo/tags/item/a.json", r##"{"values":["#demo:b"]}"##),
                ("demo/tags/item/b.json", r##"{"values":["#demo:a"]}"##),
            ],
        )?;
        let load = DataPackOverlay::discover(world.path(), &[], &[])?;
        assert!(
            merge_tags(&tables, &BTreeSet::new(), &base, &load.overlay)
                .err()
                .unwrap()
                .to_string()
                .contains("cyclic tag")
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn canvas_configuration_accepts_world_datapacks() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        write_pack(
            world.path(),
            "custom",
            None,
            &[
                (
                    "demo/painting_variant/custom.json",
                    r#"{"asset_id":"demo:custom","width":2,"height":3}"#,
                ),
                (
                    "demo/jukebox_song/custom.json",
                    r#"{"sound_event":"minecraft:music_disc.cat","description":{"text":"Custom"},"length_in_seconds":40,"comparator_output":4}"#,
                ),
                (
                    "demo/damage_type/custom.json",
                    r#"{"message_id":"custom","scaling":"never","exhaustion":0.25}"#,
                ),
                (
                    "demo/tags/block/custom.json",
                    r#"{"values":["minecraft:stone"]}"#,
                ),
                (
                    "demo/tags/items/custom.json",
                    r#"{"values":["minecraft:dirt"]}"#,
                ),
            ],
        )?;
        let load = DataPackOverlay::discover(world.path(), &[], &[])?;
        assert!(load.diagnostics.is_empty(), "{:?}", load.diagnostics);
        let base = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
        let next = base.with_datapacks(&load.overlay)?;
        for registry in [
            "minecraft:painting_variant",
            "minecraft:jukebox_song",
            "minecraft:damage_type",
        ] {
            let pinned = base.entries(registry).unwrap();
            assert_eq!(&next.entries(registry).unwrap()[..pinned.len()], pinned);
            assert_eq!(next.id(registry, "demo:custom"), Some(pinned.len() as u32));
        }
        assert_eq!(next.painting_dimensions()?.last(), Some(&[2, 3]));
        assert_eq!(next.songs["demo:custom"].signal, 4);
        assert_eq!(next.songs["demo:custom"].stop_at, 820);
        for (registry, element) in [
            ("minecraft:block", "minecraft:stone"),
            ("minecraft:item", "minecraft:dirt"),
        ] {
            assert_eq!(
                next.tag_ids(registry, "demo:custom")?,
                Some(vec![base.id(registry, element).unwrap()])
            );
        }
        let base_packets = base.configuration_packets();
        let next_packets = next.configuration_packets();
        assert_eq!(next_packets[..2], base_packets[..2]);
        assert_eq!(
            base_packets
                .iter()
                .zip(next_packets)
                .filter(|(a, b)| a.id == 7 && a != b)
                .count(),
            3
        );
        packet::validate_configuration(next_packets, &next.tables, &mut Default::default())
    }
}
