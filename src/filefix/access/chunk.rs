use super::{DataFixer, DataType, as_compound, data_version, field, update};
use crate::filefix::errors::FileFixException;
use crate::filefix::vfs::CopyOnWriteFileSystem;
use crate::nbt::{self, Compound, Limits, Tag};
use crate::region::ChunkPos;
use crate::storage::{Compression, RegionFile, RegionPos, SECTOR};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub struct ChunkNbt {
    pub path: PathBuf,
    pub kind: DataType,
    pub target_version: i32,
}

impl ChunkNbt {
    pub fn update_chunk(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        fixer: &dyn DataFixer,
        position: ChunkPos,
        context: &Compound,
        allow_below_zero_generation: bool,
        transform: impl FnOnce(Compound) -> Compound,
    ) -> Result<(), FileFixException> {
        let mut transform = Some(transform);
        self.update_region(
            fs,
            fixer,
            position.into(),
            context,
            allow_below_zero_generation,
            |pos, original| {
                Ok(if pos == position {
                    original.map(|tag| transform.take().expect("unique chunk")(tag))
                } else {
                    None
                })
            },
            &[position],
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep conversion context and progress reporting explicit"
    )]
    pub(crate) fn update_region(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        fixer: &dyn DataFixer,
        region: RegionPos,
        context: &Compound,
        allow_below_zero_generation: bool,
        mut transform: impl FnMut(
            ChunkPos,
            Option<Compound>,
        ) -> Result<Option<Compound>, FileFixException>,
        positions: &[ChunkPos],
    ) -> Result<(), FileFixException> {
        let region_path = self.path.join(region.name());
        let source = match fs.backing_file(&region_path) {
            Ok(source) => source,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                for &position in positions {
                    transform(position, None)?;
                }
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        let input = tempfile::tempdir_in(fs.scratch())?;
        link_or_copy(source, &input.path().join(region.name()))?;
        let mut original = RegionFile::open(input.path(), region)?;
        let mut output = None;
        for &position in positions {
            let sidecar = self.path.join(sidecar_name(position));
            if original
                .entry(position)?
                .is_some_and(|entry| entry.external)
            {
                link_or_copy(
                    fs.backing_file(&sidecar)?,
                    &input.path().join(sidecar_name(position)),
                )?;
            }
            let result = original
                .read(position)?
                .map(|bytes| {
                    let mut tag =
                        nbt::read_file(&bytes, Limits::uncompressed()).map_err(io::Error::other)?;
                    let version = data_version(&tag);
                    if version < self.target_version {
                        let stop_below_zero = self.kind == DataType::Chunk
                            && version <= 2730
                            && !allow_below_zero_generation
                            && field(&tag, "Level").get("Status")
                                == Some(&Tag::String("full".into()));
                        tag.insert("__context", Tag::Compound(context.clone()));
                        tag = as_compound(update(
                            fixer,
                            self.kind,
                            Tag::Compound(tag),
                            version,
                            self.target_version,
                        )?)?;
                        if stop_below_zero {
                            tag.insert("Status", Tag::String("minecraft:spawn".into()));
                        }
                        tag.remove("__context");
                        tag.insert("DataVersion", Tag::Int(self.target_version));
                    }
                    Ok::<_, io::Error>(tag)
                })
                .transpose()?;
            if let Some(tag) = transform(position, result)? {
                let stage = match &mut output {
                    Some(stage) => stage,
                    None => output.insert(RegionStage::new(fs, &region_path)?),
                };
                let raw = nbt::write_file_with_fallback(&tag).map_err(io::Error::other)?;
                stage.write(position, &raw)?;
            }
        }
        if let Some(stage) = output {
            stage.install(fs, &region_path)?;
        }
        Ok(())
    }
}

fn link_or_copy(source: &Path, target: &Path) -> io::Result<()> {
    if fs::hard_link(source, target).is_err() {
        fs::copy(source, target)?;
    }
    Ok(())
}

fn sidecar_name(position: ChunkPos) -> String {
    format!("c.{}.{}.mcc", position.x, position.z)
}

/// A private region copy with Canvas's allocate-before-free write order.
/// RegionFile handles validation and decoding. Only updated chunk streams and
/// their sector-table entries are written, leaving other streams byte-identical.
struct RegionStage {
    temporary: tempfile::TempDir,
    file: File,
    header: [u8; 2 * SECTOR],
    allocated: BTreeMap<u32, u32>,
    sidecars: BTreeMap<String, bool>,
}

impl RegionStage {
    fn new(fs: &CopyOnWriteFileSystem, region: &Path) -> io::Result<Self> {
        let temporary = tempfile::tempdir_in(fs.scratch())?;
        let path = temporary.path().join("region");
        fs::copy(fs.backing_file(region)?, &path)?;
        let mut file = OpenOptions::new().read(true).write(true).open(&path)?;
        let mut header = [0; 2 * SECTOR];
        file.read_exact(&mut header)?;
        let mut allocated = BTreeMap::new();
        for location in header[..SECTOR].as_chunks::<4>().0 {
            let location = u32::from_be_bytes(*location);
            if location == 0 {
                continue;
            }
            let first = location >> 8;
            let mut count = location & 255;
            if count == 255 {
                file.seek(SeekFrom::Start(u64::from(first) * SECTOR as u64))?;
                let mut length = [0; 4];
                file.read_exact(&mut length)?;
                count = (u32::from_be_bytes(length) + 4).div_ceil(SECTOR as u32);
            }
            allocated.insert(first, count);
        }
        Ok(Self {
            temporary,
            file,
            header,
            allocated,
            sidecars: BTreeMap::new(),
        })
    }

