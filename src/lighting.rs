//! Recompute block and sky light within a bounded set of chunk snapshots.
//! Absent horizontal neighbors supply no light. Include a one-chunk halo to
//! obtain complete results in the interior, since lateral light travels up
//! to 14 blocks. Nothing outside the supplied snapshots is read or generated.

mod grid;
mod propagate;
#[cfg(test)]
mod tests;

use crate::chunk::{BlockState, ChunkData, DATA_VERSION};
use crate::chunk_wire::ChunkIds;
use crate::holder::ChunkStatus;
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use grid::{Cell, Grid};
use std::io::{self, ErrorKind};

const AREA: usize = 16 * 16;
const VOLUME: usize = AREA * 16;
/// Limit temporary arrays and queue indices to 4,194,304 cells per batch,
/// including the light-only section above and below each chunk.
pub const MAX_LIGHT_SECTIONS: usize = 1024;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message.into())
}

trait Optics: Sync {
    fn cell(&self, state: &BlockState) -> Option<Cell>;
    fn blocked(&self, from: u32, to: u32, face: u8) -> bool;
}

impl Optics for RegistrySnapshot {
    fn cell(&self, state: &BlockState) -> Option<Cell> {
        let id = self.block_id(state)?;
        let meta = self.block_metadata(id)?;
        Some(Cell {
            id,
            opacity: meta.opacity,
            emission: meta.emission,
            sided: meta.can_occlude && meta.uses_shape_for_light_occlusion,
        })
    }

    fn blocked(&self, from: u32, to: u32, face: u8) -> bool {
        self.light_blocked(from, to, face)
            .expect("validated light state and face")
    }
}

#[derive(Debug)]
struct Layer {
    block: Vec<u8>,
    sky: Option<Vec<u8>>,
}

/// A packed snapshot for one chunk, in ascending light-section Y order.
#[derive(Debug)]
pub struct ChunkLight {
    pos: ChunkPos,
    bottom: i32,
    revision: u64,
    layers: Vec<Layer>,
}

impl ChunkLight {
    pub fn pos(&self) -> ChunkPos {
        self.pos
    }

    pub(crate) fn layers(&self) -> impl ExactSizeIterator<Item = (Option<&[u8]>, Option<&[u8]>)> {
        self.layers
            .iter()
            .map(|layer| (layer.sky.as_deref(), Some(layer.block.as_slice())))
    }

    /// Apply to the same chunk snapshot. The caller must keep neighboring
    /// inputs stable while the batch is being computed and published.
    pub fn apply(self, chunk: &mut ChunkData) -> io::Result<bool> {
        if self.pos != chunk.pos()
            || self.bottom != chunk.min_section_y()
            || self.revision != chunk.block_revision()
        {
            return Err(invalid("stale or mismatched light snapshot"));
        }
        check_chunk(chunk, self.bottom, self.layers.len() - 2)?;
        let mut changed = false;
        for (offset, layer) in self.layers.into_iter().enumerate() {
            changed |= chunk
                .set_section_light(
                    self.bottom - 1 + offset as i32,
                    Some(layer.block),
                    layer.sky,
                )
                .map_err(|err| invalid(err.to_string()))?;
        }
        changed |= chunk.mark_lit();
        Ok(changed)
    }
}

fn check_chunk(chunk: &ChunkData, bottom: i32, count: usize) -> io::Result<()> {
    if chunk.data_version() != DATA_VERSION
        || !matches!(
            chunk.stage(),
            Some(ChunkStatus::Light | ChunkStatus::Spawn | ChunkStatus::Full)
        )
    {
        return Err(invalid(
            "lighting requires current chunks at LIGHT status or later",
        ));
    }
    if chunk.min_section_y() != bottom
        || !(-127..=126).contains(&bottom)
        || bottom + count as i32 > 127
    {
        return Err(invalid("invalid or inconsistent dimension light bounds"));
    }
    let top = bottom + count as i32;
    for section in chunk.sections() {
        let y = i32::from(section.y());
        if !(bottom - 1..=top).contains(&y)
            || (!(bottom..top).contains(&y)
                && (section.block_palette().is_some() || section.biome_palette().is_some()))
        {
            return Err(invalid("chunk section outside light bounds"));
        }
    }
    Ok(())
}

fn limit(count: u16) -> io::Result<usize> {
    if !(1..=254).contains(&count) {
        return Err(invalid("invalid section count for lighting"));
    }
    Ok(MAX_LIGHT_SECTIONS / (usize::from(count) + 2))
}

/// Compute without mutating input. The output order matches the input order.
/// The count excludes the two extra light layers and is shared by all chunks.
pub fn compute<'a>(
    chunks: impl IntoIterator<Item = &'a ChunkData>,
    registry: &RegistrySnapshot,
    section_count: u16,
    skylight: bool,
) -> io::Result<Vec<ChunkLight>> {
    if registry.data_version() != DATA_VERSION as u32 {
        return Err(invalid("incompatible registry for lighting"));
    }
    calculate(chunks, registry, section_count, skylight)
}

fn calculate<'a>(
    chunks: impl IntoIterator<Item = &'a ChunkData>,
    registry: &impl Optics,
    section_count: u16,
    skylight: bool,
) -> io::Result<Vec<ChunkLight>> {
    let max = limit(section_count)?;
    let chunks: Vec<_> = chunks.into_iter().take(max + 1).collect();
    if chunks.len() > max {
        return Err(invalid("lighting batch exceeds section budget"));
    }
    let Some(first) = chunks.first() else {
        return Ok(Vec::new());
    };
    let bottom = first.min_section_y();
    let count = usize::from(section_count);
    for chunk in &chunks {
        check_chunk(chunk, bottom, count)?;
    }
    let grid = Grid::new(&chunks, registry, bottom, count)?;
    let (block, sky) = if skylight {
        std::thread::scope(|scope| {
            let block = scope.spawn(|| grid.block_light(registry));
            let sky = grid.sky_light(registry);
            (block.join().unwrap(), Some(sky))
        })
    } else {
        (grid.block_light(registry), None)
    };
    let mut results = Vec::with_capacity(chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
        let mut layers = Vec::with_capacity(count + 2);
        for offset in 0..count + 2 {
            let start = (index * (count + 2) + offset) * VOLUME;
            layers.push(Layer {
                block: pack(&block[start..start + VOLUME]),
                sky: sky.as_ref().map(|v| pack(&v[start..start + VOLUME])),
            });
        }
        results.push(ChunkLight {
            pos: chunk.pos(),
            bottom,
            revision: chunk.block_revision(),
            layers,
        });
    }
    Ok(results)
}

fn pack(values: &[u8]) -> Vec<u8> {
    // Uniform sections dominate empty space and flat worlds.
    if values == [0; VOLUME] {
        return vec![0; VOLUME / 2];
    }
    if values == [15; VOLUME] {
        return vec![255; VOLUME / 2];
    }
    values
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[a, b]| *a | *b << 4)
        .collect()
}

/// Compute the complete batch before editing any of its chunks.
pub fn relight<'a>(
    chunks: impl IntoIterator<Item = &'a mut ChunkData>,
    registry: &RegistrySnapshot,
    section_count: u16,
    skylight: bool,
) -> io::Result<()> {
    let chunks: Vec<_> = chunks.into_iter().take(limit(section_count)? + 1).collect();
    let results = compute(
        chunks.iter().map(|v| &**v),
        registry,
        section_count,
        skylight,
    )?;
    for (result, chunk) in results.into_iter().zip(chunks) {
        result.apply(chunk)?;
    }
    Ok(())
}
