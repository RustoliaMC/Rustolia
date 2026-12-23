use super::*;
use crate::nbt::{Compound, Tag};
use std::collections::BTreeSet;

impl WorldAccess {
    pub fn plugin_structure_starts(
        &self,
        pos: ChunkPos,
        filter: Option<&str>,
    ) -> Result<Vec<Compound>, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !self.live.owns(pos) || self.live.in_shutdown_region() {
            return Err(WrongOwner);
        }
        let world = self.world.upgrade().ok_or(Unavailable)?;
        let _arrival = world.mount.arrive().ok_or(Unavailable)?;
        let column = |pos| -> Result<Option<Arc<ChunkData>>, PluginBlockError> {
            match world.resident_column(pos) {
                Some(chunk) => Ok(Some(chunk)),
                None => world.save.read_disk_chunk(pos).map(|chunk| chunk.map(Arc::new)).map_err(|_| Unavailable),
            }
        };
        let Some(chunk) = column(pos)? else {
            return Ok(Vec::new());
        };
        let mut starts = Vec::new();
        let Some(Tag::Compound(entries)) = chunk.structure_records().and_then(|records| records.get("References")) else {
            return Ok(starts);
        };
        let mut columns = HashMap::from([(pos, Some(chunk.clone()))]);
        for (key, entry) in entries.iter() {
            let name = key.to_string_lossy();
            if filter.is_some_and(|filter| filter != name) {
                continue;
            }
            let Tag::LongArray(refs) = entry else { continue };
            for start in refs.iter().copied().collect::<BTreeSet<_>>() {
                let start = ChunkPos::from_packed(start);
                if pos.x.abs_diff(start.x) > 8 || pos.z.abs_diff(start.z) > 8 {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(entry) = columns.entry(start) {
                    entry.insert(column(start)?);
                }
                if let Some(record) = columns[&start].as_ref().and_then(|chunk| structure_start(chunk, &name)) {
                    starts.push(record);
                }
            }
        }
        Ok(starts)
    }

    pub fn plugin_generation_properties(&self) -> io::Result<(bool, bool, Vec<String>)> {
        let world = self.world.upgrade().ok_or_else(|| invalid("world is unavailable"))?;
        let pack_root = World::datapack_root(&world.save);
        let copied = world.save.root().join("world");
        let metadata_root = if world.staged_copy() { &copied } else { pack_root };
        let metadata = crate::level::LevelSave::inspect(metadata_root).ok().map(|save| save.metadata);
        let options = if let Some(mount) = &world.save.java {
            mount.generation_options(&mount.layout(world.dimension())?, &mount.metadata()?)?
                .map(|options| (options.structures, options.bonus_chest))
        } else if world.staged_copy() {
            let options = world.save.copied_worldgen_settings()?;
            Some((options.generate_structures, options.bonus_chest))
        } else {
            let dimension = crate::level::Dimension {
                id: world.dimension().id().into(),
                path: world.save.root().into(),
            };
            dimension.world_gen_settings()?.map(|settings| (settings.generate_structures, settings.bonus_chest))
        };
        let (structures, bonus_chest) = options.unwrap_or_else(|| {
            (world.save.generator().is_some_and(|generator| generator.generates_structures()), false)
        });
        let mut flags = BTreeSet::from(["minecraft:vanilla".to_owned()]);
        if let Some(Tag::List(enabled)) = metadata.as_ref().and_then(|metadata| metadata.fields().get("enabled_features")) {
            flags.extend(enabled.iter().filter_map(|tag| match tag {
                Tag::String(key) => Some(key.to_string_lossy()),
                _ => None,
            }));
        }
        let selected = world.primary_datapacks.get().unwrap_or(&world.datapacks)
            .read().unwrap().selection.enabled.clone();
        for feature in ["redstone_experiments", "minecart_improvements", "trade_rebalance"] {
            let key = format!("minecraft:{feature}");
            if selected.iter().any(|pack| pack == feature ||
                circuit::features::requested_by_pack(pack_root, pack, |id| id == key) == Some(true))
            {
                flags.insert(key);
            }
        }
        Ok((structures, bonus_chest, flags.into_iter().collect()))
    }

