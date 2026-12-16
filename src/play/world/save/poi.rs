//! POI files are a derived index. Capture reservations at the same boundary
//! as the mob checkpoint. Rebuild only touched columns from *durable* terrain
//! after the chunk writer succeeds. No generation or I/O on a region thread.
use super::*;
use crate::auxiliary::{Auxiliary, PoiChunk, PoiType};
use crate::level::BuiltinDimension;
use std::collections::{BTreeMap, HashSet};

type Tickets = HashMap<[i32; 3], i32>;

#[derive(Default)]
pub(super) struct Index {
    state: Mutex<Pending>,
    writer: Mutex<()>,
}

#[derive(Default)]
struct Pending {
    known: HashSet<ChunkPos>,
    dirty: HashSet<ChunkPos>,
    tickets: Arc<Tickets>,
}

fn key([x, _, z]: [i32; 3]) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl Save {
    fn indexes_poi(&self) -> bool {
        self.generator().is_some()
            && !self.is_copy()
            && self.dimension() == BuiltinDimension::Overworld
    }

    pub(in crate::play::world) fn has_poi(&self, chunk: &ChunkData) -> bool {
        self.indexes_poi()
            && chunk.sections().iter().any(|section| {
                section.block_palette().is_some_and(|states| {
                    states
                        .iter()
                        .any(|state| PoiType::for_block(state).is_some())
                })
            })
    }

    /// A stored chunk may predate POI support, or a crash may have left its
    /// index a checkpoint behind. Reconcile when it is next brought into play.
    pub(in crate::play::world) fn track_poi(&self, chunk: &ChunkData, has_records: bool) {
        if !self.indexes_poi() {
            return;
        }
        let pos = chunk.pos();
        let possible = has_records || self.has_poi(chunk);
        let mut pending = self.poi.state.lock().unwrap();
        if possible {
            pending.known.insert(pos);
        }
        // Include edits that removed the last bed, job site, hive or portal.
        if possible || pending.known.contains(&pos) {
            pending.dirty.insert(pos);
        }
    }

    pub(in crate::play::world) fn record_tickets(&self, tickets: Tickets) {
        if !self.indexes_poi() {
            return;
        }
        let mut pending = self.poi.state.lock().unwrap();
        let old = std::mem::replace(&mut pending.tickets, Arc::new(tickets));
        let Pending { tickets, dirty, .. } = &mut *pending;
        for (&pos, value) in tickets.iter() {
            if old.get(&pos) != Some(value) {
                dirty.insert(key(pos));
            }
        }
        for &pos in old.keys() {
            if !tickets.contains_key(&pos) {
                dirty.insert(key(pos));
            }
        }
    }

    pub(in crate::play::world) fn flush_poi(&self) -> io::Result<()> {
        if !self.indexes_poi() {
            return Ok(());
        }
        let _writer = self.poi.writer.lock().unwrap();
        let (mut positions, tickets) = {
            let mut pending = self.poi.state.lock().unwrap();
            if pending.dirty.is_empty() {
                return Ok(());
            }
            (
                pending.dirty.drain().collect::<Vec<_>>(),
                pending.tickets.clone(),
            )
        };
        positions.sort_unstable_by_key(|p| (p.x >> 5, p.z >> 5, p.x, p.z));
        let result = self.write_poi(&positions, &tickets);
        if result.is_err() {
            self.poi.state.lock().unwrap().dirty.extend(positions);
        }
        result
    }

    fn write_poi(&self, positions: &[ChunkPos], tickets: &Tickets) -> io::Result<()> {
        self.check_writer()?;
        let profile = self.generator().expect("terrain save").preview_metadata();
        let mut store = Auxiliary::terrain_poi(
            self.root(),
            self.lock.as_deref().expect("terrain marker lock"),
            profile,
        )?;
        for batch in positions.chunks(32) {
            let (stored, _) = self.read_columns(batch.iter().copied(), None)?;
            for entry in stored.into_iter().filter(|p| p.editable && !p.generated) {
                let pos = entry.data.pos();
                let mut sites = BTreeMap::new();
                PoiType::visit(&entry.data, false, |p, kind, _| {
                    sites.insert(p, (kind, tickets.get(&p).copied().unwrap_or_default()));
                });
                let mut chunk = store.poi(pos)?.unwrap_or_else(|| PoiChunk::new(pos));
                if chunk.refresh_native(sites)? {
                    store.save_poi(&mut chunk)?;
                }
                if chunk.is_empty() {
                    let mut pending = self.poi.state.lock().unwrap();
                    if !pending.dirty.contains(&pos) {
                        pending.known.remove(&pos);
                    }
                }
            }
        }
        Ok(())
    }
}
