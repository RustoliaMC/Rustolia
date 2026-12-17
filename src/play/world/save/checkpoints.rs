//! Exercise copied chunk publication without requiring a recipe or registry.
//! Stand in for the timer owner at the point it marks the publication dirty.
use super::*;
use crate::nbt::{Compound, Tag};

const WEST: ChunkPos = ChunkPos::new(-1, 0);
const EAST: ChunkPos = ChunkPos::new(0, 0);

fn timed(key: ChunkPos, remaining: i32) -> ChunkData {
    let x = key.x * 16 + 8;
    let state = BlockState::new("minecraft:furnace")
        .with_property("facing", "north")
        .with_property("lit", "true");
    let mut chunk = storage::flat_chunk(key);
    chunk.set_block(x, 64, 8, state).unwrap();
    let furnace = [
        ("id", Tag::String("minecraft:furnace".into())),
        ("x", Tag::Int(x)),
        ("y", Tag::Int(64)),
        ("z", Tag::Int(8)),
        ("lit_time_remaining", Tag::Int(remaining)),
        ("Items", Tag::List(Vec::new())),
    ]
    .into_iter()
    .collect();
    let mut fields = chunk.into_nbt();
    fields.insert("block_entities", Tag::List(vec![Tag::Compound(furnace)]));
    fields.insert("fixture:opaque", Tag::Double(0x7ff8_0000_0000_0001));
    ChunkData::from_nbt(fields).unwrap()
}

fn replace(dir: &Path, pos: ChunkPos, data: &Compound) -> io::Result<()> {
    storage::replace_inline(
        dir,
        RegionChunk {
            chunk: pos,
            timestamp: 1,
            compression: Compression::None,
            bytes: &nbt::write_file(data).unwrap(),
        },
    )
}

fn read(dir: &Path, pos: ChunkPos) -> io::Result<Compound> {
    Ok(RegionFile::open(dir, pos.into())?
        .read_chunk(pos)?
        .unwrap()
        .into_nbt())
}

fn fixture(root: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let input = root.join("source");
    fs::create_dir(&input)?;
    let original = crate::play::world::tests::java_world(&input);
    for pos in [WEST, EAST] {
        replace(&original, pos, &timed(pos, 40).into_nbt())?;
    }
    let world = level::copy_world(&input, root.join("copy"))?;
    let copied = level::dimension_path(&world, "minecraft:overworld")?.join("region");
    Ok((original, copied))
}

