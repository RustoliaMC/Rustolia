//! Anvil regions with checked sector tables, stream limits and oversized
//! chunks. Opening a region is strictly read-only, including corrupt headers.

mod chunks;
pub use chunks::{flat_chunk, write_new_chunks};
mod compression;
mod writer;
pub use compression::Compression;
pub(crate) use writer::{PairJournal, RegionEdit, replace_inline};
pub use writer::{RegionChunk, write_new_region};

use crate::region::ChunkPos;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const SECTOR: usize = 4096;
const HEADER: usize = SECTOR * 2;
const SLOTS: usize = 1024;
const EXTERNAL: u8 = 0x80;
const DEFAULT_MAX: usize = 100 * 1024 * 1024;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionPos {
    pub x: i32,
    pub z: i32,
}

impl From<ChunkPos> for RegionPos {
    fn from(pos: ChunkPos) -> Self {
        Self {
            x: pos.x >> 5,
            z: pos.z >> 5,
        }
    }
}

impl RegionPos {
    pub fn name(self) -> String {
        format!("r.{}.{}.mca", self.x, self.z)
    }

    fn index(self, chunk: ChunkPos) -> io::Result<usize> {
        if Self::from(chunk) != self {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "chunk belongs to another region",
            ));
        }
        Ok(((chunk.x & 31) + 32 * (chunk.z & 31)) as usize)
    }

    fn chunk(self, index: usize) -> io::Result<ChunkPos> {
        let pos = ChunkPos::new(
            (self.x << 5) | (index as i32 & 31),
            (self.z << 5) | (index as i32 >> 5),
        );
        self.index(pos)?;
        Ok(pos)
    }
}

fn external_path(directory: &Path, chunk: ChunkPos) -> PathBuf {
    directory.join(format!("c.{}.{}.mcc", chunk.x, chunk.z))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkRecord {
    pub chunk: ChunkPos,
    pub timestamp: u32,
    pub external: bool,
    pub compression: Compression,
    offset: u64,
    length: u32,
}

pub struct RegionFile {
    file: File,
    directory: PathBuf,
    region: RegionPos,
    entries: Vec<Option<ChunkRecord>>,
    pinned: HashMap<ChunkPos, File>,
}

fn read_word(header: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap())
}

impl RegionFile {
    pub fn open(directory: impl AsRef<Path>, region: RegionPos) -> io::Result<Self> {
        let directory = directory.as_ref().to_owned();
        let mut file = File::open(directory.join(region.name()))?;
        let length = file.metadata()?.len();
        let mut header = [0; HEADER];
        if length != 0 {
            file.read_exact(&mut header)?;
        }
        let mut entries = vec![None; SLOTS];
        let mut ranges = Vec::new();
        for (index, slot) in entries.iter_mut().enumerate() {
            let raw = read_word(&header, index * 4);
            if raw == 0 {
                continue;
            }
            let first = u64::from(raw >> 8);
            let mut sectors = u64::from(raw & 255);
            let offset = first * SECTOR as u64;
            if first < 2 || sectors == 0 || offset + 5 > length {
                return Err(invalid("invalid region sector location"));
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut record = [0; 5];
            file.read_exact(&mut record)?;
            let size = read_word(&record, 0);
            if size == 0 || size > i32::MAX as u32 {
                return Err(invalid("invalid chunk length"));
            }
            let used = u64::from(size) + 4;
            if sectors == 255 {
                // Spigot uses this sentinel for old files with very large
                // inline chunks. Modern writers switch to .mcc at 256.
                sectors = used.div_ceil(SECTOR as u64);
            }
            if used > sectors * SECTOR as u64 || offset + used > length {
                return Err(invalid("chunk exceeds allocated sectors or file length"));
            }
            let external = record[4] & EXTERNAL != 0;
            if external && size != 1 {
                return Err(invalid("external chunk also has inline data"));
            }
            ranges.push((first, first + sectors));
            *slot = Some(ChunkRecord {
                chunk: region.chunk(index)?,
                timestamp: read_word(&header, SECTOR + index * 4),
                external,
                compression: Compression::try_from(record[4] & !EXTERNAL)?,
                offset: offset + 5,
                length: size - 1,
            });
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(invalid("overlapping region allocations"));
        }
        Ok(Self {
            file,
            directory,
            region,
            entries,
            pinned: HashMap::new(),
        })
    }

    pub fn entries(&self) -> impl Iterator<Item = &ChunkRecord> {
        self.entries.iter().flatten()
    }

    pub fn entry(&self, chunk: ChunkPos) -> io::Result<Option<&ChunkRecord>> {
        Ok(self.entries[self.region.index(chunk)?].as_ref())
    }

    // Portal searches release their file stripes before decoding. Keep
    // the sidecar inode paired with the already-open region inode.
    pub(crate) fn pin_external(&mut self, chunk: ChunkPos) -> io::Result<()> {
        if self.entry(chunk)?.is_some_and(|record| record.external) {
            let path = external_path(&self.directory, chunk);
            self.pinned
                .insert(chunk, crate::level::open_regular(&path, false)?);
        }
        Ok(())
    }

    /// The compressed and decoded budgets are independent. The reader never
    /// allocates a buffer the size of a whole sector range or region.
    pub fn read_limited(
        &mut self,
        chunk: ChunkPos,
        encoded_limit: usize,
        decoded_limit: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let Some(&record) = self.entry(chunk)? else {
            return Ok(None);
        };
        let mut external;
        let (file, size) = if record.external {
            let file = if let Some(pinned) = self.pinned.get_mut(&chunk) {
                pinned.rewind()?;
                pinned
            } else {
                external =
                    crate::level::open_regular(&external_path(&self.directory, chunk), false)?;
                &mut external
            };
            let size = file.metadata()?.len();
            (file, size)
        } else {
            self.file.seek(SeekFrom::Start(record.offset))?;
            (&mut self.file, u64::from(record.length))
        };
        if size > encoded_limit as u64 {
            return Err(invalid("chunk exceeds encoded size limit"));
        }
        let mut data = vec![0; size as usize];
        file.read_exact(&mut data)?;
        record.compression.decode(&data, decoded_limit).map(Some)
    }

    pub fn read(&mut self, chunk: ChunkPos) -> io::Result<Option<Vec<u8>>> {
        self.read_limited(chunk, DEFAULT_MAX, DEFAULT_MAX)
    }
}
