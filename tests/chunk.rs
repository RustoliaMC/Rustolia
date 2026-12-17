use rustolia::chunk::{BlockState, ChunkData, ChunkError, DATA_VERSION};
use rustolia::holder::ChunkStatus;
use rustolia::nbt::{self, Compound, Limits, NbtString, Tag};
use rustolia::region::ChunkPos;

const POS: ChunkPos = ChunkPos::new(-2, -1);

fn empty() -> ChunkData {
    ChunkData::new_flat(POS, -4, 1, &[], "minecraft:plains").unwrap()
}

fn section(root: &mut Compound) -> &mut Compound {
    let Some(Tag::List(sections)) = root.get_mut("sections") else {
        panic!()
    };
    let Tag::Compound(data) = &mut sections[0] else {
        panic!()
    };
    data
}

fn blocks(root: &mut Compound) -> &mut Compound {
    let Some(Tag::Compound(palette)) = section(root).get_mut("block_states") else {
        panic!()
    };
    palette
}

#[test]
fn flat_layers_across_signed_section_boundaries_and_absolute_coordinates() {
    let stone = BlockState::new("minecraft:stone");
    let oak = BlockState::new("minecraft:oak_log").with_property("axis", "z");
    let chunk = ChunkData::new_flat(
        POS,
        -4,
        3,
        &[(15, stone.clone()), (2, oak.clone())],
        "minecraft:forest",
    )
    .unwrap();
    assert_eq!(chunk.data_version(), DATA_VERSION);
    assert_eq!(chunk.stage(), Some(ChunkStatus::Full));
    assert_eq!(chunk.min_section_y(), -4);
    assert_eq!(chunk.block(-32, -50, -16), Some(&stone));
    assert_eq!(chunk.block(-17, -49, -1), Some(&oak));
    assert_eq!(chunk.block(-18, -48, -14), Some(&oak));
    assert_eq!(
        chunk.block(-30, -47, -5),
        Some(&BlockState::new("minecraft:air"))
    );
    assert_eq!(chunk.block(-33, -64, -1), None);
    assert_eq!(chunk.block(-32, -65, -1), None);
    assert_eq!(chunk.block(-32, -16, -1), None);
    assert_eq!(chunk.section(-4).unwrap().block_at(4095), Some(&oak));
    assert_eq!(chunk.section(-4).unwrap().block_index(4096), None);
    let bytes = nbt::write_file(&chunk.to_nbt()).unwrap();
    let copy = ChunkData::from_nbt(nbt::read_file(&bytes, Limits::default()).unwrap()).unwrap();
    assert_eq!(copy.block(-18, -48, -14), Some(&oak));
    assert_eq!(
        copy.biome(-18, -48, -14),
        Some(&NbtString::from("minecraft:forest"))
    );
    assert!(ChunkData::new_flat(POS, 127, 2, &[], "x").is_err());
    assert!(ChunkData::new_flat(POS, -4, 1, &[(17, stone)], "x").is_err());
}

#[test]
fn biomes_are_quart_cells_and_compact_back_to_a_single_entry() {
    let mut chunk = empty();
    let plains = NbtString::from("minecraft:plains");
    assert_eq!(chunk.set_biome(-31, -63, -15, "test:cave").unwrap(), plains);
    assert_eq!(
        chunk.biome(-29, -61, -13),
        Some(&NbtString::from("test:cave"))
    );
    assert_eq!(chunk.biome(-28, -61, -13), Some(&plains));
    let s = chunk.section(-4).unwrap();
    assert_eq!(s.biome_storage(), Some((1, [1].as_slice())));
    assert_eq!(s.biome_index(0), Some(1));
    assert_eq!(s.biome_at(64), None);
    chunk.set_biome(-32, -64, -16, plains).unwrap();
    let copy = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert_eq!(
        copy.section(-4).unwrap().biome_storage(),
        Some((0, [].as_slice()))
    );
}

#[test]
fn palette_expansion_preserves_every_index_and_padding() {
    let mut chunk = empty();
    for i in 1..=32 {
        let name = format!("test:block_{i}");
        chunk
            .set_block(-32 + i % 16, -64, -16 + i / 16, BlockState::new(name))
            .unwrap();
        let (bits, words) = chunk.section(-4).unwrap().block_storage().unwrap();
        let expected = match i {
            1..=15 => (4, 256),
            16..=31 => (5, 342),
            _ => (6, 410),
        };
        assert_eq!((bits, words.len()), expected);
    }
    let copy = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    for i in 1..=32 {
        assert_eq!(
            copy.section(-4).unwrap().block_at(i),
            Some(&BlockState::new(format!("test:block_{i}")))
        );
    }
    assert_eq!(
        copy.section(-4).unwrap().block_at(4095),
        Some(&BlockState::new("minecraft:air"))
    );
}

