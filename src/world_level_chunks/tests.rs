use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    ops::ControlFlow,
    sync::{Arc, Mutex},
};

use crate::{
    nbt::{Compound, Tag},
    phys::Aabb,
};

use super::{
    ChunkPos,
    chunk::{
        status::{
            ChunkDependencies, ChunkStatus, ChunkStatusTask, GENERATION_PYRAMID, LOADING_PYRAMID,
        },
        storage::*,
        *,
    },
    entity::*,
    storage::*,
};

#[test]
fn data_layer_default_and_nibble_order() {
    let mut data = DataLayer::new(7);
    assert!(data.is_definitely_filled_with(7));
    assert_eq!(data.get(15, 15, 15), Some(7));
    assert!(data.set(2, 1, 9, 23));
    assert!(data.set(3, 1, 9, 10));
    assert!(!data.is_definitely_homogenous());
    assert_eq!(data.data_mut()[((1 << 8) | (9 << 4) | 2) / 2], 0xa7);
    assert_eq!(data.data_mut()[2047], 0x77);
    assert_eq!(data.get(3, 1, 9), Some(10));
    assert_eq!(data.get(16, 1, 9), None);
    assert!(!data.set(0, usize::MAX, 0, 4));
    let copied = data.clone();
    data.fill(0);
    assert!(data.is_empty());
    assert_eq!(copied.get(3, 1, 9), Some(10));
    assert!(DataLayer::from_bytes(&[0; 2047]).is_none());
    let mut byte_data = DataLayer::from_bytes(&[0x43; 2048]).unwrap();
    assert_eq!(byte_data.get(0, 15, 15), Some(3));
    assert_eq!(byte_data.get(1, 15, 15), Some(4));
    byte_data.set(0, 15, 15, -1);
    assert_eq!(byte_data.get(0, 15, 15), Some(15));
}

#[test]
fn carving_mask_visits_in_x_z_y_order_and_splits_columns() {
    let mut mask = CarvingMask::new(-64, 62).unwrap();
    assert!(mask.is_empty());
    for y in -64..=62 {
        assert!(mask.carve(1, y, 15));
    }
    for y in [-64, -63, -60, -59, 61, 62] {
        assert!(mask.carve(2, y, 0));
    }
    assert!(mask.contains(2, -60, 0));
    assert!(!mask.contains(2, -61, 0));
    assert!(!mask.carve(16, -64, 0));
    let mut spans = Vec::new();
    mask.visit(|x, z, bottom, top| spans.push((x, z, bottom, top)));
    assert_eq!(
        spans,
        [
            (1, 15, -64, 62),
            (2, 0, -64, -63),
            (2, 0, -60, -59),
            (2, 0, 61, 62)
        ]
    );
    assert!(CarvingMask::new(i32::MIN, i32::MAX).is_none());
    let mut extreme = CarvingMask::new(i32::MIN, i32::MIN + 1).unwrap();
    extreme.carve(0, i32::MIN, 0);
    extreme.carve(0, i32::MIN, 1);
    let mut calls = 0;
    extreme.visit(|_, _, _, _| calls += 1);
    assert_eq!(calls, 2);
}

#[test]
fn palette_types_guard_missing_ids_and_resize() {
    let mut single = SingleValuePalette::new(None);
    assert_eq!(single.id_for(11), Ok(0));
    assert_eq!(single.id_for(11), Ok(0));
    assert_eq!(single.id_for(12), Err(PaletteError::Resize(1)));
    assert_eq!(single.value_for(1), Err(MissingPaletteEntryException(1)));
    let mut linear = LinearPalette::new(1, vec![11]).unwrap();
    assert_eq!(linear.id_for(12), Ok(1));
    assert_eq!(linear.id_for(13), Err(PaletteError::Resize(2)));
    assert_eq!(
        linear.value_for(usize::MAX),
        Err(MissingPaletteEntryException(usize::MAX))
    );
    let mut hashed = HashMapPalette::new(1, vec![4]).unwrap();
    assert_eq!(hashed.id_for(5), Ok(1));
    assert_eq!(hashed.id_for(4), Ok(0));
    assert_eq!(hashed.id_for(6), Err(PaletteError::Resize(2)));
    assert_eq!(
        hashed.value_for(usize::MAX),
        Err(MissingPaletteEntryException(usize::MAX))
    );
    let global = GlobalPalette::new(vec![20, 19, 18]);
    assert_eq!(global.id_for(&19), 1);
    assert_eq!(global.id_for(&100), 0);
    assert_eq!(global.value_for(2), Ok(&18));
    assert_eq!(global.value_for(3), Err(MissingPaletteEntryException(3)));
}

