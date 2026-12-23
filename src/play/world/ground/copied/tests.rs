mod migration;
use super::*;
use crate::registry::{CollisionBox, VANILLA_SNAPSHOT};
use crate::storage;

const WEST: ChunkPos = ChunkPos::new(-1, 0);
const EAST: ChunkPos = ChunkPos::new(0, 0);
const POS: [f64; 3] = [-6.5, 64., 8.5];

fn registry() -> Arc<RegistrySnapshot> {
    static REGISTRY: std::sync::OnceLock<Arc<RegistrySnapshot>> = std::sync::OnceLock::new();
    REGISTRY
        .get_or_init(|| Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap()))
        .clone()
}

struct Fixture {
    _src: tempfile::TempDir,
    _dst: tempfile::TempDir,
    original: PathBuf,
    directory: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new(seed: impl FnOnce(&Path)) -> Self {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let terrain = crate::play::world::tests::java_world(src.path());
        storage::write_new_chunks(
            &terrain,
            EAST.into(),
            &[storage::flat_chunk(EAST)],
            Compression::Gzip,
            1,
        )
        .unwrap();
        let original = terrain.with_file_name("entities");
        seed(&original);
        let root = dst.path().join("copy");
        let copied = level::copy_world(src.path(), &root).unwrap();
        let directory = level::dimension_path(copied, "minecraft:overworld")
            .unwrap()
            .join("entities");
        Self {
            _src: src,
            _dst: dst,
            original,
            directory,
            root,
        }
    }

    fn try_open(&self) -> io::Result<(World, Executor)> {
        let (mut world, executor) = World::open(&self.root, TickRate::new(50.).unwrap())?;
        world.registry = Some(registry());
        if let Err(e) = world.install_ground(
            &self.root,
            registry(),
            Default::default(),
            Default::default(),
        ) {
            executor.shutdown().unwrap();
            return Err(e);
        }
        Ok((world, executor))
    }

    fn path(&self, pos: ChunkPos) -> PathBuf {
        self.directory.join(RegionPos::from(pos).name())
    }

    fn read(&self, pos: ChunkPos) -> EntityChunk {
        let raw = RegionFile::open(&self.directory, pos.into())
            .unwrap()
            .read(pos)
            .unwrap()
            .unwrap();
        EntityChunk::from_nbt(pos, decode(&raw).unwrap()).unwrap()
    }
}

fn canvas(dir: &Path, mode: &str) {
    let output = std::process::Command::new("./gradlew")
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/storage/ground.gradle",
            ":canvas-server:rustoliaCopiedGround",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.display()))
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

