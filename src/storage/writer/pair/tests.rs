use super::*;

const PAIR: [ChunkPos; 2] = [ChunkPos::new(-1, -33), ChunkPos::new(0, -33)];

fn record(chunk: ChunkPos, bytes: &[u8]) -> RegionChunk<'_> {
    RegionChunk {
        chunk,
        timestamp: 123,
        compression: Compression::None,
        bytes,
    }
}

fn records() -> [RegionChunk<'static>; 2] {
    [record(PAIR[0], b"west"), record(PAIR[1], b"east")]
}

fn paths(directory: &Path) -> [PathBuf; 2] {
    PAIR.map(|pos| directory.join(RegionPos::from(pos).name()))
}

fn seed(directory: &Path, mask: u8) -> [Option<Vec<u8>>; 2] {
    for (i, pos) in PAIR.into_iter().enumerate() {
        if mask & (1 << i) != 0 {
            replace_inline(directory, record(pos, b"original")).unwrap();
        }
    }
    paths(directory).map(|path| fs::read(path).ok())
}

fn interrupt(directory: &Path, published: usize) {
    let scratch = prepare(directory, &grouped(records()).unwrap()).unwrap();
    let journal = directory.join(ACTIVE);
    fs::rename(scratch.path(), &journal).unwrap();
    sync_directory(directory).unwrap();
    for (dest, name) in paths(directory)
        .into_iter()
        .zip((0..).map(pending))
        .take(published)
    {
        fs::rename(journal.join(name), dest).unwrap();
    }
}

#[test]
fn recovers_every_publication_boundary_and_missing_region_combination() {
    for mask in 0..4 {
        for published in 0..=2 {
            let dir = tempfile::tempdir().unwrap();
            let before = seed(dir.path(), mask);
            interrupt(dir.path(), published);
            for _ in 0..2 {
                PairJournal::open(dir.path()).unwrap();
                assert_eq!(paths(dir.path()).map(|path| fs::read(path).ok()), before);
                assert_eq!(
                    fs::read_dir(dir.path()).unwrap().count(),
                    mask.count_ones() as usize
                );
            }
        }
    }
}

#[test]
fn second_interruption_during_rollback_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let before = seed(dir.path(), 3);
    interrupt(dir.path(), 2);
    let [first, _] = paths(dir.path());
    let restored = dir.path().join("copy");
    fs::hard_link(
        dir.path().join(ACTIVE).join(first.file_name().unwrap()),
        &restored,
    )
    .unwrap();
    fs::rename(restored, first).unwrap();
    PairJournal::open(dir.path()).unwrap();
    assert_eq!(paths(dir.path()).map(|path| fs::read(path).ok()), before);
}

#[test]
fn corrupt_pending_write_never_rolls_back_just_one_region() {
    for case in 0..6 {
        let dir = tempfile::tempdir().unwrap();
        seed(dir.path(), 3);
        interrupt(dir.path(), 2);
        let journal = dir.path().join(ACTIVE);
        let [_, second] = paths(dir.path());
        let backup = journal.join(second.file_name().unwrap());
        match case {
            0 => fs::remove_file(backup).unwrap(),
            1 => fs::write(backup, b"corrupt backup").unwrap(),
            2 => fs::write(second, b"unrelated file").unwrap(),
            3 => fs::write(journal.join("unrelated"), b"keep").unwrap(),
            4 => {
                let mut manifest = fs::read(journal.join(MANIFEST)).unwrap();
                manifest[9] ^= 1;
                fs::write(journal.join(MANIFEST), manifest).unwrap();
            }
            _ => fs::write(journal.join(pending(1)), b"unrelated pending file").unwrap(),
        }
        let before = paths(dir.path()).map(|path| fs::read(path).unwrap());
        assert!(PairJournal::open(dir.path()).is_err());
        assert!(journal.exists());
        assert_eq!(
            paths(dir.path()).map(|path| fs::read(path).unwrap()),
            before
        );
    }
}

