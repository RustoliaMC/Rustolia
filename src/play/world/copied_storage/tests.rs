use super::*;
use crate::chunk::ChestPair;
use crate::level::{SessionLock, copy_world, dimension_path};
use crate::nbt::{self, Compound, Tag};
use crate::player_data::Item;
use crate::registry::VANILLA_SNAPSHOT;
use crate::storage::{self, Compression, RegionChunk, RegionFile, RegionPos};
use std::fs;
use std::path::PathBuf;

mod lectern;
mod machines;

const WEST: ChunkPos = ChunkPos::new(-1, 0);
const EAST: ChunkPos = ChunkPos::new(0, 0);
const SINGLE: [i32; 3] = [-8, 64, 8];
const BARREL: [i32; 3] = [-6, 64, 8];
const LEFT: [i32; 3] = [-1, 64, 8];
const RIGHT: [i32; 3] = [0, 64, 8];

fn registry() -> Arc<RegistrySnapshot> {
    static REGISTRY: std::sync::OnceLock<Arc<RegistrySnapshot>> = std::sync::OnceLock::new();
    REGISTRY
        .get_or_init(|| Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()))
        .clone()
}

fn sample(pos: ChunkPos) -> ChunkData {
    let mut chunk = storage::flat_chunk(pos);
    for at in [SINGLE, BARREL, LEFT, RIGHT] {
        let [x, y, z] = at;
        if x >> 4 != pos.x {
            continue;
        }
        let state = match at {
            BARREL => BlockState::new("minecraft:barrel"),
            SINGLE => BlockState::new("minecraft:chest"),
            _ => BlockState::new("minecraft:chest")
                .with_property("facing", "north")
                .with_property("type", if at == LEFT { "left" } else { "right" })
                .with_property("waterlogged", "false"),
        };
        let grid = StorageGrid::for_block(&state, 6).unwrap();
        chunk.set_block(x, y, z, state).unwrap();
        let mut items = vec![None; grid.capacity()];
        items[0] = Some(Item::new("stone", 42).unwrap());
        let mut tool = Item::new("diamond_pickaxe", 1).unwrap();
        tool.set_damage(131).unwrap();
        *items.last_mut().unwrap() = Some(tool);
        grid.write(&mut chunk, at, &items, &registry()).unwrap();
    }
    ChunkData::from_nbt(with_fixture_fields(chunk)).unwrap()
}

fn with_fixture_fields(chunk: ChunkData) -> Compound {
    let mut fields = chunk.into_nbt();
    fields.insert("fixture:custom", Tag::ByteArray(vec![19; 37]));
    fields.insert(
        "Heightmaps",
        Tag::Compound(
            [("WORLD_SURFACE", Tag::LongArray(vec![0; 37]))]
                .into_iter()
                .collect(),
        ),
    );
    let Some(Tag::List(sections)) = fields.get_mut("sections") else {
        panic!()
    };
    let Tag::Compound(section) = &mut sections[8] else {
        panic!()
    };
    section.insert("SkyLight", Tag::ByteArray(vec![0xff; 2048]));
    section.insert("fixture:section", Tag::Long(1234));
    fields
}

fn entity(fields: &mut Compound, [x, _, _]: [i32; 3]) -> &mut Compound {
    let Some(Tag::List(entities)) = fields.get_mut("block_entities") else {
        panic!()
    };
    entities
        .iter_mut()
        .find_map(|tag| match tag {
            Tag::Compound(entity) if entity.get("x") == Some(&Tag::Int(x)) => Some(entity),
            _ => None,
        })
        .unwrap()
}

fn pair(view: &View) -> ChestPair {
    ChestPair::from_half(RIGHT, &view.block(RIGHT).unwrap()).unwrap()
}

fn region_bytes(path: &Path) -> [Vec<u8>; 2] {
    [WEST, EAST].map(|pos| fs::read(path.join(RegionPos::from(pos).name())).unwrap())
}

fn read(path: &Path, pos: ChunkPos) -> ChunkData {
    RegionFile::open(path, pos.into())
        .unwrap()
        .read_chunk(pos)
        .unwrap()
        .unwrap()
}

fn write(path: &Path, pos: ChunkPos, fields: &Compound) {
    storage::replace_inline(
        path,
        RegionChunk {
            chunk: pos,
            bytes: &nbt::write_file(fields).unwrap(),
            compression: Compression::None,
            timestamp: 1,
        },
    )
    .unwrap();
}