#[test]
fn strategy_thresholds_and_packed_round_trip() {
    let states = Strategy::for_block_states((0..500).collect());
    let biomes = Strategy::for_biomes((0..64).collect());
    assert_eq!(states.entry_count(), 4096);
    assert_eq!(biomes.entry_count(), 64);
    assert_eq!(states.index(2, 1, 9), Some((1 << 8) | (9 << 4) | 2));
    assert_eq!(biomes.index(3, 2, 1), Some((2 << 4) | (1 << 2) | 3));
    assert_eq!(biomes.index(4, 2, 1), None);
    for bits in 1..=4 {
        assert_eq!(states.configuration(bits), Configuration::Linear(4));
    }
    for bits in 5..=8 {
        assert_eq!(states.configuration(bits), Configuration::HashMap(bits));
    }
    for bits in 1..=3 {
        assert_eq!(biomes.configuration(bits), Configuration::Linear(bits));
    }
    assert_eq!(
        states.configuration(10),
        Configuration::Global {
            memory: 9,
            storage: 10
        }
    );
    assert_eq!(
        biomes.configuration(4),
        Configuration::Global {
            memory: 6,
            storage: 4
        }
    );

    let mut blocks = PalettedContainer::new(states.clone(), 0);
    for value in 1..=257 {
        assert_eq!(blocks.set(value, value), Ok(0));
        if [1, 16, 32, 64, 128, 256].contains(&value) {
            assert_eq!(
                blocks.configuration(),
                states.configuration_for_size(value + 1)
            );
        }
    }
    let (palette, words) = blocks.pack().unwrap();
    assert_eq!(words.len(), 4096_usize.div_ceil(7));
    let other = PalettedContainer::unpack(states.clone(), palette.clone(), &words).unwrap();
    for index in 0..4096 {
        assert_eq!(blocks.get(index), other.get(index));
    }
    assert!(PalettedContainer::unpack(states, palette, &words[1..]).is_err());

    let mut biome_data = PalettedContainer::new(biomes, 0);
    for id in 1..=8 {
        biome_data.set(id, id).unwrap();
    }
    assert!(biome_data.configuration().always_repack());
    assert!(biome_data.set(64, 0).is_err());
}

#[test]
fn pyramids_match_all_canvas_dependencies() {
    let generation = [
        ("", "", -1),
        ("0", "0", -1),
        ("111111111", "111111111", -1),
        ("211111111", "211111111", -1),
        ("331111111", "3311111111", 0),
        ("441111111", "44311111111", 1),
        ("5", "54311111111", -1),
        ("66", "664311111111", -1),
        ("73", "764311111111", -1),
        ("8", "864311111111", -1),
    ];
    let stringify = |deps: &ChunkDependencies| {
        deps.as_list()
            .iter()
            .map(|status| char::from(b'0' + *status as u8))
            .collect::<String>()
    };
    for (index, status) in ChunkStatus::ALL.into_iter().enumerate() {
        let step = GENERATION_PYRAMID.step_to(status);
        let (direct, accumulated, radius) = generation[index];
        assert_eq!(stringify(&step.direct_dependencies), direct);
        assert_eq!(stringify(&step.accumulated_dependencies), accumulated);
        assert_eq!(step.block_state_write_radius, radius);
        let loading = LOADING_PYRAMID.step_to(status);
        assert_eq!(
            loading.direct_dependencies.as_list(),
            &ChunkStatus::ALL[index.saturating_sub(1)..index]
        );
        assert_eq!(
            loading.direct_dependencies,
            loading.accumulated_dependencies
        );
        assert_eq!(step.accumulated_radius_of(status), Some(0));
    }
    let full = GENERATION_PYRAMID.step_to(ChunkStatus::Full);
    assert_eq!(full.accumulated_radius_of(ChunkStatus::Empty), Some(11));
    assert_eq!(full.accumulated_radius_of(ChunkStatus::Terrain), Some(2));
    assert_eq!(
        full.accumulated_dependencies.radius_of(ChunkStatus::Full),
        None
    );
    assert_eq!(
        LOADING_PYRAMID.step_to(ChunkStatus::StructureStarts).task,
        ChunkStatusTask::LoadStructureStarts
    );
    assert_eq!(
        super::chunk::status::max_chunk_coordinate_value(),
        2_097_061
    );
}

