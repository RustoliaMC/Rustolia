//! Compare scalar and volume sampling separately, since Java intentionally
//! rounds the two interpolation paths differently.
use flate2::Crc;
use rustolia::climate::{BiomePreset, Climate, VANILLA_CLIMATE};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::terrain::*;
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
        "-PrustoliaTerrainTrace",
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
fn scalar_and_full_chunk_densities_match_canvas() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        generate(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        );
    }
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    if !std::path::Path::new(VANILLA_CLIMATE).exists() {
        generate(
            "parity/climate/dump.gradle",
            ":canvas-server:rustoliaClimateDump",
        );
    }
    let climate = Climate::load(VANILLA_CLIMATE, &registry).unwrap();
    let trace = generate(
        "parity/terrain/dump.gradle",
        ":canvas-server:rustoliaTerrainDump",
    );
    let terrain = Terrain::load(VANILLA_TERRAIN).unwrap();
    let mut lines = trace.lines().filter(|s| {
        s.starts_with("SEED ")
            || s.starts_with("POINT ")
            || s.starts_with("END ")
            || s.starts_with("COLUMN ")
            || s.starts_with("MATERIAL ")
            || s.starts_with("MASK ")
            || s.starts_with("CARVED ")
    });
    let mut scheduled = 0;
    for (name, preset) in [
        ("nether", BiomePreset::Nether),
        ("overworld", BiomePreset::Overworld),
        ("large_biomes", BiomePreset::LargeBiomes),
        ("amplified", BiomePreset::Amplified),
        ("end", BiomePreset::End),
    ] {
        for seed in [0, -123456789, i64::MAX] {
            let surface = SurfaceSampler::new(terrain.sampler(preset, seed), &registry).unwrap();
            let sampler = surface.inner();
            let names: &[&str] = if preset == BiomePreset::Nether {
                &[
                    "nether_wastes",
                    "crimson_forest",
                    "warped_forest",
                    "basalt_deltas",
                    "soul_sand_valley",
                ]
            } else {
                &[
                    "plains",
                    "desert",
                    "snowy_slopes",
                    "stony_peaks",
                    "sulfur_caves",
                    "frozen_ocean",
                    "eroded_badlands",
                    "dappled_forest",
                    "mangrove_swamp",
                    "swamp",
                    "beach",
                    "windswept_gravelly_hills",
                ]
            };
            let options = names
                .iter()
                .map(|n| {
                    registry
                        .id("minecraft:worldgen/biome", &format!("minecraft:{n}"))
                        .unwrap()
                })
                .collect::<Vec<_>>();
            let settings = sampler.settings();
            assert_eq!(
                lines.next().unwrap(),
                format!("SEED minecraft:{name} {seed}")
            );
            for i in -32..=32 {
                let x = i * 937499;
                let y = (i + 32) * (settings.height as i32 / 64) + settings.min_y;
                let z = -i * 137;
                let surface = sampler.chunk_surface_level(x, z).to_bits() as i32;
                let density = sampler.density([x, y, z]).to_bits() as i32;
                assert_eq!(
                    format!("POINT {x} {y} {z} {surface} {density}"),
                    lines.next().unwrap(),
                    "{name} seed {seed}"
                );
            }
            if preset == BiomePreset::End {
                let sampler = climate.sampler(preset, seed);
                let mut resolver = sampler.resolver();
                let mut found = std::collections::BTreeSet::new();
                for _ in 0..511 {
                    let mut row = lines.next().unwrap().split_ascii_whitespace();
                    assert_eq!(row.next(), Some("END"));
                    let qx = row.next().unwrap().parse::<i32>().unwrap();
                    let qz = row.next().unwrap().parse::<i32>().unwrap();
                    let expected = row.next().unwrap().parse::<i32>().unwrap();
                    let biome = row.next().unwrap();
                    let erosion = sampler.sample_block([qx * 4, 52, qz * 4])[3];
                    assert_eq!(
                        erosion.to_bits() as i32,
                        expected,
                        "End seed {seed} qx {qx} qz {qz}"
                    );
                    let actual = resolver.biome_quart([qx, 13, qz]);
                    assert_eq!(
                        registry.name("minecraft:worldgen/biome", actual),
                        Some(biome)
                    );
                    let mut sections = [[u32::MAX; 64]; 16];
                    resolver.fill_chunk(qx >> 2, qz >> 2, 0, &mut sections);
                    assert_eq!(sections, [[actual; 64]; 16]);
                    found.insert(biome);
                }
                assert_eq!(found.len(), 5);
            }
            for (bx, bz) in [(-144, 112), (0, 0), (29999792, -29999792)] {
                let chunk = sampler.density_chunk(bx >> 4, bz >> 4);
                let blocks = sampler.base_chunk(bx >> 4, bz >> 4);
                assert_eq!(chunk.len(), settings.height * 256);
                for (i, column) in chunk.chunks_exact(settings.height).enumerate() {
                    let x = bx + i as i32 % 16;
                    let z = bz + i as i32 / 16;
                    let mut crc = Crc::new();
                    for v in column.iter().rev() {
                        crc.update(&v.to_le_bytes());
                    }
                    let cells = &blocks[i * settings.height..(i + 1) * settings.height];
                    let codes = cells
                        .iter()
                        .map(|cell| {
                            let code = match cell.block {
                                BaseBlock::Air => 'A',
                                BaseBlock::Stone => 'S',
                                BaseBlock::Netherrack => 'N',
                                BaseBlock::EndStone => 'E',
                                BaseBlock::Lava => 'L',
                                BaseBlock::Water => 'W',
                            };
                            if cell.schedule_fluid_update {
                                scheduled += 1;
                                code.to_ascii_lowercase()
                            } else {
                                code
                            }
                        })
                        .collect::<String>();
                    assert_eq!(
                        format!("COLUMN {} {codes}", crc.sum()),
                        lines.next().unwrap(),
                        "{name} seed {seed} x={x} z={z}"
                    );
                    if matches!(i, 0 | 31 | 123 | 255) {
                        assert_eq!(sampler.density_column(x, z), column);
                        assert_eq!(sampler.base_column(x, z), cells);
                    }
                }
                let sampler = climate.sampler(preset, seed);
                let mut result = if bx == 0 || preset == BiomePreset::End {
                    let mut sections = vec![
                        [0; 64];
                        if matches!(preset, BiomePreset::Nether | BiomePreset::End) {
                            16
                        } else {
                            24
                        }
                    ];
                    sampler.resolver().fill_chunk(
                        bx >> 4,
                        bz >> 4,
                        settings.min_y >> 4,
                        &mut sections,
                    );
                    surface
                        .chunk(bx >> 4, bz >> 4, &sampler, &sections)
                        .unwrap()
                } else {
                    surface
                        .chunk_with_quarts(bx >> 4, bz >> 4, |[qx, qy, qz]| {
                            options
                                [(qx * 7 + qy * 5 + qz).rem_euclid(options.len() as i32) as usize]
                        })
                        .unwrap()
                };
                for stage in ["MATERIAL", "CARVED"] {
                    if stage == "CARVED" {
                        let ranges = surface
                            .carve(bx >> 4, bz >> 4, &sampler, &mut result)
                            .unwrap();
                        let mut crc = Crc::new();
                        for range in ranges {
                            for field in [range.x as i32, range.z as i32, range.bottom, range.top] {
                                crc.update(&field.to_le_bytes());
                            }
                        }
                        assert_eq!(
                            format!("MASK {}", crc.sum()),
                            lines.next().unwrap(),
                            "{name} seed {seed} chunk {bx} {bz}"
                        );
                    }
                    for i in 0..256 {
                        let mut crc = Crc::new();
                        for j in i * settings.height..(i + 1) * settings.height {
                            crc.update(&result.states[j].to_le_bytes());
                            crc.update(&[u8::from(result.updates[j])]);
                        }
                        let x = bx + i as i32 % 16;
                        let z = bz + i as i32 / 16;
                        assert_eq!(
                            format!("{stage} {}", crc.sum()),
                            lines.next().unwrap(),
                            "{name} seed {seed} x={x} z={z}"
                        );
                    }
                }
            }
        }
    }
    assert!(scheduled > 0);
    assert!(lines.next().is_none());
}
