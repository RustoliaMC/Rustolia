//! Typed chunk I/O for the pinned version. The raw region reader can inspect
//! other versions, but writing them requires a migration path.
use super::*;
use crate::chunk::{BlockState, ChunkData, DATA_VERSION};
use crate::nbt::{self, Limits};

fn bad_data(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

impl RegionFile {
    pub fn read_chunk(&mut self, pos: ChunkPos) -> io::Result<Option<ChunkData>> {
        let Some(bytes) = self.read(pos)? else {
            return Ok(None);
        };
        let nbt = nbt::read_file(&bytes, Limits::uncompressed()).map_err(bad_data)?;
        let chunk = ChunkData::from_nbt(nbt).map_err(bad_data)?;
        if chunk.pos() != pos {
            return Err(invalid("chunk coordinates disagree with the region index"));
        }
        Ok(Some(chunk))
    }
}

/// Create a new region file. Each chunk is validated against the pinned
/// version before any files are created. Existing saves are left untouched.
pub fn write_new_chunks(
    directory: impl AsRef<Path>,
    region: RegionPos,
    chunks: &[ChunkData],
    compression: Compression,
    timestamp: u32,
) -> io::Result<()> {
    let records = chunks
        .iter()
        .map(|chunk| {
            region.index(chunk.pos())?;
            if chunk.data_version() != DATA_VERSION {
                return Err(invalid("chunk data version requires conversion"));
            }
            let bytes = nbt::write_file(&chunk.to_nbt()).map_err(bad_data)?;
            if bytes.len() > DEFAULT_MAX {
                return Err(invalid("chunk exceeds decoded size limit"));
            }
            Ok((chunk.pos(), bytes))
        })
        .collect::<io::Result<Vec<_>>>()?;
    write_new_region(
        directory,
        region,
        records.iter().map(|(chunk, bytes)| RegionChunk {
            chunk: *chunk,
            timestamp,
            compression,
            bytes,
        }),
    )
}

/// A disposable overworld chunk with an exposed grass surface at Y=63.
/// This is a fixture for storage and network tests, independent of worldgen.
pub fn flat_chunk(pos: ChunkPos) -> ChunkData {
    ChunkData::new_flat(
        pos,
        -4,
        24,
        &[
            (1, BlockState::new("minecraft:bedrock")),
            (123, BlockState::new("minecraft:stone")),
            (3, BlockState::new("minecraft:dirt")),
            (
                1,
                BlockState::new("minecraft:grass_block").with_property("snowy", "false"),
            ),
        ],
        "minecraft:plains",
    )
    .expect("valid overworld fixture")
}
