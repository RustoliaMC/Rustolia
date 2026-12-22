use super::*;
use crate::auxiliary::PersistentData;
use crate::nbt::Compound;
use PluginBlockError::{Unavailable, WrongOwner};

impl WorldAccess {
    pub fn plugin_chunk_persistent_data(
        &self,
        pos: ChunkPos,
        replacement: Option<Compound>,
    ) -> Result<Compound, PluginBlockError> {
        let Some(replacement) = replacement else {
            let published = self
                .index
                .lock()
                .unwrap()
                .get(&pos)
                .and_then(Weak::upgrade)
                .ok_or(Unavailable)?;
            return Ok(published.read().unwrap().persistent_data().snapshot());
        };
        if !self.live.owns(pos) {
            return Err(WrongOwner);
        }
        if !self.live.owns_full_columns(std::iter::once(pos)) {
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
            .get_mut(&pos)
            .filter(|c| c.editable && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let current = loaded.chunk.read().unwrap().clone();
        let mut data = PersistentData::default();
        data.replace(replacement);
        let mut edited = (*current).clone();
        edited.set_persistent_data(&data);
        let dirty = self.dirty.upgrade().ok_or(Unavailable)?;
        let _publication = dirty.publication();
        loaded.replace(Arc::new(edited));
        dirty.mark(pos, loaded);
        Ok(Compound::new())
    }

    pub fn plugin_event_persistent_data(
        &self,
        id: i32,
        hash: i32,
        replacement: Option<Compound>,
    ) -> Result<Compound, PluginBlockError> {
        let data = crate::auxiliary::EventData::find(id, hash).ok_or(Unavailable)?;
        if let Some(replacement) = replacement {
            if self.live.local_data_owner().is_none() {
                return Err(WrongOwner);
            }
            data.replace(replacement);
            return Ok(Compound::new());
        }
        Ok(data.snapshot())
    }

    pub fn plugin_entity_persistent_data(
        &self,
        id: i32,
        replacement: Option<Compound>,
    ) -> Result<Compound, PluginBlockError> {
        self.mobs
            .upgrade()
            .ok_or(Unavailable)?
            .get()
            .ok_or(Unavailable)?
            .plugin_persistent_data(&self.live, id, replacement)
    }

    pub fn plugin_world_persistent_data(
        &self,
        primary: &Self,
        replacement: Option<Compound>,
    ) -> Result<Compound, PluginBlockError> {
        let world = self.world.upgrade().ok_or(Unavailable)?;
        if self.live.is_stopped() {
            return Err(Unavailable);
        }
        if let Some(replacement) = replacement {
            if !primary.live.owns_global() {
                return Err(WrongOwner);
            }
            world.persistent_data.replace(replacement);
            return Ok(Compound::new());
        }
        Ok(world.persistent_data.snapshot())
    }
}