#[test]
#[ignore = "requires compiled Canvas and the vanilla registry snapshot"]
fn canvas_ground_pickups_roundtrip_without_duplicate_spawns() {
    let fixture = Fixture::new(|dir| canvas(dir, "seed"));
    let source = fs::read(fixture.original.join("r.-1.0.mca")).unwrap();
    for (round, stack_count, orb_count) in [(0, 42, 2), (1, 40, 1)] {
        let (world, executor) = fixture.try_open().unwrap();
        let first = world.drops(WEST, 0);
        assert_eq!((first.items.len(), first.orbs.len()), (1, 1));
        let item = first.items.values().next().unwrap();
        let orb = first.orbs.values().next().unwrap();
        assert_eq!(item.item().unwrap().count, stack_count);
        assert_eq!(orb.count(), orb_count);
        assert_eq!(orb.value(), 130001);
        let before = fs::read(fixture.path(WEST)).unwrap();
        world.save_ground().unwrap();
        assert_eq!(fs::read(fixture.path(WEST)).unwrap(), before);
        let (view, _) = world.watch(WEST).unwrap();
        let profile = Profile {
            name: "Pickup".into(),
            id: [22; 16],
            properties: Vec::new(),
        };
        let slot = Roster::default()
            .reserve(&world, &profile)
            .unwrap()
            .unwrap();
        let area = PickupArea::new(CollisionBox::standing(POS));
        let inv = std::array::from_fn(|i| {
            if round == 1 || i >= 36 {
                None
            } else {
                Some(Item::new("stone", if i == 0 { 62 } else { 64 }).unwrap())
            }
        });
        let taken = world.pick_up(&view, &slot, area, inv, 0).unwrap();
        assert_eq!(
            taken[0].as_ref().unwrap().count,
            if round == 0 { 64 } else { 40 }
        );
        assert_eq!(
            world
                .pick_up_experience(&view, &slot, area, None)
                .unwrap()
                .points,
            130001
        );
        drop((slot, view));
        executor.shutdown().unwrap();
        world.save_ground().unwrap();
        let after = fs::read(fixture.path(WEST)).unwrap();
        world.save_ground().unwrap();
        assert_eq!(fs::read(fixture.path(WEST)).unwrap(), after);
        drop(world);
        if round == 0 {
            canvas(&fixture.directory, "check")
        }
    }
    let (world, executor) = fixture.try_open().unwrap();
    let snapshot = world.drops(WEST, 0);
    assert!(snapshot.items.is_empty() && snapshot.orbs.is_empty());
    let chunk = fixture.read(WEST);
    assert_eq!((chunk.entities().len(), chunk.entity_count()), (2, 3));
    assert_eq!(
        fs::read(fixture.original.join("r.-1.0.mca")).unwrap(),
        source
    );
    assert!(!fixture.root.join("rustolia.items.dat").exists());
    executor.shutdown().unwrap();
}

