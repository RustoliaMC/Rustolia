//! Anvil reads and owner installation need one stable set of region files.
//! Missing terrain can take considerably longer than either operation.
use super::*;
use std::sync::MutexGuard;

pub(in crate::play::world) struct Reserved<'a> {
    pub(in crate::play::world) prepared: Vec<Prepared>,
    _files: Vec<MutexGuard<'a, ()>>,
    _tiles: Vec<Arc<simulation::Tile>>,
    _windows: Vec<Arc<Window>>,
}

impl World {
    pub(in crate::play::world) fn reserve_columns(
        &self,
        center: ChunkPos,
        wanted: impl Iterator<Item = ChunkPos>,
        portal: Option<&PortalSnapshot>,
        activation: Activation,
        permit: Option<&streaming::Permit<'_>>,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Option<Reserved<'_>>> {
        if TickWorld::is_worker() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let mut stripes: Vec<_> = grid(center).map(stripe).collect();
        stripes.sort_unstable();
        stripes.dedup();
        let lock = || {
            stripes
                .iter()
                .map(|&i| self.files[i].lock().unwrap())
                .collect::<Vec<_>>()
        };
        // Another view can move or disconnect during generation. Retain
        // these subscriptions until the incoming owner adds its own.
        let tiles = self.retained_tiles(center);
        let overlap = 2 * u32::from(VIEW_RADIUS);
        let windows: Vec<_> = self
            .windows
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p.x.abs_diff(center.x).max(p.z.abs_diff(center.z)) <= overlap)
            .filter_map(|(_, window)| window.upgrade())
            .collect();
        let wanted: Vec<_> = wanted
            .filter(|pos| !tiles.iter().any(|tile| tile.visible.contains_key(pos)))
            .filter(|pos| !windows.iter().any(|w| w.visible.contains_key(pos)))
            .collect();
        let generate = match activation {
            Activation::Tile { generate }
            | Activation::View { generate }
            | Activation::Plugin { generate, .. } => generate,
            Activation::Forced => true,
        };
        if permit.is_some_and(|p| !p.load(wanted.len(), generate)) {
            return Ok(None);
        }
        let mut guards = lock();
        if cancelled() || self.live.is_stopped() {
            return Ok(None);
        }
        let (mut prepared, mut missing) = self.save.read_for_load(
            wanted.iter().copied(),
            portal,
            generate && permit.is_none(),
        )?;
        // Empty flat columns also count as generation. Delay creating
        // them, and charge no generation for cached or saved FULL data.
        if !generate || permit.is_some() {
            missing.retain(|&pos| {
                let Some(cell) = self.dirty.pending(pos) else {
                    return true;
                };
                prepared.push(Prepared {
                    data: cell.read().unwrap().clone(),
                    editable: true,
                    generated: false,
                    copy: None,
                });
                false
            });
        }
        if let Some(permit) = permit {
            if !permit.admit(wanted.len(), if generate { missing.len() } else { 0 }) {
                return Ok(None);
            }
            if generate && self.save.generator.is_none() {
                prepared.extend(
                    missing
                        .drain(..)
                        .map(|pos| Prepared::stored(storage::flat_chunk(pos), true)),
                );
            }
        }
        if !generate && !missing.is_empty() {
            return Ok(None);
        }
        if !missing.is_empty() {
            drop(guards);
            let mut generated: Vec<_> = prepared
                .into_iter()
                .filter(|entry| entry.generated)
                .collect();
            let budget = if matches!(activation, Activation::View { .. }) {
                &self.save.foreground
            } else {
                &self.save.background
            };
            let batch = permit.map_or(3, |p| p.batch());
            for group in missing.chunks(batch) {
                if cancelled() || self.live.is_stopped() {
                    return Ok(None);
                }
                self.save.generate_cached(budget, &mut generated, group)?;
            }

            // A writer or overlapping window could have published while
            // these columns generated. Disk takes precedence over pristine
            // output. Live and dirty publications take precedence on attach.
            guards = lock();
            if cancelled() || self.live.is_stopped() {
                return Ok(None);
            }
            let (mut current, uncached) = self.save.read_columns(wanted.into_iter(), portal)?;
            for pos in uncached {
                // Other concurrent windows can evict this generation from
                // the shared cache. Keep the local result until installation.
                let index = generated
                    .iter()
                    .position(|entry| entry.data.pos() == pos)
                    .ok_or_else(|| invalid("column disappeared during terrain generation"))?;
                current.push(generated.swap_remove(index));
            }
            prepared = current;
        }
        Ok(Some(Reserved {
            prepared,
            _files: guards,
            _tiles: tiles,
            _windows: windows,
        }))
    }
}
