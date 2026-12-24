use super::*;
use crate::chunk::{HANGING_SIGN, SIGN, Sign, Spawner};
use crate::nbt::{Compound, Tag, write_network};

// Paper.excessiveTELimit counts every block entity. Only types overriding
// BlockEntity.getUpdatePacket can leave the inline list (even for empty tags).
const DEFAULT_LIMIT: usize = 750;
pub(super) static BLOCK_ENTITY_LIMIT: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
    std::env::var("Paper.excessiveTELimit")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .map_or(DEFAULT_LIMIT, |limit| limit.max(0) as usize)
});

fn has_update(entry: &Tag) -> bool {
    let Tag::Compound(fields) = entry else { return false };
    let Some(Tag::String(id)) = fields.get("id") else { return false };
    matches!(
        id.to_string_lossy().as_str(),
        SIGN | HANGING_SIGN | "minecraft:banner" | "minecraft:beacon"
            | "minecraft:brushable_block" | "minecraft:campfire" | "minecraft:conduit"
            | "minecraft:copper_golem_statue" | "minecraft:creaking_heart"
            | "minecraft:decorated_pot" | "minecraft:end_gateway" | "minecraft:jigsaw"
            | "minecraft:mob_spawner" | "minecraft:shelf" | "minecraft:skull"
            | "minecraft:structure_block" | "minecraft:test_block"
            | "minecraft:test_instance_block" | "minecraft:trial_spawner" | "minecraft:vault"
    )
}

/// BlockEntityInfo uses an optional network tag. Disk tags may contain
/// inventories, private plugin data and commands. Build each supported
/// client payload separately and send an absent tag for all other types.
pub(super) fn append(
    packets: &mut ChunkPackets,
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    sections: u16,
    limit: usize,
) -> Result<(), ChunkWireError> {
    append_entities(packets, chunk, ids, Some(sections), limit, None)
}

/// Resend the selected block entity through the regular client tag encoder.
pub(crate) fn block_entity_update(
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    pos: [i32; 3],
) -> Result<Option<Vec<u8>>, ChunkWireError> {
    let mut packets = ChunkPackets::default();
    append_entities(&mut packets, chunk, ids, None, 0, Some(pos))?;
    Ok(packets.updates.pop())
}

