//! Compare independent 3 × 3 source calls on common staged buffers with
//! one rectangular, serial decoration history. No holder is installed.

use super::*;
use crabgen_engine::{
    ChunkPos as Point,
    feature_263::{FeaturePlan, FeatureWindow},
};

struct Column {
    volume: CarvedVolume,
    floor: GenerationFloor,
    effects: DecorationReport,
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
            let baseline = &expected[index];
            assert_eq!(position(index), at);
            let states = &column.volume.cells.states;
            let reference = &baseline.volume.cells.states;
            assert_eq!(states.len(), reference.len());
            if let Some(i) = states.iter().zip(reference).position(|(a, b)| a != b) {
                panic!(
                    "{at:?} state {i} mismatch {} vs {}",
                    states[i], reference[i]
                );
            }
            assert_eq!(column.volume.biomes, baseline.volume.biomes, "{at:?}");
            assert!(
                column.volume.cells.updates == baseline.volume.cells.updates,
                "flags at {at:?}"
            );
            assert_eq!(column.effects, baseline.effects, "{at:?}");
        }
        Ok(())
    }
}
