//! Share completed terrain across player movement, simulation, portal and
//! send loaders. The generator's own cache stops at carving. This one
//! covers decoration, structures and the final validated chunk snapshot.
use super::*;
use std::sync::OnceLock;

type Build = Arc<OnceLock<io::Result<Arc<ChunkData>>>>;

#[derive(Default)]
pub(super) struct Pristine(Mutex<VecDeque<(ChunkPos, Build)>>);

impl Pristine {
    // read_columns may hold region-file locks. Never wait for work here.
    pub(super) fn ready(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        let mut entries = self.0.lock().unwrap();
        let index = entries.iter().position(|(key, _)| *key == pos)?;
        let data = entries[index].1.get()?.as_ref().ok()?.clone();
        let entry = entries.remove(index).unwrap();
        entries.push_back(entry);
        Some(data)
    }

    fn claim(&self, pos: ChunkPos) -> Build {
        let mut entries = self.0.lock().unwrap();
        if let Some((_, build)) = entries.iter().find(|(key, _)| *key == pos) {
            return build.clone();
        }
        let build = Build::default();
        let mut retired = None;
        if entries.len() >= 192 {
            // Do not evict a build that just started on another loader.
            let Some(i) = entries.iter().position(|(_, b)| Arc::strong_count(b) == 1) else {
                return build;
            };
            retired = entries.remove(i);
        }
        entries.push_back((pos, build.clone()));
        drop(entries);
        drop(retired);
        build
    }

    pub(super) fn generate(
        &self,
        generator: &Generator,
        pos: ChunkPos,
    ) -> io::Result<Arc<ChunkData>> {
        let build = self.claim(pos);
        match build.get_or_init(|| {
            let mut chunk = generator.generate(pos)?;
            chunk
                .prepare_preview(generator.stage())
                .map_err(io::Error::other)?;
            Save::validate_dimension(&chunk, false, generator.dimension())?;
            Ok(Arc::new(chunk))
        }) {
            Ok(chunk) => Ok(chunk.clone()),
            Err(error) => {
                // A new request can retry a failed build. A late waiter
                // must not discard a replacement for the same coordinates.
                self.0
                    .lock()
                    .unwrap()
                    .retain(|(_, b)| !Arc::ptr_eq(b, &build));
                Err(io::Error::new(error.kind(), error.to_string()))
            }
        }
    }
}
