//! Search reads saved Anvil records alongside live portal publications.
use super::*;
use crate::ticket::FULL_CHUNK_LEVEL;
use std::collections::HashSet;

pub(in crate::play::world) type PortalFiles = HashMap<(i32, i32), Option<RegionFile>>;

impl Save {
    pub(in crate::play::world) fn open_region(
        &self,
        region: RegionPos,
    ) -> io::Result<Option<RegionFile>> {
        let path = self.directory.join(region.name());
        match path.symlink_metadata() {
            Ok(info) if info.is_file() => RegionFile::open(&self.directory, region).map(Some),
            Ok(_) => Err(invalid("invalid play region path")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    // Open once per region while holding the destination file stripes. A
    // checkpoint replaces the file atomically, so decoding can happen later.
    pub(in crate::play::world) fn portal_files(
        &self,
        columns: &[(ChunkPos, u8)],
    ) -> io::Result<PortalFiles> {
        let _publication = self.journal.read()?;
        self.check_dimension()?;
        let mut files = HashMap::new();
        for &(pos, _) in columns {
            let region = RegionPos::from(pos);
            if let std::collections::hash_map::Entry::Vacant(slot) =
                files.entry((region.x, region.z))
            {
                slot.insert(self.open_region(region)?);
            }
            if let Some(file) = files
                .get_mut(&(region.x, region.z))
                .and_then(Option::as_mut)
            {
                file.pin_external(pos)?;
            }
        }
        Ok(files)
    }

    pub(in crate::play::world) fn load_portal(
        &self,
        mut files: PortalFiles,
        columns: &[(ChunkPos, u8)],
        loaded: &mut HashMap<ChunkPos, Arc<ChunkData>>,
        fresh: &mut HashSet<ChunkPos>,
    ) -> io::Result<HashSet<ChunkPos>> {
        // Apply the region reader's ordinary decoded size limit to the
        // entire request, including the wider return trip to the Overworld.
        let mut budget = 100 * 1024 * 1024;
        let mut empty = HashSet::new();
        let mut missing = Vec::new();
        for &(pos, level) in columns {
            if loaded.contains_key(&pos) {
                continue;
            }
            let region = RegionPos::from(pos);
            let file = files
                .get_mut(&(region.x, region.z))
                .and_then(Option::as_mut);
            let bytes = match file {
                Some(file) => file.read_limited(pos, budget, budget)?,
                None => None,
            };
            let Some(bytes) = bytes else {
                if level != FULL_CHUNK_LEVEL || (self.is_copy() && self.generator.is_none()) {
                    empty.insert(pos);
                } else if self.generator.is_some() {
                    missing.push(pos);
                } else {
                    loaded.insert(pos, Arc::new(storage::flat_chunk(pos)));
                    fresh.insert(pos);
                }
                continue;
            };
            budget -= bytes.len();
            if let Some(chunk) = self.decode_column(pos, &bytes)? {
                loaded.insert(pos, Arc::new(chunk));
            }
        }
        let mut generated = Vec::new();
        // Share the bounded generator and pristine output with streaming
        // and simulation. Concurrent travelers often request the same exit.
        self.generate_missing_cached(&mut generated, &missing)?;
        for chunk in generated {
            fresh.insert(chunk.data.pos());
            loaded.insert(chunk.data.pos(), chunk.data);
        }
        Ok(empty)
    }
}

#[test]
fn portal_scan_reads_pinned_external_terrain_after_checkpoint() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let save = Save::open(dir.path())?;
    let pos = ChunkPos::new(33, 0);
    let x = pos.x * 16;
    let portal =
        crate::chunk::BlockState::new("minecraft:nether_portal").with_property("axis", "x");
    let mut chunk = storage::flat_chunk(pos);
    chunk
        .set_block(x, 65, 0, portal.clone())
        .map_err(io::Error::other)?;
    let mut fields = chunk.into_nbt();
    fields.insert("fixture:large", nbt::Tag::ByteArray(vec![42; 1024 * 1024]));
    storage::write_new_region(
        dir.path(),
        pos.into(),
        [RegionChunk {
            chunk: pos,
            timestamp: 1,
            compression: Compression::None,
            bytes: &nbt::write_file(&fields).map_err(io::Error::other)?,
        }],
    )?;
    let columns = [(pos, FULL_CHUNK_LEVEL)];
    let files = save.portal_files(&columns)?;
    save.write(&storage::flat_chunk(pos))?;
    assert!(!dir.path().join("c.33.0.mcc").exists());

    let mut loaded = HashMap::new();
    let mut fresh = HashSet::new();
    assert!(
        save.load_portal(files, &columns, &mut loaded, &mut fresh)?
            .is_empty()
    );
    assert_eq!(loaded[&pos].block(x, 65, 0), Some(&portal));
    assert!(fresh.is_empty());
    Ok(())
}

#[test]
fn cold_portal_and_streaming_upgrade_the_same_pinned_record_in_memory() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let save = Save::open(dir.path())?;
    let pos = ChunkPos::new(-1, 0);
    let mut fields = storage::flat_chunk(pos).into_nbt();
    fields.insert("DataVersion", nbt::Tag::Int(4903));
    fields.insert("fixture:preserved", nbt::Tag::Long(17));
    let bytes = nbt::write_file(&fields).map_err(io::Error::other)?;
    storage::write_new_region(
        dir.path(),
        pos.into(),
        [RegionChunk {
            chunk: pos,
            timestamp: 1,
            compression: Compression::Deflate,
            bytes: &bytes,
        }],
    )?;
    let columns = [(pos, FULL_CHUNK_LEVEL)];
    let mut loaded = HashMap::new();
    let mut fresh = HashSet::new();
    let empty = save.load_portal(
        save.portal_files(&columns)?,
        &columns,
        &mut loaded,
        &mut fresh,
    )?;
    assert!(empty.is_empty() && fresh.is_empty());
    let (streamed, missing) = save.read_columns(std::iter::once(pos), None)?;
    assert!(missing.is_empty());
    assert_eq!(loaded[&pos].data_version(), DATA_VERSION);
    assert_eq!(loaded[&pos].to_nbt(), streamed[0].data.to_nbt());
    assert_eq!(
        loaded[&pos].to_nbt().get("fixture:preserved"),
        Some(&nbt::Tag::Long(17))
    );
    assert_eq!(
        save.open_region(pos.into())?.unwrap().read(pos)?,
        Some(bytes)
    );
    Ok(())
}
