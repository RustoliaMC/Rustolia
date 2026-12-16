use super::*;
use crate::chunk::{HANGING_SIGN, SIGN, Sign, Spawner};
use crate::nbt::{Compound, Tag, write_network};

/// BlockEntityInfo uses an optional network tag. Disk tags may contain
/// inventories, private plugin data and commands. Build each supported
/// client payload separately and send an absent tag for all other types.
pub(super) fn append(
    out: &mut Vec<u8>,
    chunk: &ChunkData,
    ids: &impl ChunkIds,
    sections: u16,
) -> Result<(), ChunkWireError> {
    let bad = ChunkWireError::BlockEntities;
    let entities = chunk
        .block_entities()
        .map_err(|_| ChunkWireError::BlockEntities)?;
    put_varint(out, entities.len());
    for entry in entities {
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
            || !(0..i32::from(sections)).contains(&index)
        {
            return Err(bad);
        }
        let kind = ids
            .block_entity_id(&name.to_string_lossy())
            .ok_or(ChunkWireError::BlockEntities)?;
        out.push(((x & 15) << 4 | (z & 15)) as u8);
        out.extend((y as i16).to_be_bytes());
        put_varint(out, kind as usize);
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
            out.extend(
                write_network(&brush.update(None)).map_err(|_| ChunkWireError::BlockEntities)?,
            );
        } else if *name == "minecraft:end_gateway"
            && let Ok(update) = chunk.gateway_update([x, y, z])
        {
            out.extend(write_network(&update).map_err(|_| ChunkWireError::BlockEntities)?);
        } else if (*name == SIGN || *name == HANGING_SIGN)
            && let Some(kind) = chunk
                .block(x, y, z)
                .and_then(|state| Sign::entity_id(&state.name().to_string_lossy()))
            && let Ok(sign) = Sign::from_nbt_for(fields, kind)
            && let Ok(tag) = crate::protocol::sign::encoded_tag(&sign)
        {
            out.extend(tag);
        } else if let Some((_, tag)) = chunk
            .block(x, y, z)
            .and_then(|state| crate::chunk::operator::update_tag(state, fields))
        {
            out.extend(write_network(&tag).map_err(|_| ChunkWireError::BlockEntities)?);
        } else {
            out.push(0);
        }
    }
    Ok(())
}

// Even SpawnData.entity may contain arbitrary nested server data. Only
// reconstruct its allowlisted id, never copy the saved compound.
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
            let mob = match self.entity.as_str() {
                "" => "",
                id => crate::mobs::Kind::from_id(id)?.id(),
            };
            insert("SpawnData", spawn_data(mob));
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
