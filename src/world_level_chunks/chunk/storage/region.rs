use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicU8, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    nbt::{self, Compound, Limits},
    region::ChunkPos as AnvilChunkPos,
    storage::{Compression, RegionFile, RegionPos, SECTOR},
};

use super::super::super::{
    ChunkPos,
    storage::{atomic_write, invalid},
};

/// Occupied half-open sector spans, kept disjoint and non-adjacent.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RegionBitmap {
    used: BTreeMap<u32, u32>,
}

impl RegionBitmap {
    fn end(position: u32, size: u32) -> io::Result<u32> {
        position
            .checked_add(size)
            .filter(|&end| end <= i32::MAX as u32)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "region sector range overflows")
            })
    }

    pub fn force(&mut self, position: u32, size: u32) -> io::Result<()> {
        let mut end = Self::end(position, size)?;
        if size == 0 {
            return Ok(());
        }
        let mut start = position;
        if let Some((&old_start, &old_end)) = self.used.range(..=position).next_back()
            && old_end >= position
        {
            start = old_start;
        }
        while let Some((&next, &next_end)) = self.used.range(start..=end).next() {
            self.used.remove(&next);
            end = end.max(next_end);
        }
        self.used.insert(start, end);
        Ok(())
    }

    pub fn free(&mut self, position: u32, size: u32) -> io::Result<()> {
        let end = Self::end(position, size)?;
        if size == 0 {
            return Ok(());
        }
        if let Some((&start, &old_end)) = self.used.range(..position).next_back()
            && old_end > position
        {
            self.used.insert(start, position);
            if old_end > end {
                self.used.insert(end, old_end);
                return Ok(());
            }
        }
        while let Some((&start, &old_end)) = self.used.range(position..end).next() {
            self.used.remove(&start);
            if old_end > end {
                self.used.insert(end, old_end);
            }
        }
        Ok(())
    }

    pub fn allocate(&mut self, size: u32) -> io::Result<u32> {
        let mut start = 0;
        for (&next, &end) in &self.used {
            if next - start >= size && next != start {
                break;
            }
            start = end;
        }
        self.force(start, size)?;
        Ok(start)
    }

    pub fn get_used(&self) -> impl Iterator<Item = u32> + '_ {
        self.used.iter().flat_map(|(&start, &end)| start..end)
    }

    fn overlaps(&self, start: u32, end: u32) -> bool {
        self.used
            .range(..end)
            .next_back()
            .is_some_and(|(_, &old_end)| old_end > start)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum RegionFileVersion {
    Gzip = 1,
    #[default]
    Deflate = 2,
    None = 3,
    Lz4 = 4,
    Custom = 127,
}

static SELECTED: AtomicU8 = AtomicU8::new(RegionFileVersion::Deflate as u8);

impl RegionFileVersion {
    pub fn from_id(id: u8) -> Option<Self> {
        Some(match id {
            1 => Self::Gzip,
            2 => Self::Deflate,
            3 => Self::None,
            4 => Self::Lz4,
            127 => Self::Custom,
            _ => return None,
        })
    }
    pub fn is_valid_version(id: u8) -> bool {
        Self::from_id(id).is_some()
    }
    pub fn id(self) -> u8 {
        self as u8
    }
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::Gzip => "gzip",
            Self::Deflate => "deflate",
            Self::None => "none",
            Self::Lz4 => "lz4",
            Self::Custom => return None,
        })
    }
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Gzip, Self::Deflate, Self::None, Self::Lz4]
            .into_iter()
            .find(|version| version.name() == Some(name))
    }
    pub fn configure(name: &str) -> bool {
        let Some(value) = Self::from_name(name) else {
            return false;
        };
        SELECTED.store(value.id(), Ordering::Relaxed);
        true
    }
    pub fn selected() -> Self {
        Self::from_id(SELECTED.load(Ordering::Relaxed)).unwrap_or_default()
    }
    pub fn encode(self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        Compression::try_from(self.id())?.encode(bytes)
    }
    pub fn decode(self, bytes: &[u8], limit: usize) -> io::Result<Vec<u8>> {
        Compression::try_from(self.id())?.decode(bytes, limit)
    }
}

const HEADER: usize = SECTOR * 2;
const LIMIT: usize = 100 * 1024 * 1024;

fn region_pos(pos: ChunkPos) -> RegionPos {
    RegionPos {
        x: pos.x >> 5,
        z: pos.z >> 5,
    }
}
fn anvil_pos(pos: ChunkPos) -> AnvilChunkPos {
    AnvilChunkPos::new(pos.x, pos.z)
}

pub(super) fn read(directory: &Path, pos: ChunkPos) -> io::Result<Option<Compound>> {
    let mut region = match RegionFile::open(directory, region_pos(pos)) {
        Ok(region) => region,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    region
        .read(anvil_pos(pos))?
        .map(|data| nbt::read_file(&data, Limits::uncompressed()).map_err(invalid))
        .transpose()
}

fn word(bytes: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*bytes)
}

