//! LevelChunk.postProcessGeneration, fluid part. Moonrise runs it on first
//! block-ticking promotion or when sending a FULL chunk, whichever is first.
use super::*;
use crate::config::FluidPostProcessingMode as Mode;

#[cfg(test)]
mod tests;

impl Simulation {
    fn has_posts(loaded: &Loaded) -> bool {
        loaded.liquid.as_ref().is_some_and(|q| q.awaiting_posts)
    }

    fn writable(chunks: &Chunks, key: ChunkPos) -> bool {
        (-1..=1).all(|dz| {
            (-1..=1).all(|dx| {
                chunks
                    .get(&ChunkPos::new(key.x + dx, key.z + dz))
                    .is_some_and(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            })
        })
    }

    pub(in crate::play::world) fn promote(
        &self,
        live: &TickWorld,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        center: ChunkPos,
        activation: Activation,
    ) -> io::Result<()> {
        // A foreground or forced ticket has already promoted the 3x3
        // interior. A simulation tile is acquired at FULL only, before its
        // ticking radius or individual columns to send are known.
        let mut ready = Vec::new();
        for key in grid(center) {
            let loaded = chunks.get_mut(&key).unwrap();
            if loaded.liquid.is_none() {
                let pending = loaded
                    .chunk
                    .read()
                    .unwrap()
                    .fluid_post_positions()
                    .is_some();
                loaded.queue()?.awaiting_posts = pending;
            }
            if !matches!(activation, Activation::Tile { .. })
                && key.x.abs_diff(center.x) <= 1
                && key.z.abs_diff(center.z) <= 1
                && Self::has_posts(loaded)
            {
                let order = live
                    .chunk_state(key)
                    .map_or(u64::MAX, |s| s.tick_activation);
                ready.push((order, key));
            }
        }
        ready.sort_by_key(|v| v.0);
        self.finish_posts(chunks, ground, ready.into_iter().map(|(_, key)| key))
    }

    // BaseChunkSystemHooks.onChunkTicking runs before either saved tick
    // queue is unpacked. Retry a writer or incomplete neighborhood without
    // delaying other newly promoted chunks on this owner.
    pub(in crate::play::world) fn tick_posts(
        &self,
        live: &TickWorld,
        chunks: &mut Chunks,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.post_mode.is_none() {
            return Ok(());
        }
        let mut ready = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.get(&key) else {
                continue;
            };
            if Self::has_posts(loaded)
                && let Some(state) = live.tick_readiness(key)
                && matches!(
                    state.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
                && Self::writable(chunks, key)
            {
                ready.push((state.tick_activation, key));
            }
        }
        ready.sort_unstable();
        self.finish_posts(chunks, ground, ready.into_iter().map(|(_, key)| key))
    }

    pub(in crate::play::world) fn finish_posts(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        columns: impl ExactSizeIterator<Item = ChunkPos>,
    ) -> io::Result<()> {
        if columns.len() == 0 {
            return Ok(());
        }
        let Some(configured) = self.post_mode else {
            return Ok(());
        };
        let mut ready = Vec::new();
        for key in columns {
            if !chunks.get(&key).is_some_and(Self::has_posts) {
                continue;
            }
            if !Self::writable(chunks, key) {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "fluid promotion requires writable neighbors",
                ));
            }
            let positions = chunks[&key].chunk.read().unwrap().fluid_post_positions();
            ready.push((key, positions.unwrap_or_default()));
        }
        let mode = self.reload.get(configured, |settings| {
            settings.fluid_post_processing_algorithm
        });
        let (rules, settings) = self.rules();
        let registry = &ground.registry;
        let mut touched = Vec::new();
        for (key, positions) in ready {
            // Canvas filters the whole list before the first tick. Preserve
            // order and duplicates and re-read each state on the tick pass.
            let mut consumed = Vec::with_capacity(positions.len());
            let mut retained = Vec::new();
            for pos @ [x, y, z] in positions {
                let Some(id) = block(registry, chunks, x, y, z) else {
                    return Err(invalid("missing generated post-processing block"));
                };
                consumed.push(self.tables.liquid_block(id));
                if mode == Mode::Vanilla
                    || (mode == Mode::Filtered
                        && (self.tables.state(id).is_none()
                            || self.tables.needs_post_processing(
                                registry,
                                &settings,
                                pos,
                                |x, y, z| block(registry, chunks, x, y, z),
                            )?))
                {
                    retained.push(pos);
                }
            }
            if !retained.is_empty() {
                farming::precipitation::with_level_random(|random| {
                    for pos @ [x, y, z] in retained {
                        let Some(fluid) =
                            block(registry, chunks, x, y, z).and_then(|id| self.tables.state(id))
                        else {
                            continue;
                        };
                        let tick = FluidTick::new(pos, fluid.kind, 0);
                        let update = self.flow_tick(chunks, registry, &settings, tick, random)?;
                        if !update.is_empty() {
                            self.apply(chunks, ground, update, rules.block_drops, &mut touched)?;
                        }
                    }
                    Ok(())
                })?;
            }
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.liquid.as_mut().unwrap().awaiting_posts = false;
            Arc::make_mut(&mut loaded.chunk.write().unwrap()).finish_fluid_posts(&consumed);
            self.dirty.mark(key, loaded);
        }
        self.flush(chunks, touched)
    }
}