fn canvas(path: &Path, mode: &str) {
    let output = std::process::Command::new("./gradlew")
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/storage/copied.gradle",
            ":canvas-server:rustoliaCopiedStorage",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .arg(format!("-PrustoliaMode={mode}"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

struct Fixture {
    _source: tempfile::TempDir,
    _target: tempfile::TempDir,
    original: PathBuf,
    directory: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new(setup: impl FnOnce(&Path)) -> Self {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let original = super::super::tests::java_world(source.path());
        for pos in [WEST, EAST] {
            write(&original, pos, &sample(pos).into_nbt());
        }
        setup(&original);
        let root = target.path().join("copy");
        let world = copy_world(source.path(), &root).unwrap();
        let directory = dimension_path(&world, "minecraft:overworld")
            .unwrap()
            .join("region");
        Self {
            _source: source,
            _target: target,
            original,
            directory,
            root,
        }
    }

    fn open(&self) -> (World, Executor, View) {
        let (mut world, executor) = World::open(&self.root, TickRate::new(100.).unwrap()).unwrap();
        assert!(SessionLock::is_locked(self.root.join("world")).unwrap());
        world.registry = Some(registry());
        world.barrel_rows = 6;
        let (view, _) = world.watch(WEST).unwrap();
        (world, executor, view)
    }
}

#[test]
#[ignore = "requires compiled Canvas and the vanilla registry snapshot"]
fn canvas_reads_copied_chest_barrel_and_double_inventory_edits() {
    let fixture = Fixture::new(|dir| canvas(dir, "seed"));
    let source = region_bytes(&fixture.original);
    let (world, executor, view) = fixture.open();
    let (peer, _) = world.watch(EAST).unwrap();
    let single = world.storage_snapshot(&view, SINGLE).unwrap().unwrap();
    let grid = StorageGrid::SINGLE_CHEST;
    assert_eq!(
        grid.menu_name(&single, SINGLE).unwrap().as_deref(),
        Some("Crate -8 雪")
    );
    assert!(
        !world
            .set_block(&view, SINGLE, BlockState::new("minecraft:air"))
            .unwrap()
    );
    let mut items = grid.read(&single, SINGLE, &registry()).unwrap();
    items[0] = Some(Item::new("stone", 7).unwrap());
    world
        .write_container(&view, SINGLE, single.clone(), items.clone(), false)
        .unwrap()
        .unwrap();
    assert!(
        world
            .write_container(&peer, SINGLE, single, vec![None; 27], false)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        grid.read(&peer.chunk(WEST).unwrap(), SINGLE, &registry())
            .unwrap(),
        items
    );

    let barrel = StorageGrid::barrel(6).unwrap();
    let snapshot = world.storage_snapshot(&view, BARREL).unwrap().unwrap();
    let before = snapshot.to_nbt();
    let mut items = barrel.read(&snapshot, BARREL, &registry()).unwrap();
    assert_eq!(items[53].as_ref().unwrap().damage(), 131);
    let viewer = world.open_barrel(&view, BARREL).unwrap().unwrap();
    assert_eq!(
        *peer.block(BARREL).unwrap().property("open").unwrap(),
        "true"
    );
    assert_eq!(view.chunk(WEST).unwrap().to_nbt(), before);
    items[0] = Some(Item::new("stone", 9).unwrap());
    world
        .write_container(&view, BARREL, snapshot, items, false)
        .unwrap()
        .unwrap();
    let disk = read(&fixture.directory, WEST).into_nbt();
    for name in ["sections", "Heightmaps", "fixture:custom"] {
        assert_eq!(disk.get(name), before.get(name));
    }
    assert_eq!(view.chunk(WEST).unwrap().to_nbt(), disk);
    let chest = world.double_chest(&view, pair(&view)).unwrap().unwrap();
    assert_eq!(chest.menu_name().unwrap().as_deref(), Some("Crate 0 雪"));
    let mut slots = chest.slots(&registry()).unwrap();
    slots[0] = Some(Item::new("stone", 11).unwrap());
    slots[27] = Some(Item::new("stone", 13).unwrap());
    world
        .write_double_chest(&view, &chest, slots.clone())
        .unwrap()
        .unwrap();
    assert!(
        world
            .write_double_chest(&peer, &chest, vec![None; 54])
            .unwrap()
            .is_none()
    );
    world.release_barrel(&view, viewer, WEST).unwrap();
    assert_eq!(
        *peer.block(BARREL).unwrap().property("open").unwrap(),
        "false"
    );
    drop((view, peer));
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);
    assert_eq!(region_bytes(&fixture.original), source);
    let (world, executor, view) = fixture.open();
    assert_eq!(
        world
            .double_chest(&view, pair(&view))
            .unwrap()
            .unwrap()
            .slots(&registry())
            .unwrap(),
        slots
    );
    drop(view);
    executor.shutdown().unwrap();
    drop(world);
    canvas(&fixture.directory, "verify");
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn in_place_java_container_write_preserves_foreign_nbt() {
    let source = tempfile::tempdir().unwrap();
    let region = super::super::tests::java_world(source.path());
    let mut fields = sample(WEST).into_nbt();
    let foreign_chunk = Tag::ByteArray(vec![19, 26, 3]);
    let foreign_block_entity = Tag::Long(1234);
    fields.insert("foreign_chunk", foreign_chunk.clone());
    entity(&mut fields, SINGLE).insert("foreign_block_entity", foreign_block_entity.clone());
    write(&region, WEST, &fields);

    let mount = crate::level::MountedJava::primary(source.path()).unwrap();
    let (mut world, executor) = World::open_java(mount, &PlaySettings::default()).unwrap();
    assert!(world.in_place_java());
    let registry = registry();
    world.registry = Some(registry.clone());
    let (view, _) = world.watch(WEST).unwrap();
    let snapshot = world.storage_snapshot(&view, SINGLE).unwrap().unwrap();
    let grid = StorageGrid::SINGLE_CHEST;
    let mut items = grid.read(&snapshot, SINGLE, &registry).unwrap();
    items[0] = Some(Item::new("stone", 7).unwrap());
    let (updated, _) = world
        .write_container(&view, SINGLE, snapshot, items.clone(), false)
        .unwrap()
        .unwrap();
    assert_eq!(grid.read(&updated, SINGLE, &registry).unwrap(), items);
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    let saved = read(&region, WEST);
    assert_eq!(grid.read(&saved, SINGLE, &registry).unwrap(), items);
    let mut saved = saved.into_nbt();
    assert_eq!(saved.get("foreign_chunk"), Some(&foreign_chunk));
    assert_eq!(
        entity(&mut saved, SINGLE).get("foreign_block_entity"),
        Some(&foreign_block_entity)
    );
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn rejected_copied_inventory_never_becomes_an_empty_writable_menu() {
    for case in 0..8 {
        let fixture = Fixture::new(|dir| {
            let mut fields = read(dir, WEST).into_nbt();
            for at in [SINGLE, BARREL, LEFT] {
                let target = entity(&mut fields, at);
                match case {
                    0 => {
                        target.insert("lock", Tag::Compound(Compound::new()));
                    }
                    1 => {
                        target.insert(
                            "LootTable",
                            Tag::String("minecraft:chests/buried_treasure".into()),
                        );
                        target.insert("LootTableSeed", Tag::Long(100));
                    }
                    2 => {
                        target.insert("Paper.LootableData", Tag::Compound(Compound::new()));
                    }
                    3 => {
                        target.insert(
                            "CustomName",
                            Tag::Compound(
                                [("translate", Tag::String("protected".into()))]
                                    .into_iter()
                                    .collect(),
                            ),
                        );
                    }
                    4 => {
                        target.insert("keepPacked", Tag::Byte(1));
                    }
                    5 => {
                        target.insert(
                            "components",
                            Tag::Compound([("fixture:custom", Tag::Int(17))].into_iter().collect()),
                        );
                    }
                    6 => {
                        let Some(Tag::List(items)) = target.get_mut("Items") else {
                            panic!()
                        };
                        let Tag::Compound(stack) = &mut items[0] else {
                            panic!()
                        };
                        stack.insert(
                            "components",
                            Tag::Compound(
                                [("minecraft:custom_data", Tag::Int(17))]
                                    .into_iter()
                                    .collect(),
                            ),
                        );
                    }
                    _ => {
                        target.remove("Items");
                    }
                }
            }
            write(dir, WEST, &fields);
        });
        let before = region_bytes(&fixture.original);
        let (world, executor, view) = fixture.open();
        assert!(
            world.open_barrel(&view, BARREL).unwrap().is_none(),
            "barrel case {case}"
        );
        assert!(
            world.double_chest(&view, pair(&view)).unwrap().is_none(),
            "pair case {case}"
        );
        for (at, slots) in [(SINGLE, 27), (BARREL, 54), (LEFT, 27)] {
            assert!(
                world.storage_snapshot(&view, at).unwrap().is_none(),
                "menu case {case}"
            );
            let current = view.chunk(WEST).unwrap();
            assert!(
                world
                    .write_container(&view, at, current, vec![None; slots], false)
                    .unwrap()
                    .is_none(),
                "write case {case}"
            );
        }
        assert_eq!(view.changes().unwrap().count(), 0);
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks().unwrap();
        drop(world);
        assert_eq!(region_bytes(&fixture.directory), before);
        assert_eq!(region_bytes(&fixture.original), before);
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn external_copied_container_and_pair_remain_visible_and_read_only() {
    // The copied spawn itself must be inline. Put all three external
    // containers in its immediate eastern neighbor.
    let single = [7, 64, 8];
    let barrel = [9, 64, 8];
    let fixture = Fixture::new(|dir| {
        let mut chunk = read(dir, EAST);
        for (pos, kind) in [(single, "minecraft:chest"), (barrel, "minecraft:barrel")] {
            let state = BlockState::new(kind);
            let grid = StorageGrid::for_block(&state, 6).unwrap();
            chunk.set_block(pos[0], pos[1], pos[2], state).unwrap();
            grid.write(&mut chunk, pos, &vec![None; grid.capacity()], &registry())
                .unwrap();
        }
        let mut fields = chunk.into_nbt();
        fields.insert(
            "fixture:oversized",
            Tag::ByteArray(vec![42; 256 * storage::SECTOR]),
        );
        fs::remove_file(dir.join(RegionPos::from(EAST).name())).unwrap();
        write(dir, EAST, &fields);
    });
    let before = region_bytes(&fixture.directory);
    let sidecar = fixture.directory.join("c.0.0.mcc");
    let bytes = fs::read(&sidecar).unwrap();
    let (world, executor, view) = fixture.open();
    for (at, slots) in [(single, 27), (barrel, 54)] {
        assert!(world.storage_snapshot(&view, at).unwrap().is_none());
        assert!(
            world
                .write_container(
                    &view,
                    at,
                    view.chunk(EAST).unwrap(),
                    vec![None; slots],
                    false
                )
                .unwrap()
                .is_none()
        );
    }
    assert!(world.open_barrel(&view, barrel).unwrap().is_none());
    assert!(world.double_chest(&view, pair(&view)).unwrap().is_none());
    assert_eq!(*view.block(barrel).unwrap().name(), "minecraft:barrel");
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);
    assert_eq!(region_bytes(&fixture.directory), before);
    assert_eq!(fs::read(sidecar).unwrap(), bytes);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_pair_rechecks_even_the_unchanged_half_before_committing() {
    let fixture = Fixture::new(|_| {});
    let (world, executor, view) = fixture.open();
    let chest = world.double_chest(&view, pair(&view)).unwrap().unwrap();
    let mut slots = chest.slots(&registry()).unwrap();
    slots[0] = None; // right (east) half only
    let mut fields = read(&fixture.directory, WEST).into_nbt();
    entity(&mut fields, LEFT).insert("lock", Tag::String("changed externally".into()));
    write(&fixture.directory, WEST, &fields);
    let before = region_bytes(&fixture.directory);
    assert!(
        world
            .write_double_chest(&view, &chest, slots)
            .unwrap()
            .is_none()
    );
    let current = view.chunk(WEST).unwrap();
    assert!(
        world
            .write_container(&view, SINGLE, current, vec![None; 27], false)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        chest.slots(&registry()).unwrap(),
        world
            .double_chest(&view, pair(&view))
            .unwrap()
            .unwrap()
            .slots(&registry())
            .unwrap()
    );
    assert_eq!(region_bytes(&fixture.directory), before);
    drop(view);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_storage_requires_compatible_version_rows_and_held_java_lock() {
    let fixture = Fixture::new(|_| {});
    let (mut world, executor, view) = fixture.open();
    world.barrel_rows = 3;
    assert!(world.storage_snapshot(&view, BARREL).unwrap().is_none());
    assert!(world.open_barrel(&view, BARREL).unwrap().is_none());
    let before = region_bytes(&fixture.directory);
    let root = fixture.root.join("world");
    fs::remove_file(root.join("session.lock")).unwrap();
    let _replacement = SessionLock::create_new(&root).unwrap();
    assert!(
        world
            .write_container(
                &view,
                SINGLE,
                view.chunk(WEST).unwrap(),
                vec![None; 27],
                false
            )
            .is_err()
    );
    drop(view);
    executor.shutdown().unwrap();
    drop(world);
    drop(_replacement);
    assert_eq!(region_bytes(&fixture.directory), before);
    let mut fields = read(&fixture.directory, WEST).into_nbt();
    fields.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION - 1));
    write(&fixture.directory, WEST, &fields);
    let bytes = region_bytes(&fixture.directory);
    assert!(World::open(&fixture.root, TickRate::default()).is_err());
    assert_eq!(region_bytes(&fixture.directory), bytes);
}
