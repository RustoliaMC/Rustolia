//! The first non-spectator sets OPEN. Paper delays the last close callback
//! until the next tick. Only menus own strong references, so disconnects,
//! menu replacement and abandoned requests cannot keep a barrel open.
use super::*;

#[derive(Clone)]
pub(in crate::play) struct BarrelViewer(Arc<AtomicBool>);

impl BarrelViewer {
    pub(in crate::play) fn removed(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl Loaded {
    fn set_barrel_open(&mut self, [x, y, z]: [i32; 3], open: bool) -> io::Result<bool> {
        let mut chunk = self.chunk.write().unwrap();
        let Some(block) = chunk
            .block(x, y, z)
            .filter(|s| *s.name() == "minecraft:barrel")
        else {
            return Ok(false);
        };
        let cue = openers::Cue::barrel(
            self.registry
                .as_deref()
                .ok_or_else(|| invalid("missing barrel registry"))?,
            [x, y, z],
            block,
        )?;
        // Java serializes a default state as just its identifier.
        let mut state = block.clone();
        if state.property("facing").is_none() {
            state = state.with_property("facing", "north");
        }
        let state = state.with_property("open", if open { "true" } else { "false" });
        if block != &state {
            let live = Arc::make_mut(&mut chunk);
            let old = if self.copied {
                live.display_barrel([x, y, z], &state)
            } else {
                live.set_block(x, y, z, state.clone())
            }
            .map_err(io::Error::other)?;
            drop(chunk);
            self.publish([x, y, z], &old, &state);
        }
        cue.play(&self.effects, open);
        Ok(true)
    }

    pub(super) fn forget_barrel(&mut self, pos: [i32; 3]) {
        if let Some(viewers) = self
            .barrels
            .remove(&pos)
            .and_then(|active| active.upgrade())
        {
            viewers.store(true, Ordering::Release);
        }
    }

    pub(super) fn recheck_barrels(&mut self, key: ChunkPos, dirty: &Dirty) -> io::Result<()> {
        if self.barrels.is_empty() || self.writing.strong_count() != 0 {
            return Ok(());
        }
        let mut closed = Vec::new();
        self.barrels.retain(|&pos, viewers| {
            if viewers.strong_count() != 0 {
                return true;
            }
            closed.push(pos);
            false
        });
        for pos in closed {
            if self.set_barrel_open(pos, false)? && !self.copied {
                self.circuit.lids.push(openers::LidChange::Close(pos, None));
                dirty.mark(key, self);
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn open_barrel<'a>(
        &self,
        source_view: impl Into<openers::Opening<'a>>,
        pos: [i32; 3],
    ) -> io::Result<Option<BarrelViewer>> {
        let openers::Opening { view, player } = source_view.into();
        let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        if self.registry.is_none() || !visible(view.center, key) {
            return Ok(None);
        }
        let _guard = self.files[stripe(key)].lock().unwrap();
        let dirty = self.dirty.clone();
        let registry = self.registry.clone().unwrap();
        let grid = StorageGrid::barrel(self.barrel_rows)?;
        let mobs = self.mobs.clone();
        self.commit(view.center, move |chunks| {
            let Some(loaded) = chunks.get_mut(&key) else {
                return Ok(None);
            };
            if !loaded.editable
                || loaded.copied
                    && !grid.accepts_copy(&loaded.chunk.read().unwrap(), pos, &registry)
                || grid
                    .read(&loaded.chunk.read().unwrap(), pos, &registry)
                    .is_err()
            {
                return Ok(None);
            }
            let viewers = if let Some(viewers) = loaded.barrels.get(&pos).and_then(Weak::upgrade) {
                viewers
            } else {
                if !loaded.set_barrel_open(pos, true)? {
                    return Ok(None);
                }
                let viewers = Arc::new(AtomicBool::new(false));
                loaded.barrels.insert(pos, Arc::downgrade(&viewers));
                if !loaded.copied {
                    loaded
                        .circuit
                        .lids
                        .push(openers::LidChange::Open(pos, player));
                    dirty.mark(key, loaded);
                }
                viewers
            };
            if let (Some(sim), Some(actor)) = (mobs.get(), player) {
                sim.anger_piglins(chunks, actor, true);
            }
            Ok(Some(BarrelViewer(viewers)))
        })?
    }

    pub(in crate::play) fn release_barrel(
        &self,
        view: &View,
        viewer: BarrelViewer,
        pos: ChunkPos,
    ) -> io::Result<()> {
        drop(viewer);
        // Serialize with a possible slot write and wait for the owner before
        // the last ticket disappears or shutdown persists the chunk.
        if visible(view.center, pos) {
            let _guard = self.files[stripe(pos)].lock().unwrap();
            let dirty = self.dirty.clone();
            self.commit(view.center, move |chunks| {
                if let Some(chunk) = chunks.get_mut(&pos) {
                    chunk.recheck_barrels(pos, &dirty)?;
                }
                Ok(())
            })?
        } else {
            Ok(())
        }
    }
}