#[test]
fn same_region_keeps_unrelated_external_and_compressed_records() {
    let dir = tempfile::tempdir().unwrap();
    let a = PAIR[0];
    let b = ChunkPos::new(-32, -64);
    let c = ChunkPos::new(-31, -64);
    let d = ChunkPos::new(-30, -64);
    let region = RegionPos::from(a);
    let large = vec![42; 255 * SECTOR - 4];
    let mut kept = record(c, b"untouched");
    kept.compression = Compression::Lz4;
    kept.timestamp = 9001;
    write_new_region(
        dir.path(),
        region,
        [record(a, b"old"), kept, record(d, &large)],
    )
    .unwrap();
    let journal = PairJournal::open(dir.path()).unwrap();
    let mut snapshot = RegionFile::open(dir.path(), region).unwrap();
    journal
        .replace(dir.path(), [record(a, b"new"), record(b, b"inserted")])
        .unwrap();
    assert_eq!(snapshot.read(a).unwrap().unwrap(), b"old");
    assert_eq!(snapshot.read(b).unwrap(), None);
    let mut file = RegionFile::open(dir.path(), region).unwrap();
    assert_eq!(file.read(a).unwrap().unwrap(), b"new");
    assert_eq!(file.read(b).unwrap().unwrap(), b"inserted");
    assert_eq!(file.entry(c).unwrap().unwrap().timestamp, 9001);
    assert_eq!(
        file.entry(c).unwrap().unwrap().compression,
        Compression::Lz4
    );
    assert_eq!(file.read(c).unwrap().unwrap(), b"untouched");
    assert!(file.entry(d).unwrap().unwrap().external);
    assert_eq!(file.read(d).unwrap().unwrap(), large);
    let before = fs::read(dir.path().join(region.name())).unwrap();
    assert!(
        journal
            .replace(
                dir.path(),
                [record(a, b"duplicate"), record(a, b"duplicate")]
            )
            .is_err()
    );
    assert_eq!(fs::read(dir.path().join(region.name())).unwrap(), before);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn concurrent_disjoint_commits_retire_their_own_backups() {
    let dir = tempfile::tempdir().unwrap();
    let journal = PairJournal::open(dir.path()).unwrap();
    std::thread::scope(|scope| {
        for z in 0..6 {
            let journal = &journal;
            let root = dir.path();
            scope.spawn(move || {
                let [a, b] = PAIR.map(|p| ChunkPos::new(p.x, z * 32));
                for generation in 0u8..3 {
                    journal
                        .replace(root, [record(a, &[generation]), record(b, &[generation])])
                        .unwrap();
                }
            });
        }
    });
    PairJournal::open(dir.path()).unwrap();
    for z in 0..6 {
        for pos in PAIR.map(|p| ChunkPos::new(p.x, z * 32)) {
            let mut file = RegionFile::open(dir.path(), pos.into()).unwrap();
            assert_eq!(file.read(pos).unwrap().unwrap(), [2]);
        }
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 12);
}

#[cfg(unix)]
#[test]
fn symlinked_journals_and_destinations_are_rejected() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let active = dir.path().join(ACTIVE);
    symlink(outside.path(), &active).unwrap();
    assert!(PairJournal::open(dir.path()).is_err());
    fs::remove_file(active).unwrap();
    let journal = PairJournal::open(dir.path()).unwrap();
    let [first, second] = paths(dir.path());
    let target = outside.path().join("protected");
    fs::write(&target, b"preserve").unwrap();
    symlink(&target, &second).unwrap();
    assert!(journal.replace(dir.path(), records()).is_err());
    assert!(!first.exists());
    assert!(second.is_symlink());
    assert_eq!(fs::read(target).unwrap(), b"preserve");
}

#[test]
fn grouped_checkpoint_rolls_back_all_regions_and_commits_all_local_slots() {
    let chunks = [-33, -32, -31, 0, 1, 32].map(|x| ChunkPos::new(x, -1));
    for count in 0..=4 {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        replace_inline(root, record(chunks[0], b"prior")).unwrap();
        let records = || chunks.map(|p| record(p, b"later"));
        let groups = grouped(records()).unwrap();
        let scratch = prepare(root, &groups).unwrap();
        let journal = root.join(ACTIVE);
        fs::rename(scratch.path(), &journal).unwrap();
        for (i, (p, _)) in groups.iter().enumerate().take(count) {
            fs::rename(journal.join(pending(i)), root.join(p.name())).unwrap();
        }
        let resumed = PairJournal::open(root).unwrap();
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
        assert_eq!(
            RegionFile::open(root, chunks[0].into())
                .unwrap()
                .read(chunks[0])
                .unwrap()
                .unwrap(),
            b"prior"
        );
        resumed.replace_many(root, records()).unwrap();
        for p in chunks {
            assert_eq!(
                RegionFile::open(root, p.into())
                    .unwrap()
                    .read(p)
                    .unwrap()
                    .unwrap(),
                b"later"
            );
        }
    }
}

#[test]
fn external_transitions_are_atomic_and_recover_at_each_publication_boundary() {
    let pos = PAIR[0];
    let region = pos.into();
    let large_before = vec![42; 255 * SECTOR - 4];
    let large_after = vec![88; 255 * SECTOR - 3];
    for (before, after) in [
        (b"inline".as_slice(), large_after.as_slice()),
        (large_before.as_slice(), large_after.as_slice()),
        (large_before.as_slice(), b"inline".as_slice()),
    ] {
        for published in 0..=2 {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_new_region(root, region, [record(pos, before)]).unwrap();
            let sidecar = external_path(root, pos);
            let original_sidecar = fs::read(&sidecar).ok();
            let original_region = fs::read(root.join(region.name())).unwrap();
            let groups = grouped([record(pos, after)]).unwrap();
            let scratch = prepare(root, &groups).unwrap();
            let journal = root.join(ACTIVE);
            fs::rename(scratch.path(), &journal).unwrap();

            let changes = read_manifest(&journal).unwrap();
            assert_eq!(changes.len(), 2);
            for (i, change) in changes.into_iter().enumerate().take(published) {
                let dest = root.join(change.target.name());
                if change.after.is_some() {
                    fs::rename(journal.join(pending(i)), dest).unwrap();
                } else {
                    fs::remove_file(dest).unwrap();
                }
            }

            let resumed = PairJournal::open(root).unwrap();
            assert_eq!(fs::read(root.join(region.name())).unwrap(), original_region);
            assert_eq!(fs::read(&sidecar).ok(), original_sidecar);
            let mut pinned = RegionFile::open(root, region).unwrap();
            pinned.pin_external(pos).unwrap();
            resumed.replace_many(root, [record(pos, after)]).unwrap();
            assert_eq!(pinned.read(pos).unwrap().unwrap(), before);
            let mut reopened = RegionFile::open(root, region).unwrap();
            assert_eq!(reopened.read(pos).unwrap().unwrap(), after);
            assert_eq!(sidecar.exists(), after.len() + 5 > 255 * SECTOR);
        }
    }
}