    pub fn plugin_source_biomes(&self, sample: Option<[i32; 3]>) -> Option<Vec<String>> {
        let world = self.world.upgrade()?;
        let generator = if world.staged_copy() {
            Some(world.save.copy_terrain().ok()?)
        } else {
            world.save.generator()
        };
        let Some(generator) = generator else {
            let biome = match world.dimension() {
                crate::level::BuiltinDimension::Overworld => "minecraft:plains",
                crate::level::BuiltinDimension::Nether => "minecraft:nether_wastes",
                crate::level::BuiltinDimension::End => "minecraft:the_end",
            };
            return Some(vec![biome.to_owned()]);
        };
        if let Some([x, y, z]) = sample {
            return Some(vec![generator.source_biome([x, y, z])?.to_owned()]);
        }
        Some(generator.source_biomes())
    }
}

fn structure_start(chunk: &ChunkData, name: &str) -> Option<Compound> {
    let boxes = chunk.structure_start_boxes(name)?;
    if boxes.is_empty() {
        return None;
    }
    let Tag::Compound(starts) = chunk.structure_records()?.get("starts")? else { return None };
    let Tag::Compound(start) = starts.get(name)? else { return None };
    let mut copy: Compound = [
        ("id", Tag::String(name.into())),
        ("pieces", Tag::List(boxes.into_iter().map(|bounds| Tag::IntArray(bounds.to_vec())).collect())),
    ].into_iter().collect();
    if let Some(data) = start.get("StructureBukkitValues") {
        copy.insert("StructureBukkitValues", data.clone());
    }
    Some(copy)
}


#[test]
fn structure_query_resolves_filtered_references_to_saved_starts() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();
    let queried = ChunkPos::new(0, 0);
    let start = ChunkPos::new(1, 0);
    let name = "minecraft:monument";
    let boxes = vec![11, 48, -2, 28, 63, 14];
    let piece = [("BB", Tag::IntArray(boxes.clone()))].into_iter().collect();
    let record = [
        ("id", Tag::String(name.into())),
        ("ChunkX", Tag::Int(start.x)),
        ("ChunkZ", Tag::Int(start.z)),
        ("Children", Tag::List(vec![Tag::Compound(piece)])),
    ].into_iter().collect();
    let references = [(name, Tag::LongArray(vec![start.packed(), start.packed()]))].into_iter().collect();
    let starts = [(name, Tag::Compound(record))].into_iter().collect();
    for (pos, field, data) in [(queried, "References", references), (start, "starts", starts)] {
        let mut chunk = ChunkData::new_flat(pos, -4, 24, &[], "minecraft:plains").map_err(io::Error::other)?.to_nbt();
        chunk.insert("structures", Tag::Compound([(field, Tag::Compound(data))].into_iter().collect()));
        world.save.write(&ChunkData::from_nbt(chunk).map_err(io::Error::other)?)?;
    }
    let access = world.access();
    assert_eq!(access.plugin_structure_starts(queried, None), Err(PluginBlockError::WrongOwner));
    let (view, _) = world.watch(queried)?;
    let (send, receive) = mpsc::channel();
    world.live.queue_task(queried, crate::queue::QueueKind::Chunk, crate::queue::Priority::Higher, move || {
        let results = (
            access.plugin_structure_starts(queried, Some(name)),
            access.plugin_structure_starts(queried, Some("minecraft:stronghold")),
        );
        let _ = send.send(results);
    }).map_err(io::Error::other)?;
    let (found, filtered) = receive.recv_timeout(Duration::from_secs(5)).map_err(io::Error::other)?;
    let found = found.map_err(|error| io::Error::other(format!("{error:?}")))?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].get("pieces"), Some(&Tag::List(vec![Tag::IntArray(boxes)])));
    assert!(filtered.unwrap().is_empty());
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