#[test]
fn bitmap_first_fit_and_version_ids() {
    let mut bitmap = RegionBitmap::default();
    bitmap.force(0, 2).unwrap();
    bitmap.force(4, 2).unwrap();
    bitmap.force(7, 3).unwrap();
    assert_eq!(bitmap.allocate(3).unwrap(), 10);
    assert_eq!(bitmap.allocate(2).unwrap(), 2);
    assert_eq!(bitmap.allocate(1).unwrap(), 6);
    bitmap.free(2, 6).unwrap();
    assert_eq!(bitmap.allocate(0).unwrap(), 2);
    assert_eq!(bitmap.allocate(5).unwrap(), 2);
    assert_eq!(
        bitmap.get_used().collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12]
    );
    let before = bitmap.clone();
    assert!(bitmap.force(u32::MAX, 1).is_err());
    assert!(bitmap.free(i32::MAX as u32, 1).is_err());
    assert_eq!(bitmap, before);
    for (version, id, name) in [
        (RegionFileVersion::Gzip, 1, "gzip"),
        (RegionFileVersion::Deflate, 2, "deflate"),
        (RegionFileVersion::None, 3, "none"),
        (RegionFileVersion::Lz4, 4, "lz4"),
    ] {
        assert_eq!(RegionFileVersion::from_id(id), Some(version));
        assert_eq!(RegionFileVersion::from_name(name), Some(version));
        let bytes = version.encode(b"Canvas region stream").unwrap();
        assert_eq!(
            version.decode(&bytes, 100).unwrap(),
            b"Canvas region stream"
        );
        assert!(version.decode(&bytes, 2).is_err());
    }
    assert_eq!(
        RegionFileVersion::from_id(127),
        Some(RegionFileVersion::Custom)
    );
    assert!(RegionFileVersion::Custom.encode(b"").is_err());
    assert!(!RegionFileVersion::is_valid_version(5));
}

struct TestEntity {
    id: i32,
    pos: Mutex<[i32; 3]>,
    always: bool,
}

impl TestEntity {
    fn new(id: i32, pos: [i32; 3], always: bool) -> Arc<Self> {
        Arc::new(Self {
            id,
            pos: Mutex::new(pos),
            always,
        })
    }
}
impl UniquelyIdentifyable for TestEntity {
    fn uuid(&self) -> Uuid {
        i128::from(self.id).to_be_bytes()
    }
}
impl EntityAccess for TestEntity {
    fn id(&self) -> i32 {
        self.id
    }
    fn block_position(&self) -> [i32; 3] {
        *self.pos.lock().unwrap()
    }
    fn bounding_box(&self) -> Aabb {
        let min = self.block_position().map(f64::from);
        Aabb::new(min, min.map(|value| value + 1.0))
    }
    fn is_always_ticking(&self) -> bool {
        self.always
    }
}

#[test]
fn section_storage_search_uses_canvas_grace_and_abort() {
    let mut sections = EntitySectionStorage::default();
    let first = TestEntity::new(1, [-1, -1, 0], false);
    let second = TestEntity::new(2, [-1, -1, 0], false);
    let hidden = TestEntity::new(3, [0, 0, 0], false);
    let pos = SectionPos::from_block(first.block_position());
    assert_eq!(SectionPos::from_packed(pos.packed()), pos);
    sections.get_or_create(pos, Visibility::Tracked).add(first);
    sections.get_or_create(pos, Visibility::Tracked).add(second);
    sections
        .get_or_create(SectionPos::from_block([0; 3]), Visibility::Hidden)
        .add(hidden);
    assert_eq!(sections.count(), 2);
    assert_eq!(sections.in_chunk(ChunkPos { x: -1, z: 0 }).count(), 1);
    let mut seen = Vec::new();
    let result = sections.query(&Aabb::new([-0.3; 3], [0.5; 3]), |entity| {
        seen.push(entity.id());
        ControlFlow::Break(())
    });
    assert_eq!(result, ControlFlow::Break(()));
    assert_eq!(seen, [1]);
    assert_eq!(sections.all_entities().count(), 3);
}

