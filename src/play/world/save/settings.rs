//! The same dimension-local snapshot supplies the play border anchor,
//! difficulty and weather. Opening the copy does not rewrite these files.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::properties::Difficulty;

fn nested<const N: usize>(fields: [(&str, Tag); N]) -> Tag {
    Tag::Compound(fields.into_iter().collect())
}

fn saved(data: Tag) -> Vec<u8> {
    let root: Compound = [("DataVersion", Tag::Int(DATA_VERSION)), ("data", data)]
        .into_iter()
        .collect();
    Compression::Gzip
        .encode(&nbt::write_file(&root).unwrap())
        .unwrap()
}

fn overrides() -> Vec<u8> {
    saved(nested([
        ("game_time", Tag::Long(1300)),
        ("game_type", Tag::Int(0)),
        ("initialized", Tag::Byte(1)),
        (
            "spawn",
            nested([
                ("pos", Tag::IntArray(vec![-7, 64, 8])),
                ("yaw", Tag::Float(0)),
                ("pitch", Tag::Float(0)),
            ]),
        ),
        (
            "difficulty_settings",
            nested([
                ("difficulty", Tag::String("hard".into())),
                ("locked", Tag::Byte(1)),
                ("hardcore", Tag::Byte(0)),
            ]),
        ),
    ]))
}

#[test]
fn copied_save_uses_dimension_clock_and_weather_without_rewriting_the_files() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let original = crate::play::world::tests::java_world(source.path()).with_file_name("data");
    let directory = target.path().join("copy");
    let double = |n: f64| Tag::Double(n.to_bits());
    let files = [
        ("paper/level_overrides.dat", overrides()),
        (
            "minecraft/world_border.dat",
            saved(nested([
                ("center_x", double(-17.)),
                ("center_z", double(18.5)),
                ("size", double(2048.)),
                ("lerp_target", double(1024.)),
                ("lerp_time", Tag::Long(1000)),
                ("warning_blocks", Tag::Int(2)),
                ("warning_time", Tag::Int(400)),
                ("safe_zone", double(5.)),
                ("damage_per_block", double(0.25)),
            ])),
        ),
        (
            "minecraft/weather.dat",
            saved(nested([
                ("clear_weather_time", Tag::Int(0)),
                ("rain_time", Tag::Int(1200)),
                ("thunder_time", Tag::Int(1000)),
                ("raining", Tag::Byte(1)),
                ("thundering", Tag::Byte(1)),
            ])),
        ),
    ];
    for (name, bytes) in &files {
        let path = original.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let world = level::copy_world(source.path(), &directory).unwrap();
    let data = level::dimension_path(world, "minecraft:overworld")
        .unwrap()
        .join("data");
    for _ in 0..2 {
        let save = Save::open(&directory).unwrap();
        assert_eq!(save.difficulty, Some((Difficulty::Hard, true)));
        assert_eq!(save.border.initial_game_time(), 1300);
        let state = save.border.at(1550);
        assert_eq!((state.lerp_time, state.size), (750, 1792.));
        assert_eq!(save.weather.clock.data.initial_levels(), (1., 1.));
        assert_eq!(save.weather.clock.data.thunder_time, 1000);
        for (name, bytes) in &files {
            assert_eq!(fs::read(original.join(name)).unwrap(), *bytes);
            assert_eq!(fs::read(data.join(name)).unwrap(), *bytes);
        }
    }
    for (name, bytes) in &files[1..] {
        let path = data.join(name);
        fs::write(&path, b"broken").unwrap();
        assert!(Save::open(&directory).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"broken");
        fs::write(&path, bytes).unwrap();
    }
}

#[test]
fn copied_dimension_edits_keep_shared_locks_and_leave_donor_untouched() -> io::Result<()> {
    use level::BuiltinDimension::{End, Nether};
    let source = tempfile::tempdir()?;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("copy");
    let primary = crate::play::world::tests::java_world(source.path());
    let orig = level::dimension_path(source.path(), Nether.id())?;
    let key = ChunkPos::new(-1, 0);
    let name = RegionPos::from(key).name();
    let region = orig.join("region");
    fs::create_dir_all(&region)?;
    let chunk = ChunkData::new_flat(key, 0, 16, &[], "minecraft:nether_wastes")
        .map_err(io::Error::other)?;
    storage::write_new_chunks(&region, key.into(), &[chunk], Compression::Gzip, 71)?;
    fs::create_dir_all(orig.join("data/paper"))?;
    fs::write(orig.join("data/paper/level_overrides.dat"), overrides())?;
    let donor = fs::read(region.join(&name))?;
    let original_overworld = fs::read(primary.join(&name))?;
    let inner = level::copy_world(source.path(), &root)?;
    let path = level::dimension_path(&inner, Nether.id())?;
    let settings = PlaySettings::default();
    let (world, main) = World::configured(&root, &settings)?;
    assert!(world.open_copied_dimension(&settings, End)?.is_none());
    assert!(!level::dimension_path(&inner, End.id())?.try_exists()?);
    let (nether, executor) = world.open_copied_dimension(&settings, Nether)?.unwrap();
    assert!(world.open_copied_dimension(&settings, Nether).is_err());
    assert_eq!(nether.dimension(), Nether);
    assert_eq!(nether.spawn().chunk(), key);
    assert_eq!(nether.save.copied_entities(&root)?, path.join("entities"));
    main.shutdown().unwrap();
    drop(world);
    assert!(SessionLock::is_locked(&inner)?);
    assert!(Save::open(&root).is_err());
    let (view, chunks) = nether.watch(key)?;
    assert!(
        chunks
            .iter()
            .all(|c| c.min_section_y() == 0 && c.sections().len() == 16)
    );
    let state = BlockState::new("minecraft:obsidian");
    assert!(nether.set_block(&view, [-7, 63, 8], state.clone())?);
    assert!(!nether.set_block(&view, [0, 63, 8], state.clone())?);
    drop(view);
    executor.shutdown().unwrap();
    drop(nether);
    assert!(!SessionLock::is_locked(&inner)?);
    assert!(!path.join("region/r.0.0.mca").try_exists()?);
    let mut saved_region = RegionFile::open(path.join("region"), key.into())?;
    assert_eq!(
        saved_region.read_chunk(key)?.unwrap().block(-7, 63, 8),
        Some(&state)
    );
    assert_eq!(fs::read(region.join(&name))?, donor);
    let overworld = level::dimension_path(&inner, level::BuiltinDimension::Overworld.id())?;
    assert_eq!(
        fs::read(overworld.join("region").join(name))?,
        original_overworld
    );
    Ok(())
}