fn append_entities(
    packets: &mut ChunkPackets,
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    sections: Option<u16>,
    limit: usize,
    selected: Option<[i32; 3]>,
) -> Result<(), ChunkWireError> {
    let bad = ChunkWireError::BlockEntities;
    let entities = chunk
        .block_entities()
        .map_err(|_| ChunkWireError::BlockEntities)?;
    if selected.is_none() {
        let overflow = entities
            .iter()
            .skip(limit)
            .filter(|e| has_update(e))
            .count();
        put_varint(&mut packets.initial, entities.len() - overflow);
        packets.updates.reserve(overflow);
    }
    for (ordinal, entry) in entities.iter().enumerate() {
        if let Some([x, y, z]) = selected {
            let Tag::Compound(fields) = entry else {
                continue;
            };
            if fields.get("x") != Some(&Tag::Int(x))
                || fields.get("y") != Some(&Tag::Int(y))
                || fields.get("z") != Some(&Tag::Int(z))
                || !has_update(entry)
            {
                continue;
            }
        }
        let Tag::Compound(fields) = entry else {
            return Err(bad);
        };
        let (Some(Tag::String(name)), Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) = (
            fields.get("id"),
            fields.get("x"),
            fields.get("y"),
            fields.get("z"),
        ) else {
            return Err(bad);
        };
        let index = (y >> 4) - chunk.min_section_y();
        if x >> 4 != chunk.pos().x
            || z >> 4 != chunk.pos().z
            || sections.is_some_and(|sections| !(0..i32::from(sections)).contains(&index))
        {
            return Err(bad);
        }
        let kind = ids
            .block_entity_id(&name.to_string_lossy())
            .ok_or(ChunkWireError::BlockEntities)?;
        let separate = selected.is_some() || ordinal >= limit && has_update(entry);
        let out = if separate {
            let pos = crate::protocol::pack_position([x, y, z]);
            packets.updates.push(pos.to_be_bytes().to_vec());
            packets.updates.last_mut().unwrap()
        } else {
            packets.initial.push(((x & 15) << 4 | (z & 15)) as u8);
            packets.initial.extend((y as i16).to_be_bytes());
            &mut packets.initial
        };
        put_varint(out, kind as usize);
        let tag_start = out.len();
        if *name == "minecraft:mob_spawner"
            && chunk.supports_spawners()
            && chunk
                .block(x, y, z)
                .is_some_and(|state| *state.name() == "minecraft:spawner")
            && let Some(update) = Spawner::parse(fields)
                .ok()
                .and_then(|spawner| spawner.update_tag())
                .or_else(|| room_spawner(chunk, fields))
        {
            out.extend(write_network(&update).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == "minecraft:trial_spawner"
            && let Some(trial) = chunk
                .block(x, y, z)
                .and_then(|s| crate::chunk::trial::Trial::parse(s, fields))
        {
            out.extend(
                write_network(&trial.update_tag()).map_err(|_| ChunkWireError::BlockEntities)?,
            );
        } else if *name == "minecraft:piston"
            && let Some(tag) = chunk
                .block(x, y, z)
                .and_then(|state| crate::chunk::MovingPiston::network(state, fields, ids))
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::Campfire::ID
            && let Some(registry) = ids.item_registry()
            && let Ok(fire) = chunk.campfire([x, y, z], registry)
        {
            out.extend(write_network(&fire.update()).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::WoodenShelf::ID
            && let Some(registry) = ids.item_registry()
            && let Ok(shelf) = chunk.wooden_shelf([x, y, z], registry)
        {
            out.extend(write_network(&shelf.update()).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::pot::ID
            && chunk
                .block(x, y, z)
                .is_some_and(|s| *s.name() == crate::chunk::pot::ID)
            && let Some(update) = crate::chunk::pot::update(fields).filter(|tag| !tag.is_empty())
        {
            out.extend(
                write_network(&Tag::Compound(update)).map_err(|_| ChunkWireError::BlockEntities)?,
            );
        } else if *name == crate::chunk::BANNER
            && let Some(tag) = chunk
                .block(x, y, z)
                .and_then(|state| crate::chunk::Banner::network(state, fields))
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::vault::ID
            && let Ok(vault) = chunk.vault([x, y, z])
        {
            out.extend(
                write_network(&vault.shared.update()).map_err(|_| ChunkWireError::BlockEntities)?,
            );
        } else if *name == crate::chunk::heart::ID
            && let Ok(tag) = chunk.heart_update([x, y, z])
            && matches!(&tag, Tag::Compound(fields) if !fields.is_empty())
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == "minecraft:skull"
            && chunk.block(x, y, z).is_some_and(crate::chunk::skull)
            && let Some(tag) = ChunkData::skull_tag(fields)
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::BEACON
            && let Ok(tag) = chunk.beacon_update([x, y, z])
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::CONDUIT
            && let Ok(tag) = chunk.conduit_update([x, y, z])
            && matches!(&tag, Tag::Compound(fields) if !fields.is_empty())
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == crate::chunk::brush::ID
            && let Ok(brush) = chunk.brushable([x, y, z])
        {
            let tag = brush.update(chunk.brush_face([x, y, z]));
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if *name == "minecraft:end_gateway"
            && let Ok(update) = chunk.gateway_update([x, y, z])
        {
            out.extend(write_network(&update).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if (*name == SIGN || *name == HANGING_SIGN)
            && let Some(kind) = chunk
                .block(x, y, z)
                .and_then(|state| Sign::entity_id(&state.name().to_string_lossy()))
            && let Ok(tag) = Sign::client_tag(fields, kind)
            && let Ok(tag) = write_network(&Tag::Compound(tag))
        {
            out.extend(tag);
        } else if let Some((_, tag)) = chunk
            .block(x, y, z)
            .and_then(|state| crate::chunk::operator::update_tag(state, fields))
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if separate {
            // BlockEntityData requires a compound, unlike the optional inline tag.
            out.extend([10, 0]);
        } else {
            out.push(0);
        }
        if !separate && out[tag_start..] == [10, 0] {
            out.truncate(tag_start);
            out.push(0);
        }
        if selected.is_some() {
            break;
        }
    }
    Ok(())
}

fn spawn_data(mob: &str) -> Tag {
    let mut entity = Compound::new();
    if !mob.is_empty() {
        entity.insert("id", Tag::String(mob.into()));
    }
    let mut spawn = Compound::new();
    spawn.insert("entity", Tag::Compound(entity));
    Tag::Compound(spawn)
}

impl Spawner {
    /// SpawnerBlockEntity.getUpdateTag omits SpawnPotentials. Both the
    /// initial chunk and a subsequent egg edit use the same custom tag.
    pub(crate) fn update_tag(&self) -> Option<Tag> {
        // BaseSpawner.save inserts at most eleven fields before the final
        // SpawnPotentials (removed in getUpdateTag). Paper's 16-slot fastutil
        // table changes iteration order when extended delay keys are present.
        let mut slots = [const { None }; 16];
        let mut insert = |key: &'static str, tag: Tag| {
            let hash = key
                .bytes()
                .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
            let mixed = hash.wrapping_mul(0x9e37_79b9);
            let mut i = ((mixed ^ (mixed >> 16)) & 15) as usize;
            while slots[i].is_some() {
                i = (i + 1) & 15;
            }
            slots[i] = Some((key, tag));
        };
        // Paper retains the full delays alongside the vanilla shorts.
        let limit = i32::from(i16::MAX);
        if self.delay > limit {
            insert("Paper.Delay", Tag::Int(self.delay));
        }
        insert("Delay", Tag::Short(self.delay.min(limit) as i16));
        if self.min_spawn_delay.max(self.max_spawn_delay) > limit {
            insert("Paper.MinSpawnDelay", Tag::Int(self.min_spawn_delay));
            insert("Paper.MaxSpawnDelay", Tag::Int(self.max_spawn_delay));
        }
        insert(
            "MinSpawnDelay",
            Tag::Short(self.min_spawn_delay.min(limit) as i16),
        );
        insert(
            "MaxSpawnDelay",
            Tag::Short(self.max_spawn_delay.min(limit) as i16),
        );
        insert("SpawnCount", Tag::Short(self.spawn_count as i16));
        insert(
            "MaxNearbyEntities",
            Tag::Short(self.max_nearby_entities as i16),
        );
        insert(
            "RequiredPlayerRange",
            Tag::Short(self.required_player_range as i16),
        );
        insert("SpawnRange", Tag::Short(self.spawn_range as i16));
        if self.has_spawn_data {
            insert("SpawnData", self.network_spawn_data());
        }
        Some(Tag::Compound(slots.into_iter().rev().flatten().collect()))
    }
}

/// For records outside the editable schema, only project fresh monster
/// room defaults and the original three dungeon types.
fn room_spawner(chunk: &ChunkData, fields: &Compound) -> Option<Tag> {
    if !chunk.has_monster_room_profile() {
        return None;
    }
    let Tag::Compound(spawn) = fields.get("SpawnData")? else {
        return None;
    };
    let Tag::Compound(entity) = spawn.get("entity")? else {
        return None;
    };
    let Tag::String(id) = entity.get("id")? else {
        return None;
    };
    let mob = ["minecraft:skeleton", "minecraft:zombie", "minecraft:spider"]
        .into_iter()
        .find(|mob| *id == *mob)?;
    let mut update = Compound::new();
    update.insert("SpawnData", spawn_data(mob));
    for (field, value) in [
        ("MaxNearbyEntities", 6),
        ("MinSpawnDelay", 200),
        ("SpawnRange", 4),
        ("MaxSpawnDelay", 800),
        ("RequiredPlayerRange", 16),
        ("SpawnCount", 4),
        ("Delay", 20),
    ] {
        if fields.get(field) != Some(&Tag::Short(value)) {
            return None;
        }
        update.insert(field, Tag::Short(value));
    }
    Some(Tag::Compound(update))
}

#[test]
fn excessive_signs_split_after_750_and_null_updates_stay_inline() {
    struct Ids;
    impl ChunkIds for Ids {
        fn block_id(&self, _: &BlockState) -> Option<u32> { Some(1) }
        fn block_entity_id(&self, id: &str) -> Option<u32> {
            match id {
                SIGN => Some(130),
                "minecraft:chest" => Some(2),
                _ => None,
            }
        }
        fn biome_id(&self, _: &str) -> Option<u32> { Some(0) }
        fn block_bits(&self) -> u8 { 15 }
        fn biome_bits(&self) -> u8 { 6 }
    }
    let chunk = ChunkData::new_flat(
        ChunkPos::new(-1, 2), -1, 1,
        &[(16, BlockState::new("minecraft:oak_sign"))], "minecraft:plains",
    ).unwrap();
    let pos = |i: i32| [-16 + i % 16, -16 + i / 256, 32 + (i / 16) % 16];
    let sign = Sign::default();
    let mut entries = Vec::new();
    for i in 0..753 {
        let mut fields = sign.to_nbt(pos(i)).unwrap();
        if i == 751 {
            fields.insert("id", Tag::String("minecraft:chest".into()));
        }
        entries.push(Tag::Compound(fields));
        if i < 749 { continue; }
        let mut data = chunk.to_nbt();
        data.insert("block_entities", Tag::List(entries.clone()));
        let source = ChunkData::from_nbt(data).unwrap();
        let mut packets = ChunkPackets::default();
        append(&mut packets, &source, &Ids, 1, DEFAULT_LIMIT).unwrap();
        assert_eq!(&packets.initial[..2], &[if i >= 751 { 0xef } else { 0xee }, 5]);
        let expected = [750, 752].into_iter().filter(|&n| n <= i).map(|n| {
            let mut body = crate::protocol::pack_position(pos(n)).to_be_bytes().to_vec();
            put_varint(&mut body, 130);
            body.extend(crate::protocol::sign::encoded_tag(&sign).unwrap());
            body
        }).collect::<Vec<_>>();
        assert_eq!(packets.updates, expected);
        if i == 752 {
            assert_eq!(
                block_entity_update(&source, &Ids, pos(750)).unwrap(),
                expected.first().cloned(),
            );
            assert!(
                block_entity_update(&source, &Ids, pos(751))
                    .unwrap()
                    .is_none()
            );
        }
    }
}

#[test]
fn lane_b_spawner_update_retains_spawn_data_without_potentials() -> std::io::Result<()> {
    let fields = crate::nbt::snbt::compound(
        r#"{id:"minecraft:mob_spawner",x:0,y:0,z:0,PublicBukkitValues:{private:1},
        SpawnData:{entity:{id:"sheep",Color:14b},internal:1,
        custom_spawn_rules:{block_light_limit:{min_inclusive:0,max_inclusive:7}},
        equipment:{loot_table:"minecraft:equipment/trial_chamber",slot_drop_chances:0.5f}},
        SpawnPotentials:[]}"#,
    ).map_err(std::io::Error::other)?;
    let Tag::Compound(update) = Spawner::parse(&fields)?.update_tag().unwrap() else {
        panic!("missing spawner update");
    };
    assert!(update.get("SpawnPotentials").is_none());
    assert!(update.get("PublicBukkitValues").is_none());
    let Some(Tag::Compound(spawn)) = update.get("SpawnData") else {
        panic!("missing SpawnData");
    };
    assert!(spawn.get("internal").is_none());
    let Some(Tag::Compound(entity)) = spawn.get("entity") else {
        panic!("missing entity");
    };
    assert_eq!(entity.get("id"), Some(&Tag::String("minecraft:sheep".into())));
    assert_eq!(entity.get("Color"), Some(&Tag::Byte(14)));
    let Some(Tag::Compound(rules)) = spawn.get("custom_spawn_rules") else {
        panic!("missing rules");
    };
    assert_eq!(rules.get("block_light_limit"), Some(&Tag::List(vec![Tag::Int(0), Tag::Int(7)])));
    assert!(spawn.get("equipment").is_some());
    Ok(())
}

#[test]
fn lane_b_brush_chunk_tag_uses_snapshot_face_and_optional_empty_tag() -> std::io::Result<()> {
    let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let pos = [0, 0, 0];
    let mut chunk = ChunkData::new_flat(
        ChunkPos::new(0, 0), 0, 1,
        &[(1, BlockState::new(crate::chunk::brush::SAND))], "minecraft:plains",
    ).map_err(std::io::Error::other)?;
    assert!(chunk.add_brushable(pos)?);
    let encode = |chunk: &ChunkData| {
        let mut packets = ChunkPackets::default();
        append(&mut packets, chunk, &registry, 1, DEFAULT_LIMIT).unwrap();
        packets.initial
    };
    assert_eq!(encode(&chunk)[5..], [0]);
    chunk.set_brush_face(pos, Some(4));
    let encoded = encode(&chunk);
    let expected = chunk.brushable(pos)?.update(Some(4));
    assert_eq!(encoded[5..], write_network(&expected).unwrap());
    assert_eq!(ChunkData::from_nbt(chunk.to_nbt()).unwrap().brush_face(pos), None);
    chunk.set_brush_face(pos, None);
    assert_eq!(encode(&chunk)[5..], [0]);
    Ok(())
}
