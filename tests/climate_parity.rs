//! Compare the order-sensitive indexed biome lookup with both Java searches.
use rustolia::climate::*;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::process::Command;

fn generate(script: &str, task: &str) -> String {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-PrustoliaClimateTrace",
        "-I",
        script,
        task,
    ])
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn vanilla_overworld_and_nether_climate_indexes_match_canvas() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        generate(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        );
    }
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let trace = generate(
        "parity/climate/dump.gradle",
        ":canvas-server:rustoliaClimateDump",
    );
    let climate = Climate::load(VANILLA_CLIMATE, &registry).unwrap();
    let mut lines = trace
        .lines()
        .filter(|s| s.starts_with("TRACE ") || s.starts_with("PRESET "));
    let mut ties = 0;
    for (name, count, list) in [
        ("minecraft:overworld", 7594usize, &climate.overworld),
        ("minecraft:nether", 5, &climate.nether),
    ] {
        assert_eq!(lines.next().unwrap(), format!("PRESET {name} {count}"));
        assert_eq!(list.points().len(), count);
        let mut search = list.searcher();
        for i in 0..(519 + 2 * count.div_ceil(13)) {
            let mut row = lines.next().unwrap().split_ascii_whitespace();
            assert_eq!(row.next(), Some("TRACE"));
            let point = TargetPoint(std::array::from_fn(|_| {
                row.next().unwrap().parse().unwrap()
            }));
            let expected = row.next().unwrap();
            let brute = row.next().unwrap();
            assert_eq!(row.next(), None);
            let got = search.find(point);
            let actual = registry.name("minecraft:worldgen/biome", got).unwrap();
            assert_eq!(
                actual, expected,
                "indexed search {name} case {i} at {point:?}"
            );
            let reference = registry
                .name("minecraft:worldgen/biome", list.brute_force(point))
                .unwrap();
            assert_eq!(reference, brute, "brute force {name} case {i} at {point:?}");
            ties += usize::from(expected != brute);
        }
    }
    assert_eq!(ties, 673);
    assert_eq!(lines.next(), None);
    compare_seeded(&climate, &registry, &trace);

    let mut bytes = std::fs::read(VANILLA_CLIMATE).unwrap();
    bytes[0] ^= 1;
    assert!(Climate::from_bytes(&bytes, &registry).is_err());
    bytes[0] ^= 1;
    let name = b"minecraft:";
    let first = bytes.windows(name.len()).position(|s| s == name).unwrap();
    // Replace the first biome name, retaining valid protocol and checksum.
    let second = bytes[first + 1..]
        .windows(name.len())
        .position(|s| s == name)
        .unwrap()
        + first
        + 1;
    bytes[second] = b'r';
    let split = bytes.len() - 4;
    let mut crc = flate2::Crc::new();
    crc.update(&bytes[..split]);
    bytes[split..].copy_from_slice(&crc.sum().to_be_bytes());
    assert!(
        Climate::from_bytes(&bytes, &registry)
            .err()
            .unwrap()
            .to_string()
            .contains("unknown climate biome")
    );
}

fn compare_seeded(climate: &Climate, registry: &RegistrySnapshot, trace: &str) {
    let mut lines = trace
        .lines()
        .filter(|s| s.starts_with("SEED ") || s.starts_with("POINT ") || s.starts_with("SECTION "));
    for (name, preset) in [
        ("nether", BiomePreset::Nether),
        ("overworld", BiomePreset::Overworld),
        ("large_biomes", BiomePreset::LargeBiomes),
        ("amplified", BiomePreset::Amplified),
    ] {
        for seed in [0, -123456789, i64::MAX] {
            assert_eq!(
                lines.next().unwrap(),
                format!("SEED minecraft:{name} {seed}")
            );
            let sampler = climate.sampler(preset, seed);
            let mut search = sampler.searcher();
            for i in -40..=40 {
                let quart = [i * 187499, i * 2, -i * 137];
                let mut row = lines.next().unwrap().split_ascii_whitespace();
                assert_eq!(row.next(), Some("POINT"));
                let channels: [i32; 6] =
                    std::array::from_fn(|_| row.next().unwrap().parse().unwrap());
                let values = sampler.sample_block(quart.map(|v| v * 4));
                assert_eq!(
                    values.map(|v| v.to_bits() as i32),
                    channels,
                    "{name} seed {seed} at {quart:?}"
                );
                let id = search.find(sampler.sample_quart(quart));
                assert_eq!(
                    registry.name("minecraft:worldgen/biome", id),
                    row.next(),
                    "{name} seed {seed} at {quart:?}"
                );
            }
            let (min, count) = if preset == BiomePreset::Nether {
                (0, 8)
            } else {
                (-4, 24)
            };
            let mut sections = vec![[0; 64]; count];
            sampler.resolver().fill_chunk(-99, 37, min, &mut sections);
            for section in sections {
                let mut names = lines.next().unwrap().split_ascii_whitespace();
                assert_eq!(names.next(), Some("SECTION"));
                for id in section {
                    assert_eq!(registry.name("minecraft:worldgen/biome", id), names.next());
                }
                assert_eq!(names.next(), None);
            }
        }
    }
    assert_eq!(lines.next(), None);
}
