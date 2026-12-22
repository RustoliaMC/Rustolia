use super::{Digest, EntityChunk, PoiChunk, invalid};
use crate::crypto::sha256;
use crate::generation::dimension::{directory, read_profile};
use crate::level::{
    BuiltinDimension, COPY_MARKER, Dimension, LevelMetadata, MarkerLock, MountedJava, SessionLock,
    check_directory, dimension_path, open_regular,
};
use crate::nbt::{self, Limits};
use crate::region::ChunkPos;
use crate::storage::{Compression, RegionChunk, RegionFile, RegionPos, SECTOR, replace_inline};
use std::collections::{HashMap, hash_map::Entry};
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

// Multiple borrowed handles can exist for a single lock. Keep each read,
// compare and atomic region replacement together, even for different slots.
static WRITER: Mutex<()> = Mutex::new(());

#[derive(Debug)]
enum Guard<'a> {
    Owned(SessionLock),
    Borrowed(&'a SessionLock),
    MountedPoi(&'a MountedJava),
    TerrainPoi {
        lock: &'a MarkerLock,
        profile: String,
        dimension: BuiltinDimension,
    },
    Generated {
        lock: MarkerLock,
        id: BuiltinDimension,
        seed: i64,
        structures: bool,
    },
}

#[derive(Debug)]
pub struct Auxiliary<'a> {
    dimension: Dimension,
    target: Option<(PathBuf, Guard<'a>)>,
}

fn check_copy(root: &Path) -> io::Result<()> {
    check_directory(root)?;
    let file = open_regular(&root.join("rustolia.copy"), false)?;
    let mut bytes = Vec::new();
    file.take(COPY_MARKER.len() as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes != COPY_MARKER {
        return Err(invalid("invalid disposable copy marker"));
    }
    check_directory(&root.join("world"))
}

fn checked_dimension(root: &Path, id: &str, guard: &Guard<'_>) -> io::Result<PathBuf> {
    let lock = match guard {
        Guard::Owned(lock) => lock,
        Guard::Borrowed(lock) => *lock,
        Guard::MountedPoi(mount) => {
            if id != mount.id.id() {
                return Err(invalid("mounted POI dimension mismatch"));
            }
            return Ok(mount.layout(mount.id)?.path);
        }
        Guard::TerrainPoi {
            lock,
            profile,
            dimension,
        } => {
            check_directory(root)?;
            lock.check(&root.join("rustolia.terrain"), crate::generation::MARKER)?;
            let mut current = Vec::new();
            open_regular(&root.join("terrain.seed"), false)?
                .take(profile.len() as u64 + 1)
                .read_to_end(&mut current)?;
            if id != dimension.id() || current != profile.as_bytes() {
                return Err(invalid("terrain profile changed before POI write"));
            }
            return Ok(root.to_owned());
        }
        Guard::Generated {
            lock,
            id: dimension,
            seed,
            structures,
        } => {
            let (layout, current_seed) = directory(root, *dimension, None)?;
            lock.check(
                &layout.path.join("rustolia.terrain"),
                crate::generation::MARKER,
            )?;
            if id != dimension.id()
                || *seed != current_seed
                || read_profile(&layout.path, *dimension, *seed)? != *structures
            {
                return Err(invalid("generated dimension changed"));
            }
            for dir in [layout.region_dir(), layout.entities_dir(), layout.poi_dir()] {
                check_directory(&dir)?;
            }
            crate::storage::PairJournal::require_clean(&layout.entities_dir())?;
            return Ok(layout.path);
        }
    };
    check_copy(root)?;
    let world = root.join("world");
    if !lock.guards(&world)? {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "session lock belongs to another save",
        ));
    }
    LevelMetadata::read(world.join("level.dat"))?.require_current()?;
    let dimension = dimension_path(&world, id)?;
    let mut path = world.clone();
    for component in dimension
        .strip_prefix(&world)
        .expect("dimension path below world")
    {
        path.push(component);
        check_directory(&path)?;
    }
    let entities = dimension.join("entities");
    match check_directory(&entities) {
        Ok(()) => crate::storage::PairJournal::require_clean(&entities)?,
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    Ok(dimension)
}

fn open_region(directory: &Path, region: RegionPos) -> io::Result<Option<RegionFile>> {
    let open = || {
        // RegionFile opens by path and does not perform the side-record
        // regular-file and no-follow checks.
        open_regular(&directory.join(region.name()), false)?;
        RegionFile::open(directory, region)
    };
    match open() {
        Ok(region) => Ok(Some(region)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn read(directory: &Path, pos: ChunkPos) -> io::Result<Option<(Vec<u8>, Compression)>> {
    match check_directory(directory) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let Some(mut region) = open_region(directory, pos.into())? else {
        return Ok(None);
    };
    read_record(directory, &mut region, pos)
}

fn read_record(
    directory: &Path,
    region: &mut RegionFile,
    pos: ChunkPos,
) -> io::Result<Option<(Vec<u8>, Compression)>> {
    let Some(&entry) = region.entry(pos)? else {
        return Ok(None);
    };
    if entry.external {
        open_regular(&directory.join(format!("c.{}.{}.mcc", pos.x, pos.z)), false)?;
    }
    let bytes = region.read(pos)?.expect("allocated record");
    Ok(Some((bytes, entry.compression)))
}

fn decode_poi(pos: ChunkPos, bytes: &[u8]) -> io::Result<PoiChunk> {
    let root = nbt::read_file(bytes, Limits::uncompressed()).map_err(|e| invalid(e.to_string()))?;
    let root = crate::level::upgrade::upgrade_nbt_in_memory(
        root,
        crate::filefix::access::DataType::PoiChunk,
    )?;
    let mut chunk = PoiChunk::from_nbt(pos, root)?;
    chunk.source = Some(sha256(bytes));
    Ok(chunk)
}

impl Auxiliary<'static> {
    /// Inspect an existing dimension. Does not require a world marker or lock.
    pub fn inspect(dimension: &Dimension) -> io::Result<Self> {
        check_directory(&dimension.path)?;
        Ok(Self {
            dimension: dimension.clone(),
            target: None,
        })
    }

    /// Open Anvil side records for an existing offline Nether or End
    /// preview. Use the same exclusive marker as the live terrain owner.
    pub fn open_generated(root: impl AsRef<Path>, id: BuiltinDimension) -> io::Result<Self> {
        check_directory(root.as_ref())?;
        let root = root.as_ref().canonicalize()?;
        let (dimension, seed) = directory(&root, id, None)?;
        let lock = MarkerLock::acquire(open_regular(
            &dimension.path.join("rustolia.terrain"),
            true,
        )?)?;
        let structures = read_profile(&dimension.path, id, seed)?;
        let guard = Guard::Generated {
            lock,
            id,
            seed,
            structures,
        };
        checked_dimension(&root, id.id(), &guard)?;
        Ok(Self {
            dimension,
            target: Some((root, guard)),
        })
    }

    /// Acquire and retain the copied world's existing session.lock.
    pub fn open_disposable(root: impl AsRef<Path>, dimension_id: &str) -> io::Result<Self> {
        check_copy(root.as_ref())?;
        let lock = SessionLock::try_existing(root.as_ref().join("world"))?;
        Self::open(root.as_ref(), dimension_id, Guard::Owned(lock))
    }
}

impl<'a> Auxiliary<'a> {
    /// Share a native terrain marker for POI checkpoints.
    pub(crate) fn terrain_poi(
        root: &Path,
        lock: &'a MarkerLock,
        profile: String,
        dimension: BuiltinDimension,
    ) -> io::Result<Self> {
        let id = dimension.id();
        let guard = Guard::TerrainPoi {
            lock,
            profile,
            dimension,
        };
        let path = checked_dimension(root, id, &guard)?;
        Ok(Self {
            dimension: Dimension {
                id: id.to_owned(),
                path,
            },
            target: Some((root.to_owned(), guard)),
        })
    }

    pub(crate) fn mounted_poi(mount: &'a MountedJava) -> io::Result<Self> {
        let dimension = mount.layout(mount.id)?;
        Ok(Self {
            dimension,
            target: Some((mount.path.clone(), Guard::MountedPoi(mount))),
        })
    }

    /// Return the UUID that CraftWorld.getUID reads from PaperWorldMetadata.
    /// An existing dimension and current data are required for generated
    /// entity writes. Never invent a replacement identity for a copied save.
    pub(crate) fn checked_world_uuid(&self, dimension: &str) -> io::Result<[u8; 16]> {
        let Some((root, guard)) = &self.target else {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "auxiliary inspection is read-only",
            ));
        };
        if self.dimension.id != dimension {
            return Err(invalid("entity destination dimension mismatch"));
        }
        if matches!(
            guard,
            Guard::Generated { .. } | Guard::TerrainPoi { .. } | Guard::MountedPoi(_)
        ) {
            return Err(invalid(
                "auxiliary guard does not authorize copied Paper world UUIDs",
            ));
        }
        let path = checked_dimension(root, dimension, guard)?.join("data");
        check_directory(&path)?;
        check_directory(&path.join("paper"))?;
        let metadata_path = path.join("paper/metadata.dat");
        let metadata = crate::level::upgrade::upgrade_saved_in_memory(
            &metadata_path,
            crate::level::read_gzip(&metadata_path)?,
        )?;
        super::entity::uuid(crate::level::saved::data(&metadata)?, "uuid")
    }

    /// Share the lab's already held lock. The handle cannot outlive its guard.
    pub fn with_lock(
        root: impl AsRef<Path>,
        dimension_id: &str,
        lock: &'a SessionLock,
    ) -> io::Result<Self> {
        Self::open(root.as_ref(), dimension_id, Guard::Borrowed(lock))
    }

    fn open(root: &Path, id: &str, guard: Guard<'a>) -> io::Result<Self> {
        check_copy(root)?;
        let root = root.canonicalize()?;
        let path = checked_dimension(&root, id, &guard)?;
        Ok(Self {
            dimension: Dimension {
                id: id.to_owned(),
                path,
            },
            target: Some((root, guard)),
        })
    }

    pub fn entities(&self, pos: ChunkPos) -> io::Result<Option<EntityChunk>> {
        check_directory(&self.dimension.path)?;
        let Some((bytes, _)) = read(&self.dimension.entities_dir(), pos)? else {
            return Ok(None);
        };
        let root =
            nbt::read_file(&bytes, Limits::uncompressed()).map_err(|e| invalid(e.to_string()))?;
        let root = crate::level::upgrade::upgrade_nbt_in_memory(
            root,
            crate::filefix::access::DataType::EntityChunk,
        )?;
        let mut chunk = EntityChunk::from_nbt(pos, root)?;
        chunk.source = Some(sha256(&bytes));
        Ok(Some(chunk))
    }

    pub fn poi(&self, pos: ChunkPos) -> io::Result<Option<PoiChunk>> {
        check_directory(&self.dimension.path)?;
        let Some((bytes, _)) = read(&self.dimension.poi_dir(), pos)? else {
            return Ok(None);
        };
        decode_poi(pos, &bytes).map(Some)
    }

    /// Read POI records in input order, retaining readers and missing regions
    /// for the duration of the batch.
    pub(crate) fn poi_batch(
        &self,
        positions: impl Iterator<Item = ChunkPos>,
    ) -> io::Result<Vec<Option<PoiChunk>>> {
        check_directory(&self.dimension.path)?;
        let directory = self.dimension.poi_dir();
        match check_directory(&directory) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(positions.map(|_| None).collect());
            }
            Err(e) => return Err(e),
        }
        let mut regions = HashMap::new();
        positions
            .map(|pos| {
                let region = RegionPos::from(pos);
                let file = match regions.entry((region.x, region.z)) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => entry.insert(open_region(&directory, region)?),
                };
                let Some(file) = file else { return Ok(None) };
                read_record(&directory, file, pos)?
                    .map(|(bytes, _)| decode_poi(pos, &bytes))
                    .transpose()
            })
            .collect()
    }

    /// Editing a saved record requires a matching source revision. A newly
    /// constructed chunk is only eligible for an unallocated slot.
    pub fn save_entities(&mut self, chunk: &mut EntityChunk) -> io::Result<()> {
        if matches!(
            self.target,
            Some((_, Guard::TerrainPoi { .. } | Guard::MountedPoi(_)))
        ) {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "POI checkpoint cannot write entities",
            ));
        }
        chunk.source = Some(self.save(
            &self.dimension.entities_dir(),
            chunk.pos(),
            chunk.as_nbt(),
            chunk.source,
        )?);
        Ok(())
    }

    pub fn save_poi(&mut self, chunk: &mut PoiChunk) -> io::Result<()> {
        chunk.source = Some(self.save(
            &self.dimension.poi_dir(),
            chunk.pos(),
            chunk.as_nbt(),
            chunk.source,
        )?);
        Ok(())
    }

    fn save(
        &self,
        directory: &Path,
        pos: ChunkPos,
        root: &nbt::Compound,
        source: Option<Digest>,
    ) -> io::Result<Digest> {
        let Some((lab, guard)) = &self.target else {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "auxiliary inspection is read-only",
            ));
        };
        let bytes = nbt::write_file(root).map_err(|e| invalid(e.to_string()))?;
        let digest = sha256(&bytes);
        if bytes.len() as u64 > Limits::uncompressed().max_bytes {
            return Err(invalid("oversized auxiliary NBT"));
        }
        let _writer = WRITER
            .lock()
            .map_err(|_| io::Error::other("auxiliary writer poisoned"))?;
        if checked_dimension(lab, &self.dimension.id, guard)? != self.dimension.path {
            return Err(invalid("auxiliary dimension changed before save"));
        }
        let previous = read(directory, pos)?;
        if previous.as_ref().map(|(bytes, _)| sha256(bytes)) != source {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                "auxiliary record has changed since it was read",
            ));
        }
        let compression = previous.map_or(Compression::default(), |(_, version)| version);
        // The replacement primitive publishes one inline stream. External
        // streams remain inspectable, including untouched neighboring slots.
        const MAX_INLINE: usize = 255 * SECTOR - 5;
        if bytes.len() > MAX_INLINE / 2 && compression.encode(&bytes)?.len() > MAX_INLINE {
            return Err(invalid(
                "auxiliary replacement would require an external stream",
            ));
        }
        match fs::create_dir(directory) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => check_directory(directory)?,
            Err(e) => return Err(e),
        }
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs() as u32;
        replace_inline(
            directory,
            RegionChunk {
                chunk: pos,
                timestamp,
                compression,
                bytes: &bytes,
            },
        )?;
        Ok(digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::write_new_region;

    #[test]
    fn poi_batch_preserves_order_across_regions_and_missing_slots() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let dimension = Dimension {
            id: BuiltinDimension::Overworld.id().into(),
            path: dir.path().to_owned(),
        };
        let aux = Auxiliary::inspect(&dimension)?;
        let first = ChunkPos::new(0, 0);
        let second = ChunkPos::new(1, 0);
        assert!(
            aux.poi_batch([first, second].into_iter())?
                .iter()
                .all(Option::is_none)
        );

        let directory = dimension.poi_dir();
        fs::create_dir(&directory)?;
        let chunks = [first, second].map(|pos| {
            let mut poi = PoiChunk::new(pos);
            poi.insert([pos.x * 16, 64, 0], "minecraft:home").unwrap();
            nbt::write_file(poi.as_nbt()).unwrap()
        });
        write_new_region(
            &directory,
            first.into(),
            [first, second]
                .into_iter()
                .zip(&chunks)
                .map(|(chunk, bytes)| RegionChunk {
                    chunk,
                    timestamp: 0,
                    compression: Compression::default(),
                    bytes,
                }),
        )?;
        let positions = [
            second,
            ChunkPos::new(32, 0),
            first,
            ChunkPos::new(2, 0),
            ChunkPos::new(33, 0),
        ];
        let records = aux.poi_batch(positions.into_iter())?;
        assert_eq!(
            records
                .iter()
                .map(|record| record.as_ref().map(PoiChunk::pos))
                .collect::<Vec<_>>(),
            [Some(second), None, Some(first), None, None]
        );
        assert_eq!(
            records[0].as_ref().unwrap().source,
            Some(sha256(&chunks[1]))
        );
        Ok(())
    }
}
