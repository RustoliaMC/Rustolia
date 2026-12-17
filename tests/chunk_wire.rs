use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::{ChunkIds, ChunkWireError, Lighting, encode_chunk, encode_chunk_with};
use rustolia::lighting;
use rustolia::nbt::{Compound, Tag, read_network_prefix};
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::path::Path;
use std::process::Command;

const POS: ChunkPos = ChunkPos::new(-4, -9);

struct Ids;

impl ChunkIds for Ids {
    fn block_entity_id(&self, name: &str) -> Option<u32> {
        match name {
            "minecraft:mob_spawner" => Some(9),
            "minecraft:chest" => Some(11),
            _ => None,
        }
    }
    fn block_id(&self, state: &BlockState) -> Option<u32> {
        match state.name().to_string_lossy().as_str() {
            "minecraft:air" => Some(0),
            "minecraft:stone" => Some(1),
            "minecraft:dirt" => Some(2),
            "minecraft:water" => Some(3),
            "minecraft:oak_leaves" => Some(4),
            "minecraft:spawner" => Some(5),
            name => name.strip_prefix("test:")?.parse().ok(),
        }
    }
    fn biome_id(&self, name: &str) -> Option<u32> {
        if name == "minecraft:plains" {
            Some(7)
        } else {
            name.strip_prefix("test:")?.parse().ok()
        }
    }
    fn block_bits(&self) -> u8 {
        15
    }
    fn biome_bits(&self) -> u8 {
        7
    }
}

fn varied() -> ChunkData {
    let mut chunk = ChunkData::new_flat(
        POS,
        -4,
        24,
        &[
            (16, BlockState::new("minecraft:stone")),
            (3, BlockState::new("minecraft:dirt")),
        ],
        "minecraft:plains",
    )
    .unwrap();
    let (x, z) = (POS.x * 16, POS.z * 16);
    chunk.set_biome(x, -48, z, "test:9").unwrap();
    for i in 0..=256 {
        chunk
            .set_block(
                x + i % 16,
                -32 + i / 256,
                z + i / 16 % 16,
                BlockState::new(format!("test:{}", 1000 + i)),
            )
            .unwrap();
    }
    for i in 0..9 {
        chunk
            .set_biome(
                x + i % 4 * 4,
                -32,
                z + i / 4 * 4,
                format!("test:{}", 20 + i),
            )
            .unwrap();
    }
    chunk
        .set_block(x + 2, -13, z + 7, BlockState::new("minecraft:water"))
        .unwrap();
    chunk
        .set_block(x + 3, -12, z + 7, BlockState::new("minecraft:oak_leaves"))
        .unwrap();
    chunk
}

fn void() -> ChunkData {
    ChunkData::new_flat(POS, -4, 1, &[], "minecraft:plains").unwrap()
}

fn stored() -> ChunkData {
    let mut raw = void().into_nbt();
    let mut heights = vec![0; 22];
    heights[0] = 16;
    let maps: Compound = [("WORLD_SURFACE", Tag::LongArray(heights))]
        .into_iter()
        .collect();
    raw.insert("Heightmaps", Tag::Compound(maps));
    let Some(Tag::List(sections)) = raw.get_mut("sections") else {
        panic!()
    };
    for (y, name, value) in [(-3, "SkyLight", 0x7c), (-5, "BlockLight", 0xb4)] {
        let fields = [
            ("Y", Tag::Byte(y)),
            (name, Tag::ByteArray(vec![value; 2048])),
        ]
        .into_iter()
        .collect();
        sections.push(Tag::Compound(fields));
    }
    ChunkData::from_nbt(raw).unwrap()
}

#[test]
fn void_payload_has_fixed_size_palettes_and_empty_masks() {
    let packet = encode_chunk(&void(), &Ids).unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(&POS.x.to_be_bytes());
    expected.extend_from_slice(&POS.z.to_be_bytes());
    expected.push(3);
    for id in [1, 4, 5] {
        expected.extend_from_slice(&[id, 22]);
        expected.extend_from_slice(&[0; 22 * 8]);
    }
    // Section byte length, two shorts, two singleton palettes, no entities.
    expected.extend_from_slice(&[8, 0, 0, 0, 0, 0, 0, 0, 7, 0]);
    expected.extend_from_slice(&[0; 6]);
    assert_eq!(packet, expected);
}

