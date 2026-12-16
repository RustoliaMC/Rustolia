use super::*;
use crate::nbt::Tag;

struct Materials;
impl Optics for Materials {
    fn cell(&self, state: &BlockState) -> Option<Cell> {
        let (id, opacity, emission, sided) = match state.name().to_string_lossy().as_str() {
            "minecraft:air" => (0, 0, 0, false),
            "stone" => (1, 15, 0, false),
            "lamp" => (2, 15, 15, false),
            "candle" => (3, 0, 7, false),
            "water" => (4, 1, 0, false),
            "slab" => (5, 0, 0, true),
            "fog" => (6, 4, 0, false),
            _ => return None,
        };
        Some(Cell {
            id,
            opacity,
            emission,
            sided,
        })
    }
    fn blocked(&self, from: u32, to: u32, face: u8) -> bool {
        // A bottom slab's full face is on its underside.
        (from == 5 && face == 0) || (to == 5 && face == 1)
    }
}

fn empty(x: i32, z: i32) -> ChunkData {
    ChunkData::new_flat(ChunkPos::new(x, z), -1, 2, &[], "minecraft:plains").unwrap()
}

fn light(chunks: &mut [ChunkData], sky: bool) -> Vec<bool> {
    calculate(chunks.iter(), &Materials, 2, sky)
        .unwrap()
        .into_iter()
        .zip(chunks)
        .map(|(result, chunk)| result.apply(chunk).unwrap())
        .collect()
}

