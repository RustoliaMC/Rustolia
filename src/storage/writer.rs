use super::*;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

/// A named NBT root encoded to bytes, before region compression.
pub struct RegionChunk<'a> {
    pub chunk: ChunkPos,
    pub timestamp: u32,
    pub compression: Compression,
    pub bytes: &'a [u8],
}

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

// Staging files live on the same filesystem as the destination. Publishing
// with hard_link refuses to replace a file created by a competing writer.
struct Staged {
    temp: PathBuf,
    destination: PathBuf,
    published: bool,
}

impl Staged {
    fn create(destination: PathBuf) -> io::Result<(Self, File)> {
        let next = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = destination.with_extension(format!("tmp-{}-{next}", std::process::id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        Ok((
            Self {
                temp,
                destination,
                published: false,
            },
            file,
        ))
    }

    fn publish(&mut self) -> io::Result<()> {
        fs::hard_link(&self.temp, &self.destination)?;
        self.published = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
        if self.published {
            let _ = fs::remove_file(&self.destination);
        }
    }
}

/// Build a fresh region in an existing directory. Every record must be
/// unique and in range. Existing regions and external chunks are preserved.
/// The region header becomes visible only after all sidecars are in place.
pub fn write_new_region<'a>(
    directory: impl AsRef<Path>,
    region: RegionPos,
    chunks: impl IntoIterator<Item = RegionChunk<'a>>,
) -> io::Result<()> {
    let directory = directory.as_ref();
    let destination = directory.join(region.name());
    if destination.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let (mut output, mut file) = Staged::create(destination)?;
    let mut external_files = Vec::new();
    let mut header = [0; HEADER];
    let mut sector = 2u32;
    for record in chunks {
        let index = region.index(record.chunk)? * 4;
        if read_word(&header, index) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "duplicate chunk",
            ));
        }
        let data = record.compression.encode(record.bytes)?;
        let mut sectors = (data.len() + 5).div_ceil(SECTOR);
        file.seek(SeekFrom::Start(u64::from(sector) * SECTOR as u64))?;
        if sectors >= 256 {
            let (sidecar, mut external) = Staged::create(external_path(directory, record.chunk))?;
            external.write_all(&data)?;
            external.sync_all()?;
            drop(external);
            external_files.push(sidecar);
            file.write_all(&[0, 0, 0, 1, EXTERNAL | record.compression as u8])?;
            sectors = 1;
        } else {
            file.write_all(&((data.len() + 1) as u32).to_be_bytes())?;
            file.write_all(&[record.compression as u8])?;
            file.write_all(&data)?;
        }
        let location = (sector << 8) | sectors as u32;
        header[index..index + 4].copy_from_slice(&location.to_be_bytes());
        header[SECTOR + index..SECTOR + index + 4].copy_from_slice(&record.timestamp.to_be_bytes());
        sector += sectors as u32;
    }
    file.set_len(u64::from(sector) * SECTOR as u64)?;
    file.rewind()?;
    file.write_all(&header)?;
    file.sync_all()?;
    drop(file);
    for external in &mut external_files {
        external.publish()?;
    }
    output.publish()?;
    // Disarm rollback after the final atomic create. Temporary names are
    // removed by Drop. Crash recovery for abandoned sidecars is separate.
    output.published = false;
    for external in &mut external_files {
        external.published = false;
    }
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(())
}

mod pair;
pub(crate) use pair::PairJournal;

pub(crate) enum RegionEdit<'a> {
    Replace(RegionChunk<'a>),
    Delete(ChunkPos),
}

impl<'a> From<RegionChunk<'a>> for RegionEdit<'a> {
    fn from(record: RegionChunk<'a>) -> Self {
        Self::Replace(record)
    }
}

impl RegionEdit<'_> {
    fn chunk(&self) -> ChunkPos {
        match self {
            Self::Replace(record) => record.chunk,
            Self::Delete(chunk) => *chunk,
        }
    }
}

fn sync_directory(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(())
}

