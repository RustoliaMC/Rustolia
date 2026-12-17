//! Compare independent 3 × 3 source calls on common staged buffers with
//! one rectangular, serial decoration history. No holder is installed.

use super::*;
use crabgen_engine::{
    ChunkPos as Point,
    feature_263::{FeaturePlan, FeatureStep, FeatureWindow, RunError, Update, Writers},
};
use std::{collections::HashSet, time::Instant};

mod recovery;

struct Column {
    volume: CarvedVolume,
    floor: GenerationFloor,
    effects: DecorationReport,
}

impl Column {
    // The owner keeps its previous image until the whole request succeeds.
    fn working_copy(&self) -> Self {
        let report = &self.effects;
        Self {
            volume: self.volume.clone(),
            floor: Arc::clone(&self.floor),
            effects: DecorationReport {
                stats: report.stats,
                nests: report.nests.clone(),
                gateways: report.gateways.clone(),
                room_entities: report.room_entities.clone(),
                crystals: report.crystals.clone(),
                block_ticks: report.block_ticks.clone(),
                fluid_ticks: report.fluid_ticks.clone(),
                post_processing: report.post_processing.clone(),
            },
        }
    }

    fn compare(&self, at: Point, baseline: &Self) {
        let states = &self.volume.cells.states;
        let reference = &baseline.volume.cells.states;
        assert_eq!(states.len(), reference.len());
        if let Some(i) = states.iter().zip(reference).position(|(a, b)| a != b) {
            panic!(
                "{at:?} state {i} mismatch {} vs {}",
                states[i], reference[i]
            );
        }
        assert_eq!(self.floor, baseline.floor, "generation floor at {at:?}");
        assert_eq!(self.volume.biomes, baseline.volume.biomes, "{at:?}");
        assert!(
            self.volume.cells.updates == baseline.volume.cells.updates,
            "flags at {at:?}"
        );
        assert_eq!(self.effects, baseline.effects, "{at:?}");
    }
}

// Route every event to its own column in invocation order. Previously
// installed room entities have already passed through Grid::set again.
fn distribute(columns: &mut [&mut Column], nw: ChunkPos, width: usize, report: DecorationReport) {
    let depth = columns.len() / width;
    let slot = |[x, _, z]: [i32; 3]| {
        let dx = ((x >> 4) - nw.x) as usize;
        let dz = ((z >> 4) - nw.z) as usize;
        assert!(dx < width && dz < depth, "event outside grid at {x},{z}");
        dz * width + dx
    };
    assert!(report.gateways.is_empty() && report.crystals.is_empty());
    for entry in report.room_entities {
        columns[slot(entry.pos)].effects.room_entities.push(entry);
    }
    for entry in report.nests {
        columns[slot(entry.pos)].effects.nests.push(entry);
    }
    for entry in report.block_ticks {
        columns[slot(entry.pos)].effects.block_ticks.push(entry);
    }
    for entry in report.fluid_ticks {
        columns[slot(entry.pos)].effects.fluid_ticks.push(entry);
    }
    for entry in report.post_processing {
        columns[slot(entry)].effects.post_processing.push(entry);
    }
}

struct Control<'a> {
    decorator: &'a OreDecorator,
    registry: &'a crate::registry::RegistrySnapshot,
    terrain: &'a crate::terrain::TerrainSampler,
    only_slot: bool,
}