    fn write(&mut self, position: ChunkPos, raw: &[u8]) -> io::Result<()> {
        let codec = Compression::Deflate;
        let bytes = codec.encode(raw)?;
        let count = (bytes.len() + 5).div_ceil(SECTOR);
        let external = count >= 256;
        let count = if external { 1 } else { count as u32 };
        let mut first = 2;
        for (&used, &len) in &self.allocated {
            if used - first >= count {
                break;
            }
            first = used + len;
        }
        if first > 0x00ff_ffff {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "region sector offset exceeds 24 bits",
            ));
        }
        self.file
            .seek(SeekFrom::Start(u64::from(first) * SECTOR as u64))?;
        let sidecar = sidecar_name(position);
        if external {
            let file = self.temporary.path().join(&sidecar);
            fs::write(&file, bytes)?;
            File::open(file)?.sync_all()?;
            self.file.write_all(&[0, 0, 0, 1, 0x80 | codec as u8])?;
        } else {
            self.file
                .write_all(&((bytes.len() + 1) as u32).to_be_bytes())?;
            self.file.write_all(&[codec as u8])?;
            self.file.write_all(&bytes)?;
        }
        self.sidecars.insert(sidecar, external);
        let slot = (((position.x & 31) + 32 * (position.z & 31)) * 4) as usize;
        let entry = &mut self.header[slot..slot + 4];
        let old = u32::from_be_bytes(entry.try_into().expect("sector table word")) >> 8;
        entry.copy_from_slice(&((first << 8) | count).to_be_bytes());
        let timestamp = (super::super::runner::epoch_millis() / 1000) as u32;
        self.header[SECTOR + slot..SECTOR + slot + 4].copy_from_slice(&timestamp.to_be_bytes());
        self.allocated.insert(first, count);
        self.allocated.remove(&old);
        Ok(())
    }

    fn install(mut self, fs: &mut CopyOnWriteFileSystem, region: &Path) -> io::Result<()> {
        self.file.rewind()?;
        self.file.write_all(&self.header)?;
        let sector = SECTOR as u64;
        self.file
            .set_len(self.file.metadata()?.len().div_ceil(sector) * sector)?;
        self.file.sync_all()?;
        drop(self.file);
        for (name, external) in self.sidecars {
            let target = region.with_file_name(&name);
            if external {
                fs.install_file(&target, &self.temporary.path().join(name))?;
            } else if fs.exists(&target) {
                fs.remove(&target)?;
            }
        }
        fs.install_file(region, &self.temporary.path().join("region"))
    }
}
