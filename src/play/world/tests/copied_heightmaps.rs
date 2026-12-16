use super::*;
use crate::chunk::StorageGrid;
use crate::chunk_wire::{Lighting, encode_chunk_with};
use crate::level::{SessionLock, copy_world, dimension_path};
use crate::nbt::{self, Tag};
use crate::player_data::Item;
use crate::storage::{Compression, RegionChunk, RegionFile, RegionPos, replace_inline};
use crate::worldgen_core::heightmap::{Heightmap, LIVE_TYPES, Opacity};

const COLUMN: ChunkPos = ChunkPos::new(-1, 0);
const BARREL: [i32; 3] = [-8, 64, 8];
fn maps(chunk: &ChunkData) -> [Vec<i64>; 4] {
    LIVE_TYPES.map(|kind| chunk.stored_heightmap(kind.name()).unwrap().to_vec())
}

fn primed(chunk: &ChunkData, registry: &RegistrySnapshot) -> [Vec<i64>; 4] {
    LIVE_TYPES.map(|kind| {
        let mut map = Heightmap::new(kind, -64, 384);
        map.prime(304, |kind, [x, y, z]| {
            chunk
                .block((COLUMN.x << 4) + x, y, z)
                .is_some_and(|state| Opacity::from_block(state, registry).matches(kind))
        });
        map.raw_data().iter().map(|&word| word as i64).collect()
    })
}

fn assert_packet(chunk: &ChunkData, registry: &RegistrySnapshot) {
    let payload = encode_chunk_with(chunk, registry, 24, Lighting::Stored).unwrap();
    // Compare the real packet's heightmap header and longs against the
    // encoder's independent section-based fallback.
    let mut fields = chunk.to_nbt();
    fields.remove("Heightmaps");
    let uncached = ChunkData::from_nbt(fields).unwrap();
    let expected = encode_chunk_with(&uncached, registry, 24, Lighting::Stored).unwrap();
    let start = 8; // Fixed-width chunk coordinates.
    let map_size = 2 + 37 * 8; // Type and length VarInts, then packed longs.
    assert_eq!(payload[start], 3);
    for (index, id) in [1, 4, 5].into_iter().enumerate() {
        let at = start + 1 + index * map_size;
        assert_eq!(payload[at], id);
        assert_eq!(payload[at + 1], 37);
        assert!(
            payload[at..at + map_size] == expected[at..at + map_size],
            "heightmap {id}"
        );
    }
}