fn item(id: u8, x: f64, dx: f64) -> GroundItem {
    GroundItem::new(
        i32::from(id),
        [id; 16],
        Item::new("diamond", 8).unwrap(),
        [x, 65., 8.5],
        [dx, 0., 0.],
        &registry(),
    )
    .unwrap()
}
fn chunk(pos: ChunkPos, roots: impl IntoIterator<Item = Compound>) -> Compound {
    let mut chunk = EntityChunk::new(pos);
    for root in roots {
        chunk.insert(root).unwrap()
    }
    chunk.into_nbt()
}
fn write(dir: &Path, pos: ChunkPos, root: &Compound) {
    fs::create_dir_all(dir).unwrap();
    storage::replace_inline(
        dir,
        RegionChunk {
            chunk: pos,
            timestamp: 101,
            compression: Compression::None,
            bytes: &nbt::write_file(root).unwrap(),
        },
    )
    .unwrap();
}
fn seed(dir: &Path) {
    write(
        dir,
        WEST,
        &chunk(WEST, [item(1, -0.25, 0.5).to_nbt().unwrap()]),
    );
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_owner_crosses_region_once_and_restores_new_awards() {
    let fixture = Fixture::new(seed);
    let (world, executor) = fixture.try_open().unwrap();
    let (view, _) = world.watch(WEST).unwrap();
    let (other, _) = world.watch(EAST).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = world.drops(WEST, 0);
        assert_eq!(current.items.len(), 1);
        if current.items.values().next().unwrap().chunk() == EAST {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "item never reached the second owned region"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    world
        .award_experience(
            &view,
            POS,
            vec![17],
            crate::experience::OrbOrigin::PlayerDeath([3; 16]),
        )
        .unwrap();
    world
        .drop_stacks(
            &view,
            None,
            Source::Block([-7, 64, 8]),
            vec![Item::new("stone", 5).unwrap()],
        )
        .unwrap();
    drop((view, other));
    executor.shutdown().unwrap();
    world.save_ground().unwrap();
    let stored = world.drops(WEST, 0);
    drop(world);
    let (world, executor) = fixture.try_open().unwrap();
    let after = world.drops(WEST, 0);
    assert_eq!((after.items.len(), after.orbs.len()), (2, 1));
    for old in stored.items.values() {
        let restored = after
            .items
            .values()
            .find(|d| d.uuid() == old.uuid())
            .unwrap();
        assert_eq!(restored.pos(), old.pos());
        assert_eq!(restored.motion(), old.motion());
        assert_eq!(restored.item(), old.item());
    }
    let xp = after.orbs.values().next().unwrap();
    assert_eq!(xp.value(), 17);
    assert_eq!(xp.uuid(), stored.orbs.values().next().unwrap().uuid());
    assert!(fixture.read(WEST).find([1; 16]).is_none());
    assert!(fixture.read(EAST).find([1; 16]).is_some());
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn interrupted_ground_publication_recovers_before_loading_or_editing() {
    const CHILD: &str = "RUSTOLIA_INTERRUPTED_GROUND_TEST_COPY";
    if let Some(dir) = std::env::var_os(CHILD) {
        let root = Path::new(&dir);
        let save = Save::open(root).unwrap();
        let mut store = Ground::new(root, registry(), Default::default(), Default::default());
        let mut copy = Copied::load(&save, &mut store).unwrap();
        // Commit an ownership transfer to the other side of x=0, killing
        // the child after the old entry disappears and before the new one.
        let state = store.state.get_mut().unwrap();
        let old = state.items.remove(&WEST).unwrap();
        assert_eq!(old.len(), 1);
        state.slices.remove(old[0].id());
        store.publish(vec![item(1, 0.25, 0.)]);
        copy.journal.after_rename = Some(|| std::process::exit(89));
        copy.save(&save, &store, |_| unreachable!()).unwrap();
        panic!("expected interrupted checkpoint");
    }
    let fixture = Fixture::new(seed);
    let original = fs::read(fixture.path(WEST)).unwrap();
    let test = concat!(
        module_path!(),
        "::interrupted_ground_publication_recovers_before_loading_or_editing"
    )
    .split_once("::")
    .unwrap()
    .1;
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", test])
        .env(CHILD, &fixture.root)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(89),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(!fixture.path(WEST).exists());
    assert!(!fixture.path(EAST).exists());
    assert!(fixture.directory.join(".rustolia-pair").is_dir());
    let denied = crate::auxiliary::Auxiliary::open_disposable(&fixture.root, "minecraft:overworld")
        .unwrap_err();
    assert!(denied.to_string().contains("pending region journal"));
    let (world, executor) = fixture.try_open().unwrap();
    let entities = world.drops(WEST, 0);
    assert_eq!(entities.items.len(), 1);
    assert_eq!(entities.items.values().next().unwrap().uuid(), [1; 16]);
    assert_eq!(fs::read(fixture.path(WEST)).unwrap(), original);
    assert!(!fixture.path(EAST).exists());
    assert!(!fixture.directory.join(".rustolia-pair").exists());
    executor.shutdown().unwrap();
    drop(world);
    crate::auxiliary::Auxiliary::open_disposable(&fixture.root, "minecraft:overworld").unwrap();
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn absent_entities_directory_stays_absent_until_the_first_real_save() {
    let fixture = Fixture::new(|_| {});
    let (world, executor) = fixture.try_open().unwrap();
    world.save_ground().unwrap();
    assert!(!fixture.directory.exists());
    let (view, _) = world.watch(WEST).unwrap();
    world
        .award_experience(
            &view,
            POS,
            vec![17],
            crate::experience::OrbOrigin::BlockBreak(None),
        )
        .unwrap();
    world
        .drop_stacks(
            &view,
            None,
            Source::Block([-7, 64, 8]),
            vec![Item::new("stone", 2).unwrap()],
        )
        .unwrap();
    assert!(
        world
            .drop_stacks(
                &view,
                None,
                Source::Block([-26, 64, 8]),
                vec![Item::new("dirt", 2).unwrap()]
            )
            .is_err()
    );
    drop(view);
    executor.shutdown().unwrap();
    world.save_ground().unwrap();
    drop(world);
    let (world, executor) = fixture.try_open().unwrap();
    let active = world.drops(WEST, 0);
    assert_eq!((active.items.len(), active.orbs.len()), (1, 1));
    assert_eq!(fixture.read(WEST).entity_count(), 2);
    assert!(!fixture.original.exists());
    assert!(!fixture.root.join("rustolia.items.dat").exists());
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn protected_stacks_mounts_and_external_markers_survive_a_neighbor_edit() {
    let external = ChunkPos::new(-2, 0);
    let fixture = Fixture::new(|dir| {
        let mut custom = item(2, -2., 0.).to_nbt().unwrap();
        let Some(Tag::Compound(stack)) = custom.get_mut("Item") else {
            unreachable!()
        };
        stack.insert(
            "components",
            Tag::Compound(
                [("fixture:unsupported_component", Tag::Int(1))]
                    .into_iter()
                    .collect(),
            ),
        );
        let mut hidden = item(3, -3., 0.).to_nbt().unwrap();
        hidden.insert("Bukkit.visibleByDefault", Tag::Byte(0));
        let mut mounted = item(4, -4., 0.).to_nbt().unwrap();
        mounted.insert(
            "Passengers",
            Tag::List(vec![Tag::Compound(item(5, -4., 0.).to_nbt().unwrap())]),
        );
        let mut custom_orb = Orb::new(8, [8; 16], 17, POS, [0.; 3])
            .unwrap()
            .to_nbt()
            .unwrap();
        custom_orb.insert(
            "Paper.ExpData",
            Tag::Compound([("plugin:reward", Tag::Int(99))].into_iter().collect()),
        );
        let custom_data = Tag::List(vec![Tag::IntArray(vec![17, 42])]);
        custom_orb.insert("fixture:orb", custom_data.clone());
        let mut active = item(1, -1., 0.).to_nbt().unwrap();
        active.insert("fixture:item", custom_data);
        active.insert("Paper.SpawnReason", Tag::String("CUSTOM".into()));
        let mut neighbor = chunk(external, [item(6, -22., 0.).to_nbt().unwrap()]);
        neighbor.insert("fixture:large", Tag::ByteArray(vec![47; 1024 * 1024]));
        write(dir, external, &neighbor);
        write(
            dir,
            WEST,
            &chunk(WEST, [custom, active, hidden, mounted, custom_orb]),
        );
        // An inline item in a chunk with absent terrain remains inert.
        let unloaded = ChunkPos::new(1, 0);
        write(
            dir,
            unloaded,
            &chunk(unloaded, [item(7, 18., 0.).to_nbt().unwrap()]),
        );
    });
    let original = fixture.read(WEST);
    let sidecar = fixture.directory.join("c.-2.0.mcc");
    let side_bytes = fs::read(&sidecar).unwrap();
    let before = fs::read(fixture.path(EAST)).unwrap();
    let (world, executor) = fixture.try_open().unwrap();
    let items = world.drops(WEST, 0).items;
    assert_eq!(items.len(), 1);
    let ground = world.ground.get().unwrap();
    assert!(!ground.copied.as_ref().unwrap().writable(external));
    let mut orb = world.drops(WEST, 0).orbs.into_values().next().unwrap();
    assert_eq!(orb.uuid(), [8; 16]);
    assert!(!ground.copied.as_ref().unwrap().protects(orb.uuid()));
    let mut item = items.into_values().next().unwrap();
    assert_eq!(item.uuid(), [1; 16]);
    item.set_pickup_delay(45);
    ground
        .state
        .lock()
        .unwrap()
        .items
        .insert(WEST, Arc::new(vec![item]));
    orb.arrive_portal(crate::auxiliary::EntityPose {
        pos: [-6., 64., 8.5],
        ..Default::default()
    });
    ground
        .state
        .lock()
        .unwrap()
        .orbs
        .insert(WEST, Arc::new(vec![orb]));
    world.save_ground().unwrap();
    let result = fixture.read(WEST);
    for id in [2, 3, 4, 5] {
        assert_eq!(original.record_nbt([id; 16]), result.record_nbt([id; 16]));
    }
    assert_eq!(
        result.record_nbt([1; 16]).unwrap().get("PickupDelay"),
        Some(&Tag::Short(45))
    );
    let dropped = result.record_nbt([1; 16]).unwrap();
    assert_eq!(
        dropped.get("fixture:item"),
        original.record_nbt([1; 16]).unwrap().get("fixture:item")
    );
    let orb = result.record_nbt([8; 16]).unwrap();
    assert_eq!(orb.get("PortalCooldown"), Some(&Tag::Int(300)));
    let original_orb = original.record_nbt([8; 16]).unwrap();
    for key in ["fixture:orb", "Paper.ExpData"] {
        assert_eq!(orb.get(key), original_orb.get(key));
    }
    assert_eq!(fs::read(sidecar).unwrap(), side_bytes);
    assert_eq!(fs::read(fixture.path(EAST)).unwrap(), before);
    assert_eq!(fixture.read(external).entity_count(), 1);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn refuses_duplicate_old_version_ambiguous_legacy_and_invalid_paths_before_install() {
    for case in 0..5 {
        let fixture = Fixture::new(seed);
        let mut legacy = None;
        match case {
            0 => write(
                &fixture.directory,
                EAST,
                &chunk(EAST, [item(1, 2., 0.).to_nbt().unwrap()]),
            ),
            1 => {
                let mut future = fixture.read(WEST).into_nbt();
                future.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION + 1));
                write(&fixture.directory, WEST, &future);
            }
            2 => {
                let root: Compound = [
                    ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
                    ("Format", Tag::String(FORMAT.into())),
                    (
                        "Entities",
                        Tag::List(vec![Tag::Compound(item(1, -0.25, 0.5).to_nbt().unwrap())]),
                    ),
                ]
                .into_iter()
                .collect();
                let bytes = Compression::Gzip
                    .encode(&nbt::write_file(&root).unwrap())
                    .unwrap();
                fs::write(fixture.root.join("rustolia.items.dat"), &bytes).unwrap();
                legacy = Some(bytes);
            }
            3 => {
                std::os::unix::fs::symlink(fixture.original.join("r.-1.0.mca"), fixture.path(EAST))
                    .unwrap()
            }
            _ => fs::write(fixture.directory.join("r.2147483647.0.mca"), []).unwrap(),
        }
        let original = fs::read(fixture.path(WEST)).unwrap();
        let Err(error) = fixture.try_open() else {
            panic!("accepted invalid case {case}")
        };
        assert_eq!(fs::read(fixture.path(WEST)).unwrap(), original);
        if let Some(bytes) = legacy {
            assert!(error.to_string().contains("explicit migration required"));
            assert_eq!(
                fs::read(fixture.root.join("rustolia.items.dat")).unwrap(),
                bytes
            );
        }
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn stale_chunks_duplicate_live_ids_and_replaced_locks_cannot_partially_publish() {
    for case in 0..5 {
        let fixture = Fixture::new(seed);
        let (world, executor) = fixture.try_open().unwrap();
        let ground = world.ground.get().unwrap();
        {
            let mut state = ground.state.lock().unwrap();
            for list in std::mem::take(&mut state.items).into_values() {
                for item in list.iter() {
                    state.slices.remove(item.id());
                }
            }
        }
        let mut moved = item(1, 2., 0.);
        match case {
            0 => {
                let mut edited = fixture.read(WEST).into_nbt();
                edited.insert("test:stale", Tag::Byte(1));
                write(&fixture.directory, WEST, &edited);
            }
            1 => write(&fixture.directory, EAST, &chunk(EAST, [])),
            2 => ground.publish(vec![item(1, -0.25, 0.)]),
            3 => moved.set_age(i32::MAX),
            _ => {
                let lock = fixture.root.join("world/session.lock");
                fs::rename(&lock, fixture.root.join("previous.lock")).unwrap();
                fs::write(lock, []).unwrap();
            }
        }
        ground.publish(vec![moved]);
        let before = [WEST, EAST].map(|p| fs::read(fixture.path(p)).ok());
        assert!(world.save_ground().is_err(), "case {case}");
        assert_eq!([WEST, EAST].map(|p| fs::read(fixture.path(p)).ok()), before);
        executor.shutdown().unwrap();
    }
}

#[test]
fn refuses_excessive_region_count_and_does_not_truncate_roots() {
    let dir = tempfile::tempdir().unwrap();
    for x in 0..MAX_REGIONS {
        fs::write(dir.path().join(format!("r.{x}.0.mca")), []).unwrap()
    }
    assert_eq!(regions(dir.path()).unwrap().len(), MAX_REGIONS);
    fs::write(dir.path().join("r.-1.0.mca"), []).unwrap();
    assert!(regions(dir.path()).is_err());
    let large = [("test:oversize", Tag::ByteArray(vec![0; MAX_ROOT_BYTES]))]
        .into_iter()
        .collect();
    assert!(encode(&large).is_err());
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_orb_pickup_swaps_last_item_on_disk_and_retains_opaque_roots() {
    let fixture = Fixture::new(|dir| {
        let mut hidden = item(9, -8., 0.).to_nbt().unwrap();
        hidden.insert("Bukkit.visibleByDefault", Tag::Byte(0));
        let orb = Orb::new(2, [2; 16], 17, POS, [0.; 3])
            .unwrap()
            .to_nbt()
            .unwrap();
        let entry = |id, x| item(id, x, 0.).to_nbt().unwrap();
        write(
            dir,
            WEST,
            &chunk(
                WEST,
                [
                    entry(1, -12.),
                    hidden,
                    orb,
                    entry(3, -10.),
                    entry(4, -4.),
                    entry(5, -2.),
                ],
            ),
        );
    });
    let before = fixture.read(WEST);
    let original = fs::read(fixture.original.join("r.-1.0.mca")).unwrap();
    let live = |world: &World| {
        let mut items = world.drops(WEST, 0).items.into_values().collect::<Vec<_>>();
        items.sort_unstable_by_key(pickup::order);
        items.iter().map(|item| item.uuid()[0]).collect::<Vec<_>>()
    };
    let (world, executor) = fixture.try_open().unwrap();
    assert_eq!(live(&world), [1, 3, 4, 5]);
    let view = world.watch(WEST).unwrap().0;
    let profile = Profile {
        name: "Mixer".into(),
        id: [22; 16],
        properties: Vec::new(),
    };
    let slot = Roster::default()
        .reserve(&world, &profile)
        .unwrap()
        .unwrap();
    let area = PickupArea::new(CollisionBox::standing(POS));
    assert_eq!(
        world
            .pick_up_experience(&view, &slot, area, None)
            .unwrap()
            .points,
        17
    );
    assert_eq!(live(&world), [1, 3, 4, 5]);
    drop((view, slot));
    executor.shutdown().unwrap();
    world.save_ground().unwrap();
    drop(world);
    let persisted = fixture.read(WEST);
    assert_eq!(
        persisted
            .entities()
            .iter()
            .map(|v| v.uuid[0])
            .collect::<Vec<_>>(),
        [1, 9, 5, 3, 4]
    );
    assert_eq!(persisted.record_nbt([9; 16]), before.record_nbt([9; 16]));
    let (world, executor) = fixture.try_open().unwrap();
    assert_eq!(live(&world), [1, 5, 3, 4]);
    assert!(world.drops(WEST, 0).orbs.is_empty());
    executor.shutdown().unwrap();
    assert_eq!(
        fs::read(fixture.original.join("r.-1.0.mca")).unwrap(),
        original
    );
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn java_residents_remain_protected_in_donor_copies() -> io::Result<()> {
    let pose = crate::auxiliary::EntityPose {
        pos: POS,
        ..Default::default()
    };
    let mut tnt = EntityRecord::create("minecraft:tnt", [31; 16], pose)?;
    tnt.insert("fuse", Tag::Short(42));
    tnt.insert("block_state", Tag::String("minecraft:tnt".into()));
    let mut egg = EntityRecord::create("minecraft:egg", [32; 16], pose)?;
    egg.insert("Item", Item::new("egg", 1)?.compound(None));
    let fixture = Fixture::new(|dir| write(dir, WEST, &chunk(WEST, [tnt, egg])));
    let donor = fixture.original.join("r.-1.0.mca");
    let source = fs::read(&donor)?;
    let copy = fs::read(fixture.path(WEST))?;
    let (world, executor) = fixture.try_open()?;
    assert!(world.copied() && !world.in_place_java());
    let settings = crate::play::PlaySettings::default();
    let roster = Roster::default();
    world.install_mobs(
        &fixture.root,
        registry(),
        roster.entities(),
        &settings,
        false,
    )?;
    assert!(world.mobs.get().is_none());
    let ground = world.ground.get().unwrap();
    assert!(ground.has_identity([31; 16]) && ground.has_identity([32; 16]));
    assert!(
        ground
            .copied
            .as_ref()
            .unwrap()
            .java_trees
            .lock()
            .unwrap()
            .is_empty()
    );
    world.save_ground()?;
    executor.shutdown().unwrap();
    assert_eq!(fs::read(donor)?, source);
    assert_eq!(fs::read(fixture.path(WEST))?, copy);
    Ok(())
}

#[test]
fn mounted_external_terrain_and_entity_chunks_activate_and_checkpoint() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    let terrain = path.join("region");
    fs::rename(crate::play::world::tests::java_world(path), &terrain)?;
    let external = ChunkPos::new(0, 0);
    let mut terrain_fields = storage::flat_chunk(external).into_nbt();
    terrain_fields.insert("fixture:large", Tag::ByteArray(vec![42; 1024 * 1024]));
    write(&terrain, external, &terrain_fields);
    let entities = terrain.with_file_name("entities");
    let mut entity_fields = chunk(external, [item(19, 6.5, 0.).to_nbt().unwrap()]);
    entity_fields.insert("fixture:large", Tag::ByteArray(vec![59; 1024 * 1024]));
    write(&entities, external, &entity_fields);
    assert!(
        RegionFile::open(&terrain, external.into())?
            .entry(external)?
            .unwrap()
            .external
    );
    assert!(
        RegionFile::open(&entities, external.into())?
            .entry(external)?
            .unwrap()
            .external
    );

    let settings = crate::play::PlaySettings::default();
    let boot = || -> io::Result<_> {
        let mount = level::MountedJava::primary(path)?;
        let (mut world, executor) = World::open_java(mount, &settings)?;
        world.registry = Some(registry());
        world.install_ground(path, registry(), Default::default(), Default::default())?;
        Ok((world, executor))
    };
    let (world, executor) = boot()?;
    let (view, _) = world.watch(external)?;
    let mut active = world.drops(external, 0).items.into_values().next().unwrap();
    assert_eq!(active.uuid(), [19; 16]);
    active.set_pickup_delay(i16::MAX);
    world
        .ground
        .get()
        .unwrap()
        .state
        .lock()
        .unwrap()
        .items
        .insert(external, Arc::new(vec![active]));
    let portal =
        crate::chunk::BlockState::new("minecraft:nether_portal").with_property("axis", "x");
    assert!(world.set_block(&view, [1, 65, 0], portal.clone())?);
    world.save_ground_and_chunks(crate::play::PearlSave::All)?;
    assert!(!terrain.join("c.0.0.mcc").exists());
    assert!(entities.join("c.0.0.mcc").exists());
    drop(view);
    executor.shutdown().unwrap();
    drop(world);

    let (world, executor) = boot()?;
    let (view, _) = world.watch(external)?;
    assert_eq!(view.block([1, 65, 0]), Some(portal));
    let active = world.drops(external, 0).items.into_values().next().unwrap();
    assert_eq!(active.uuid(), [19; 16]);
    let bytes = RegionFile::open(&entities, external.into())?
        .read(external)?
        .unwrap();
    let root = decode(&bytes)?;
    assert_eq!(
        root.get("fixture:large"),
        entity_fields.get("fixture:large")
    );
    let saved = EntityChunk::from_nbt(external, root)?;
    assert_eq!(
        saved.record_nbt([19; 16]).unwrap().get("PickupDelay"),
        Some(&Tag::Short(i16::MAX))
    );
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn vacated_entity_chunks_release_checkpoint_capacity_and_external_payloads() -> io::Result<()> {
    let fixture = Fixture::new(|dir| {
        let mut west = chunk(WEST, [item(1, -8., 0.).to_nbt().unwrap()]);
        west.insert("fixture:large", Tag::ByteArray(vec![42; 1024 * 1024]));
        write(dir, WEST, &west);
        let legacy = ChunkPos::new(-2, 0);
        write(dir, legacy, &chunk(legacy, []));
    });
    let save = Save::open(&fixture.root)?;
    let mut store = Ground::new(
        &fixture.root,
        registry(),
        Default::default(),
        Default::default(),
    );
    let mut copied = Copied::load(&save, &mut store)?;
    assert_eq!(copied.slots.lock().unwrap().len(), 2);
    // Fill the remainder with protected slots. They count toward admission
    // but don't need physical region records to exercise the capacity limit.
    copied
        .blocked
        .extend((1..(MAX_CHUNKS - 1) as i32).map(|x| ChunkPos::new(x, 0)));
    assert_eq!(
        copied.blocked.len() + copied.slots.lock().unwrap().len(),
        MAX_CHUNKS
    );
    let old = store.state.get_mut().unwrap().items.remove(&WEST).unwrap();
    store.state.get_mut().unwrap().slices.remove(old[0].id());
    store.publish(vec![item(1, 0.25, 0.)]);
    copied.save(&save, &store, |_| unreachable!())?;
    assert_eq!(
        copied
            .slots
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [EAST]
    );
    assert!(!fixture.path(WEST).exists());
    assert!(!fixture.directory.join("c.-1.0.mcc").exists());
    assert!(fixture.read(EAST).find([1; 16]).is_some());

    drop(copied);
    let mut reopened = Ground::new(
        &fixture.root,
        registry(),
        Default::default(),
        Default::default(),
    );
    let copied = Copied::load(&save, &mut reopened)?;
    assert_eq!(
        copied
            .slots
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [EAST]
    );
    Ok(())
}

#[test]
fn mounted_non_v4_wither_skeleton_keeps_equipment_drop_chances() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    let terrain = path.join("region");
    fs::rename(crate::play::world::tests::java_world(path), &terrain)?;
    let mob = Mob::new(
        1,
        Kind::WitherSkeleton,
        crate::auxiliary::EntityPose {
            pos: POS,
            ..Default::default()
        },
        false,
    )?;
    let mut fields = mob.save();
    let uuid = [0x12; 16];
    fields.insert("UUID", Tag::IntArray(vec![0x12121212; 4]));
    let chances = Tag::Compound(
        [("mainhand", Tag::Float(0.25f32.to_bits()))]
            .into_iter()
            .collect(),
    );
    fields.insert("drop_chances", chances.clone());
    write(
        &terrain.with_file_name("entities"),
        WEST,
        &chunk(WEST, [fields]),
    );
    let settings = crate::play::PlaySettings::default();
    let (mut world, executor) = World::open_java(level::MountedJava::primary(path)?, &settings)?;
    world.registry = Some(registry());
    world.install_ground(path, registry(), Default::default(), Default::default())?;
    world.time = Some(crate::play::time::Time::start(
        path,
        &registry(),
        &world,
        None,
    )?);
    world.install_mobs(
        path,
        registry(),
        Roster::default().entities(),
        &settings,
        false,
    )?;
    let active = world.mob_snapshot(WEST);
    let restored = active
        .iter()
        .flat_map(|group| group.iter())
        .find(|resident| resident.uuid == uuid)
        .expect("mounted wither skeleton was not activated");
    assert_eq!(restored.equipped_item(0), mob.equipped_item(0));
    assert_eq!(restored.save().get("drop_chances"), Some(&chances));
    executor.shutdown().unwrap();
    Ok(())
}