impl Control<'_> {
    fn replay(
        &self,
        nw: ChunkPos,
        width: usize,
        columns: &mut [&mut Column],
        sources: &[Point],
    ) -> io::Result<()> {
        let floors: Vec<_> = columns
            .iter()
            .map(|column| Arc::clone(&column.floor))
            .collect();
        let mut rooms = Vec::new();
        let mut chunks: Vec<_> = columns
            .iter_mut()
            .map(|column| {
                rooms.append(&mut column.effects.room_entities);
                column.volume.as_decoration_chunk()
            })
            .collect();
        let mut grid = Grid::new(
            self.decorator,
            nw,
            width,
            &mut chunks,
            Some(self.registry),
            Some(self.terrain),
            &floors,
        );
        grid.room_entities = rooms;
        let mut history = History::default();
        history.only_slot = self.only_slot;
        for &Point(x, z) in sources {
            let dx = (x - nw.x) as usize;
            let dz = (z - nw.z) as usize;
            assert!((1..width - 1).contains(&dx));
            assert!((1..grid.chunks.len() / width - 1).contains(&dz));
            grid.center = dz * width + dx;
            grid.source(x, z, None, Some(&mut history))?;
        }
        let report = grid.report();
        distribute(columns, nw, width, report);
        Ok(())
    }

    fn visit(&self, window: &mut FeatureWindow<'_, Column>) -> io::Result<()> {
        let source = window.source();
        let nw = ChunkPos::new(source.0 - 1, source.1 - 1);
        self.replay(nw, 3, &mut window.columns(), &[source])
    }

    fn dispatch(&self, windows: &mut [FeatureWindow<'_, Column>]) -> io::Result<()> {
        for pair in windows.chunks_mut(2) {
            let (first, remaining) = pair.split_first_mut().unwrap();
            let Some(second) = remaining.first_mut() else {
                self.visit(first)?;
                continue;
            };
            std::thread::scope(|scope| {
                let job = scope.spawn(|| self.visit(first));
                let result = self.visit(second);
                job.join().unwrap()?;
                result
            })?;
        }
        Ok(())
    }
}

impl TerrainDecorator {
    pub(crate) fn check_feature_plan(
        &self,
        nw: ChunkPos,
        [width, depth]: [usize; 2],
        slots: Option<&[ChunkPos]>,
        load: impl Fn(ChunkPos) -> (Arc<CarvedVolume>, GenerationFloor),
        context: (
            &crate::registry::RegistrySnapshot,
            &crate::terrain::TerrainSampler,
        ),
    ) -> io::Result<()> {
        let control = Control {
            decorator: &self.0,
            registry: context.0,
            terrain: context.1,
            only_slot: slots.is_some(),
        };
        let position = |i: usize| Point(nw.x + (i % width) as i32, nw.z + (i / width) as i32);
        let order = match slots {
            Some(sources) => sources.iter().map(|p| Point(p.x, p.z)).collect::<Vec<_>>(),
            None => (1..depth - 1)
                .flat_map(|z| (1..width - 1).map(move |x| position(z * width + x)))
                .collect(),
        };
        let plan = FeaturePlan::new(&order).map_err(io::Error::other)?;
        let copy = |Point(x, z)| {
            let (volume, floor) = load(ChunkPos::new(x, z));
            Column {
                volume: (*volume).clone(),
                floor,
                effects: DecorationReport::default(),
            }
        };
        let mut expected = (0..width * depth)
            .map(|i| copy(position(i)))
            .collect::<Vec<_>>();
        control.replay(
            nw,
            width,
            &mut expected.iter_mut().collect::<Vec<_>>(),
            &order,
        )?;
        let mut batches = Vec::new();
        let results = plan
            .execute(
                |at| Ok::<_, io::Error>(copy(at)),
                |batch| {
                    batches.push(batch.len());
                    control.dispatch(batch)
                },
            )
            .map_err(io::Error::other)?;
        eprintln!(
            "sources {} inputs {} batches {:?}",
            order.len(),
            results.len(),
            batches
        );
        if width >= 6 && slots.is_none() {
            assert!(batches.iter().any(|&n| n > 1));
        }
        for (at, column) in results {
            let index = ((at.1 - nw.z) as usize) * width + (at.0 - nw.x) as usize;
            assert_eq!(position(index), at);
            column.compare(at, &expected[index]);
        }
        Ok(())
    }
}

type Store = HashMap<Point, Update<Column>>;

fn mask(store: &Store, at: Point) -> Writers {
    store.get(&at).map_or_else(Writers::default, |c| c.writers)
}

fn current(step: &FeatureStep, store: &Store) -> bool {
    step.read_set()
        .iter()
        .all(|&(at, prior)| mask(store, at) == prior)
}

fn square(center: ChunkPos, radius: i32) -> Vec<Point> {
    (-radius..=radius)
        .flat_map(|z| (-radius..=radius).map(move |x| Point(center.x + x, center.z + z)))
        .collect()
}

