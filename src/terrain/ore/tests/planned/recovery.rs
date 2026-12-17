//! Recover only private feature history. No activated or published column
//! is used as a replay input, and the recovery never commits source visits.

use super::*;
use crabgen_engine::feature_263::{RecoveryLimits, RecoveryPlan};

type Masks = HashMap<Point, Writers>;
type Fresh = (Arc<CarvedVolume>, GenerationFloor, Arc<[Vec<u16>; 24]>);

fn fresh(pos: Point, (terrain, floor, marks): Fresh) -> Column {
    // Carry ordered, possibly repeated terrain events as the immutable
    // prefix of each receiver's feature marks. No activation runs here.
    let mut target = DecoratedVolume::target(
        (*terrain).clone(),
        DecorationReport::default(),
        pos.0,
        pos.1,
    );
    target
        .prepend_terrain_updates(ChunkPos::new(pos.0, pos.1), -4, &marks)
        .unwrap();
    // Finalization would clear this lossy projection. Feature placement
    // must still see and update the original terrain flags independently.
    target
        .volume
        .cells
        .updates
        .clone_from(&terrain.cells.updates);
    Column {
        volume: target.volume,
        floor,
        effects: DecorationReport {
            post_processing: target.post_processing,
            ..DecorationReport::default()
        },
    }
}

fn recorded(masks: &Masks, pos: Point) -> Writers {
    masks.get(&pos).copied().unwrap_or_default()
}

fn check_read_set(rows: &[(Point, Writers)], masks: &Masks) {
    let mut seen = HashSet::new();
    for &(pos, writers) in rows {
        assert!(seen.insert(pos));
        assert_eq!(writers, recorded(masks, pos), "stale receiver {pos:?}");
    }
}

impl Control<'_> {
    fn restore(
        &self,
        order: &[Point],
        requested: &[Point],
        masks: &Masks,
        pristine: &impl Fn(Point) -> Column,
    ) -> io::Result<Store> {
        let limits = RecoveryLimits {
            max_history: order.len(),
            max_sources: order.len(),
            max_inputs: masks.len(),
        };
        let recovery = RecoveryPlan::new(order, requested, limits, |at| {
            Ok::<_, io::Error>(recorded(masks, at))
        })
        .map_err(io::Error::other)?;
        let selected = recovery.sources();
        let mut cursor = order.iter();
        for source in selected {
            assert!(cursor.any(|at| at == source), "reordered source {source:?}");
        }
        let receivers: HashSet<_> = selected
            .iter()
            .flat_map(|s| s.biome_window().unwrap())
            .collect();
        let mut loaded = HashSet::new();
        let mut visits = HashSet::new();
        let updates = recovery
            .execute(
                |at| {
                    assert!(loaded.insert(at));
                    Ok::<_, io::Error>(pristine(at))
                },
                |batch| {
                    for window in batch {
                        assert!(visits.insert(window.source()));
                        self.visit(window)?;
                    }
                    Ok(())
                },
            )
            .map_err(io::Error::other)?;
        assert_eq!(loaded, receivers);
        assert_eq!(visits, selected.iter().copied().collect::<HashSet<_>>());
        check_read_set(recovery.read_set(), masks);
        assert_eq!(recovery.read_set().len(), loaded.len());
        assert!(
            recovery
                .read_set()
                .iter()
                .all(|(at, _)| loaded.contains(at))
        );
        eprintln!(
            "Restore {} requested, {} inputs, {} of {} sources",
            requested.len(),
            loaded.len(),
            visits.len(),
            order.len()
        );
        let mut store = Store::new();
        assert_eq!(updates.len(), requested.len());
        for (&pos, update) in requested.iter().zip(updates) {
            assert_eq!(update.position, pos);
            assert_eq!(update.writers, masks[&pos]);
            assert!(store.insert(pos, update).is_none());
        }
        Ok(store)
    }
}

