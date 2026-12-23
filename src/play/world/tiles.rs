use super::*;
use crate::chunk::{PUBLIC_BUKKIT_VALUES, Sign, tile_data};
use crate::chunk_wire::ChunkIds;
use crate::nbt::{Compound, Tag};
use PluginBlockError::{Unavailable, WrongOwner};

pub(super) fn entity_kind(material: &str) -> Option<&str> {
    if let Some(kind) = Sign::entity_id(material) {
        return Some(kind);
    }
    match material {
        "minecraft:chest"
        | "minecraft:trapped_chest"
        | "minecraft:barrel"
        | "minecraft:hopper"
        | "minecraft:dispenser"
        | "minecraft:dropper" => Some(material),
        _ => None,
    }
}

fn tile_snapshot(
    chunk: &ChunkData,
    pos: [i32; 3],
    state: &BlockState,
) -> Result<Compound, PluginBlockError> {
    let material = state.name().to_string_lossy();
    let Some(kind) = entity_kind(&material) else {
        let kind = crate::chunk::command_entity_type(state);
        return chunk
            .find_block_entity_id(pos, &kind)
            .map(|record| record.map(|(_, fields)| fields.clone()).unwrap_or_default())
            .map_err(|_| Unavailable);
    };
    let root = chunk.tile_record(pos, kind).map_err(|_| Unavailable)?;
    let mut snapshot = if Sign::entity_id(&material).is_some() {
        Sign::client_tag(root, kind).map_err(|_| Unavailable)?
    } else {
        root.clone()
    };
    snapshot.insert(
        PUBLIC_BUKKIT_VALUES,
        Tag::Compound(tile_data(root).map_err(|_| Unavailable)?),
    );
    Ok(snapshot)
}