#[test]
fn separate_light_layers_and_synthetic_sky_cover_the_extra_sections() {
    let packet = encode_chunk(&stored(), &Ids).unwrap();
    let light = &packet[packet.len() - (8 + 2 * 2050)..];
    assert_eq!(&light[..10], &[1, 4, 1, 1, 0, 0, 1, 0x80, 0x10, 0x7c]);
    assert_eq!(light.last(), Some(&0xb4));
    let packet = encode_chunk_with(&varied(), &Ids, 24, Lighting::FullSky).unwrap();
    let light = &packet[packet.len() - (14 + 26 * 2050)..];
    assert_eq!(
        &light[..13],
        &[4, 255, 255, 255, 3, 0, 0, 4, 255, 255, 255, 3, 26]
    );
    assert_eq!(light.last(), Some(&0));
}

#[test]
fn rejects_unknown_ids_invalid_dimensions_and_raw_entities() {
    let mut chunk = void();
    assert_eq!(
        encode_chunk_with(&chunk, &Ids, 0, Lighting::Stored),
        Err(ChunkWireError::InvalidSections)
    );
    chunk
        .set_block(-64, -64, -144, BlockState::new("mod:unknown"))
        .unwrap();
    assert!(matches!(
        encode_chunk(&chunk, &Ids),
        Err(ChunkWireError::UnknownBlock(_))
    ));
    let chunk = ChunkData::new_flat(POS, -4, 1, &[], "mod:unknown").unwrap();
    assert_eq!(
        encode_chunk(&chunk, &Ids),
        Err(ChunkWireError::UnknownBiome("mod:unknown".into()))
    );
    // Network serialization resolves every entry in the in-memory palette,
    // including previously used states. Test the width on a fresh palette.
    let mut chunk = void();
    chunk
        .set_block(-64, -64, -144, BlockState::new("test:32768"))
        .unwrap();
    assert_eq!(
        encode_chunk(&chunk, &Ids),
        Err(ChunkWireError::InvalidRegistryWidth(15))
    );
    let mut raw = void().into_nbt();
    raw.insert(
        "block_entities",
        Tag::List(vec![Tag::Compound(Compound::new())]),
    );
    assert_eq!(
        encode_chunk(&ChunkData::from_nbt(raw).unwrap(), &Ids),
        Err(ChunkWireError::BlockEntities)
    );
}

#[test]
fn malformed_heightmaps_use_the_calculated_heights() {
    let chunk = ChunkData::new_flat(
        POS,
        -4,
        1,
        &[(3, BlockState::new("minecraft:stone"))],
        "minecraft:plains",
    )
    .unwrap();
    let expected = encode_chunk(&chunk, &Ids).unwrap();
    for words in [vec![0], vec![31; 22]] {
        let mut raw = chunk.to_nbt();
        let maps = [
            ("WORLD_SURFACE", Tag::LongArray(words.clone())),
            ("MOTION_BLOCKING", Tag::LongArray(words.clone())),
            ("MOTION_BLOCKING_NO_LEAVES", Tag::LongArray(words)),
        ]
        .into_iter()
        .collect();
        raw.insert("Heightmaps", Tag::Compound(maps));
        assert_eq!(
            encode_chunk(&ChunkData::from_nbt(raw).unwrap(), &Ids).unwrap(),
            expected
        );
    }
}

#[test]
fn an_overwide_disk_biome_palette_fits_the_wire_local_palette() {
    let mut chunk = void();
    chunk
        .set_biome(POS.x * 16 + 4, -64, POS.z * 16, "test:9")
        .unwrap();
    let expected = encode_chunk(&chunk, &Ids).unwrap();
    let mut raw = chunk.into_nbt();
    let Some(Tag::List(sections)) = raw.get_mut("sections") else {
        panic!()
    };
    let Tag::Compound(section) = &mut sections[0] else {
        panic!()
    };
    let Some(Tag::Compound(biomes)) = section.get_mut("biomes") else {
        panic!()
    };
    biomes.insert("data", Tag::LongArray(vec![16, 0, 0, 0]));
    let decoded = ChunkData::from_nbt(raw).unwrap();
    assert_eq!(decoded.section(-4).unwrap().biome_storage().unwrap().0, 4);
    assert_eq!(encode_chunk(&decoded, &Ids).unwrap(), expected);
}