#[test]
fn tick_list_handles_reentrant_add_remove_and_reinsertion() {
    let a = TestEntity::new(1, [0; 3], false);
    let b = TestEntity::new(2, [0; 3], false);
    let c = TestEntity::new(3, [0; 3], false);
    let mut list = EntityTickList::default();
    list.add(a);
    list.add(Arc::clone(&b));
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    list.for_each(|entity, list| {
        outer.push(entity.id());
        assert!(list.remove(2));
        assert!(list.add(Arc::clone(&c)));
        assert!(list.add(Arc::clone(&b)));
        list.for_each(|entity, _| inner.push(entity.id()));
    });
    assert_eq!(outer, [1]);
    assert_eq!(inner, [1, 3, 2]);
}

#[derive(Default)]
struct Events(Vec<(&'static str, i32)>);

impl LevelCallback<TestEntity> for Events {
    fn on_created(&mut self, e: &TestEntity) {
        self.0.push(("created", e.id()));
    }
    fn on_destroyed(&mut self, e: &TestEntity) {
        self.0.push(("destroyed", e.id()));
    }
    fn on_ticking_start(&mut self, e: &TestEntity) {
        self.0.push(("tick+", e.id()));
    }
    fn on_ticking_end(&mut self, e: &TestEntity) {
        self.0.push(("tick-", e.id()));
    }
    fn on_tracking_start(&mut self, e: &TestEntity) {
        self.0.push(("track+", e.id()));
    }
    fn on_tracking_end(&mut self, e: &TestEntity) {
        self.0.push(("track-", e.id()));
    }
    fn on_section_change(&mut self, e: &TestEntity) {
        self.0.push(("move", e.id()));
    }
}

#[derive(Default)]
struct MemoryEntities(BTreeMap<ChunkPos, Vec<Arc<TestEntity>>>);

impl EntityPersistentStorage<TestEntity> for MemoryEntities {
    fn load_entities(&mut self, pos: ChunkPos) -> io::Result<ChunkEntities<Arc<TestEntity>>> {
        Ok(ChunkEntities {
            pos,
            entities: self.0.get(&pos).cloned().unwrap_or_default(),
        })
    }
    fn store_entities(&mut self, chunk: ChunkEntities<Arc<TestEntity>>) -> io::Result<()> {
        self.0.insert(chunk.pos, chunk.entities);
        Ok(())
    }
}

#[test]
fn persistent_manager_tracks_ticks_and_unloads_with_reload() {
    let mut manager =
        PersistentEntitySectionManager::new(Events::default(), MemoryEntities::default());
    let pos = ChunkPos { x: 0, z: 0 };
    let entity = TestEntity::new(1, [0; 3], false);
    let always = TestEntity::new(2, [0; 3], true);
    assert!(manager.add_new_entity(Arc::clone(&entity)));
    assert!(!manager.add_new_entity(Arc::clone(&entity)));
    assert!(manager.add_new_entity(Arc::clone(&always)));
    assert!(manager.getter().by_id(1).is_none());
    assert!(manager.getter().by_uuid(always.uuid()).is_some());
    manager.update_chunk_status(pos, Visibility::Tracked);
    assert!(manager.is_pending(pos));
    manager.tick().unwrap();
    assert!(manager.are_entities_loaded(pos));
    manager.on_chunk_status_change(pos, FullChunkStatus::EntityTicking);
    assert!(manager.is_ticking(pos));
    manager.update_chunk_status(pos, Visibility::Hidden);
    manager.tick().unwrap();
    assert!(!manager.is_loaded(entity.uuid()));
    assert_eq!(manager.count(), 0);
    assert_eq!(
        manager.callbacks().0,
        [
            ("created", 1),
            ("created", 2),
            ("track+", 2),
            ("tick+", 2),
            ("track+", 1),
            ("tick+", 1),
            ("tick-", 1),
            ("track-", 1),
            ("tick-", 2),
            ("track-", 2),
        ]
    );
    manager.update_chunk_status(pos, Visibility::Tracked);
    manager.tick().unwrap();
    assert!(manager.getter().by_id(1).is_some());
    assert_eq!(manager.count(), 2);
    assert_eq!(
        Visibility::from_full_chunk_status(FullChunkStatus::BlockTicking),
        Visibility::Tracked
    );
}

#[test]
fn transient_manager_moves_and_removes_in_canvas_order() {
    let mut manager = TransientEntitySectionManager::new(Events::default());
    let entity = TestEntity::new(1, [0; 3], false);
    manager.add_entity(Arc::clone(&entity));
    manager.start_ticking(ChunkPos { x: 1, z: 0 });
    *entity.pos.lock().unwrap() = [16, 0, 0];
    manager.on_move(1);
    manager.stop_ticking(ChunkPos { x: 1, z: 0 });
    manager.on_remove(1, RemovalReason::ChangedDimension);
    assert_eq!(manager.count(), 0);
    assert_eq!(
        manager.callbacks().0,
        [
            ("created", 1),
            ("track+", 1),
            ("move", 1),
            ("tick+", 1),
            ("tick-", 1),
            ("track-", 1),
            ("destroyed", 1),
        ]
    );
}

#[test]
fn command_storage_lazy_keys_round_trip_and_empty_removal() {
    let temp = tempfile::tempdir().unwrap();
    let id = SavedDataId::parse("example:ish/values").unwrap();
    let other = SavedDataId::parse("other:thing").unwrap();
    let mut tag = Compound::new();
    tag.insert("one", Tag::Int(1));
    {
        let saved = SavedDataStorage::new(temp.path(), 5023);
        let storage = CommandStorage::new(&saved);
        assert!(storage.get(&id).unwrap().is_empty());
        storage.set(&id, tag.clone()).unwrap();
        storage.set(&other, tag.clone()).unwrap();
        assert_eq!(storage.keys().unwrap(), [id.clone(), other]);
        assert!(saved.has_pending_writes().unwrap());
        saved.save_and_join().unwrap();
        assert!(!saved.has_pending_writes().unwrap());
    }
    assert!(temp.path().join("example/command_storage.dat").is_file());
    let saved = SavedDataStorage::new(temp.path(), 5023);
    let storage = CommandStorage::new(&saved);
    assert!(storage.keys().unwrap().is_empty());
    assert_eq!(storage.get(&id).unwrap(), tag);
    assert_eq!(storage.keys().unwrap(), std::slice::from_ref(&id));
    storage.set(&id, Compound::new()).unwrap();
    assert!(storage.keys().unwrap().is_empty());
    saved.save_and_join().unwrap();
    assert!(SavedDataId::parse("mod:../outside").is_err());
}

#[test]
fn level_resource_and_timestamp_names() {
    let resources = [
        LevelResource::PLAYER_ADVANCEMENTS_DIR,
        LevelResource::PLAYER_STATS_DIR,
        LevelResource::PLAYER_DATA_DIR,
        LevelResource::PLAYER_OLD_DATA_DIR,
        LevelResource::LEVEL_DATA_FILE,
        LevelResource::OLD_LEVEL_DATA_FILE,
        LevelResource::ICON_FILE,
        LevelResource::LOCK_FILE,
        LevelResource::GENERATED_DIR,
        LevelResource::DATAPACK_DIR,
        LevelResource::MAP_RESOURCE_FILE,
        LevelResource::DATA,
        LevelResource::ROOT,
    ];
    assert_eq!(
        resources.map(LevelResource::id),
        [
            "players/advancements",
            "players/stats",
            "players/data",
            "players",
            "level.dat",
            "level.dat_old",
            "icon.png",
            "session.lock",
            "generated",
            "datapacks",
            "resourcepacks/resources.zip",
            "data",
            ".",
        ]
    );
    assert_eq!(LevelResource::ROOT.to_string(), "/.");
    assert_eq!(
        FileNameDateFormatter::format(26, 3, 2, 1, 0, 59),
        "0026-03-02_01-00-59"
    );
    assert_eq!(
        FileNameDateFormatter::format(-26, 3, 2, 1, 0, 59),
        "-0026-03-02_01-00-59"
    );
    assert_eq!(
        FileNameDateFormatter::format(10_000, 3, 2, 1, 0, 59),
        "+10000-03-02_01-00-59"
    );
}

struct Partial;

impl ValueCodec<i32> for Partial {
    fn decode(&self, tag: &Tag, _: &()) -> Result<i32, CodecError<i32>> {
        match tag {
            Tag::Int(n) => Ok(*n),
            Tag::Byte(n) => Err(CodecError {
                message: "expected int".into(),
                partial: Some(i32::from(*n)),
            }),
            _ => Err(CodecError {
                message: "expected int".into(),
                partial: None,
            }),
        }
    }
    fn encode(&self, value: &i32, _: &()) -> Result<Tag, CodecError<Tag>> {
        if *value < 0 {
            Err(CodecError {
                message: "expected positive int".into(),
                partial: Some(Tag::Int(0)),
            })
        } else {
            Ok(Tag::Int(*value))
        }
    }
}

#[test]
fn tag_input_output_use_defaults_and_report_partial_values() {
    let problems = RefCell::new(Vec::new());
    let reporter = |problem| problems.borrow_mut().push(problem);
    let mut output = TagValueOutput::create_without_context(&reporter);
    assert!(output.is_empty());
    output.put_boolean("bool", false);
    output.put_float("float", -1.2);
    output.put_double("double", -1.2);
    output.put_int("wide", 256);
    output.put_int_array("array", vec![2, 3]);
    output.put_string("discard", "remove me");
    output.discard("discard");
    output.child("child").put_string("wrong", "string");
    output.store_nullable("absent", &Partial, None);
    output.store("partial", &Partial, &-1);
    let mut children = output.children_list("children");
    children.add_child().put_int("num", 12);
    children.add_child().put_int("num", 13);
    children.discard_last();
    let mut list = output.list("typed", &Partial);
    list.add(&2);
    list.add(&-1);
    let mut root = output.build_result();
    root.insert(
        "mixed",
        Tag::List(vec![Tag::Byte(9), Tag::String("bad".into()), Tag::Int(3)]),
    );
    root.insert("not_children", Tag::List(vec![Tag::Int(1)]));
    let input = TagValueInput::create(&reporter, &(), &root);
    assert!(!input.get_boolean_or("bool", true));
    assert!(!input.get_boolean_or("wide", true));
    assert_eq!(input.get_int("float"), Some(-2));
    assert_eq!(input.get_long("float"), Some(-1));
    assert_eq!(input.get_long("double"), Some(-2));
    assert_eq!(input.get_int_array("array"), Some(&[2, 3][..]));
    assert_eq!(input.get_int("discard"), None);
    assert_eq!(input.get_int("absent"), None);
    assert_eq!(input.read("partial", &Partial), Some(0));
    assert_eq!(input.child("child").unwrap().get_int_or("wrong", 10), 10);
    assert_eq!(
        input.child_or_empty("missing").get_int("also_missing"),
        None
    );
    assert_eq!(
        input
            .children_list_or_empty("children")
            .into_iter()
            .map(|child| child.get_int("num"))
            .collect::<Vec<_>>(),
        [Some(12)]
    );
    assert!(input.children_list_or_empty("missing").is_empty());
    assert!(!input.children_list_or_empty("not_children").is_empty());
    assert_eq!(
        input
            .children_list_or_empty("not_children")
            .into_iter()
            .count(),
        0
    );
    assert_eq!(
        input.list_or_empty("mixed", &Partial).collect::<Vec<_>>(),
        [9, 3]
    );
    assert_eq!(
        input.list_or_empty("typed", &Partial).collect::<Vec<_>>(),
        [2, 0]
    );
    let paths: Vec<_> = problems
        .into_inner()
        .into_iter()
        .map(|problem| problem.path)
        .collect();
    assert_eq!(
        paths,
        [
            "partial",
            "typed[1]",
            "child.wrong",
            "not_children[0]",
            "mixed[0]",
            "mixed[1]"
        ]
    );
}

#[test]
fn region_worker_reopens_updates_and_deletes_chunks() {
    let tempfile = tempfile::tempdir().unwrap();
    let pos = ChunkPos { x: -1, z: 3 };
    let neighbor = ChunkPos { x: -2, z: 3 };
    let info = RegionStorageInfo {
        level: "world".into(),
        dimension: "minecraft:overworld".into(),
        kind: "entities".into(),
    };
    let mut worker = IOWorker::new(info.clone(), tempfile.path().into(), true).unwrap();
    let mut first = Compound::new();
    first.insert("DataVersion", Tag::Int(5023));
    let mut second = first.clone();
    second.insert("test", Tag::Int(1));
    worker
        .store(pos, Some(first.clone()))
        .unwrap()
        .join()
        .unwrap();
    worker
        .store(neighbor, Some(second.clone()))
        .unwrap()
        .join()
        .unwrap();
    worker
        .store(pos, Some(second.clone()))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(
        worker.load_async(pos).unwrap().join().unwrap(),
        Some(second.clone())
    );
    assert!(!worker.is_old_chunk_around(pos, 1).unwrap());
    worker.store(pos, None).unwrap().join().unwrap();
    worker.close().unwrap();
    let reopened = IOWorker::new(info, tempfile.path().into(), true).unwrap();
    assert_eq!(reopened.load_async(pos).unwrap().join().unwrap(), None);
    assert_eq!(
        reopened.load_async(neighbor).unwrap().join().unwrap(),
        Some(second)
    );
}

#[test]
fn level_storage_lock_and_old_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let source = LevelStorageSource::create_default(dir.path().into());
    let access = source.create_access("example").unwrap();
    assert_eq!(
        source.create_access("example").err().unwrap().kind(),
        io::ErrorKind::WouldBlock
    );
    let mut data = Compound::new();
    data.insert("version", Tag::Int(19133));
    data.insert("LevelName", Tag::String("old".into()));
    access.save_level_data(&data).unwrap();
    access.rename_level("new", false).unwrap();
    assert_eq!(access.read_data(true).unwrap(), data);
    let summaries =
        source.load_level_summaries(&source.find_level_candidates().unwrap(), |_| false);
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].level_name(), "new");
    assert!(summaries[0].locked);
    access.restore_level_data_from_old().unwrap();
    assert_eq!(access.read_data(false).unwrap(), data);
}

