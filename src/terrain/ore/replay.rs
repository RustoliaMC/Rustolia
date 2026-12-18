//! Per-target decoration writes are private. Untouched pages of a chunk
//! still read from its immutable carved input.
use super::{CarvedVolume, DecorationChunk, SurfaceChunk};
use std::{
    cell::RefCell,
    io,
    ops::Range,
    sync::{Arc, Weak},
};

const PAGE: usize = 128;
const MAX_PAGES: usize = 256 * 384 / PAGE;
const PRISTINE: u16 = u16::MAX;

struct Page {
    states: [u32; PAGE],
    cleared: [u64; PAGE / 64],
}

pub(super) struct ReplayPages {
    slots: [u16; MAX_PAGES],
    dirty: Vec<Page>,
}

pub(super) struct Workspace {
    pub(super) pages: [ReplayPages; 25],
    validated: std::collections::VecDeque<Weak<CarvedVolume>>,
    limits: [usize; 4],
}

impl Workspace {
    pub(super) fn validate(
        &mut self,
        inputs: &[Arc<CarvedVolume>],
        decorator: &super::OreDecorator,
    ) -> io::Result<()> {
        let limits = [
            decorator.height,
            decorator.noise_height,
            decorator.biome_count,
            decorator.states.len(),
        ];
        if self.limits != limits {
            self.limits = limits;
            self.validated.clear();
        }
        let sections = inputs[0].biomes.len();
        for input in inputs {
            if input.biomes.len() != sections {
                return Err(super::invalid("inconsistent ore biome section count"));
            }
            if self
                .validated
                .iter()
                .all(|cached| cached.as_ptr() != Arc::as_ptr(input))
            {
                decorator.validate(&input.cells, &input.biomes)?;
                if self.validated.len() == 64 {
                    self.validated.pop_front();
                }
                self.validated.push_back(Arc::downgrade(input));
            }
        }
        Ok(())
    }
}

thread_local! {
    pub(super) static REPLAY_PAGES: RefCell<Workspace> = RefCell::new(Workspace {
        pages: std::array::from_fn(|_| ReplayPages {
            slots: [PRISTINE; MAX_PAGES],
            dirty: Vec::new(),
        }),
        validated: std::collections::VecDeque::new(),
        limits: [0; 4],
    });
}

enum Cells<'a> {
    Direct(&'a mut SurfaceChunk),
    Overlay {
        input: &'a SurfaceChunk,
        pages: &'a mut ReplayPages,
    },
    Owned(SurfaceChunk),
}

pub(super) struct GridChunk<'a> {
    cells: Cells<'a>,
    pub(super) biomes: &'a [[u32; 64]],
}

impl ReplayPages {
    fn edit(&mut self, input: &SurfaceChunk, cell: usize) -> &mut Page {
        let slot = &mut self.slots[cell / PAGE];
        if *slot == PRISTINE {
            *slot = self.dirty.len() as u16;
            let start = cell / PAGE * PAGE;
            self.dirty.push(Page {
                states: input.states[start..start + PAGE].try_into().unwrap(),
                cleared: [0; PAGE / 64],
            });
        }
        &mut self.dirty[*slot as usize]
    }

    fn write_into(&self, output: &mut SurfaceChunk) {
        for (index, &slot) in self.slots.iter().enumerate() {
            if slot != PRISTINE {
                let start = index * PAGE;
                let page = &self.dirty[slot as usize];
                output.states[start..start + PAGE].copy_from_slice(&page.states);
                for (word, &mask) in page.cleared.iter().enumerate() {
                    let mut remaining = mask;
                    while remaining != 0 {
                        let bit = remaining.trailing_zeros() as usize;
                        output.updates[start + word * 64 + bit] = false;
                        remaining &= remaining - 1;
                    }
                }
            }
        }
    }
}

impl<'a> GridChunk<'a> {
    pub(super) fn direct(chunk: &'a mut DecorationChunk<'_>) -> Self {
        Self {
            biomes: chunk.biomes,
            cells: Cells::Direct(chunk.cells),
        }
    }

    pub(super) fn replay(input: &'a CarvedVolume, pages: &'a mut ReplayPages) -> Self {
        pages.slots.fill(PRISTINE);
        pages.dirty.clear();
        Self {
            biomes: &input.biomes,
            cells: Cells::Overlay {
                input: &input.cells,
                pages,
            },
        }
    }

    pub(super) fn state(&self, cell: usize) -> u32 {
        match &self.cells {
            Cells::Direct(cells) => cells.states[cell],
            Cells::Owned(cells) => cells.states[cell],
            Cells::Overlay { input, pages } => {
                let slot = pages.slots[cell / PAGE];
                if slot == PRISTINE {
                    input.states[cell]
                } else {
                    pages.dirty[slot as usize].states[cell % PAGE]
                }
            }
        }
    }

    pub(super) fn write_state(&mut self, cell: usize, state: u32) -> u32 {
        let old = match &mut self.cells {
            Cells::Direct(cells) => &mut cells.states[cell],
            Cells::Owned(cells) => &mut cells.states[cell],
            Cells::Overlay { input, pages } => &mut pages.edit(input, cell).states[cell % PAGE],
        };
        std::mem::replace(old, state)
    }

    pub(super) fn clear_update(&mut self, cell: usize) {
        match &mut self.cells {
            Cells::Direct(cells) => cells.updates[cell] = false,
            Cells::Owned(cells) => cells.updates[cell] = false,
            Cells::Overlay { input, pages } => {
                if input.updates[cell] {
                    pages.edit(input, cell).cleared[(cell % PAGE) / 64] |= 1 << (cell % 64);
                }
            }
        }
    }

    pub(super) fn rposition(
        &self,
        range: Range<usize>,
        mut test: impl FnMut(u32) -> bool,
    ) -> Option<usize> {
        match &self.cells {
            Cells::Direct(cells) => cells.states[range].iter().copied().rposition(test),
            Cells::Owned(cells) => cells.states[range].iter().copied().rposition(test),
            Cells::Overlay { input, pages } => {
                let mut end = range.end;
                while end > range.start {
                    let page = (end - 1) / PAGE;
                    let base = page * PAGE;
                    let start = range.start.max(base);
                    let slot = pages.slots[page];
                    let states = if slot == PRISTINE {
                        &input.states[start..end]
                    } else {
                        &pages.dirty[slot as usize].states[start - base..end - base]
                    };
                    if let Some(y) = states.iter().copied().rposition(&mut test) {
                        return Some(start - range.start + y);
                    }
                    end = start;
                }
                None
            }
        }
    }

    /// Structure placers that consume a whole SurfaceChunk can use the same
    /// backing buffer for the rest of this replay.
    pub(super) fn cells_mut(&mut self) -> &mut SurfaceChunk {
        if let Cells::Overlay { input, pages } = &self.cells {
            let mut cells = (*input).clone();
            pages.write_into(&mut cells);
            self.cells = Cells::Owned(cells);
        }
        match &mut self.cells {
            Cells::Direct(cells) => cells,
            Cells::Owned(cells) => cells,
            Cells::Overlay { .. } => unreachable!(),
        }
    }

    pub(super) fn take_cells(&mut self) -> SurfaceChunk {
        let cells = self.cells_mut();
        SurfaceChunk {
            states: std::mem::take(&mut cells.states),
            updates: std::mem::take(&mut cells.updates),
        }
    }
}
