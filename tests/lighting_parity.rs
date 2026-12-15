use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::ChunkIds;
use rustolia::lighting;
use rustolia::nbt::Tag;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::io::Read;
use std::process::Command;

const MIN: i32 = -1;
const COUNT: u16 = 3;
fn set(chunks: &mut [ChunkData], x: i32, y: i32, z: i32, id: &str) {
    let chunk = chunks
        .iter_mut()
        .find(|chunk| chunk.pos() == ChunkPos::new(x >> 4, z >> 4))
        .unwrap();
    chunk.set_block(x, y, z, BlockState::new(id)).unwrap();
}

fn scenes() -> Vec<Vec<ChunkData>> {
    let mut chunks = Vec::new();
    for z in -1..=0 {
        for x in -1..=0 {
            chunks.push(
                ChunkData::new_flat(
                    ChunkPos::new(x, z),
                    MIN,
                    COUNT,
                    &[(1, BlockState::new("minecraft:stone"))],
                    "minecraft:plains",
                )
                .unwrap(),
            );
            set(&mut chunks, 16 * x + 5, 24, 16 * z + 3, "minecraft:glass");
        }
    }
    for x in -12..=8 {
        for z in -7..=10 {
            set(&mut chunks, x, 9, z, "minecraft:stone");
        }
    }
    for x in -4..=4 {
        for z in -2..=2 {
            set(&mut chunks, x, 18, z, "minecraft:water");
        }
    }
    for z in -7..=8 {
        set(&mut chunks, 3, 4, z, "minecraft:stone_slab");
        set(&mut chunks, -2, 15, z, "minecraft:oak_leaves");
        set(&mut chunks, 7, 20, z, "minecraft:oak_stairs");
    }
    set(&mut chunks, -1, 4, -1, "minecraft:glowstone");
    set(&mut chunks, 4, 5, 6, "minecraft:torch");
    set(&mut chunks, 1, 31, 1, "minecraft:lava");
    set(&mut chunks, -3, -16, 3, "minecraft:sea_lantern");
    let mut edited = chunks.clone();
    set(&mut edited, -1, 4, -1, "minecraft:air");
    set(&mut edited, 1, 31, 1, "minecraft:air");
    set(&mut edited, 0, 9, 0, "minecraft:air");
    set(&mut edited, -1, 9, 0, "minecraft:stone_slab");
    set(&mut edited, -4, 6, -1, "minecraft:redstone_torch");
    set(&mut edited, 0, -1, -1, "minecraft:shroomlight");
    vec![chunks, edited]
}

fn write_scene(input: &mut Vec<u8>, chunks: &[ChunkData], registry: &RegistrySnapshot) {
    for value in [MIN, i32::from(COUNT), chunks.len() as i32] {
        input.extend(value.to_be_bytes());
    }
    for chunk in chunks {
        input.extend(chunk.pos().x.to_be_bytes());
        input.extend(chunk.pos().z.to_be_bytes());
        for y in MIN..MIN + i32::from(COUNT) {
            let section = chunk.section(y).unwrap();
            let ids: Vec<_> = section
                .block_palette()
                .unwrap()
                .iter()
                .map(|state| registry.block_id(state).unwrap())
                .collect();
            for i in 0..4096 {
                input.extend(ids[section.block_index(i).unwrap()].to_be_bytes());
            }
        }
    }
}

fn number(input: &mut &[u8]) -> i32 {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes).unwrap();
    i32::from_be_bytes(bytes)
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the current vanilla registry snapshot"]
fn compare_both_layers_to_moonrise_light_on_real_protochunks() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut scenes = scenes();
    let mut input = (scenes.len() as i32).to_be_bytes().to_vec();
    for scene in &scenes {
        write_scene(&mut input, scene, &registry);
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("blocks"), input).unwrap();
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
        "parity/lighting/trace.gradle",
        ":canvas-server:rustoliaLightingTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.path().display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(dir.path().join("light")).unwrap();
    let mut input = bytes.as_slice();
    let version = number(&mut input);
    for (scene_id, scene) in scenes.iter_mut().enumerate() {
        lighting::relight(scene.iter_mut(), &registry, COUNT, true).unwrap();
        for chunk in scene {
            let data = chunk.to_nbt();
            assert_eq!(
                data.get("starlight.light_version"),
                Some(&Tag::Int(version))
            );
            assert_eq!(data.get("isLightOn"), Some(&Tag::Byte(0)));
            let Some(Tag::List(sections)) = data.get("sections") else {
                unreachable!()
            };
            for sky in [false, true] {
                for y in MIN - 1..=MIN + i32::from(COUNT) {
                    let state = number(&mut input);
                    let (expected, rest) = input.split_at(2048);
                    input = rest;
                    let section = chunk.section(y).unwrap();
                    let actual = if sky {
                        section.sky_light_bytes()
                    } else {
                        section.block_light_bytes()
                    }
                    .unwrap();
                    if let Some(i) = expected.iter().zip(actual).position(|(a, b)| a != b) {
                        let slot = 2 * i + usize::from(expected[i] & 15 == actual[i] & 15);
                        let shift = (slot & 1) * 4;
                        let x = chunk.pos().x * 16 + (slot as i32 & 15);
                        let z = chunk.pos().z * 16 + ((slot as i32 >> 4) & 15);
                        let y = y * 16 + (slot as i32 >> 8);
                        panic!(
                            "scene {scene_id} sky={sky} at ({x},{y},{z}), Java {} Rust {}, differing bytes {}",
                            (expected[i] >> shift) & 15,
                            (actual[i] >> shift) & 15,
                            expected.iter().zip(actual).filter(|(a, b)| a != b).count()
                        );
                    }
                    let section = sections
                        .iter()
                        .find_map(|tag| match tag {
                            Tag::Compound(c) if c.get("Y") == Some(&Tag::Byte(y as i8)) => Some(c),
                            _ => None,
                        })
                        .unwrap();
                    let key = if sky {
                        "starlight.skylight_state"
                    } else {
                        "starlight.blocklight_state"
                    };
                    assert_eq!(section.get(key), Some(&Tag::Int(state)));
                }
            }
        }
    }
    assert!(input.is_empty());
}