fn read_files(root: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn visit(
        root: &std::path::Path,
        dir: &std::path::Path,
        result: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>,
    ) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                visit(root, &path, result);
            } else {
                result.insert(
                    path.strip_prefix(root).unwrap().into(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut result = std::collections::BTreeMap::new();
    visit(root, root, &mut result);
    result
}

#[test]
fn copied_heightmaps_and_container_survive_checkpoint_and_clean_reopen() -> io::Result<()> {
    let grid = StorageGrid::barrel(3)?;
    let registry = Arc::new(crate::registry::heightmap_registry());
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let original = java_world(source.path());
    let root = target.path().join("copy");
    let mut chunk = ChunkData::new_flat(COLUMN, -4, 24, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(
            BARREL[0],
            BARREL[1],
            BARREL[2],
            BlockState::new("minecraft:barrel"),
        )
        .unwrap();
    chunk
        .set_block(-16, -33, 15, BlockState::new("minecraft:stone"))
        .unwrap();
    let mut slots = vec![None; grid.capacity()];
    slots[0] = Some(Item::new("stone", 2)?);
    grid.write(&mut chunk, BARREL, &slots, &registry)?;
    let seed_maps = primed(&chunk, &registry);
    let mut fields = chunk.into_nbt();
    let Some(Tag::List(sections)) = fields.get_mut("sections") else {
        panic!("missing fixture sections");
    };
    // Omit the empty sections above the barrel, including Y=12 and Y=13.
    sections.truncate(9);
    fields.insert(
        "Heightmaps",
        Tag::Compound(
            LIVE_TYPES
                .into_iter()
                .zip(seed_maps.clone())
                .map(|(kind, words)| (kind.name(), Tag::LongArray(words)))
                .collect(),
        ),
    );
    replace_inline(
        &original,
        RegionChunk {
            chunk: COLUMN,
            bytes: &nbt::write_file(&fields).unwrap(),
            compression: Compression::Gzip,
            timestamp: 1,
        },
    )?;
    let source_before = read_files(source.path());
    let copy = copy_world(source.path(), &root)?;
    let open = || {
        let (mut world, executor) = World::open(&root, TickRate::new(100.).unwrap())?;
        world.registry = Some(registry.clone());
        Ok::<_, io::Error>((world, executor))
    };
    let (world, executor) = open()?;
    let (view, _) = world.watch(COLUMN)?;
    let initial = view.chunk(COLUMN).unwrap();
    assert!(initial.section(12).is_none());
    assert_eq!(maps(&initial), seed_maps);

    for (y, block) in [
        (80, "minecraft:water"),
        (193, "minecraft:oak_leaves"),
        (209, "minecraft:stone"),
        (209, "minecraft:air"),
        (193, "minecraft:air"),
        (193, "minecraft:oak_leaves"),
    ] {
        let at = [-16, y, 15];
        assert!(world.set_block(&view, at, BlockState::new(block))?);
        let publication = view.chunk(COLUMN).unwrap();
        assert_eq!(*publication.block(at[0], y, at[2]).unwrap().name(), block);
        assert_eq!(maps(&publication), primed(&publication, &registry));
    }

    let missing = [0, 80, 15];
    assert!(!world.set_block(&view, missing, BlockState::new("minecraft:stone"))?);
    let snapshot = world.storage_snapshot(&view, BARREL)?.unwrap();
    slots[0] = Some(Item::new("stone", 17)?);
    slots[26] = Some(Item::new("stone", 1)?);
    assert!(
        world
            .write_container(&view, BARREL, snapshot, slots.clone(), false)?
            .is_some()
    );
    let copied_region = dimension_path(&copy, "minecraft:overworld")?.join("region");
    let read_copy = || {
        RegionFile::open(&copied_region, RegionPos::from(COLUMN))?
            .read_chunk(COLUMN)?
            .ok_or_else(|| io::Error::other("missing copied fixture chunk"))
    };
    let at = [-16, 112, 15];
    assert!(read_copy()?.block(at[0], at[1], at[2]).is_none());
    let dirty = world.dirty.clone();
    world.call(COLUMN, move |chunks| {
        let _publication = dirty.publication();
        let loaded = chunks.get_mut(&COLUMN).unwrap();
        let old = Arc::make_mut(&mut loaded.chunk.write().unwrap())
            .set_block(at[0], at[1], at[2], BlockState::new("minecraft:stone"))
            .unwrap();
        assert_eq!(*old.name(), "minecraft:air");
        dirty.mark(COLUMN, loaded);
    })?;
    let published = view.chunk(COLUMN).unwrap();
    let expected = maps(&published);
    assert_eq!(expected, primed(&published, &registry));
    assert_packet(&published, &registry);
    world.save_chunks()?;
    drop(view);
    executor.shutdown().unwrap();
    drop(world);
    assert!(!SessionLock::is_locked(&copy)?);

    let disk = read_copy()?;
    assert_eq!(maps(&disk), expected);
    assert!(!copied_region.join("r.0.0.mca").exists());
    let (world, executor) = open()?;
    let (view, _) = world.watch(COLUMN)?;
    let reopened = view.chunk(COLUMN).unwrap();
    for (y, block) in [
        (-33, "minecraft:stone"),
        (80, "minecraft:water"),
        (112, "minecraft:stone"),
        (193, "minecraft:oak_leaves"),
        (209, "minecraft:air"),
    ] {
        assert_eq!(*reopened.block(-16, y, 15).unwrap().name(), block);
    }
    assert_eq!(maps(&reopened), expected);
    assert_eq!(grid.read(&reopened, BARREL, &registry)?, slots);
    assert_packet(&reopened, &registry);
    drop(view);
    executor.shutdown().unwrap();
    drop(world);
    assert_eq!(read_files(source.path()), source_before);
    Ok(())
}