fn prepare(center: ChunkPos, radius: i32, store: &Store) -> io::Result<FeatureStep> {
    let step = FeatureStep::new(&square(center, radius + 1), |at| {
        Ok::<_, io::Error>(mask(store, at))
    })
    .map_err(io::Error::other)?;
    for at in square(center, radius) {
        step.check_target(at).map_err(io::Error::other)?;
    }
    Ok(step)
}

impl Control<'_> {
    fn apply_step(
        &self,
        step: &FeatureStep,
        store: &mut Store,
        pristine: &impl Fn(Point) -> Column,
        cancel: bool,
    ) -> io::Result<()> {
        let start = Instant::now();
        let mut loaded = HashSet::new();
        let mut fresh = 0;
        let mut visits = HashSet::new();
        let result = step.execute(
            |at, prior| {
                assert!(loaded.insert(at));
                assert_eq!(prior, mask(store, at));
                assert!(!prior.is_complete());
                Ok::<_, io::Error>(match store.get(&at) {
                    Some(column) => column.value.working_copy(),
                    None => {
                        fresh += 1;
                        pristine(at)
                    }
                })
            },
            |batch| {
                self.dispatch(batch)?;
                for window in batch {
                    assert!(visits.insert(window.source()));
                }
                if cancel {
                    // Abort only after real writes have reached staged columns.
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(())
            },
        );
        eprintln!(
            "cancel={cancel} observed={} staged={} fresh={fresh} visits={} elapsed={:?}",
            step.read_set().len(),
            loaded.len(),
            visits.len(),
            start.elapsed()
        );
        assert_eq!(loaded.len(), step.inputs().len());
        assert!(current(step, store));
        if cancel {
            assert!(!visits.is_empty() && visits.len() < step.source_count());
            assert!(matches!(
                result,
                Err(RunError::Placement(ref e)) if e.kind() == io::ErrorKind::Interrupted
            ));
            return Ok(());
        }
        assert_eq!(visits.len(), step.source_count());
        let updates = result.map_err(io::Error::other)?;
        for update in updates {
            assert!(loaded.remove(&update.position));
            store.insert(update.position, update);
        }
        assert!(loaded.is_empty());
        Ok(())
    }
}

impl TerrainDecorator {
    /// Two adjacent views, from cold terrain through one committed extension.
    /// Return the entire union in row order, including the unfinished border.
    pub(crate) fn check_feature_continuation(
        &self,
        [first, next]: [ChunkPos; 2],
        radius: i32,
        load: impl Fn(ChunkPos) -> (Arc<CarvedVolume>, GenerationFloor),
        context: (
            &crate::registry::RegistrySnapshot,
            &crate::terrain::TerrainSampler,
        ),
    ) -> io::Result<Vec<CarvedVolume>> {
        let control = Control {
            decorator: &self.0,
            registry: context.0,
            terrain: context.1,
            only_slot: false,
        };
        let pristine = |Point(x, z)| {
            let (volume, floor) = load(ChunkPos::new(x, z));
            Column {
                volume: (*volume).clone(),
                floor,
                effects: DecorationReport::default(),
            }
        };
        let dx = next.x.abs_diff(first.x) as usize;
        let dz = next.z.abs_diff(first.z) as usize;
        assert_eq!(dx + dz, 1);
        let side = 2 * radius as usize + 5;
        let width = side + dx;
        let depth = side + dz;
        let nw = ChunkPos::new(
            first.x.min(next.x) - radius - 2,
            first.z.min(next.z) - radius - 2,
        );
        eprintln!("Seed 0 {first:?} to {next:?}, radius {radius}, {width}×{depth} columns");

        let mut store = Store::new();
        let initial = prepare(first, radius, &store)?;
        let stale = prepare(next, radius, &store)?;
        assert_eq!(initial.source_count(), (side - 2).pow(2));
        control.apply_step(&initial, &mut store, &pristine, false)?;
        assert_eq!(store.len(), side * side);
        assert!(!current(&stale, &store));
        let extension = prepare(next, radius, &store)?;
        assert_eq!(extension.source_count(), side - 2);
        assert_eq!(extension.inputs().len(), 3 * side);
        control.apply_step(&extension, &mut store, &pristine, true)?;
        control.apply_step(&extension, &mut store, &pristine, false)?;
        assert_eq!(store.len(), width * depth);
        let repeat = prepare(next, radius, &store)?;
        assert_eq!(repeat.source_count(), 0);
        control.apply_step(&repeat, &mut store, &pristine, false)?;

        let mut order = square(first, radius + 1);
        for at in square(next, radius + 1) {
            if !order.contains(&at) {
                order.push(at);
            }
        }
        assert_eq!(
            order.len(),
            initial.source_count() + extension.source_count()
        );
        Ok(control
            .compare_serial(nw, width, depth, &order, store, &pristine)?
            .into_iter()
            .map(|column| column.volume)
            .collect())
    }