#[test]
fn legacy_header_numbers_missing_status_and_wider_palette_load() {
    let mut raw = empty().into_nbt();
    raw.insert("DataVersion", Tag::Short(DATA_VERSION as i16));
    raw.insert("xPos", Tag::Long(i64::from(POS.x)));
    raw.insert("zPos", Tag::Byte(POS.z as i8));
    raw.insert("yPos", Tag::Long(-4));
    raw.remove("Status");
    blocks(&mut raw).insert(
        "palette",
        Tag::List(
            (0..10)
                .map(|i| Tag::String(format!("test:block_{i}").into()))
                .collect(),
        ),
    );
    let mut words = vec![0; 342];
    words[0] = 9 << 55;
    words[1] = 8;
    words[341] = 7 << 15;
    blocks(&mut raw).insert("data", Tag::LongArray(words.clone()));
    let mut chunk = ChunkData::from_nbt(raw.clone()).unwrap();
    assert_eq!(chunk.data_version(), DATA_VERSION);
    assert_eq!(chunk.pos(), POS);
    assert_eq!(chunk.min_section_y(), -4);
    assert_eq!(*chunk.status(), "minecraft:empty");
    assert_eq!(chunk.stage(), Some(ChunkStatus::Empty));
    let section = chunk.section(-4).unwrap();
    assert_eq!(section.block_storage(), Some((5, words.as_slice())));
    assert_eq!(section.block_index(11), Some(9));
    assert_eq!(section.block_index(12), Some(8));
    assert_eq!(section.block_index(4095), Some(7));
    assert_eq!(chunk.to_nbt(), raw);
    let replacement = BlockState::new("test:block_6");
    chunk.set_block(-20, -64, -16, replacement.clone()).unwrap();
    let copy = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert_eq!(copy.block(-20, -64, -16), Some(&replacement));
    assert_eq!(*copy.block(-21, -64, -16).unwrap().name(), "test:block_9");

    let mut wide = raw.clone();
    let mut words = vec![0; 820];
    words[0] = 9 << 12;
    blocks(&mut wide).insert("data", Tag::LongArray(words.clone()));
    let decoded = ChunkData::from_nbt(wide.clone()).unwrap();
    let section = decoded.section(-4).unwrap();
    assert_eq!(section.block_storage(), Some((12, words.as_slice())));
    assert_eq!(section.block_index(1), Some(9));
    assert_eq!(decoded.into_nbt(), wide);

    let mut bad = raw.clone();
    let mut words = vec![0; 342];
    words[0] = 10;
    blocks(&mut bad).insert("data", Tag::LongArray(words));
    assert!(matches!(
        ChunkData::from_nbt(bad),
        Err(ChunkError::PaletteIndex {
            index: 0,
            value: 10,
            ..
        })
    ));

    raw.insert("xPos", Tag::Long(i64::from(i32::MAX) + 1));
    assert_eq!(
        ChunkData::from_nbt(raw).unwrap_err(),
        ChunkError::InvalidField("xPos")
    );
}

#[test]
fn lossless_unknown_tags_and_legacy_state_names_survive_edits() {
    let mut raw = empty().into_nbt();
    raw.insert("Status", Tag::String("another:full".into()));
    raw.insert("plugin", Tag::Long(i64::MIN));
    section(&mut raw).insert("extra", Tag::LongArray(vec![-1, 42]));
    blocks(&mut raw).insert("marker", Tag::Float(0x7fa1_2345));
    let props: Compound = [("variant", Tag::String("blue".into()))]
        .into_iter()
        .collect();
    let original: Compound = [
        ("Name", Tag::String("mod:tiles".into())),
        ("Properties", Tag::Compound(props)),
        ("extra", Tag::Byte(4)),
    ]
    .into_iter()
    .collect();
    blocks(&mut raw).insert("palette", Tag::List(vec![Tag::Compound(original.clone())]));
    let bytes = nbt::write_file(&raw).unwrap();
    let mut chunk = ChunkData::from_nbt(raw).unwrap();
    assert_eq!(chunk.stage(), None);
    assert_eq!(nbt::write_file(&chunk.to_nbt()).unwrap(), bytes);
    assert_eq!(
        chunk.block(-32, -64, -16).unwrap().property("variant"),
        Some(&NbtString::from("blue"))
    );
    chunk
        .set_block(-32, -64, -16, BlockState::new("minecraft:dirt"))
        .unwrap();
    let mut edited = chunk.into_nbt();
    assert_eq!(edited.get("plugin"), Some(&Tag::Long(i64::MIN)));
    assert_eq!(
        section(&mut edited).get("extra"),
        Some(&Tag::LongArray(vec![-1, 42]))
    );
    assert_eq!(
        blocks(&mut edited).get("marker"),
        Some(&Tag::Float(0x7fa1_2345))
    );
    let Some(Tag::List(palette)) = blocks(&mut edited).get("palette") else {
        panic!()
    };
    assert_eq!(palette[0], Tag::Compound(original));
}

