//! Observe a specific feature slot without drawing any extra random values.
//! Isolated replays use the same source loop as full neighboring histories.

use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Attempt {
    pub(crate) source: ChunkPos,
    pub(crate) xz: [i32; 2],
    pub(crate) draws: i32,
    pub(crate) floor: i32,
    pub(crate) surface: i32,
    pub(crate) state: u32,
    pub(crate) y: Option<i32>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct History {
    pub(in crate::terrain::ore) only_slot: bool,
    slots: Option<&'static [(i32, i32)]>,
    pub(crate) attempts: Vec<Attempt>,
    pub(crate) draws: Vec<(ChunkPos, i32)>,
    pub(crate) post_processing: Vec<[i32; 3]>,
}

impl History {
    pub(in crate::terrain::ore) fn observes(&self, feature: &Placed) -> bool {
        self.slots
            .unwrap_or(&[(9, 28)])
            .contains(&(feature.step, feature.index))
    }

    pub(in crate::terrain::ore) fn attempt(
        &mut self,
        grid: &Grid,
        source: ChunkPos,
        [x, z]: [i32; 2],
        pos: Option<[i32; 3]>,
        draws: i32,
    ) {
        // Inspect the actual live column without refreshing cached heights.
        let (chunk, col) = grid.column(x, z);
        let d = grid.decorator;
        let states = &grid.chunks[chunk].cells.states[col * d.height..(col + 1) * d.height];
        let height = |matches: fn(&State) -> bool| {
            d.min_y
                + states
                    .iter()
                    .rposition(|&id| matches(&d.states[id as usize]))
                    .map_or(0, |y| y as i32 + 1)
        };
        let floor = height(|s| s.motion);
        let surface = height(|s| !s.air);
        let state = states[(floor - d.min_y) as usize];
        self.attempts.push(Attempt {
            source,
            xz: [x, z],
            draws,
            floor,
            surface,
            state,
            y: pos.map(|p| p[1]),
        });
    }
}

type IsolatedSlots<'a> = (&'a [ChunkPos], &'static [(i32, i32)]);

impl TerrainDecorator {
    /// Run all interior sources in X-fast order or just the given sources
    /// and slots. This control only receives private, fully carved columns.
    pub(crate) fn shared_decoration_control(
        &self,
        nw: ChunkPos,
        width: usize,
        volumes: &mut [CarvedVolume],
        floors: &[GenerationFloor],
        context: (
            &crate::registry::RegistrySnapshot,
            &crate::terrain::TerrainSampler,
        ),
        sources: Option<IsolatedSlots<'_>>,
    ) -> io::Result<History> {
        assert!(width >= 3 && volumes.len().is_multiple_of(width));
        let depth = volumes.len() / width;
        assert!(depth >= 3 && volumes.len() == floors.len());
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let mut grid = Grid::new(
            &self.0,
            nw,
            width,
            &mut chunks,
            Some(context.0),
            Some(context.1),
            floors,
        );
        let mut history = History {
            only_slot: sources.is_some(),
            slots: sources.map(|(_, slots)| slots),
            ..History::default()
        };
        let mut run = |source: ChunkPos| -> io::Result<()> {
            let x = (source.x - nw.x) as usize;
            let z = (source.z - nw.z) as usize;
            assert!((1..width - 1).contains(&x) && (1..depth - 1).contains(&z));
            grid.center = z * width + x;
            grid.source(source.x, source.z, None, Some(&mut history))
        };
        if let Some((sources, _)) = sources {
            for &source in sources {
                run(source)?;
            }
        } else {
            for z in 1..depth - 1 {
                for x in 1..width - 1 {
                    run(ChunkPos::new(nw.x + x as i32, nw.z + z as i32))?;
                }
            }
        }
        history.post_processing = grid.post_processing;
        Ok(history)
    }
}
