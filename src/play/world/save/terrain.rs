//! Share completed terrain across player movement, simulation, portal and
//! send loaders. The generator's own cache stops at carving. This one
//! covers decoration, structures and the final validated chunk snapshot.
use super::*;
use std::sync::OnceLock;

type Build = Arc<OnceLock<io::Result<Arc<ChunkData>>>>;

#[derive(Default)]
struct Cache {
    ready: Lru<ChunkPos, Arc<ChunkData>>,
    building: HashMap<ChunkPos, Build>,
}

#[derive(Default)]
pub(super) struct LoadCache {
    pristine: Mutex<Cache>,
    pub(super) readers: RegionReaders,
}

impl LoadCache {
    // read_columns may hold region-file locks. Never wait for work here.
    pub(super) fn ready(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        self.pristine.lock().unwrap().ready.get(pos).cloned()
    }

    pub(super) fn generate(
        &self,
        generator: &Generator,
        pos: ChunkPos,
    ) -> io::Result<Arc<ChunkData>> {
        let build = {
            let mut cache = self.pristine.lock().unwrap();
            if let Some(chunk) = cache.ready.get(pos) {
                return Ok(chunk.clone());
            }
            cache.building.entry(pos).or_default().clone()
        };
        let result = build.get_or_init(|| {
            let mut chunk = generator.generate(pos)?;
            chunk
                .prepare_preview(generator.stage())
                .map_err(io::Error::other)?;
            Save::validate_dimension(&chunk, false, generator.dimension())?;
            Ok(Arc::new(chunk))
        });
        let mut cache = self.pristine.lock().unwrap();
        // A late waiter must not remove or reinsert a replacement build.
        if cache
            .building
            .get(&pos)
            .is_some_and(|current| Arc::ptr_eq(current, &build))
        {
            cache.building.remove(&pos);
            if let Ok(chunk) = result {
                cache.ready.insert(pos, chunk.clone(), 1024);
            }
        }
        result
            .as_ref()
            .cloned()
            .map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }
}