#[test]
fn proto_chunk_uses_local_sections_and_imposter_write_policy() {
    let pos = ChunkPos { x: -2, z: 3 };
    let mut proto = ProtoChunk::new(
        pos,
        -64..=319,
        0_u16,
        1,
        Strategy::for_block_states((0..500).collect()),
        |state| u8::from(*state == 2),
    );
    let block = [-31, -61, 50];
    assert_eq!(proto.set_block_state(block, 2), Some(0));
    assert_eq!(proto.block_state(block), &2);
    assert_eq!(proto.block_state([0, -65, 0]), &1);
    assert_eq!(proto.set_block_state([0, 320, 0], 2), Some(1));
    let mut lights = Vec::new();
    proto.find_block_light_sources(|pos, _| lights.push(pos));
    assert_eq!(lights, [block]);
    proto.mark_pos_for_post_processing(block);
    let packed = proto.post_processing()[&-4][0];
    assert_eq!(
        ProtoChunk::<u16>::unpack_offset_coordinates(packed, -4, pos),
        block
    );
    let mut view = ImposterProtoChunk::new(proto, false);
    assert!(!view.can_be_serialized());
    assert_eq!(view.set_block_state(block, 3), None);
    view.set_start_for_structure("test:structure".into(), Compound::new());
    assert_eq!(view.block_state(block), &2);
    assert!(view.all_starts().is_empty());
    assert!(view.into_wrapped().try_mark_saved());
}

