use super::*;
use crate::chunk::DATA_VERSION;
use crate::level::{ANVIL_VERSION, COPY_MARKER, saved::data as fields};
use crate::nbt::{Tag, encode_gzip_save, write_file};
use std::fs;
use tempfile::TempDir;

fn world() -> io::Result<TempDir> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("rustolia.terrain"),
        crate::generation::MARKER,
    )?;
    Ok(root)
}

#[test]
fn map_index_reserves_orphans_and_concurrent_allocations() -> io::Result<()> {
    let root = world()?;
    let dir = root.path();
    disk::write(dir, disk::INDEX, None, &data::index(2, None))?;
    let orphan = dir.join("data/minecraft/maps/9.dat");
    fs::write(&orphan, b"foreign")?;
    let maps = MapStore::open(dir)?;
    assert!(maps.get(9).is_err());
    let mut ids = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| maps.create(-65, 64)))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect::<io::Result<Vec<_>>>()
    })?;
    ids.sort_unstable();
    assert_eq!(ids, (10..18).collect::<Vec<_>>());
    assert!(maps.get(8)?.is_none());
    maps.save()?;
    assert_eq!(fs::read(&orphan)?, b"foreign");
    let maps = MapStore::open(dir)?;
    assert!(maps.loaded(10).is_none());
    let held = maps.get(10)?.unwrap();
    assert_eq!((held.x, held.z), (-128, 128));
    maps.save()?;
    maps.save()?;
    assert!(Arc::ptr_eq(&held, &maps.loaded(10).unwrap()));
    drop(held);
    maps.save()?;
    maps.save()?;
    assert!(maps.loaded(10).is_none());
    assert_eq!(maps.create(0, 0)?, 18);
    let file = dir.join("data/minecraft/maps/18.dat");
    fs::write(&file, b"foreign")?;
    assert!(maps.save().is_err());
    assert_eq!(fs::read(&file)?, b"foreign");
    assert_eq!(data::last_id(&disk::read(dir, disk::INDEX)?.unwrap())?, 17);
    fs::remove_file(file)?;
    maps.save()?;
    assert_eq!(data::last_id(&disk::read(dir, disk::INDEX)?.unwrap())?, 18);
    Ok(())
}

#[test]
fn map_index_exhaustion_and_write_limits_leave_previous_counter_intact() -> io::Result<()> {
    let root = world()?;
    let dir = root.path();
    let index = data::index(i32::MAX, None);
    disk::write(dir, disk::INDEX, None, &index)?;
    let maps = MapStore::open(dir)?;
    assert!(maps.create(0, 0).is_err());
    maps.save()?;
    let mut oversized = index.clone();
    let limit = crate::nbt::Limits::default().max_bytes as usize;
    oversized.insert("extension", Tag::ByteArray(vec![0; limit]));
    assert!(disk::write(dir, disk::INDEX, Some(&index), &oversized).is_err());
    assert_eq!(disk::read(dir, disk::INDEX)?, Some(index));
    Ok(())
}

#[test]
fn copied_map_paint_preserves_extensions_and_original_files() -> io::Result<()> {
    let wrapper = tempfile::tempdir()?;
    let dir = wrapper.path();
    fs::write(dir.join("rustolia.copy"), COPY_MARKER)?;
    let copy = dir.join("world");
    let files = copy.join("data/minecraft/maps");
    fs::create_dir_all(&files)?;
    let version = [("Id", Tag::Int(DATA_VERSION))].into_iter().collect();
    let metadata = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Version", Tag::Compound(version)),
        ("version", Tag::Int(ANVIL_VERSION)),
    ]
    .into_iter()
    .collect();
    let level = [("Data", Tag::Compound(metadata))].into_iter().collect();
    fs::write(copy.join("level.dat"), encode_gzip_save(&level)?)?;
    let mut original =
        MapData::fresh(1, 2, 1, false, true, "minecraft:the_nether".into()).encode(None);
    let Some(Tag::Compound(content)) = original.get_mut("data") else {
        panic!()
    };
    content.insert("UUIDMost", Tag::Long(123));
    content.insert("UUIDLeast", Tag::Long(-456));
    content.insert("custom", Tag::IntArray(vec![42]));
    let mut index = data::index(10, None);
    index.insert("extra", Tag::Byte(1));
    let raw = write_file(&original).unwrap();
    let compressed = encode_gzip_save(&index)?;
    fs::write(files.join("4.dat"), &raw)?;
    fs::write(files.join(disk::INDEX), &compressed)?;
    let maps = MapStore::open(dir)?;
    let held = maps.get(4)?.unwrap();
    assert!(maps.paint(4, &[(1, 7), (data::PIXELS, 0)]).is_err());
    assert!(Arc::ptr_eq(&held, &maps.loaded(4).unwrap()));
    assert!(maps.paint(4, &[(1, 7), (data::PIXELS - 1, 255)])?);
    assert_eq!(held.colors[1], 0);
    assert_eq!(maps.loaded(4).unwrap().colors[1], 7);
    assert!(!maps.paint(4, &[(1, 7)])?);
    assert_eq!(maps.scale(4)?, Some(11));
    maps.save()?;
    assert_eq!(fs::read(files.join("4.dat"))?, raw);
    assert_eq!(fs::read(files.join(disk::INDEX))?, compressed);
    let edited = disk::read(dir, "4.dat")?.unwrap();
    for key in ["custom", "UUIDMost", "UUIDLeast"] {
        assert_eq!(fields(&edited)?.get(key), fields(&original)?.get(key));
    }
    assert_eq!(
        disk::read(dir, disk::INDEX)?.unwrap().get("extra"),
        Some(&Tag::Byte(1))
    );
    let maps = MapStore::open(dir)?;
    assert_eq!(maps.get(4)?.unwrap().colors[data::PIXELS - 1], 255);
    let fresh = maps.get(11)?.unwrap();
    assert_eq!(fresh.dimension, "minecraft:the_nether");
    assert_eq!(
        (fresh.scale, fresh.tracking, fresh.unlimited, fresh.locked),
        (2, false, true, false)
    );
    assert!(fresh.colors.iter().all(|&pixel| pixel == 0));
    Ok(())
}

