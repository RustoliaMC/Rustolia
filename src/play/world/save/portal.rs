//! Search reads immutable region files, never empty view placeholders or
//! external streams. An absent record cannot contain a saved portal.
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
        self.journal.check()?;
        self.check_dimension()?;
        let mut files = HashMap::new();
        for &(pos, _) in columns {
            let region = RegionPos::from(pos);
            if let std::collections::hash_map::Entry::Vacant(slot) =
                files.entry((region.x, region.z))
            {
                slot.insert(self.open_region(region)?);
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
                Some(file) if file.entry(pos)?.is_some_and(|entry| entry.external) => continue,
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
            let nbt =
                nbt::read_file(&bytes, nbt::Limits::uncompressed()).map_err(io::Error::other)?;
            let mut chunk = ChunkData::from_nbt(nbt).map_err(io::Error::other)?;
            if chunk.pos() != pos {
                return Err(invalid("chunk coordinates disagree with the region index"));
            }
            if self.is_copy() && *chunk.status() != "minecraft:full" {
                continue;
            }
            if let Some(generator) = self.preview_generator() {
                chunk
                    .prepare_preview(generator.stage())
                    .map_err(io::Error::other)?;
            }
            Self::validate_dimension(&chunk, self.is_copy(), self.dimension())?;
            loaded.insert(pos, Arc::new(chunk));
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
