use super::{AREA, BlockState, ChunkData, ChunkPos, Optics, VOLUME, invalid};
use crate::chunk::ChunkSection;
use std::collections::HashMap;
use std::io;

#[derive(Clone, Copy)]
pub(super) struct Cell {
    pub id: u32,
    pub emission: u8,
    pub opacity: u8,
    pub sided: bool,
}

impl Cell {
    pub fn blocked(self, to: Self, face: u8, registry: &impl Optics) -> bool {
        (self.sided || to.sided) && registry.blocked(self.id, to.id, face)
    }
}

pub(super) enum Section {
    Uniform(Cell),
    Mixed { cells: Box<[Cell]>, emits: bool },
}

impl Section {
    fn read(section: Option<&ChunkSection>, registry: &impl Optics, air: Cell) -> io::Result<Self> {
        let Some(section) = section else {
            return Ok(Self::Uniform(air));
        };
        let Some(entries) = section.block_palette() else {
            return Ok(Self::Uniform(air));
        };
        let optics = |state: &BlockState| {
            registry.cell(state).ok_or_else(|| {
                invalid(format!(
                    "unknown lighting state {}",
                    state.name().to_string_lossy()
                ))
            })
        };
        if let [state] = entries {
            return Ok(Self::Uniform(optics(state)?));
        }
        let palette = entries.iter().map(optics).collect::<io::Result<Vec<_>>>()?;
        let mut cells = Vec::with_capacity(VOLUME);
        for index in 0..VOLUME {
            let id = section.block_index(index).expect("validated block palette");
            cells.push(palette[id]);
        }
        Ok(Self::Mixed {
            cells: cells.into_boxed_slice(),
            emits: palette.iter().any(|cell| cell.emission > 0),
        })
    }

    pub fn transparent(&self) -> bool {
        matches!(self, Self::Uniform(cell) if cell.opacity == 0 && !cell.sided && cell.emission == 0)
    }
}

/// Linear indices use the same YZX ordering as DataLayer. Each chunk's
/// light layers are consecutive, even across section boundaries.
pub(super) struct Grid {
    pub sections: Vec<Section>,
    pub stride: usize,
    neighbors: Vec<[Option<usize>; 4]>,
}

impl Grid {
    pub fn new(
        chunks: &[&ChunkData],
        registry: &impl Optics,
        bottom: i32,
        count: usize,
    ) -> io::Result<Self> {
        let air = registry
            .cell(&BlockState::new("minecraft:air"))
            .ok_or_else(|| invalid("missing air state"))?;
        if air.sided || air.emission != 0 || air.opacity != 0 {
            return Err(invalid("invalid air light metadata"));
        }
        let mut ids = HashMap::with_capacity(chunks.len());
        for (i, chunk) in chunks.iter().enumerate() {
            if ids.insert(chunk.pos(), i).is_some() {
                return Err(invalid("duplicate chunk position in lighting batch"));
            }
        }
        let mut sections = Vec::with_capacity(chunks.len() * (count + 2));
        let mut neighbors = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let pos = chunk.pos();
            neighbors.push([(0, -1), (0, 1), (-1, 0), (1, 0)].map(|(dx, dz)| {
                ids.get(&ChunkPos::new(
                    pos.x.checked_add(dx)?,
                    pos.z.checked_add(dz)?,
                ))
                .copied()
            }));
            sections.push(Section::Uniform(air));
            for y in bottom..bottom + count as i32 {
                sections.push(Section::read(chunk.section(y), registry, air)?);
            }
            sections.push(Section::Uniform(air));
        }
        Ok(Self {
            sections,
            stride: (count + 2) * VOLUME,
            neighbors,
        })
    }

    pub fn cell(&self, index: usize) -> Cell {
        match &self.sections[index / VOLUME] {
            Section::Uniform(cell) => *cell,
            Section::Mixed { cells, .. } => cells[index % VOLUME],
        }
    }

    /// Order matches Direction.get3DDataValue, including x/z boundary edges.
    pub fn neighbors(&self, i: usize) -> [Option<usize>; 6] {
        let chunk = i / self.stride;
        let offset = i % self.stride;
        let cell = offset % AREA;
        let [north, south, west, east] = self.neighbors[chunk];
        let other = |id: usize| id * self.stride + offset;
        [
            if offset >= AREA { Some(i - AREA) } else { None },
            (offset + AREA < self.stride).then_some(i + AREA),
            if cell >= 16 {
                Some(i - 16)
            } else {
                north.map(|id| other(id) + 240)
            },
            if cell < 240 {
                Some(i + 16)
            } else {
                south.map(|id| other(id) - 240)
            },
            if cell & 15 != 0 {
                Some(i - 1)
            } else {
                west.map(|id| other(id) + 15)
            },
            if cell & 15 != 15 {
                Some(i + 1)
            } else {
                east.map(|id| other(id) - 15)
            },
        ]
    }
}
