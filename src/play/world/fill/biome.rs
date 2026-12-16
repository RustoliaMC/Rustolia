//! FillBiomeCommand edits the noise biome palette, independently of
//! block state, light and block-entity revisions.
use super::*;
use crate::commands::FillBiome;
use std::sync::atomic::AtomicU64;

#[derive(Default)]
pub(in crate::play::world) struct BiomeUpdates {
    published: AtomicU64,
    order: Mutex<()>,
}

impl BiomeUpdates {
    fn publish(&self, columns: impl IntoIterator<Item = Arc<Snapshot>>) {
        let _order = self.order.lock().unwrap();
        let next = self.published.load(Ordering::Relaxed).wrapping_add(1);
        for column in columns {
            column.biome_revision.store(next, Ordering::Release);
        }
        self.published.store(next, Ordering::Release);
    }
}

impl WorldAccess {
    /// Get or edit the noise biome of a resident column, on its current owner.
    pub fn plugin_biome(
        &self,
        pos @ [x, y, z]: [i32; 3],
        biome: Option<u32>,
    ) -> Result<u32, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let key = chunk(pos);
        if !self.live.owns(key) {
            return Err(WrongOwner);
        }
        let world = self.world.upgrade().ok_or(Unavailable)?;
        let registry = world.registry.as_deref().ok_or(Unavailable)?;
        let range = self.dimension.build_range();
        let y = y.clamp(range.start, range.end - 1);
        let Some(id) = biome else {
            let column = self.owned_chunk(key).ok_or(Unavailable)?;
            let name = column.biome(x, y, z).ok_or(Unavailable)?;
            return registry
                .biome_id(&name.to_string_lossy())
                .ok_or(Unavailable);
        };
        let name = registry
            .name("minecraft:worldgen/biome", id)
            .filter(|name| *name != "minecraft:custom")
            .ok_or(Unavailable)?;
        if !self.is_chunk_loaded(key.x, key.z) {
            return Ok(id);
        }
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
        let columns = store.try_lock().map_err(|_| Unavailable)?;
        let loaded = columns
            .get(&key)
            .filter(|column| {
                column.editable && !column.copied && column.writing.strong_count() == 0
            })
            .ok_or(Unavailable)?;
        let mut column = loaded.chunk.write().unwrap();
        if *column.biome(x, y, z).ok_or(Unavailable)? != name {
            Arc::make_mut(&mut column)
                .set_biome(x, y, z, name)
                .map_err(|_| Unavailable)?;
            drop(column);
            world.dirty.mark(key, loaded);
            world.biome_updates.publish([loaded.chunk.clone()]);
        }
        Ok(id)
    }
}

impl World {
    pub(in crate::play) fn fill_biomes(&self, request: FillBiome) -> Result<usize, FillError> {
        self.edit_bounds(request.from, request.to)?;
        let (min, max) = request.bounds();
        let center = chunk(min);
        let loaded = |key| {
            self.live.chunk_state(key).is_some_and(|state| {
                !state.unloading && state.status != FullChunkStatus::Inaccessible
            })
        };
        if !loaded(center) || !loaded(chunk(max)) {
            return Err(FillError::Unloaded);
        }
        self.edit_volume(min, max)?;
        let registry = self.registry.as_deref().ok_or(FillError::Unloaded)?;
        if registry.biome_id(&request.biome).is_none() {
            return Err(FillError::Protected);
        }
        let mut columns = Batch::capture(self, min, max)?;
        let mut count = 0;
        for (key, column) in &mut columns {
            let x0 = key.x << 4;
            let z0 = key.z << 4;
            for z in (min[2].max(z0)..=max[2].min(z0 + 15)).step_by(4) {
                for y in (min[1]..=max[1]).step_by(4) {
                    for x in (min[0].max(x0)..=max[0].min(x0 + 15)).step_by(4) {
                        let current = column.base.biome(x, y, z).ok_or(FillError::Unloaded)?;
                        if *current == request.biome.as_str() {
                            continue;
                        }
                        if let Some(filter) = &request.filter {
                            let id = registry
                                .biome_id(&current.to_string_lossy())
                                .ok_or(FillError::Protected)?;
                            if filter.binary_search(&id).is_err() {
                                continue;
                            }
                        }
                        Arc::make_mut(&mut column.after)
                            .set_biome(x, y, z, request.biome.as_str())
                            .map_err(io::Error::other)?;
                        count += 1;
                    }
                }
            }
        }

        // No neighbor notifications or entity-ticking center are required.
        // A split, pending demotion, staged writer or changed snapshot
        // invalidates the entire operation before the first publication.
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let updates = self.biome_updates.clone();
        self.dispatch(center, RequestMode::Resident, move |chunks| {
            if !live.owns_full_columns(columns.keys().copied()) {
                return Err(FillError::Unloaded);
            }
            Batch::validate(&columns, chunks, &live)?;
            if count == 0 {
                return Ok(0);
            }
            let mut changed = Vec::new();
            for (pos, column) in columns {
                if Arc::ptr_eq(&column.base, &column.after) {
                    continue;
                }
                let loaded = &chunks[&pos];
                *loaded.chunk.write().unwrap() = column.after;
                dirty.mark(pos, loaded);
                changed.push(loaded.chunk.clone());
            }
            updates.publish(changed);
            Ok(count)
        })?
    }

    pub(in crate::play) fn biome_revision(&self) -> u64 {
        self.biome_updates.published.load(Ordering::Acquire)
    }

    pub(in crate::play) fn changed_biomes(
        &self,
        view: TrackingView<'_>,
        since: u64,
    ) -> Vec<Arc<ChunkData>> {
        let mut current: Vec<_> = {
            let index = self.index.lock().unwrap();
            grid(view.center)
                .chain(view.sent.into_iter().flat_map(|sent| sent.keys().copied()))
                .filter_map(|pos| index.get(&pos)?.upgrade())
                .filter(|cell| {
                    cell.biome_revision
                        .load(Ordering::Acquire)
                        .wrapping_sub(since) as i64
                        > 0
                })
                .collect()
        };
        let mut chunks: Vec<_> = current
            .drain(..)
            .map(|cell| cell.read().unwrap().clone())
            .collect();
        chunks.sort_unstable_by_key(|chunk| (chunk.pos().z, chunk.pos().x));
        chunks
    }
}
