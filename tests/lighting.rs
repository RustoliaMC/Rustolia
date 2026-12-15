use rustolia::chunk::{BlockState, ChunkData};
use rustolia::lighting::{self, MAX_LIGHT_SECTIONS};
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::flat_chunk;
use std::time::Instant;

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn full_play_window_recomputes_across_chunk_and_section_edges() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut chunks: Vec<_> = (-2..=2)
        .flat_map(|z| (-2..=2).map(move |x| flat_chunk(ChunkPos::new(x, z))))
        .collect();
    let start = Instant::now();
    lighting::relight(chunks.iter_mut(), &registry, 24, true).unwrap();
    eprintln!(
        "25 flat chunks, including writing light arrays: {:?}",
        start.elapsed()
    );
    for chunk in &chunks {
        let x = chunk.pos().x * 16;
        let z = chunk.pos().z * 16;
        assert_eq!(chunk.sections().len(), 26);
        assert_eq!(chunk.sky_light(x, -80, z), Some(0));
        assert_eq!(chunk.sky_light(x, 63, z), Some(0));
        assert_eq!(chunk.sky_light(x, 64, z), Some(15));
        assert_eq!(chunk.sky_light(x, 335, z), Some(15));
        assert_eq!(chunk.block_light(x, 64, z), Some(0));
    }
    chunks[12]
        .set_block(15, 64, 15, BlockState::new("minecraft:glowstone"))
        .unwrap();
    let start = Instant::now();
    let result = lighting::compute(&chunks, &registry, 24, true).unwrap();
    let mut changed = Vec::new();
    for (chunk, light) in chunks.iter_mut().zip(result) {
        assert_eq!(chunk.pos(), light.pos());
        if light.apply(chunk).unwrap() {
            changed.push(chunk.pos());
        }
    }
    eprintln!("25 chunks after corner light edit: {:?}", start.elapsed());
    assert_eq!(
        changed,
        [
            ChunkPos::new(0, 0),
            ChunkPos::new(1, 0),
            ChunkPos::new(0, 1),
            ChunkPos::new(1, 1)
        ]
    );
    assert_eq!(chunks[13].block_light(16, 64, 15), Some(14));
    assert_eq!(chunks[18].block_light(16, 64, 16), Some(13));
    chunks[12]
        .set_block(15, 64, 15, BlockState::new("minecraft:air"))
        .unwrap();
    lighting::relight(chunks.iter_mut(), &registry, 24, true).unwrap();
    assert_eq!(chunks[18].block_light(16, 64, 16), Some(0));
    let input = std::iter::repeat_n(&chunks[0], 1 + MAX_LIGHT_SECTIONS / 26);
    assert!(lighting::compute(input, &registry, 24, true).is_err());
}

#[test]
fn section_light_setter_validates_both_channels_before_modifying() {
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-1, 0), -1, 1, &[], "minecraft:plains").unwrap();
    let original = chunk.to_nbt();
    assert!(
        chunk
            .set_section_light(-2, Some(vec![1; 2048]), Some(vec![2; 2047]))
            .is_err()
    );
    assert!(
        chunk
            .set_section_light(128, Some(vec![1; 2048]), None)
            .is_err()
    );
    assert_eq!(original, chunk.to_nbt());
    assert!(
        chunk
            .set_section_light(-2, Some(vec![0xa3; 2048]), Some(vec![0; 2048]))
            .unwrap()
    );
    assert_eq!(chunk.block_light(-16, -32, 0), Some(3));
    assert_eq!(chunk.block_light(-15, -32, 0), Some(10));
    assert_eq!(chunk.sky_light(-15, -32, 0), Some(0));
    assert!(
        !chunk
            .set_section_light(-2, Some(vec![0xa3; 2048]), Some(vec![0; 2048]))
            .unwrap()
    );
    let mut loaded = ChunkData::from_nbt(chunk.to_nbt()).unwrap();
    assert_eq!(loaded.block_light(-15, -32, 0), Some(10));
    assert_eq!(loaded.sky_light(-15, -32, 0), Some(0));
    loaded
        .set_block(-12, -8, 14, BlockState::new("minecraft:stone"))
        .unwrap();
    assert!(loaded.block_light(-15, -32, 0).is_none());
    assert!(loaded.sky_light(-15, -32, 0).is_none());
}