#[test]
fn parallel_passes_pack_identically_to_sequential_passes() {
    let mut chunks = [empty(-1, 0), empty(0, 0)];
    for (index, x, material) in [(0, -1, "lamp"), (1, 0, "slab"), (1, 1, "water")] {
        chunks[index]
            .set_block(x, 0, 3, BlockState::new(material))
            .unwrap();
    }
    let parallel = calculate(&chunks, &Materials, 2, true).unwrap();
    assert_sequential_light(&chunks, &Materials, parallel);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn compute_matches_sequential_passes_with_vanilla_registry() {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let mut chunks = [empty(-1, 0), empty(0, 0)];
    chunks[0]
        .set_block(-1, 0, 3, BlockState::new("minecraft:glowstone"))
        .unwrap();
    chunks[1]
        .set_block(0, 0, 3, BlockState::new("minecraft:stone"))
        .unwrap();
    let parallel = compute(&chunks, &registry, 2, true).unwrap();
    assert_sequential_light(&chunks, &registry, parallel);
}

fn assert_sequential_light(
    chunks: &[ChunkData],
    registry: &impl Optics,
    parallel: Vec<ChunkLight>,
) {
    let grid = Grid::new(&chunks.iter().collect::<Vec<_>>(), registry, -1, 2).unwrap();
    let block = grid.block_light(registry);
    let sky = grid.sky_light(registry);
    assert_eq!(parallel.len(), chunks.len());
    for (index, result) in parallel.iter().enumerate() {
        assert_eq!(result.pos(), chunks[index].pos());
        for (layer, actual) in result.layers().enumerate() {
            let start = (index * 4 + layer) * VOLUME;
            assert_eq!(
                actual,
                (
                    Some(pack(&sky[start..start + VOLUME]).as_slice()),
                    Some(pack(&block[start..start + VOLUME]).as_slice()),
                ),
            );
        }
    }
}

#[test]
fn brightest_emitter_wins_despite_input_order_and_removal() {
    let mut chunks = [empty(0, 0), empty(-1, 0)];
    chunks[0]
        .set_block(3, 0, 1, BlockState::new("candle"))
        .unwrap();
    chunks[1]
        .set_block(-1, 0, 1, BlockState::new("lamp"))
        .unwrap();
    assert_eq!(light(&mut chunks, false), [true, true]);
    assert_eq!(chunks[0].block_light(0, 0, 1), Some(14));
    assert_eq!(chunks[0].block_light(3, 0, 1), Some(11));
    assert_eq!(chunks[0].block_light(13, 0, 1), Some(1));
    assert_eq!(chunks[0].block_light(14, 0, 1), Some(0));
    assert_eq!(chunks[0].sky_light(3, 0, 1), None);
    chunks.reverse();
    assert_eq!(light(&mut chunks, false), [false, false]);
    chunks[0]
        .set_block(-1, 0, 1, BlockState::new("minecraft:air"))
        .unwrap();
    assert_eq!(light(&mut chunks, false), [true, true]);
    assert_eq!(chunks[1].block_light(3, 0, 1), Some(7));
    assert_eq!(chunks[0].block_light(-1, 0, 1), Some(3));
}

#[test]
fn direct_sky_and_lateral_flood_respect_opacity_and_faces() {
    let mut chunks = [empty(0, 0)];
    for (x, material) in [(1, "stone"), (4, "slab"), (7, "water"), (10, "fog")] {
        chunks[0]
            .set_block(x, 0, 3, BlockState::new(material))
            .unwrap();
    }
    light(&mut chunks, true);
    let c = &chunks[0];
    assert_eq!(c.sky_light(1, 0, 3), Some(0));
    assert_eq!(c.sky_light(1, -1, 3), Some(14));
    assert_eq!(c.sky_light(4, 0, 3), Some(15));
    assert_eq!(c.sky_light(4, -1, 3), Some(14));
    assert_eq!(c.sky_light(7, 0, 3), Some(14));
    assert_eq!(c.sky_light(10, 0, 3), Some(11));
    assert_eq!(c.sky_light(5, 31, 3), Some(15));
    assert_eq!(c.sky_light(5, -32, 3), Some(15));
    assert_eq!(c.sky_light(5, 32, 3), None);
    assert_eq!(c.sky_light(5, -33, 3), None);
}

#[test]
fn chunk_edge_sunlight_enters_a_roofed_neighbor_without_wrapping() {
    let mut chunks = [empty(-2, 1), empty(-2, 0), empty(1, 0)];
    for x in -32..=-17 {
        for z in 0..16 {
            chunks[1]
                .set_block(x, 4, z, BlockState::new("stone"))
                .unwrap();
        }
    }
    light(&mut chunks, true);
    assert_eq!(chunks[1].sky_light(-25, 3, 15), Some(14));
    assert_eq!(chunks[1].sky_light(-25, 3, 2), Some(1));
    assert_eq!(chunks[1].sky_light(-25, 3, 0), Some(0));
    assert_eq!(chunks[1].sky_light(-25, -31, 12), Some(11));
    chunks[0]
        .set_block(-18, -16, 16, BlockState::new("lamp"))
        .unwrap();
    light(&mut chunks, true);
    assert_eq!(chunks[1].block_light(-18, -17, 15), Some(13));
    assert_eq!(chunks[2].block_light(16, -16, 0), Some(0));
}

#[test]
fn stale_light_is_rejected_and_new_edits_invalidate_recomputed_channels() {
    let mut chunk = empty(0, 0);
    let mut result = calculate([&chunk], &Materials, 2, true).unwrap();
    chunk.set_block(1, 1, 1, BlockState::new("lamp")).unwrap();
    assert!(result.pop().unwrap().apply(&mut chunk).is_err());
    assert!(chunk.block_light(1, 1, 1).is_none());
    light(std::slice::from_mut(&mut chunk), true);
    let saved = ChunkData::from_nbt(chunk.to_nbt()).unwrap();
    assert_eq!(saved.block_light(1, 1, 1), Some(15));
    assert_eq!(saved.sky_light(1, 1, 1), Some(0));
    assert_eq!(
        saved.to_nbt().get("starlight.light_version"),
        Some(&Tag::Int(11))
    );
    chunk.set_block(1, 1, 1, BlockState::new("stone")).unwrap();
    assert!(chunk.sky_light(1, 1, 1).is_none());
    assert!(chunk.block_light(1, 1, 1).is_none());
    assert_eq!(chunk.to_nbt().get("starlight.light_version"), None);
    light(std::slice::from_mut(&mut chunk), false);
    assert_eq!(chunk.sky_light(1, 1, 1), None);
    assert_eq!(chunk.block_light(1, 1, 1), Some(0));
}

#[test]
fn incompatible_heights_versions_and_unresolved_states_fail_before_publication() {
    let mut chunk = empty(0, 0);
    let mut old = chunk.to_nbt();
    old.insert("DataVersion", Tag::Int(DATA_VERSION - 1));
    assert!(calculate([&ChunkData::from_nbt(old).unwrap()], &Materials, 2, true).is_err());
    assert!(calculate([&chunk, &chunk], &Materials, 2, true).is_err());
    assert!(calculate([&chunk], &Materials, 1, true).is_err());
    assert!(calculate([&chunk], &Materials, u16::MAX, true).is_err());
    assert!(calculate([&chunk], &Materials, 0, true).is_err());
    let mut result = calculate([&chunk], &Materials, 2, true).unwrap();
    assert!(result.pop().unwrap().apply(&mut empty(1, 0)).is_err());
    chunk
        .set_block(0, 0, 0, BlockState::new("unknown"))
        .unwrap();
    assert!(calculate([&chunk], &Materials, 2, true).is_err());
    assert!(chunk.sky_light(0, 0, 0).is_none());
}

impl ChunkIds for Materials {
    fn block_id(&self, state: &BlockState) -> Option<u32> {
        self.cell(state).map(|cell| cell.id)
    }
    fn biome_id(&self, _: &str) -> Option<u32> {
        Some(0)
    }
    fn block_bits(&self) -> u8 {
        15
    }
    fn biome_bits(&self) -> u8 {
        7
    }
}

#[test]
fn live_light_packets_match_materialized_chunks_after_source_removal() {
    use crate::chunk_wire::{LightPacket, Lighting, encode_chunk_with, encode_light_update};
    let mut chunks = [empty(-1, -1), empty(0, -1)];
    for sky in [true, false] {
        for state in ["lamp", "minecraft:air"] {
            chunks[0]
                .set_block(-1, 3, -3, BlockState::new(state))
                .unwrap();
            let results = calculate(chunks.iter(), &Materials, 2, sky).unwrap();
            for (chunk, result) in chunks.iter().zip(results) {
                let packet = LightPacket::new(&result);
                let mut stored = chunk.clone();
                result.apply(&mut stored).unwrap();
                assert_eq!(packet.update, encode_light_update(&stored, 2).unwrap());
                assert_eq!(
                    packet.chunk(chunk, &Materials).unwrap(),
                    encode_chunk_with(&stored, &Materials, 2, Lighting::Stored).unwrap()
                );
            }
        }
    }
}