fn open_old(directory: &Path, region: RegionPos) -> io::Result<Option<RegionFile>> {
    match directory.join(region.name()).symlink_metadata() {
        Ok(meta) if meta.is_file() => RegionFile::open(directory, region).map(Some),
        Ok(_) => Err(invalid("invalid play region path")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Save one record. Preserve support for initial creation with sidecars.
pub(crate) fn replace_inline(directory: &Path, record: RegionChunk<'_>) -> io::Result<()> {
    let region = RegionPos::from(record.chunk);
    let Some(old) = open_old(directory, region)? else {
        return write_new_region(directory, region, [record]);
    };
    let mut sidecars = Vec::new();
    let output = stage_region(
        directory,
        region,
        Some(old),
        &[record.into()],
        &mut sidecars,
    )?
    .expect("replacement produces a region");
    if !sidecars.is_empty() {
        return Err(invalid(
            "external chunk replacement requires a region journal",
        ));
    }
    fs::rename(&output.temp, &output.destination)?;
    sync_directory(directory)
}

struct Sidecar {
    chunk: ChunkPos,
    output: Option<Staged>,
}

/// Compact replacements while preserving the exact streams of other records.
fn stage_region(
    directory: &Path,
    region: RegionPos,
    mut old: Option<RegionFile>,
    records: &[RegionEdit<'_>],
    sidecars: &mut Vec<Sidecar>,
) -> io::Result<Option<Staged>> {
    let mut replacements = [None; SLOTS];
    for record in records {
        let index = region.index(record.chunk())?;
        if replacements[index].replace(record).is_some() {
            return Err(invalid("duplicate play-world chunk"));
        }
        if matches!(record, RegionEdit::Replace(record) if record.bytes.len() > DEFAULT_MAX) {
            return Err(invalid("chunk exceeds decoded size limit"));
        }
    }
    let (output, mut file) = Staged::create(directory.join(region.name()))?;
    let mut header = [0; HEADER];
    let mut first = 2u32;
    for (slot, record) in replacements.into_iter().enumerate() {
        // Encode a single replacement at a time even for dense checkpoints.
        let existing = old.as_ref().and_then(|file| file.entries[slot]);
        if record.is_none() && existing.is_none() {
            continue;
        }
        if let Some(RegionEdit::Delete(chunk)) = record {
            let entry = existing.ok_or_else(|| invalid("missing chunk to delete"))?;
            if entry.external {
                crate::level::open_regular(&external_path(directory, *chunk), false)?;
                sidecars.push(Sidecar {
                    chunk: *chunk,
                    output: None,
                });
            }
            continue;
        }
        file.seek(SeekFrom::Start(u64::from(first) * SECTOR as u64))?;
        let (size, timestamp) = match (record, existing) {
            (Some(RegionEdit::Replace(record)), existing) => {
                let data = record.compression.encode(record.bytes)?;
                if data.len() > DEFAULT_MAX {
                    return Err(invalid("chunk exceeds encoded size limit"));
                }
                let was_external = existing.is_some_and(|entry| entry.external);
                if was_external {
                    crate::level::open_regular(&external_path(directory, record.chunk), false)?;
                }
                let size = if (data.len() + 5).div_ceil(SECTOR) > 255 {
                    let path = external_path(directory, record.chunk);
                    if !was_external && path.try_exists()? {
                        return Err(invalid("unreferenced external chunk already exists"));
                    }
                    let (output, mut stream) = Staged::create(path)?;
                    stream.write_all(&data)?;
                    stream.sync_all()?;
                    sidecars.push(Sidecar {
                        chunk: record.chunk,
                        output: Some(output),
                    });
                    file.write_all(&[0, 0, 0, 1, EXTERNAL | record.compression as u8])?;
                    5
                } else {
                    if was_external {
                        sidecars.push(Sidecar {
                            chunk: record.chunk,
                            output: None,
                        });
                    }
                    file.write_all(&((data.len() + 1) as u32).to_be_bytes())?;
                    file.write_all(&[record.compression as u8])?;
                    file.write_all(&data)?;
                    data.len() + 5
                };
                (size, record.timestamp)
            }
            (None, Some(entry)) => {
                let size = entry.length as usize + 5;
                let input = &mut old.as_mut().unwrap().file;
                input.seek(SeekFrom::Start(entry.offset - 5))?;
                if io::copy(&mut input.take(size as u64), &mut file)? != size as u64 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                (size, entry.timestamp)
            }
            (None, None) => continue,
            (Some(RegionEdit::Delete(_)), _) => unreachable!(),
        };
        let sectors = size.div_ceil(SECTOR);
        if first > 0x00ff_ffff {
            return Err(invalid("region exceeds sector address space"));
        }
        let index = slot * 4;
        let location = first << 8 | sectors.min(255) as u32;
        header[index..index + 4].copy_from_slice(&location.to_be_bytes());
        header[SECTOR + index..SECTOR + index + 4].copy_from_slice(&timestamp.to_be_bytes());
        first += sectors as u32;
    }
    if first == 2
        && records
            .iter()
            .any(|edit| matches!(edit, RegionEdit::Delete(_)))
    {
        return Ok(None);
    }
    file.set_len(u64::from(first) * SECTOR as u64)?;
    file.rewind()?;
    file.write_all(&header)?;
    file.sync_all()?;
    Ok(Some(output))
}