#[test]
fn derived_fields_are_invalidated_on_real_block_changes_only() {
    let mut raw = empty().into_nbt();
    raw.insert("isLightOn", Tag::Byte(0));
    raw.insert("starlight.light_version", Tag::Int(11));
    section(&mut raw).insert("SkyLight", Tag::ByteArray(vec![0xf2; 2048]));
    let mut heights = vec![0; 37];
    heights[1] = 384;
    let maps: Compound = [
        ("WORLD_SURFACE", Tag::LongArray(heights)),
        ("plugin", Tag::Long(7)),
    ]
    .into_iter()
    .collect();
    raw.insert("Heightmaps", Tag::Compound(maps));
    let mut chunk = ChunkData::from_nbt(raw).unwrap();
    assert_eq!(chunk.sky_light(-32, -64, -16), Some(2));
    assert_eq!(chunk.sky_light(-31, -64, -16), Some(15));
    chunk
        .set_block(-32, -64, -16, BlockState::new("minecraft:air"))
        .unwrap();
    assert_eq!(
        chunk.heightmap("WORLD_SURFACE", -25, -16, 384),
        Ok(Some(320))
    );
    assert!(chunk.heightmap("WORLD_SURFACE", -25, -16, 256).is_err());
    chunk
        .set_block(-32, -64, -16, BlockState::new("minecraft:bedrock"))
        .unwrap();
    assert_eq!(chunk.heightmap("WORLD_SURFACE", -25, -16, 384), Ok(None));
    assert_eq!(chunk.sky_light(-32, -64, -16), None);
    let edited = chunk.into_nbt();
    assert!(edited.get("starlight.light_version").is_none());
    assert!(edited.get("isLightOn").is_none());
    let Some(Tag::Compound(maps)) = edited.get("Heightmaps") else {
        panic!()
    };
    assert_eq!(maps.get("plugin"), Some(&Tag::Long(7)));
}

#[test]
fn corrupt_data_indices_and_invalid_edits_are_rejected() {
    let mut chunk = empty();
    assert_eq!(
        chunk.set_block(-33, -64, -1, BlockState::new("x")),
        Err(ChunkError::OutsideChunk)
    );
    assert_eq!(
        chunk.set_block(-32, -65, -1, BlockState::new("x")),
        Err(ChunkError::MissingSection(-5))
    );
    let mut raw = chunk.into_nbt();
    section(&mut raw).insert("BlockLight", Tag::ByteArray(vec![0; 2047]));
    assert!(matches!(
        ChunkData::from_nbt(raw.clone()),
        Err(ChunkError::DataLength { .. })
    ));
    section(&mut raw).remove("BlockLight");
    blocks(&mut raw).insert(
        "palette",
        Tag::List(vec![Tag::String("a".into()), Tag::String("b".into())]),
    );
    assert!(matches!(
        ChunkData::from_nbt(raw.clone()),
        Err(ChunkError::DataLength { .. })
    ));
    let mut data = vec![0; 256];
    data[255] = i64::MIN;
    blocks(&mut raw).insert("data", Tag::LongArray(data));
    assert!(matches!(
        ChunkData::from_nbt(raw),
        Err(ChunkError::PaletteIndex {
            index: 4095,
            value: 8,
            ..
        })
    ));
}

#[test]
fn single_entry_palette_ignores_redundant_data_array_like_canvas() {
    let mut raw = empty().into_nbt();
    blocks(&mut raw).insert("data", Tag::LongArray(vec![0; 256]));
    let Some(Tag::Compound(biomes)) = section(&mut raw).get_mut("biomes") else {
        panic!("missing biomes");
    };
    biomes.insert("data", Tag::LongArray(vec![0; 1]));

    let mut chunk = ChunkData::from_nbt(raw).expect("single-entry palette with data should load");
    assert_eq!(*chunk.block(-32, -64, -16).unwrap().name(), "minecraft:air");
    assert_eq!(*chunk.biome(-32, -64, -16).unwrap(), "minecraft:plains");

    // Unmodified round-trip succeeds without breaking re-reads.
    let untouched = chunk.clone().into_nbt();
    let reread = ChunkData::from_nbt(untouched).unwrap();
    assert_eq!(*reread.block(-17, -49, -1).unwrap().name(), "minecraft:air");

    // Editing expands the palette cleanly, and reverting drops the stale data array.
    chunk
        .set_block(-32, -64, -16, BlockState::new("minecraft:stone"))
        .unwrap();
    assert_eq!(
        *chunk.block(-32, -64, -16).unwrap().name(),
        "minecraft:stone"
    );
    assert_eq!(*chunk.block(-31, -64, -16).unwrap().name(), "minecraft:air");

    chunk
        .set_block(-32, -64, -16, BlockState::new("minecraft:air"))
        .unwrap();
    let mut saved = chunk.into_nbt();
    assert!(blocks(&mut saved).get("data").is_none());

    // Wrong NBT type for data is still rejected even on a 1-entry palette.
    blocks(&mut saved).insert("data", Tag::Int(1));
    assert_eq!(
        ChunkData::from_nbt(saved).unwrap_err(),
        ChunkError::InvalidField("data")
    );
}