fn read_sector_table(
    file: &mut File,
    header: &mut [[u8; 4]; HEADER / 4],
) -> io::Result<RegionBitmap> {
    let length = file.metadata()?.len();
    let mut used = RegionBitmap::default();
    used.force(0, 2)?;
    if length == 0 {
        return Ok(used);
    }
    let mut bytes = [0; HEADER];
    file.read_exact(&mut bytes)?;
    for (out, data) in header.iter_mut().zip(bytes.as_chunks::<4>().0) {
        out.copy_from_slice(data);
    }
    let sector_length = length.div_ceil(SECTOR as u64);
    for &location in &header[..1024] {
        let location = word(&location);
        if location == 0 {
            continue;
        }
        let start = location >> 8;
        let mut count = location & 255;
        if start < 2 || count == 0 || u64::from(start) * SECTOR as u64 + 5 > length {
            return Err(invalid("invalid region sector location"));
        }
        if count == 255 {
            file.seek(SeekFrom::Start(u64::from(start) * SECTOR as u64))?;
            let mut size = [0; 4];
            file.read_exact(&mut size)?;
            let size = u64::from(word(&size)) + 4;
            count = size.div_ceil(SECTOR as u64) as u32;
        }
        let end = RegionBitmap::end(start, count)?;
        if u64::from(end) > sector_length || used.overlaps(start, end) {
            return Err(invalid("invalid or overlapping region allocation"));
        }
        used.force(start, count)?;
    }
    Ok(used)
}

fn external_version(file: &mut File, location: u32) -> io::Result<Option<RegionFileVersion>> {
    if location == 0 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(
        u64::from(location >> 8) * SECTOR as u64 + 4,
    ))?;
    let mut byte = [0];
    file.read_exact(&mut byte)?;
    if byte[0] & 0x80 == 0 {
        return Ok(None);
    }
    RegionFileVersion::from_id(byte[0] & 0x7f)
        .map(Some)
        .ok_or_else(|| invalid("unknown region codec"))
}

pub(super) fn write(
    directory: &Path,
    pos: ChunkPos,
    value: Option<&Compound>,
    sync: bool,
) -> io::Result<()> {
    let path = directory.join(region_pos(pos).name());
    if value.is_none() && !path.try_exists()? {
        return Ok(());
    }
    fs::create_dir_all(directory)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.lock()?;
    let index = ((pos.x & 31) + 32 * (pos.z & 31)) as usize;
    let mut header = [[0; 4]; HEADER / 4];
    let mut used = read_sector_table(&mut file, &mut header)?;
    let old = word(&header[index]);
    if value.is_none() && old == 0 {
        return Ok(());
    }
    let old_external = external_version(&mut file, old)?;
    let sidecar = directory.join(format!("c.{}.{}.mcc", pos.x, pos.z));
    let mut external = false;
    let location = if let Some(value) = value {
        let raw = nbt::write_file_with_fallback(value).map_err(invalid)?;
        if raw.len() > LIMIT {
            return Err(invalid("chunk exceeds decoded size limit"));
        }
        let version = RegionFileVersion::selected();
        let mut data = version.encode(&raw)?;
        let required = (data.len() + 5).div_ceil(SECTOR);
        external = required >= 256;
        let count = if external { 1 } else { required as u32 };
        let start = used.allocate(count)?;
        if start > 0x00ff_ffff {
            return Err(invalid("Anvil sector address exceeds 24 bits"));
        }
        file.seek(SeekFrom::Start(u64::from(start) * SECTOR as u64))?;
        if external {
            // Keep the old compression if replacing an external stream. The
            // old header can still read the new sidecar if publication fails.
            let format = old_external.unwrap_or(version);
            if format != version {
                data = format.encode(&raw)?;
            }
            if data.len() > LIMIT {
                return Err(invalid("chunk exceeds encoded size limit"));
            }
            atomic_write(&sidecar, &data)?;
            file.write_all(&[0, 0, 0, 1, format.id() | 0x80])?;
        } else {
            file.write_all(&((data.len() + 1) as u32).to_be_bytes())?;
            file.write_all(&[version.id()])?;
            file.write_all(&data)?;
        }
        let end = u64::from(start + count) * SECTOR as u64;
        if file.metadata()?.len() < end {
            file.set_len(end)?;
        }
        if sync {
            file.sync_data()?;
        }
        (start << 8) | count
    } else {
        0
    };
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as u32);
    file.seek(SeekFrom::Start(SECTOR as u64 + (index * 4) as u64))?;
    file.write_all(&timestamp.to_be_bytes())?;
    file.seek(SeekFrom::Start((index * 4) as u64))?;
    file.write_all(&location.to_be_bytes())?;
    // Commit a changed location before discarding its old external stream.
    if sync || (old_external.is_some() && !external) {
        file.sync_data()?;
    }
    if old_external.is_some() && !external {
        match fs::remove_file(sidecar) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
