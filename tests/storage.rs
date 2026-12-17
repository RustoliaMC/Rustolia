use rustolia::region::ChunkPos;
use rustolia::storage::{
    Compression, RegionChunk, RegionFile, RegionPos, SECTOR, write_new_region,
};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const REGION: RegionPos = RegionPos { x: -1, z: 1 };
const FIRST: ChunkPos = ChunkPos::new(-32, 63);
const LAST: ChunkPos = ChunkPos::new(-1, 63);
const CODECS: [Compression; 4] = [
    Compression::Gzip,
    Compression::Deflate,
    Compression::None,
    Compression::Lz4,
];

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "region-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn record(chunk: ChunkPos, bytes: &[u8]) -> RegionChunk<'_> {
    RegionChunk {
        chunk,
        timestamp: u32::MAX,
        compression: Compression::None,
        bytes,
    }
}

fn payload() -> Vec<u8> {
    let mut seed = 0xadd0_2ef3u32;
    (0..160_000)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if i < 65_536 {
                (seed >> 24) as u8
            } else {
                (i & 63) as u8
            }
        })
        .collect()
}

#[test]
fn compression_checks_lengths_checksums_and_truncation() {
    let input = payload();
    for codec in CODECS {
        let mut encoded = codec.encode(&input).unwrap();
        assert_eq!(codec.decode(&encoded, input.len()).unwrap(), input);
        assert!(codec.decode(&encoded, input.len() - 1).is_err());
        assert_eq!(
            codec.decode(&codec.encode(&[]).unwrap(), 0).unwrap(),
            Vec::<u8>::new()
        );
        if codec != Compression::None {
            for size in [0, 1, encoded.len() / 2, encoded.len() - 1] {
                assert!(
                    codec.decode(&encoded[..size], input.len()).is_err(),
                    "{codec:?} {size}"
                );
            }
            let middle = encoded.len() / 2;
            encoded[middle] ^= 1;
            assert!(codec.decode(&encoded, input.len()).is_err());
        }
    }
}

#[test]
fn zlib_allows_zero_padding_after_a_complete_stream() {
    let input = payload();
    let mut encoded = Compression::Deflate.encode(&input).unwrap();
    let checksum_end = encoded.len();
    encoded.resize(checksum_end + SECTOR, 0);
    assert_eq!(
        Compression::Deflate.decode(&encoded, input.len()).unwrap(),
        input
    );
    encoded[checksum_end - 1] ^= 1;
    assert!(Compression::Deflate.decode(&encoded, input.len()).is_err());
    encoded[checksum_end - 1] ^= 1;
    encoded[checksum_end] = 1;
    assert!(Compression::Deflate.decode(&encoded, input.len()).is_err());
}

#[test]
fn live_region_storage_reads_large_disk_nbt() {
    use rustolia::nbt::{Compound, Tag};
    use rustolia::world_level_chunks::ChunkPos;
    use rustolia::world_level_chunks::chunk::storage::{IOWorker, RegionStorageInfo};

    let dir = Fixture::new();
    let mut worker = IOWorker::new(
        RegionStorageInfo {
            level: "test".into(),
            dimension: "minecraft:overworld".into(),
            kind: "chunk".into(),
        },
        dir.0.clone(),
        false,
    )
    .unwrap();
    let pos = ChunkPos {
        x: FIRST.x,
        z: FIRST.z,
    };
    let saved: Compound = [("payload", Tag::ByteArray(vec![0; 3 * 1024 * 1024]))]
        .into_iter()
        .collect();
    worker
        .store(pos, Some(saved.clone()))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(worker.load_async(pos).unwrap().join().unwrap(), Some(saved));
    worker.close().unwrap();
}

#[test]
fn region_offsets_and_255_sector_sentinel_round_trip_at_negative_coordinates() {
    let dir = Fixture::new();
    let mut records = Vec::new();
    let inline = vec![20; 255 * SECTOR - 5];
    let external = vec![21; 255 * SECTOR - 4];
    records.push(record(LAST, &external));
    records.push(record(FIRST, &inline));
    write_new_region(&dir.0, REGION, records).unwrap();
    let mut region = RegionFile::open(&dir.0, REGION).unwrap();
    assert_eq!(region.entries().count(), 2);
    assert!(!region.entry(FIRST).unwrap().unwrap().external);
    assert!(region.entry(LAST).unwrap().unwrap().external);
    assert_eq!(region.entry(LAST).unwrap().unwrap().timestamp, u32::MAX);
    assert_eq!(region.read(FIRST).unwrap().unwrap(), inline);
    assert_eq!(region.read(LAST).unwrap().unwrap(), external);
    assert_eq!(region.read(ChunkPos::new(-2, 32)).unwrap(), None);
    assert!(region.read(ChunkPos::new(0, 63)).is_err());
    assert!(region.read_limited(LAST, 1024, external.len()).is_err());
    assert!(region.read_limited(FIRST, inline.len(), 1024).is_err());
    fs::remove_file(dir.0.join("c.-1.63.mcc")).unwrap();
    assert_eq!(region.read(LAST).unwrap_err().kind(), ErrorKind::NotFound);
}

