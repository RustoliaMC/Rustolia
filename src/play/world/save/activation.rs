//! Anvil reads and owner installation need one stable set of region files.
//! Missing terrain can take considerably longer than either operation.
use super::*;
use std::sync::{RwLockReadGuard, TryLockError};

#[cfg(test)]
thread_local! {
    static REVALIDATED_COLUMNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(in crate::play::world) struct Reserved<'a> {
    pub(in crate::play::world) prepared: Vec<Prepared>,
    _files: Vec<RwLockReadGuard<'a, ()>>,
    _tiles: Vec<Arc<simulation::Tile>>,
    _windows: Vec<Arc<Window>>,
}

pub(super) fn region_metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn same_region(before: Option<&fs::Metadata>, after: Option<&fs::Metadata>) -> bool {
    match (before, after) {
        (None, None) => true,
        #[cfg(unix)]
        (Some(before), Some(after)) => {
            use std::os::unix::fs::MetadataExt;
            let stamp = |m: &fs::Metadata| {
                (
                    m.dev(),
                    m.ino(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec(),
                    m.ctime(),
                    m.ctime_nsec(),
                )
            };
            // Anvil checkpoints publish replacements by rename.
            stamp(before) == stamp(after)
        }
        _ => false,
    }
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
        let synchronous = matches!(activation, Activation::Plugin { synchronous: true, .. });
        if TickWorld::is_worker() && (!synchronous || !self.live.owns(center)) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let mut stripes: Vec<_> = grid(center).map(stripe).collect();
        stripes.sort_unstable();
        stripes.dedup();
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
        // Tile workers yield to checkpoints both on entry and after generation.
        // Collect drops any partial set on contention. Synchronous view, plugin
        // and forced activations retain their blocking contract.
        let background = synchronous || permit.is_some() || matches!(activation, Activation::Tile { .. });
        let lock = || {
            stripes
                .iter()
                .map(|&i| {
                    if !background {
                        return Ok(self.files[i].read().unwrap());
                    }
                    match self.files[i].try_read() {
                        Ok(guard) => Ok(guard),
                        Err(TryLockError::WouldBlock) => {
                            Err(io::Error::from(io::ErrorKind::WouldBlock))
                        }
                        Err(TryLockError::Poisoned(error)) => panic!("{error}"),
                    }
                })
                .collect::<io::Result<Vec<_>>>()
        };
        let mut guards = lock()?;
        if cancelled() || self.live.is_stopped() {
            return Ok(None);
        }
        // Keep the live publication's snapshot ahead of any older Anvil
        // record. The owner rechecks the publication when it attaches.
        let mut prepared = Vec::new();
        let mut disk = Vec::new();
        for &pos in &wanted {
            if let Some(cell) = self.dirty.pending(pos) {
                prepared.push(Prepared {
                    data: Arc::clone(&cell.read().unwrap()),
                    editable: true,
                    generated: false,
                    resumed: false,
                    copy: None,
                });
            } else {
                disk.push(pos);
            }
        }
        let load = if let Some(permit) = permit {
            let Some(load) = permit.load(disk.len(), generate) else {
                return Ok(None);
            };
            Some(load)
        } else {
            None
        };
        let mut regions = LoadRegions::new();
        // Only native entries imply FULL. Decode Java records during the
        // probe to preserve unfinished columns and external stream protections.
        let split_saved = permit.is_some() && !self.save.is_copy();
        let (saved, probe) = if split_saved {
            self.save.split_saved_columns(&disk, &mut regions)?
        } else {
            (Vec::new(), disk)
        };
        if cancelled() || self.live.is_stopped() {
            return Ok(None);
        }
        let (stored, mut missing) = if probe.is_empty() {
            if !split_saved {
                self.save.journal.check()?;
                self.save.check_dimension()?;
            }
            (Vec::new(), Vec::new())
        } else {
            self.save.read_load_regions(
                probe.into_iter(),
                portal,
                generate && permit.is_none(),
                &mut regions,
            )?
        };
        prepared.extend(stored);
        if !saved.is_empty() {
            let (stored, absent) =
                self.save
                    .read_load_regions(saved.into_iter(), portal, false, &mut regions)?;
            if !absent.is_empty() {
                return Err(invalid("saved column disappeared during activation"));
            }
            prepared.extend(stored);
        }
        drop(regions);
        // Empty flat columns also count as generation. Charge no generation
        // for cached, pending or saved FULL data.
        let generation = if let Some(load) = load {
            if cancelled() || self.live.is_stopped() {
                return Ok(None);
            }
            let Some(generation) = load.admit(if generate { missing.len() } else { 0 }) else {
                return Ok(None);
            };
            if generate && self.save.generator.is_none() {
                prepared.extend(
                    missing
                        .drain(..)
                        .map(|pos| Prepared::stored(storage::flat_chunk(pos), true)),
                );
            }
            Some(generation)
        } else {
            None
        };
        if !missing.is_empty() {
            if !generate {
                return Ok(None);
            }
            let mut regions = Vec::new();
            for region in wanted.iter().copied().map(RegionPos::from) {
                if !regions.iter().any(|(key, _, _)| *key == region) {
                    let path = self.save.directory.join(region.name());
                    let before = region_metadata(&path)?;
                    regions.push((region, path, before));
                }
            }
            drop(guards);
            let batch = permit.map_or_else(streaming::terrain_batch_size, |p| p.batch());
            let foreground = matches!(activation, Activation::View { .. });
            for group in missing.chunks(batch) {
                if cancelled() || self.live.is_stopped() {
                    return Ok(None);
                }
                self.save
                    .generate_cached(&mut prepared, group, foreground)?;
            }
            drop(generation);
            if cancelled() || self.live.is_stopped() {
                return Ok(None);
            }

            // A writer or overlapping window could have published while
            // these columns generated. Disk takes precedence over pristine
            // output. Live and dirty publications take precedence on attach.
            guards = lock()?;
            if cancelled() || self.live.is_stopped() {
                return Ok(None);
            }
            self.save.journal.check()?;
            self.save.check_dimension()?;
            let mut changed = Vec::new();
            for (region, path, before) in regions {
                if !same_region(before.as_ref(), region_metadata(&path)?.as_ref()) {
                    changed.push(region);
                }
            }
            if !changed.is_empty() {
                let changed_columns = wanted
                    .into_iter()
                    .filter(|&pos| changed.contains(&RegionPos::from(pos)))
                    .filter(|&pos| self.dirty.pending(pos).is_none());
                #[cfg(test)]
                REVALIDATED_COLUMNS.set(changed_columns.clone().count());
                let (current, uncached) = self.save.read_columns(changed_columns, portal)?;
                for pos in uncached {
                    if !prepared
                        .iter()
                        .any(|entry| entry.generated && entry.data.pos() == pos)
                    {
                        return Err(invalid("column disappeared during terrain generation"));
                    }
                }
                for entry in current {
                    let previous = prepared
                        .iter_mut()
                        .find(|old| old.data.pos() == entry.data.pos())
                        .ok_or_else(|| invalid("unexpected column during terrain revalidation"))?;
                    if entry.resumed || !entry.generated || !previous.generated {
                        *previous = entry;
                    }
                }
            }
        }
        Ok(Some(Reserved {
            prepared,
            _files: guards,
            _tiles: tiles,
            _windows: windows,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_loads_pending_snapshot_ahead_of_stale_anvil() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let (world, executor) = World::open(directory.path(), TickRate::default())?;
        let old_center = ChunkPos::new(0, 0);
        let next_center = ChunkPos::new(1, 0);
        let leading = ChunkPos::new(3, 0);
        world.save.write(&storage::flat_chunk(leading))?;
        let (loaded, _) = world.watch(leading)?;
        let dirty = world.dirty.clone();
        let pending = world.call(leading, move |chunks| {
            let loaded = chunks.get_mut(&leading).unwrap();
            let mut edited = (**loaded.chunk.read().unwrap()).clone();
            edited
                .set_block(48, 70, 0, BlockState::new("minecraft:gold_block"))
                .unwrap();
            let pending = Arc::new(edited);
            loaded.replace(pending.clone());
            dirty.mark(leading, loaded);
            pending
        })?;
        drop(loaded);
        let (old, _) = world.watch(old_center)?;
        let reserved = world
            .reserve_columns(
                next_center,
                [leading].into_iter(),
                None,
                Activation::View { generate: true },
                None,
                || false,
            )?
            .unwrap();
        assert!(Arc::ptr_eq(&reserved.prepared[0].data, &pending));
        drop(reserved);
        let (next, _) = world.watch_from(next_center, Some(&old))?;
        assert!(Arc::ptr_eq(&next.chunk(leading).unwrap(), &pending));
        let disk = world.save.read_columns([leading].into_iter(), None)?.0;
        assert_eq!(
            *disk[0].data.block(48, 70, 0).unwrap().name(),
            "minecraft:air"
        );
        assert!(world.dirty.pending(leading).is_some());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn tile_reservations_yield_to_checkpoints_with_or_without_admission() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let (world, executor) = World::open(directory.path(), TickRate::default())?;
        let center = ChunkPos::new(0, 0);
        let budget = streaming::Budget::new(crate::config::ChunkDelivery::default());
        let permit = budget.permit(center, 32);
        let last = grid(center).map(stripe).max().unwrap();
        let writer = world.files[last].lock().unwrap();
        for admission in [None, Some(&permit)] {
            let result = world.full_tile(center, true, admission, || false);
            assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::WouldBlock));
            assert!(world.cached_tile(center).is_none());
            for i in grid(center).map(stripe).filter(|&i| i != last) {
                assert!(world.files[i].0.try_write().is_ok());
            }
        }
        drop(writer);
        assert!(world.full_tile(center, true, None, || false)?.is_some());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn overlapping_reservations_share_stripes_and_exclude_writers() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let (world, executor) = World::open(directory.path(), TickRate::default())?;
        let activation = Activation::Tile { generate: true };
        let west = ChunkPos::new(4, 4);
        let east = ChunkPos::new(7, 4);
        let reserve =
            |center| world.reserve_columns(center, grid(center), None, activation, None, || false);

        let first = reserve(west)?.unwrap();
        let second = reserve(east)?.unwrap();
        assert_eq!(first.prepared.len(), 25);
        assert_eq!(second.prepared.len(), 25);
        let lock = &world.files[stripe(west)].0;
        assert!(matches!(
            lock.try_write(),
            Err(std::sync::TryLockError::WouldBlock)
        ));
        drop(first);
        assert!(matches!(
            lock.try_write(),
            Err(std::sync::TryLockError::WouldBlock)
        ));
        drop(second);
        assert!(lock.try_write().is_ok());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the terrain and registry snapshots"]
    fn activation_reuses_generated_columns_and_revalidates_a_concurrent_save() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let generator = Generator::load(registry, crate::climate::BiomePreset::Overworld, 0)?;
        let (world, executor) =
            World::terrain(directory.path(), &PlaySettings::default(), generator)?;
        let activation = Activation::View { generate: true };
        let center = ChunkPos::new(31, 12);
        let positions = |z| (29..=33).map(move |x| ChunkPos::new(x, z));
        #[cfg(unix)]
        {
            let mut saved = Vec::new();
            world
                .save
                .generate_cached(&mut saved, &[ChunkPos::new(33, 13)], true)?;
            world.save.write(&saved[0].data)?;
        }
        REVALIDATED_COLUMNS.set(0);
        let first = world
            .reserve_columns(center, positions(11), None, activation, None, || false)?
            .unwrap();
        assert_eq!(first.prepared.len(), 5);
        assert!(first.prepared.iter().all(|entry| {
            entry.generated
                && Arc::ptr_eq(
                    &entry.data,
                    &world.save.pristine.ready(entry.data.pos()).unwrap(),
                )
        }));
        assert_eq!(REVALIDATED_COLUMNS.get(), 0);
        drop(first);

        let pos = ChunkPos::new(33, 12);
        let wrote = std::cell::Cell::new(false);
        let reserved = world
            .reserve_columns(center, positions(12), None, activation, None, || {
                if !wrote.get() && positions(12).all(|p| world.save.pristine.ready(p).is_some()) {
                    let _stripe = world.files[stripe(pos)].0.try_write().unwrap();
                    let mut chunk = world.save.pristine.ready(pos).unwrap();
                    Arc::make_mut(&mut chunk)
                        .set_block(
                            pos.x * 16,
                            100,
                            pos.z * 16,
                            crate::chunk::BlockState::new("minecraft:gold_block"),
                        )
                        .unwrap();
                    world.save.write(&chunk).unwrap();
                    wrote.set(true);
                }
                false
            })?
            .unwrap();
        assert!(wrote.get());
        assert_eq!(REVALIDATED_COLUMNS.get(), 2);
        assert_eq!(reserved.prepared.len(), 5);
        let saved = reserved
            .prepared
            .iter()
            .find(|entry| entry.data.pos() == pos)
            .unwrap();
        assert!(!saved.generated);
        assert_eq!(
            *saved
                .data
                .block(pos.x * 16, 100, pos.z * 16)
                .unwrap()
                .name(),
            "minecraft:gold_block",
        );
        assert_eq!(
            reserved
                .prepared
                .iter()
                .filter(|entry| entry.generated)
                .count(),
            4
        );
        drop(reserved);
        executor.shutdown().unwrap();
        Ok(())
    }
}