#[test]
fn region_worker_handles_external_chunk_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let info = RegionStorageInfo {
        level: "world".into(),
        dimension: "minecraft:overworld".into(),
        kind: "poi".into(),
    };
    let pos = ChunkPos { x: 32, z: -1 };
    let stream = std::iter::successors(Some(42_u32), |value| {
        let value = value ^ (value << 13);
        let value = value ^ (value >> 17);
        Some(value ^ (value << 5))
    });
    let bytes: Vec<_> = stream.take(350_000).flat_map(u32::to_le_bytes).collect();
    let mut big = Compound::new();
    big.insert("external", Tag::ByteArray(bytes));
    let sidecar = tmp.path().join("c.32.-1.mcc");
    let mut worker = IOWorker::new(info, tmp.path().into(), false).unwrap();
    worker
        .store(pos, Some(big.clone()))
        .unwrap()
        .join()
        .unwrap();
    assert!(sidecar.is_file());
    assert_eq!(worker.load_async(pos).unwrap().join().unwrap(), Some(big));
    worker
        .store(pos, Some(Compound::new()))
        .unwrap()
        .join()
        .unwrap();
    assert!(!sidecar.exists());
    assert_eq!(
        worker.load_async(pos).unwrap().join().unwrap(),
        Some(Compound::new())
    );
    worker.close().unwrap();
}