#[test]
fn bad_locations_and_stream_headers_are_rejected_without_rewriting_sources() {
    let dir = Fixture::new();
    let path = dir.0.join(REGION.name());
    write_new_region(
        &dir.0,
        REGION,
        [record(FIRST, b"test"), record(LAST, b"later")],
    )
    .unwrap();
    let original = fs::read(&path).unwrap();
    let location = (31 * 32) * 4;
    for (offset, bad) in [
        (location, &[0u8, 0, 1, 1][..]), // header
        (location, &[0, 0, 3, 1]),       // overlap
        (location, &[0, 0, 2, 0]),       // zero sector count
        (location, &[0, 0, 4, 1]),       // past EOF
        (2 * SECTOR, &[0, 0, 0, 0]),     // invalid length
        (2 * SECTOR, &[0, 0, 16, 1]),    // outside allocated sector
        (2 * SECTOR + 4, &[127]),        // unsupported custom codec
        (2 * SECTOR + 4, &[0x83]),       // internal and external at once
    ] {
        let mut bytes = original.clone();
        bytes[offset..offset + bad.len()].copy_from_slice(bad);
        fs::write(&path, &bytes).unwrap();
        assert!(RegionFile::open(&dir.0, REGION).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    for size in [1, SECTOR, SECTOR * 2, SECTOR * 3 + 4] {
        fs::write(&path, &original[..size]).unwrap();
        assert!(RegionFile::open(&dir.0, REGION).is_err());
    }
}

#[test]
fn region_publication_preserves_previous_files_and_rolls_back_partial_sidecars() {
    let dir = Fixture::new();
    let sidecar = dir.0.join("c.-1.63.mcc");
    fs::write(&sidecar, b"keep").unwrap();
    let big = vec![1; 256 * SECTOR];
    assert!(write_new_region(&dir.0, REGION, [record(FIRST, &big), record(LAST, &big)]).is_err());
    assert!(!dir.0.join(REGION.name()).exists());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    assert_eq!(fs::read(&sidecar).unwrap(), b"keep");
    assert!(write_new_region(&dir.0, REGION, [record(FIRST, b"x"), record(FIRST, b"y")]).is_err());
    assert!(write_new_region(&dir.0, REGION, [record(ChunkPos::new(0, 63), b"x")]).is_err());
    write_new_region(&dir.0, REGION, [record(FIRST, b"unchanged")]).unwrap();
    assert_eq!(
        write_new_region(&dir.0, REGION, []).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(
        RegionFile::open(&dir.0, REGION)
            .unwrap()
            .read(FIRST)
            .unwrap()
            .unwrap(),
        b"unchanged"
    );
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn anvil_streams_round_trip_through_canvas() {
    let dir = Fixture::new();
    let rust = dir.0.join("rust");
    let java = dir.0.join("java");
    fs::create_dir(&rust).unwrap();
    fs::create_dir(&java).unwrap();
    let data = payload();
    let oversized = vec![0x35; 256 * SECTOR];
    let records = CODECS
        .into_iter()
        .chain([Compression::None])
        .enumerate()
        .map(|(i, compression)| {
            let chunk = ChunkPos::new(-32 + i as i32, 63);
            let bytes = if i == 4 { &oversized } else { &data };
            fs::write(dir.0.join(format!("input-{i}")), bytes).unwrap();
            RegionChunk {
                compression,
                ..record(chunk, bytes)
            }
        });
    write_new_region(&rust, REGION, records).unwrap();
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/storage/trace.gradle",
        ":canvas-server:rustoliaRegionFiles",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.0.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "Canvas failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut region = RegionFile::open(&java, REGION).unwrap();
    assert_eq!(region.entries().count(), 5);
    for i in 0..5 {
        let chunk = ChunkPos::new(-32 + i, 63);
        assert_eq!(region.entry(chunk).unwrap().unwrap().external, i == 4);
        assert_eq!(
            region.read(chunk).unwrap().as_ref(),
            Some(if i == 4 { &oversized } else { &data })
        );
    }
}

#[test]
fn block_edit_survives_a_new_region_snapshot_without_modifying_the_original() {
    use rustolia::chunk::BlockState;
    use rustolia::storage::{flat_chunk, write_new_chunks};
    let from = Fixture::new();
    let to = Fixture::new();
    let initial = flat_chunk(LAST);
    write_new_chunks(&from.0, REGION, &[initial], Compression::Deflate, 0).unwrap();
    let mut saved = RegionFile::open(&from.0, REGION).unwrap();
    let mut edited = saved.read_chunk(LAST).unwrap().unwrap();
    let replacement = BlockState::new("minecraft:oak_log").with_property("axis", "z");
    let old = edited.set_block(-1, 64, 1023, replacement.clone()).unwrap();
    assert_eq!(old.name().to_string_lossy(), "minecraft:air");
    write_new_chunks(&to.0, REGION, &[edited], Compression::Lz4, 17).unwrap();
    let restored = RegionFile::open(&to.0, REGION)
        .unwrap()
        .read_chunk(LAST)
        .unwrap()
        .unwrap();
    assert_eq!(restored.block(-1, 64, 1023), Some(&replacement));
    assert_eq!(
        saved.read_chunk(LAST).unwrap().unwrap().block(-1, 64, 1023),
        Some(&old)
    );
}

#[test]
fn typed_regions_reject_misplaced_chunks_and_refuse_unmigrated_writes() {
    use rustolia::chunk::ChunkData;
    use rustolia::nbt::{Tag, write_file};
    use rustolia::storage::{flat_chunk, write_new_chunks};
    let from = Fixture::new();
    let mut data = flat_chunk(FIRST).into_nbt();
    data.insert("DataVersion", Tag::Int(123));
    let bytes = write_file(&data).unwrap();
    write_new_region(&from.0, REGION, [record(LAST, &bytes)]).unwrap();
    let mut saved = RegionFile::open(&from.0, REGION).unwrap();
    assert_eq!(
        saved.read_chunk(LAST).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    let to = Fixture::new();
    let chunk = ChunkData::from_nbt(data).unwrap();
    assert!(write_new_chunks(&to.0, REGION, &[chunk], Compression::None, 0).is_err());
    assert_eq!(fs::read_dir(&to.0).unwrap().count(), 0);
}
