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
        if TickWorld::is_worker() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let mut stripes: Vec<_> = grid(center).map(stripe).collect();
        stripes.sort_unstable();
        stripes.dedup();
        let lock = || {
            stripes
                .iter()
                .map(|&i| self.files[i].read().unwrap())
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
        // A checkpoint can cover every lane's next tile. Defer staged
        // requests before charging them so the pool can serve other stripes.
        let mut guards = if permit.is_some() {
            stripes
                .iter()
                .map(|&i| match self.files[i].try_read() {
                    Ok(guard) => Ok(guard),
                    Err(TryLockError::WouldBlock) => {
                        Err(io::Error::from(io::ErrorKind::WouldBlock))
                    }
                    Err(TryLockError::Poisoned(error)) => panic!("{error}"),
                })
                .collect::<io::Result<Vec<_>>>()?
        } else {
            lock()
        };
        if cancelled() || self.live.is_stopped() {
            return Ok(None);
        }
        let mut regions = LoadRegions::new();
        let split_saved = permit.is_some() && !self.save.is_copy();
        let (saved, probe) = if split_saved {
            self.save.split_saved_columns(&wanted, &mut regions)?
        } else {
            (Vec::new(), wanted.clone())
        };
        let admission = permit.map(streaming::Permit::admission);
        if cancelled() || self.live.is_stopped() {
            return Ok(None);
        }
        if permit.is_some_and(|p| !p.load(wanted.len(), generate)) {
            return Ok(None);
        }
        let (mut prepared, mut missing) = if split_saved && probe.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            self.save.read_load_regions(
                probe.into_iter(),
                portal,
                generate && permit.is_none(),
                &mut regions,
            )?
        };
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
        drop(admission);
        if !generate && !missing.is_empty() {
            return Ok(None);
        }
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
        if !missing.is_empty() {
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
            if cancelled() || self.live.is_stopped() {
                return Ok(None);
            }

            // A writer or overlapping window could have published while
            // these columns generated. Disk takes precedence over pristine
            // output. Live and dirty publications take precedence on attach.
            guards = lock();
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
                    .filter(|&pos| changed.contains(&RegionPos::from(pos)));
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
                    if !entry.generated || !previous.generated {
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