#[cfg(unix)]
#[test]
fn maps_refuse_symbolic_links_at_open_and_save() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let root = world()?;
    let dir = root.path();
    let outside = tempfile::tempdir()?;
    let maps = MapStore::open(dir)?;
    maps.create(0, 0)?;
    let parent = dir.join("data/minecraft");
    fs::create_dir_all(&parent)?;
    symlink(outside.path(), parent.join("maps"))?;
    assert!(MapStore::open(dir).is_err());
    assert!(maps.save().is_err());
    assert_eq!(fs::read_dir(outside.path())?.count(), 0);
    fs::remove_file(parent.join("maps"))?;
    maps.save()?;
    let file = parent.join("maps/0.dat");
    let target = outside.path().join("file");
    fs::rename(&file, &target)?;
    let before = fs::read(&target)?;
    symlink(&target, &file)?;
    assert!(MapStore::open(dir).is_err());
    assert!(maps.paint(0, &[(0, 12)])?);
    assert!(maps.save().is_err());
    assert_eq!(fs::read(target)?, before);
    Ok(())
}

#[test]
fn locked_map_keeps_current_pixels_and_banners_without_frame_records() -> io::Result<()> {
    fn compound<const N: usize>(fields: [(&str, Tag); N]) -> Tag {
        Tag::Compound(fields.into_iter().collect())
    }
    let root = world()?;
    let dir = root.path();
    let mut original = MapData::fresh(0, 0, 2, false, true, "minecraft:the_end".into());
    // A copied map can have a non-grid-aligned center.
    original.x = -9;
    original.z = 5;
    let mut saved = original.encode(None);
    let Some(Tag::Compound(content)) = saved.get_mut("data") else {
        panic!()
    };
    let pos = Tag::IntArray(vec![1, 64, 2]);
    let name = compound([("text", Tag::String("Fort".into())), ("bold", Tag::Byte(1))]);
    let marker = compound([
        ("pos", pos.clone()),
        ("color", Tag::String("blue".into())),
        ("name", name),
    ]);
    let frame = compound([
        ("pos", Tag::IntArray(vec![2, 62, 3])),
        ("rotation", Tag::Int(90)),
        ("entity_id", Tag::Int(15)),
    ]);
    // MapBanner.getId is the position, so the last duplicate wins.
    content.insert(
        "banners",
        Tag::List(vec![compound([("pos", pos)]), marker.clone()]),
    );
    content.insert("frames", Tag::List(vec![frame]));
    content.insert("extension", Tag::Int(93));
    disk::write(dir, "5.dat", None, &saved)?;

    let maps = MapStore::open(dir)?;
    assert_eq!(maps.lock_map(1)?, None);
    assert!(maps.paint(5, &[(128, 17)])?);
    assert_eq!(maps.lock_map(5)?, Some(6));
    assert!(maps.paint(5, &[(128, 64)])?);
    assert!(!maps.paint(6, &[(128, 88)])?);
    original.locked = true;
    original.colors[128] = 17;
    assert_eq!(maps.loaded(6).as_deref(), Some(&original));
    maps.save()?;

    let locked = disk::read(dir, "6.dat")?.unwrap();
    let content = fields(&locked)?;
    assert_eq!(content.get("banners"), Some(&Tag::List(vec![marker])));
    assert!(content.get("frames").is_none());
    assert!(content.get("extension").is_none());
    let source = disk::read(dir, "5.dat")?.unwrap();
    for key in ["banners", "frames", "extension"] {
        assert_eq!(fields(&source)?.get(key), fields(&saved)?.get(key));
    }
    let maps = MapStore::open(dir)?;
    assert_eq!(maps.get(6)?.as_deref(), Some(&original));
    assert_eq!(maps.get(5)?.unwrap().colors[128], 64);
    assert_eq!(maps.create(0, 0)?, 7);
    Ok(())
}