impl WorldAccess {
    pub fn plugin_tile_owner(&self, [x, y, z]: [i32; 3]) -> Result<ChunkPos, PluginBlockError> {
        if !self.dimension.build_range().contains(&y)
            || !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
        {
            return Err(Unavailable);
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !self.live.owns(key) {
            return Err(WrongOwner);
        }
        Ok(key)
    }

    pub fn plugin_tile(
        &self,
        pos @ [x, y, z]: [i32; 3],
        material: &str,
    ) -> Result<Compound, PluginBlockError> {
        let key = self.plugin_tile_owner(pos)?;
        let chunk = self.owned_chunk(key).ok_or(Unavailable)?;
        let state = chunk.block(x, y, z).ok_or(Unavailable)?;
        if *state.name() != material {
            return Err(Unavailable);
        }
        tile_snapshot(&chunk, pos, state)
    }

    pub fn plugin_update_tile_inventory(
        &self,
        pos: [i32; 3],
        state_id: u32,
        force: bool,
        items: Vec<Option<crate::player_data::Item>>,
        data: Compound,
    ) -> Result<bool, PluginBlockError> {
        self.plugin_edit_block(
            pos,
            state_id,
            Some(PluginContainerEdit {
                slot: None,
                update: Some(force),
                items,
                data: Some(data),
            }),
        )
    }

    pub fn plugin_update_tile_snapshot(
        &self,
        pos @ [x, y, z]: [i32; 3],
        state_id: u32,
        fields: Compound,
        force: bool,
        physics: bool,
    ) -> Result<bool, PluginBlockError> {
        let key = self.plugin_tile_owner(pos)?;
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self.chunk_stores.lock().unwrap().get(&owner)
            .and_then(Weak::upgrade).ok_or(Unavailable)?;
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        let loaded = chunks.get_mut(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let current = loaded.chunk.read().unwrap().clone();
        let old = current.block(x, y, z).ok_or(Unavailable)?;
        let registry = loaded.registry.as_ref().ok_or(Unavailable)?;
        let state = registry.block_state(state_id).ok_or(Unavailable)?;
        if *old.name() != state.name.as_str() && !force {
            return Ok(false);
        }
        if !registry.block_metadata(state_id).is_some_and(|m| m.has_block_entity)
            || entity_kind(&state.name).is_some()
        {
            return Err(Unavailable);
        }
        let new = state.pairs().fold(BlockState::new(state.name.as_str()), |block, (k, v)| {
            block.with_property(k, v)
        });
        let old_id = registry.block_id(old).ok_or(Unavailable)?;
        let edited = stage_tile_snapshot(&current, pos, &new, fields).map_err(|_| Unavailable)?;
        let dirty = self.dirty.upgrade().ok_or(Unavailable)?;
        let _publication = dirty.publication();
        let revision = edited.block_revision();
        loaded.replace(Arc::new(edited));
        dirty.mark(key, loaded);
        loaded.container_changed(pos);
        if physics && old != &new {
            loaded.publish(pos, old, &new);
            self.plugin_physics(&mut chunks, pos, old_id, &new).map_err(|_| Unavailable)?;
        } else {
            watchers::Publication::known_shape(1).push(loaded, pos, old, &new, false, revision);
        }
        Ok(true)
    }

    /// Merge live PDC or apply a sign state and its optional captured PDC.
    /// A forced sign update closes on a different material.
    pub fn plugin_write_tile(
        &self,
        pos @ [x, y, z]: [i32; 3],
        state_id: u32,
        sign: Option<Compound>,
        data: Option<Compound>,
        physics: bool,
    ) -> Result<bool, PluginBlockError> {
        let key = self.plugin_tile_owner(pos)?;
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self
            .chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        let loaded = chunks
            .get_mut(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let current = loaded.chunk.read().unwrap().clone();
        let old = current.block(x, y, z).ok_or(Unavailable)?;
        let registry = loaded.registry.as_ref().ok_or(Unavailable)?;
        let state = registry.block_state(state_id).ok_or(Unavailable)?;
        if *old.name() != state.name.as_str() {
            return Ok(false);
        }
        let kind = entity_kind(&state.name).ok_or(Unavailable)?;
        let mut edited = (*current).clone();
        let mut changed = false;
        let mut new = old.clone();
        let notify = sign.is_some();
        if let Some(sign) = sign {
            if Sign::entity_id(&state.name).is_none() {
                return Err(Unavailable);
            }
            let root = current.tile_record(pos, kind).map_err(|_| Unavailable)?;
            Sign::client_tag(root, kind).map_err(|_| Unavailable)?;
            let mut record = root.clone();
            let wax_only = sign.len() == 1;
            if wax_only {
                let Some(waxed @ Tag::Byte(0 | 1)) = sign.get("is_waxed") else {
                    return Err(Unavailable);
                };
                record.insert("is_waxed", waxed.clone());
            } else {
                for (key, value) in Sign::plugin_tag(&sign).map_err(|_| Unavailable)?.iter() {
                    if *key != "is_waxed" || sign.get("is_waxed").is_some() {
                        record.insert(key.clone(), value.clone());
                    }
                }
            }
            edited
                .replace_tile_record(pos, kind, record)
                .map_err(|_| Unavailable)?;
            if !wax_only && registry.block_id(old) != Some(state_id) {
                new = state
                    .pairs()
                    .fold(BlockState::new(state.name.as_str()), |block, (k, v)| {
                        block.with_property(k, v)
                    });
                edited
                    .set_block(x, y, z, new.clone())
                    .map_err(|_| Unavailable)?;
            } else {
                edited.advance_sign_revision();
            }
        }
        if let Some(data) = data {
            changed = edited
                .set_tile_data(pos, kind, data)
                .map_err(|_| Unavailable)?;
        }
        if notify || changed {
            let dirty = self.dirty.upgrade().ok_or(Unavailable)?;
            let _publication = dirty.publication();
            loaded.replace(Arc::new(edited));
            dirty.mark(key, loaded);
            if notify {
                if physics && old != &new {
                    loaded.publish(pos, old, &new);
                } else {
                    let revision = loaded.chunk.read().unwrap().block_revision();
                    watchers::Publication::known_shape(1)
                        .push(loaded, pos, old, &new, false, revision);
                }
            }
        }
        Ok(true)
    }
}

fn stage_tile_snapshot(
    current: &ChunkData,
    pos @ [x, y, z]: [i32; 3],
    state: &BlockState,
    mut fields: Compound,
) -> io::Result<ChunkData> {
    let kind = crate::chunk::command_entity_type(state);
    if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == kind.as_str())
        || fields.get(PUBLIC_BUKKIT_VALUES).is_some_and(|data| !matches!(data, Tag::Compound(_)))
    {
        return Err(invalid("Tile data does not match the target block"));
    }
    for (name, value) in ["x", "y", "z"].into_iter().zip(pos) {
        fields.insert(name, Tag::Int(value));
    }
    fields.remove("keepPacked");
    let mut edited = current.clone();
    edited.set_block(x, y, z, state.clone()).map_err(io::Error::other)?;
    let mut records = current.block_entities().map_err(io::Error::other)?.to_vec();
    records.retain(|record| !matches!(record, Tag::Compound(record) if
        ["x", "y", "z"].into_iter().zip(pos).all(|(name, value)| record.get(name) == Some(&Tag::Int(value)))));
    records.push(Tag::Compound(fields));
    edited.set_command_entities(records);
    if kind == "minecraft:mob_spawner" {
        edited.spawner(pos)?;
    }
    edited.mark_command_entity_change();
    Ok(edited)
}

#[test]
fn plugin_tile_reads_the_current_spawner_record_without_aliasing() -> io::Result<()> {
    let mut chunk = crate::storage::flat_chunk(ChunkPos::new(2, 2));
    let pos = [40, 72, 40];
    let state = BlockState::new("minecraft:spawner");
    chunk.set_block(40, 72, 40, state.clone()).unwrap();
    chunk.place_spawner(pos, &Default::default())?;
    chunk.set_spawner_entity(pos, "minecraft:cow")?;
    let before = tile_snapshot(&chunk, pos, &state).unwrap();
    let mut spawner = chunk.spawner(pos)?;
    spawner.delay = 48_000;
    chunk.save_spawner_tick(&spawner, false)?;
    let after = tile_snapshot(&chunk, pos, &state).unwrap();
    assert_eq!(before.get("Delay"), Some(&Tag::Short(20)));
    assert_eq!(after.get("Paper.Delay"), Some(&Tag::Int(48_000)));
    assert_eq!(&after, chunk.tile_record(pos, "minecraft:mob_spawner")?);
    assert!(after.get("SpawnData").is_some());
    assert!(tile_snapshot(&chunk, pos, &BlockState::new("minecraft:jukebox")).is_err());
    Ok(())
}

#[test]
fn plugin_tile_snapshot_includes_the_chest_inventory() -> io::Result<()> {
    let mut registry = crate::registry::terrain_registry(&["minecraft:chest"]);
    registry.test_items(&[("minecraft:stone", 64, 0)]);
    let mut chunk = crate::storage::flat_chunk(ChunkPos::new(2, 2));
    let pos @ [x, y, z] = [40, 72, 40];
    let state = BlockState::new("minecraft:chest");
    chunk.set_block(x, y, z, state.clone()).unwrap();
    let mut slots = vec![None; crate::chunk::CHEST_SLOTS];
    slots[3] = Some(crate::player_data::Item::new("stone", 7)?);
    assert!(chunk.set_chest(x, y, z, &slots, &registry)?);
    let snapshot = tile_snapshot(&chunk, pos, &state).unwrap();
    let items = chunk.tile_record(pos, "minecraft:chest")?.get("Items");
    assert!(matches!(items, Some(Tag::List(entries)) if entries.len() == 1));
    assert_eq!(snapshot.get("Items"), items);
    assert!(snapshot.get(PUBLIC_BUKKIT_VALUES).is_some());
    Ok(())
}

#[test]
fn tile_update_persists_spawner_nbt_and_rejects_a_mismatched_tile_id() -> io::Result<()> {
    let mut chunk = crate::storage::flat_chunk(ChunkPos::new(2, 2));
    let pos = [40, 72, 40];
    let state = BlockState::new("minecraft:spawner");
    chunk.set_block(40, 72, 40, state.clone()).unwrap();
    chunk.place_spawner(pos, &Default::default())?;
    chunk.set_spawner_entity(pos, "minecraft:cow")?;
    let mut source = chunk.clone();
    source.set_spawner_entity(pos, "minecraft:pig")?;
    let mut fields = tile_snapshot(&source, pos, &state).unwrap();
    fields.insert("Delay", Tag::Short(2_000));
    let next = stage_tile_snapshot(&chunk, pos, &state, fields.clone())?;
    assert_eq!(chunk.spawner(pos)?.entity, "minecraft:cow");
    let spawner = next.spawner(pos)?;
    assert_eq!(spawner.entity, "minecraft:pig");
    assert_eq!(spawner.delay, 2_000);
    let reopened = ChunkData::from_nbt(next.into_nbt()).map_err(io::Error::other)?;
    assert_eq!(reopened.spawner(pos)?.entity, "minecraft:pig");
    fields.insert("id", Tag::String("minecraft:jukebox".into()));
    assert!(stage_tile_snapshot(&chunk, pos, &state, fields).is_err());
    Ok(())
}
