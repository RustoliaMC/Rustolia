//! Resolve loaded block entities without acquiring a view or generating terrain.
//! Both the selected snapshot and its replacement belong to the same region.
use super::*;
use crate::nbt::Compound;

impl World {
    pub(in crate::play) fn block_data<T: Send + 'static>(
        &self,
        pos @ [x, y, z]: [i32; 3],
        edit: impl FnOnce(&mut Compound) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        if !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
            || !self.dimension().build_range().contains(&y)
        {
            return Err(invalid("That position is out of this world"));
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        let resident = move |world: &TickWorld| {
            world
                .chunk_state(key)
                .is_some_and(|s| s.status != FullChunkStatus::Inaccessible)
        };
        if !resident(&self.live) {
            return Err(invalid("That position is not loaded"));
        }
        let live = self.live.clone();
        let registry = self
            .registry
            .clone()
            .ok_or_else(|| invalid("Missing block registry"))?;
        let dirty = self.dirty.clone();
        let barrel_rows = self.barrel_rows;
        let copied = self.staged_copy();
        let furnaces = self.furnaces().cloned();
        let brewing = self.brewing().cloned();
        self.dispatch(key, RequestMode::Resident, move |chunks| {
            if !live.owns(key) || !resident(&live) {
                return Err(invalid("That position is not loaded"));
            }
            let loaded = chunks
                .get_mut(&key)
                .ok_or_else(|| invalid("That position is not loaded"))?;
            let current = loaded.chunk.read().unwrap().clone();
            let before = current.command_fields(pos, &registry)?;
            let mut fields = before.clone();
            let reply = edit(&mut fields)?;
            if fields == before {
                return Ok(reply);
            }
            if copied
                || loaded.copied
                || !loaded.editable
                || loaded.writing.strong_count() != 0
                || loaded
                    .sign_editors
                    .get(&pos)
                    .is_some_and(|editor| editor.strong_count() != 0)
            {
                return Err(invalid("Block entity cannot be modified right now"));
            }
            let next = current.command_edit(pos, &before, fields, &registry, barrel_rows)?;
            let state = current
                .block(x, y, z)
                .ok_or_else(|| invalid("Missing block"))?;
            // A newly supplied timer must be resumable with the active
            // machine tables. The same checks gate imported active machines.
            match state.name().to_string_lossy().as_str() {
                "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
                    let table = furnaces
                        .as_deref()
                        .ok_or_else(|| invalid("Missing furnace recipes"))?;
                    if !next.furnace(x, y, z, &registry)?.compatible_copy(table) {
                        return Err(invalid("Invalid furnace counters or recipes"));
                    }
                }
                "minecraft:brewing_stand" => {
                    let table = brewing
                        .as_deref()
                        .ok_or_else(|| invalid("Missing brewing recipes"))?;
                    if !next
                        .brewing_stand(x, y, z, &registry)?
                        .compatible_copy(table)
                    {
                        return Err(invalid("Invalid brewing counters or ingredients"));
                    }
                }
                _ => {}
            }
            loaded.replace(Arc::new(next));
            dirty.mark(key, loaded);
            loaded.broadcast(pos, state, state, false);
            loaded.container_changed(pos);
            Ok(reply)
        })?
    }
}