#[test]
#[ignore = "requires the exported Vanilla registry snapshot"]
fn saved_block_properties_and_unknown_names_resolve_for_lighting_and_wire() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let leaves = "minecraft:oak_leaves";
    let default = registry.default_block_state(leaves).unwrap();
    let persistent = registry
        .block_state_id(
            leaves,
            &[
                ("distance", "7"),
                ("persistent", "true"),
                ("waterlogged", "false"),
            ],
        )
        .unwrap();
    assert_eq!(
        registry.block_state_id(leaves, &[("persistent", "true")]),
        None
    );
    let air = registry.default_block_state("minecraft:air").unwrap();
    let cases: &[(&[(&str, &str)], u32)] = &[
        (&[("distance", "7"), ("persistent", "true")], persistent),
        (&[], default),
        (
            &[
                ("legacy", "yes"),
                ("distance", "invalid"),
                ("persistent", "true"),
            ],
            persistent,
        ),
    ];
    let mut states = Vec::new();
    for &(properties, id) in cases {
        let properties = properties
            .iter()
            .map(|&(key, value)| (key, Tag::String(value.into())))
            .collect();
        let state = BlockState::from_nbt(
            [
                ("Name", Tag::String(leaves.into())),
                ("Properties", Tag::Compound(properties)),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap();
        assert_eq!(registry.block_id(&state), Some(id));
        states.push((state, id));
    }
    let unknown = BlockState::new("mod:unknown");
    assert_eq!(registry.block_id(&unknown), Some(air));
    assert_eq!(
        registry.biome_id("mod:unknown"),
        registry.biome_id("minecraft:plains")
    );
    states.push((unknown, air));
    let encode = |state, biome| {
        let mut chunk = ChunkData::from_nbt(
            ChunkData::new_flat(POS, -4, 1, &[(16, state)], biome)
                .unwrap()
                .into_nbt(),
        )
        .unwrap();
        lighting::compute([&chunk], &registry, 1, true)
            .unwrap()
            .pop()
            .unwrap()
            .apply(&mut chunk)
            .unwrap();
        encode_chunk(&chunk, &registry).unwrap()
    };
    for (saved, id) in states {
        let state = registry.block_state(id).unwrap();
        let canonical = state.pairs().fold(
            BlockState::new(state.name.as_str()),
            |state, (key, value)| state.with_property(key, value),
        );
        assert_eq!(
            encode(saved, "mod:unknown"),
            encode(canonical, "minecraft:plains")
        );
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_decodes_and_reencodes_chunk_bodies_and_inner_palettes() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("chunk_wire");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("full.bin"),
        encode_chunk_with(&varied(), &Ids, 24, Lighting::FullSky).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("stored.bin"),
        encode_chunk(&stored(), &Ids).unwrap(),
    )
    .unwrap();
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
        "parity/chunk_wire/trace.gradle",
        ":canvas-server:rustoliaChunkWireTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.display()))
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.lines().any(|line| line == "TRACE passed"),
        "Canvas driver failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn block_entity_info_keeps_coordinates_and_type_but_excludes_private_nbt() {
    let mut chunk = void().into_nbt();
    let fields: Compound = [
        ("id", Tag::String("minecraft:chest".into())),
        ("x", Tag::Int(POS.x * 16 + 3)),
        ("z", Tag::Int(POS.z * 16 + 12)),
        ("y", Tag::Int(-60)),
        ("Items", Tag::List(vec![Tag::String("private item".into())])),
        ("CustomName", Tag::String("secret".into())),
    ]
    .into_iter()
    .collect();
    chunk.insert("block_entities", Tag::List(vec![Tag::Compound(fields)]));
    let data = ChunkData::from_nbt(chunk).unwrap();
    let baseline = encode_chunk(&void(), &Ids).unwrap();
    let encoded = encode_chunk(&data, &Ids).unwrap();
    let start = baseline
        .iter()
        .zip(&encoded)
        .position(|(a, b)| a != b)
        .unwrap();
    assert_eq!(&encoded[start..start + 6], &[1, 0x3c, 0xff, 0xc4, 11, 0]);
    assert_eq!(&encoded[start + 6..], &baseline[start + 1..]);
}

fn spawner_update(profile: &str, block: &str, mut fields: Compound) -> Tag {
    let mut chunk = void();
    let (x, y, z) = (POS.x * 16 + 3, -60, POS.z * 16 + 12);
    chunk.set_block(x, y, z, BlockState::new(block)).unwrap();
    let baseline = encode_chunk(&chunk, &Ids).unwrap();
    let mut data = chunk.into_nbt();
    data.insert("rustolia:terrain", Tag::String(profile.into()));
    fields.insert("id", Tag::String("minecraft:mob_spawner".into()));
    fields.insert("x", Tag::Int(x));
    fields.insert("y", Tag::Int(y));
    fields.insert("z", Tag::Int(z));
    data.insert("block_entities", Tag::List(vec![Tag::Compound(fields)]));
    let encoded = encode_chunk(&ChunkData::from_nbt(data).unwrap(), &Ids).unwrap();
    let start = baseline
        .iter()
        .zip(&encoded)
        .position(|(a, b)| a != b)
        .unwrap();
    assert_eq!(&encoded[start..start + 5], &[1, 0x3c, 0xff, 0xc4, 9]);
    let (update, len) = read_network_prefix(&encoded[start + 5..], Default::default()).unwrap();
    assert_eq!(&encoded[start + 5 + len..], &baseline[start + 1..]);
    update
}

#[test]
fn monster_room_updates_rebuild_only_vanilla_fields_and_a_safe_mob_id() {
    let mut entity = Compound::new();
    entity.insert("id", Tag::String("minecraft:zombie".into()));
    let mut spawn = Compound::new();
    spawn.insert("entity", Tag::Compound(entity.clone()));
    let clean: Compound = [
        ("SpawnData", Tag::Compound(spawn.clone())),
        ("MaxNearbyEntities", Tag::Short(6)),
        ("MinSpawnDelay", Tag::Short(200)),
        ("SpawnRange", Tag::Short(4)),
        ("MaxSpawnDelay", Tag::Short(800)),
        ("RequiredPlayerRange", Tag::Short(16)),
        ("SpawnCount", Tag::Short(4)),
        ("Delay", Tag::Short(20)),
    ]
    .into_iter()
    .collect();
    let mut saved = clean.clone();
    entity.insert("Passengers", Tag::List(vec![Tag::String("private".into())]));
    entity.insert("CustomName", Tag::String("hidden".into()));
    spawn.insert("entity", Tag::Compound(entity.clone()));
    spawn.insert("equipment", Tag::Compound(entity.clone()));
    saved.insert("SpawnData", Tag::Compound(spawn.clone()));
    saved.insert(
        "SpawnPotentials",
        Tag::List(vec![Tag::Compound(spawn.clone())]),
    );
    saved.insert("PublicBukkitValues", Tag::Compound(entity.clone()));
    saved.insert("components", Tag::Compound(entity.clone()));
    let update = |fields| spawner_update("monster_rooms", "minecraft:spawner", fields);
    for profile in ["monster_rooms", "swamp_huts_and_rooms", "caverns_and_rooms"] {
        assert_eq!(
            spawner_update(profile, "minecraft:spawner", saved.clone()),
            Tag::Compound(clean.clone())
        );
    }
    assert_eq!(
        spawner_update("bastions", "minecraft:spawner", saved.clone()),
        Tag::End
    );
    assert_eq!(
        spawner_update("monster_rooms", "minecraft:stone", saved.clone()),
        Tag::End
    );
    for invalid in [Tag::Short(19), Tag::Int(20), Tag::String("private".into())] {
        let mut fields = saved.clone();
        fields.insert("Delay", invalid);
        assert_eq!(update(fields), Tag::End);
    }
    entity.insert("id", Tag::String("minecraft:cave_spider".into()));
    spawn.insert("entity", Tag::Compound(entity));
    saved.insert("SpawnData", Tag::Compound(spawn));
    assert_eq!(update(saved.clone()), Tag::End);
    saved.remove("SpawnData");
    assert_eq!(update(saved), Tag::End);
}