#[test]
fn copied_timer_checkpoint_rejects_stale_disk_across_view_reload() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (original, copied) = fixture(dir.path())?;
    let (world, executor) = World::open(&dir.path().join("copy"), TickRate::new(100.).unwrap())?;
    let (view, _) = world.watch(WEST)?;
    let update = |remaining| {
        let dirty = world.dirty.clone();
        world.call(WEST, move |chunks| {
            let loaded = chunks.get_mut(&WEST).unwrap();
            loaded.replace(Arc::new(timed(WEST, remaining)));
            dirty.mark(WEST, loaded);
        })
    };
    update(39)?;
    assert!(world.save.unchanged(WEST)?);
    world.save_chunks()?;
    let durable = read(&copied, WEST)?;
    assert_eq!(durable, timed(WEST, 39).into_nbt());

    update(38)?;
    let mut external = durable.clone();
    external.insert("fixture:opaque", Tag::Double(0x7ff8_0000_0000_0002));
    replace(&copied, WEST, &external)?;
    assert!(!world.save.unchanged(WEST)?);
    assert!(world.save_chunks().is_err());
    assert_eq!(read(&copied, WEST)?, external);

    let neighbor = ChunkPos::new(2, 0);
    let (other, _) = world.watch(neighbor)?;
    drop(view);
    world.call(neighbor, |_| ())?;
    assert!(world.call(neighbor, |chunks| !chunks.contains_key(&WEST))?);
    let (again, _) = world.watch(WEST)?;
    assert_eq!(
        again.chunk(WEST).unwrap().to_nbt(),
        timed(WEST, 38).into_nbt()
    );
    assert!(world.save_chunks().is_err());
    assert_eq!(read(&copied, WEST)?, external);

    replace(&copied, WEST, &durable)?;
    world.save_chunks()?;
    assert_eq!(read(&copied, WEST)?, timed(WEST, 38).into_nbt());
    assert_eq!(read(&original, WEST)?, timed(WEST, 40).into_nbt());
    drop((again, other));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn copied_timer_checkpoint_cannot_revert_an_uninstalled_edit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, copied) = fixture(dir.path())?;
    let (world, executor) = World::open(&dir.path().join("copy"), TickRate::new(100.).unwrap())?;
    let (view, _) = world.watch(WEST)?;
    let dirty = world.dirty.clone();
    world.call(WEST, move |chunks| {
        let loaded = chunks.get_mut(&WEST).unwrap();
        loaded.replace(Arc::new(timed(WEST, 39)));
        dirty.mark(WEST, loaded);
    })?;
    // A later notification failure must not undo a completed installation.
    let applied = timed(WEST, 38);
    let receipt = world.save.stage_edit(&[&applied])?;
    assert!(!world.save.unchanged(WEST)?);
    let notification = receipt.commit(&world, WEST, move |chunks, installed| {
        chunks.get_mut(&WEST).unwrap().replace(Arc::new(applied));
        installed.done();
        Err::<(), _>(io::Error::other("failed post-install notification"))
    })?;
    assert!(notification.is_err());
    assert!(world.save.unchanged(WEST)?);

    // Losing the owner between disk publication and dispatch leaves the
    // previous dirty timer pinned. Neither a menu nor a save can replay it.
    let staged = timed(WEST, 37);
    let receipt = world.save.stage_edit(&[&staged])?;
    executor.shutdown().unwrap();
    assert!(receipt.commit(&world, WEST, |_, _| ()).is_err());
    assert_eq!(
        view.chunk(WEST).unwrap().to_nbt(),
        timed(WEST, 38).into_nbt()
    );
    assert!(world.save.stage(&[&timed(WEST, 36)], &[])?.is_none());
    assert!(world.save_chunks().is_err());
    assert_eq!(read(&copied, WEST)?, staged.into_nbt());
    Ok(())
}

#[test]
fn copied_timer_pair_advances_both_baselines_only_after_success() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, copied) = fixture(dir.path())?;
    let save = Save::open(&dir.path().join("copy"))?;
    let dirty = Dirty::default();
    let published: Vec<_> = save
        .load(WEST, None)?
        .into_iter()
        .filter(|entry| entry.editable)
        .map(|entry| entry.publish_with_origin(&dirty).0)
        .collect();
    let [west, east] = [WEST, EAST].map(|pos| timed(pos, 39));
    replace(&copied, EAST, &timed(EAST, 42).into_nbt())?;
    assert!(save.write_pair(&west, &east).is_err());
    assert_eq!(read(&copied, WEST)?, timed(WEST, 40).into_nbt());
    assert_eq!(read(&copied, EAST)?, timed(EAST, 42).into_nbt());
    replace(&copied, EAST, &timed(EAST, 40).into_nbt())?;
    save.write_pair(&west, &east)?;
    for pos in [WEST, EAST] {
        let next = timed(pos, 38);
        assert!(save.unchanged(pos)?);
        save.write(&next)?;
        assert_eq!(read(&copied, pos)?, next.into_nbt());
    }
    // A spent baseline does not keep either publication alive. A later
    // load prunes the weak entries before a new owner attaches the data.
    drop(published);
    assert!(
        save.copies
            .lock()
            .unwrap()
            .values()
            .all(|entry| entry.publication.upgrade().is_none())
    );
    drop(save.load(WEST, None)?);
    assert!(save.copies.lock().unwrap().is_empty());
    Ok(())
}
