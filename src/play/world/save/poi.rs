//! POI files are a derived index. Capture reservations at the same boundary
//! as the mob checkpoint. Rebuild only touched columns from *durable* terrain
//! after the chunk writer succeeds. No generation or I/O on a region thread.
use super::*;
use crate::auxiliary::{Auxiliary, PoiChunk, PoiType};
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
        self.in_place_java() || self.generator().is_some() && !self.is_copy()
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

    pub(in crate::play::world) fn track_loaded_poi(&self, columns: &[Prepared]) -> io::Result<()> {
        if !self.indexes_poi() {
            return Ok(());
        }
        let stored = || {
            columns
                .iter()
                .filter(|entry| entry.editable && !entry.generated)
        };
        if let Some(mount) = &self.java {
            let layout = mount.layout(mount.id)?;
            let records =
                Auxiliary::inspect(&layout)?.poi_batch(stored().map(|entry| entry.data.pos()))?;
            for (entry, records) in stored().zip(records) {
                self.track_poi(&entry.data, records.is_some_and(|chunk| !chunk.is_empty()));
            }
        } else {
            for entry in stored() {
                self.track_poi(&entry.data, false);
            }
        }
        Ok(())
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
        let _terrain = self.terrain_write.lock().unwrap();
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
        let mut store = if let Some(mount) = &self.java {
            Auxiliary::mounted_poi(mount)?
        } else {
            Auxiliary::terrain_poi(
                self.root(),
                self.lock.as_deref().expect("terrain marker lock"),
                self.generator().expect("terrain save").preview_metadata(),
                self.dimension(),
            )?
        };
        for batch in positions.chunks(32) {
            let (stored, _) = self.read_columns(batch.iter().copied(), None)?;
            for entry in stored.into_iter().filter(|p| p.editable && !p.generated) {
                let pos = entry.data.pos();
                let mut sites = BTreeMap::new();
                PoiType::visit(&entry.data, false, |p, kind, _| {
                    sites.insert(p, kind);
                });
                let mut chunk = store.poi(pos)?.unwrap_or_else(|| PoiChunk::new(pos));
                let changed = if self.in_place_java() {
                    chunk.refresh_mounted(sites, self.dimension().section_range())?
                } else {
                    let sites = sites
                        .into_iter()
                        .map(|(pos, kind)| {
                            (pos, (kind, tickets.get(&pos).copied().unwrap_or_default()))
                        })
                        .collect();
                    chunk.refresh_native(sites)?
                };
                if changed {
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

#[cfg(all(test, target_os = "linux"))]
#[test]
fn mounted_poi_checkpoint_reconciles_each_dimension_and_retries_failed_publication()
-> io::Result<()> {
    use crate::level::{BuiltinDimension, MountedJava};
    use crate::nbt::Tag;

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("world");
    fs::create_dir(&root)?;
    crate::play::world::tests::java_world(&root);
    // Exercise split Paper Nether and legacy vanilla End layouts as well
    // as the namespaced Overworld created by the fixture.
    let nether = root.with_file_name("world_nether").join("DIM-1");
    fs::create_dir_all(&nether)?;
    fs::create_dir(root.join("DIM1"))?;
    let primary = MountedJava::primary(&root)?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let key = ChunkPos::new(0, 0);
    let occupied = [1, 64, 1];
    let stale = [2, 64, 1];
    let added = [3, 64, 1];
    let foreign = [4, 64, 1];
    let replaced = [5, 64, 1];
    let portal = || BlockState::new("minecraft:nether_portal").with_property("axis", "x");

    for id in [
        BuiltinDimension::Overworld,
        BuiltinDimension::Nether,
        BuiltinDimension::End,
    ] {
        let mount = if id == BuiltinDimension::Overworld {
            primary.clone()
        } else {
            primary.dimension(id)?.unwrap()
        };
        let layout = mount.layout(id)?;
        fs::create_dir_all(layout.region_dir())?;
        let mut terrain = ChunkData::new_flat(
            key,
            id.min_section(),
            id.sections(),
            &[],
            "minecraft:plains",
        )
        .map_err(io::Error::other)?;
        for (pos, block) in [
            (occupied, BlockState::new("minecraft:composter")),
            (added, portal()),
            (replaced, portal()),
        ] {
            let [x, y, z] = pos;
            terrain
                .set_block(x, y, z, block)
                .map_err(io::Error::other)?;
        }
        storage::write_new_chunks(
            &layout.region_dir(),
            key.into(),
            &[terrain],
            Compression::Gzip,
            1,
        )?;

        let mut poi = PoiChunk::new(key);
        poi.insert(occupied, "minecraft:farmer")?;
        poi.acquire_ticket(occupied)?;
        poi.insert(stale, "minecraft:nether_portal")?;
        poi.insert(foreign, "minecraft:lodestone")?;
        poi.insert(replaced, "minecraft:farmer")?;
        poi.acquire_ticket(replaced)?;
        poi.set_valid(4, false)?;
        let mut fields = poi.into_nbt();
        let Some(Tag::Compound(sections)) = fields.get_mut("Sections") else {
            unreachable!()
        };
        let Some(Tag::Compound(section)) = sections.get_mut("4") else {
            unreachable!()
        };
        let Some(Tag::List(records)) = section.get_mut("Records") else {
            unreachable!()
        };
        let Tag::Compound(record) = &mut records[2] else {
            unreachable!()
        };
        record.insert("type", Tag::String("example:custom_site".into()));
        record.insert("free_tickets", Tag::Int(3));
        record.insert("extension", Tag::String("preserve me".into()));
        let foreign_nbt = Tag::Compound(record.clone());
        let mut store = Auxiliary::mounted_poi(&mount)?;
        store.save_poi(&mut PoiChunk::from_nbt(key, fields)?)?;

        let (world, executor) = World::open_java(mount.clone(), &PlaySettings::default())?;
        assert!(world.save.generator().is_none());
        world.install_ground(
            &mount.path,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let (view, _) = world.watch(key)?;
        world.save_ground_and_chunks(crate::play::PearlSave::All)?;

        let found = store.poi(key)?.unwrap();
        assert_eq!(found.record(occupied).unwrap().free_tickets, 0);
        assert!(found.record(stale).is_none());
        assert_eq!(found.record(added).unwrap().id, "minecraft:nether_portal");
        assert_eq!(
            found.record(replaced).unwrap().id,
            "minecraft:nether_portal"
        );
        assert_eq!(found.record(foreign).unwrap().free_tickets, 3);
        assert!(found.sections()[&4].valid);
        let Some(Tag::Compound(sections)) = found.as_nbt().get("Sections") else {
            unreachable!()
        };
        let Some(Tag::Compound(section)) = sections.get("4") else {
            unreachable!()
        };
        let Some(Tag::List(records)) = section.get("Records") else {
            unreachable!()
        };
        assert!(records.contains(&foreign_nbt));

        assert!(world.set_block(&view, added, BlockState::new("minecraft:air"))?);
        let region = layout.poi_dir().join(RegionPos::from(key).name());
        let backup = layout.poi_dir().join("backup");
        fs::rename(&region, &backup)?;
        fs::create_dir(&region)?;
        assert!(
            world
                .save_ground_and_chunks(crate::play::PearlSave::All)
                .is_err()
        );
        fs::remove_dir(&region)?;
        fs::rename(&backup, &region)?;
        assert!(store.poi(key)?.unwrap().record(added).is_some());
        world.save_ground_and_chunks(crate::play::PearlSave::All)?;
        let found = store.poi(key)?.unwrap();
        assert!(found.record(added).is_none());
        assert_eq!(found.record(occupied).unwrap().free_tickets, 0);
        assert_eq!(found.record(foreign).unwrap().free_tickets, 3);
        executor.shutdown().unwrap();
    }
    assert!(!root.join("poi").exists());
    assert!(!nether.parent().unwrap().join("poi").exists());
    Ok(())
}