    /// Replay a permutation of the central 7×7 sources on pristine 9×9 inputs.
    /// Extract only receivers with all nine writers after checking the entire halo.
    pub(crate) fn replay_observed_order(
        &self,
        center: ChunkPos,
        sources: &[ChunkPos],
        load: impl Fn(ChunkPos) -> (Arc<CarvedVolume>, GenerationFloor),
        context: (
            &crate::registry::RegistrySnapshot,
            &crate::terrain::TerrainSampler,
        ),
    ) -> io::Result<Vec<(ChunkPos, DecoratedVolume)>> {
        let control = Control {
            decorator: &self.0,
            registry: context.0,
            terrain: context.1,
            only_slot: false,
        };
        let pristine = |Point(x, z)| {
            let (volume, floor) = load(ChunkPos::new(x, z));
            Column {
                volume: (*volume).clone(),
                floor,
                effects: DecorationReport::default(),
            }
        };
        let mut store = Store::new();
        let order: Vec<_> = sources.iter().map(|p| Point(p.x, p.z)).collect();
        let step = FeatureStep::new(&order, |_| Ok::<_, io::Error>(Writers::default()))
            .map_err(io::Error::other)?;
        assert_eq!(step.source_count(), 49);
        assert_eq!(step.inputs().len(), 81);
        // Use the compact windows first. Bound Grid::chunk checks both axes,
        // while distribute rejects any effect outside the same 3×3 footprint.
        control.apply_step(&step, &mut store, &pristine, false)?;
        let targets = square(center, 2);
        for &at in &targets {
            step.check_target(at).map_err(io::Error::other)?;
            assert!(store[&at].writers.is_complete());
        }
        let nw = ChunkPos::new(center.x - 4, center.z - 4);
        let all = control.compare_serial(nw, 9, 9, &order, store, &pristine)?;
        let mut output = Vec::with_capacity(25);
        for (at, column) in square(center, 4).into_iter().zip(all) {
            if targets.contains(&at) {
                let pos = ChunkPos::new(at.0, at.1);
                let result = DecoratedVolume::target(column.volume, column.effects, pos.x, pos.z);
                output.push((pos, result));
            }
        }
        assert_eq!(output.len(), 25);
        Ok(output)
    }
}

impl Control<'_> {
    fn compare_serial(
        &self,
        nw: ChunkPos,
        width: usize,
        depth: usize,
        order: &[Point],
        mut store: Store,
        pristine: &impl Fn(Point) -> Column,
    ) -> io::Result<Vec<Column>> {
        let start = Instant::now();
        let at = |i: usize| Point(nw.x + (i % width) as i32, nw.z + (i / width) as i32);
        let mut expected = (0..width * depth)
            .map(|i| pristine(at(i)))
            .collect::<Vec<_>>();
        self.replay(
            nw,
            width,
            &mut expected.iter_mut().collect::<Vec<_>>(),
            order,
        )?;
        eprintln!(
            "Serial {} visits elapsed={:?}",
            order.len(),
            start.elapsed()
        );
        let mut actual = Vec::with_capacity(expected.len());
        for (i, baseline) in expected.iter().enumerate() {
            let position = at(i);
            let column = store.remove(&position).unwrap();
            let mut bits = 0_u16;
            for (bit, source) in position.biome_window().unwrap().into_iter().enumerate() {
                if order.contains(&source) {
                    bits |= 1 << bit;
                }
            }
            assert_eq!(
                column.writers.bits(),
                bits,
                "source coverage at {position:?}"
            );
            column.value.compare(position, baseline);
            actual.push(column.value);
        }
        assert!(store.is_empty());
        Ok(actual)
    }
}