#[test]
fn section_storage_keeps_signed_y_and_persists_dirty_chunks() {
    fn decode(tag: TagValueInput<'_>) -> io::Result<i32> {
        tag.get_int("value")
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing section value"))
    }
    fn encode(value: &i32) -> io::Result<Compound> {
        let mut tag = Compound::new();
        tag.insert("value", Tag::Int(*value));
        Ok(tag)
    }
    let directory = tempfile::tempdir().unwrap();
    let info = RegionStorageInfo {
        level: "test".into(),
        dimension: "minecraft:overworld".into(),
        kind: "poi".into(),
    };
    let new_storage = || {
        let worker = IOWorker::new(info.clone(), directory.path().into(), true).unwrap();
        SectionStorage::new(
            SimpleRegionStorage::new(worker, 5023),
            (),
            -4..=19,
            decode,
            encode,
        )
    };
    let mut storage = new_storage();
    let pos = SectionPos([-1, -4, 2]);
    assert_eq!(storage.get(pos), SectionLoad::Unloaded);
    assert_eq!(storage.get_or_load(pos).unwrap(), None);
    assert_eq!(storage.get(pos), SectionLoad::Missing);
    *storage.get_or_create(pos, || 1).unwrap().unwrap() = 2;
    assert!(storage.has_work());
    storage.close().unwrap();
    let mut storage = new_storage();
    assert_eq!(storage.get_or_load(pos).unwrap(), Some(&2));
    assert_eq!(
        storage
            .get_or_create(SectionPos([-1, -5, 2]), || 2)
            .unwrap(),
        None
    );
}

