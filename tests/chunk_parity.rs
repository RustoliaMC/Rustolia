//! Run ./gradlew applyAllPatches first, then cargo test --test chunk_parity -- --ignored.
use rustolia::chunk::{BlockState, ChunkData, DATA_VERSION};
use rustolia::nbt::{self, Limits, NbtString};
use rustolia::region::ChunkPos;
use std::process::Command;

fn verify_fixture(hex: &str) {
    let bytes: Vec<_> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let chunk = ChunkData::from_nbt(nbt::read_file(&bytes, Limits::default()).unwrap()).unwrap();
    assert_eq!(chunk.data_version(), DATA_VERSION);
    assert_eq!(chunk.pos(), ChunkPos::new(-2, 3));
    let oak = chunk.block(-29, -59, 55).unwrap();
    assert_eq!(oak.name(), &NbtString::from("minecraft:oak_log"));
    assert_eq!(oak.property("axis"), Some(&NbtString::from("x")));
    assert_eq!(
        chunk.block(-17, -64, 49),
        Some(&BlockState::new("minecraft:stone"))
    );
    for i in 0..4096 {
        let (x, y, z) = ((i & 15) - 32, (i >> 8) - 64, ((i >> 4) & 15) + 48);
        assert_eq!(chunk.block_light(x, y, z), Some(((i * 11 + 7) & 15) as u8));
        if i < 256 {
            assert_eq!(
                chunk.heightmap("WORLD_SURFACE", x, z, 384).unwrap(),
                Some((i * 129 + 3) % 385 - 64)
            );
        }
    }
    assert_eq!(nbt::write_file(&chunk.into_nbt()).unwrap(), bytes);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_compounds_palettes_and_padded_longs() {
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
        "parity/chunks/trace.gradle",
        ":canvas-server:rustoliaChunkTrace",
    ])
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas driver failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut trace = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("TRACE "));
    verify_fixture(trace.next().unwrap());
    for biomes in [false, true] {
        let mut chunk = ChunkData::new_flat(
            ChunkPos::new(-2, 3),
            -4,
            1,
            &[(16, BlockState::new("test:block_0"))],
            "test:block_0",
        )
        .unwrap();
        let (side, scale) = if biomes { (4, 4) } else { (16, 1) };
        let mut previous = 0;
        for count in [
            1, 2, 3, 5, 8, 9, 16, 17, 32, 33, 64, 65, 129, 256, 257, 513, 1025, 2049, 4096,
        ] {
            if count > side * side * side {
                break;
            }
            for i in previous..count {
                let index = i * 113 % (side * side * side);
                let x = index % side * scale - 32;
                let y = index / (side * side) * scale - 64;
                let z = index / side % side * scale + 48;
                let name = format!("test:block_{i}");
                if biomes {
                    chunk.set_biome(x, y, z, name).unwrap();
                } else {
                    chunk.set_block(x, y, z, BlockState::new(name)).unwrap();
                }
            }
            previous = count;
            // Compare every saved palette entry, including Java's resize
            // remapping, and every signed word, with no hash shortcuts.
            let saved = ChunkData::from_nbt(chunk.to_nbt()).unwrap();
            let section = saved.section(-4).unwrap();
            let mut actual = trace.next().unwrap().split_ascii_whitespace();
            let (bits, words) = if biomes {
                section.biome_storage()
            } else {
                section.block_storage()
            }
            .unwrap();
            assert_eq!(actual.next().unwrap().parse::<u32>().unwrap(), bits);
            for id in 0..count as usize {
                let name = if biomes {
                    &section.biome_palette().unwrap()[id]
                } else {
                    section.block_palette().unwrap()[id].name()
                };
                let java = format!("test:block_{}", actual.next().unwrap());
                assert_eq!(
                    name,
                    &NbtString::from(java),
                    "biomes={biomes} count={count}, entry {id}"
                );
            }
            for (i, &word) in words.iter().enumerate() {
                assert_eq!(
                    actual.next().unwrap().parse::<i64>().unwrap(),
                    word,
                    "biomes={biomes} count={count}, word {i}"
                );
            }
            assert!(actual.next().is_none());
        }
    }
    assert!(trace.next().is_none());
}