impl TerrainDecorator {
    /// One cold 5x5 request followed by an eastward move of one chunk.
    /// The only retained feature metadata across eviction is the ordered
    /// commit log and the per-receiver writer masks for the same snapshot.
    pub(crate) fn check_feature_recovery(
        &self,
        first: ChunkPos,
        sources: &[ChunkPos],
        load: impl Fn(ChunkPos) -> Fresh,
        context: (
            &crate::registry::RegistrySnapshot,
            &crate::terrain::TerrainSampler,
        ),
    ) -> io::Result<()> {
        let control = Control {
            decorator: &self.0,
            registry: context.0,
            terrain: context.1,
            only_slot: false,
        };
        let pristine = |at: Point| fresh(at, load(ChunkPos::new(at.0, at.1)));
        let nw = ChunkPos::new(first.x - 4, first.z - 4);
        let next = ChunkPos::new(first.x + 1, first.z);
        let cold: Vec<_> = sources.iter().map(|p| Point(p.x, p.z)).collect();
        let initial = FeatureStep::new(&cold, |_| Ok::<_, io::Error>(Writers::default()))
            .map_err(io::Error::other)?;
        assert_eq!(initial.accepted_sources(), cold.as_slice());
        assert_eq!((initial.source_count(), initial.inputs().len()), (49, 81));
        let mut store = Store::new();
        control.apply_step(&initial, &mut store, &pristine, false)?;
        let mut masks: Masks = store.iter().map(|(&pos, c)| (pos, c.writers)).collect();
        let mut log = initial.accepted_sources().to_vec();
        assert_eq!(masks.len(), 81);
        drop(store);

        let extension = FeatureStep::new(&square(next, 3), |at| {
            Ok::<_, io::Error>(recorded(&masks, at))
        })
        .map_err(io::Error::other)?;
        let east: Vec<_> = (first.z - 3..=first.z + 3)
            .map(|z| Point(first.x + 4, z))
            .collect();
        assert_eq!(extension.accepted_sources(), east.as_slice());
        assert_eq!(extension.inputs().len(), 27);
        let missing = extension
            .inputs()
            .iter()
            .copied()
            .filter(|at| masks.contains_key(at))
            .collect::<Vec<_>>();
        assert_eq!(missing.len(), 18);
        assert!(missing.iter().all(|at| !masks[at].is_complete()));
        let recovered = control.restore(&log, &missing, &masks, &pristine)?;
        // This independent, unpruned control is made only after recovery.
        // It is never available to the recovery or continuation loaders.
        {
            let mut serial = square(first, 4)
                .into_iter()
                .map(&pristine)
                .collect::<Vec<_>>();
            control.replay(nw, 9, &mut serial.iter_mut().collect::<Vec<_>>(), &cold)?;
            for &at in &missing {
                let i = (at.0 - nw.x + 9 * (at.1 - nw.z)) as usize;
                recovered[&at].value.compare(at, &serial[i]);
            }
        }
        let mut restored = 0;
        let mut fresh_count = 0;
        let updates = extension
            .execute(
                |at, prior| {
                    assert_eq!(prior, recorded(&masks, at));
                    Ok::<_, io::Error>(if let Some(entry) = recovered.get(&at) {
                        restored += 1;
                        assert_eq!(entry.writers, prior);
                        entry.value.working_copy()
                    } else {
                        fresh_count += 1;
                        assert_eq!(prior, Writers::default());
                        pristine(at)
                    })
                },
                |batch| control.dispatch(batch),
            )
            .map_err(io::Error::other)?;
        assert_eq!((restored, fresh_count), (18, 9));
        assert_eq!(updates.len(), 27);
        check_read_set(extension.read_set(), &masks);
        assert_eq!(log, cold);
        for item in &updates {
            masks.insert(item.position, item.writers);
        }
        log.extend_from_slice(extension.accepted_sources());
        assert_eq!((log.len(), masks.len()), (56, 90));
        drop(recovered);

        // Verify the actual extension before dropping those 27 values.
        // Recovering all values alone could hide a faulty extension loader.
        let all: Vec<_> = (0..90)
            .map(|i| Point(nw.x + i % 10, nw.z + i / 10))
            .collect();
        let mut serial = all.iter().copied().map(&pristine).collect::<Vec<_>>();
        control.replay(nw, 10, &mut serial.iter_mut().collect::<Vec<_>>(), &log)?;
        for item in updates {
            let at = item.position;
            let i = (at.0 - nw.x + 10 * (at.1 - nw.z)) as usize;
            item.value.compare(at, &serial[i]);
        }
        // A second full eviction must recover all private values, including
        // the original complete targets that were never in the extension.
        let rebuilt = control.restore(&log, &all, &masks, &pristine)?;
        for (&at, expected) in all.iter().zip(serial) {
            let mut bits = 0;
            for (i, writer) in at.biome_window().unwrap().into_iter().enumerate() {
                if log.contains(&writer) {
                    bits |= 1 << i;
                }
            }
            assert_eq!(rebuilt[&at].writers.bits(), bits, "writer mask at {at:?}");
            rebuilt[&at].value.compare(at, &expected);
        }
        assert_eq!(masks.values().filter(|m| m.is_complete()).count(), 30);
        assert_eq!(log.len(), 56);
        Ok(())
    }
}