#[test]
fn tag_map_codec_merges_child_fields_and_reports_partial() {
    struct Nested;
    impl MapCodec<i32> for Nested {
        fn decode(&self, tag: &Compound, _: &()) -> Result<i32, CodecError<i32>> {
            let input = TagValueInput::without_context(tag);
            Ok(input.child_or_empty("child").get_int_or("second", 5))
        }
        fn encode(&self, value: &i32, _: &()) -> Result<Compound, CodecError<Compound>> {
            let mut child = Compound::new();
            child.insert("second", Tag::Int(*value));
            let mut root = Compound::new();
            root.insert("child", Tag::Compound(child));
            Err(CodecError {
                message: "retaining partial map".into(),
                partial: Some(root),
            })
        }
    }
    let problems = RefCell::new(Vec::new());
    let reporter = |problem| problems.borrow_mut().push(problem);
    let mut output = TagValueOutput::create_without_context(&reporter);
    output.child("child").put_int("first", 1);
    output.store_map(&Nested, &2);
    let root = output.build_result();
    let input = TagValueInput::without_context(&root);
    assert_eq!(input.read_map(&Nested), Some(2));
    assert_eq!(input.child_or_empty("child").get_int("first"), Some(1));
    assert_eq!(input.child_or_empty("empty").read_map(&Nested), None);
    assert_eq!(problems.into_inner().len(), 1);
}
