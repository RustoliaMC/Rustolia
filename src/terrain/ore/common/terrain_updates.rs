use super::*;
use crate::chunk::ChunkData;
use crate::nbt::{self, Limits, Tag};
use crate::registry::heightmap_registry;

const POS: ChunkPos = ChunkPos::new(-2, -3);
const LOW: [i32; 3] = [-32, -64, -48];
const HIGH: [i32; 3] = [-17, 319, -33];
const REPEATED: [i32; 3] = [-25, -53, -45];

fn target(posts: Vec<[i32; 3]>) -> DecoratedVolume {
    let volume = CarvedVolume {
        cells: SurfaceChunk {
            states: vec![0; 24 * 4096],
            updates: vec![false; 24 * 4096],
        },
        biomes: vec![[0; 64]; 24],
    };
    let report = DecorationReport {
        post_processing: posts,
        ..Default::default()
    };
    DecoratedVolume::target(volume, report, POS.x, POS.z)
}

#[test]
fn ordered_terrain_and_decoration_marks_survive_chunk_nbt() {
    let registry = heightmap_registry();
    let mut decorated = target(vec![HIGH, REPEATED, LOW]);
    // Only LOW is still water. The other marked cells were overwritten.
    decorated.volume.cells.states[0] = registry.default_block_state("minecraft:water").unwrap();
    decorated.volume.cells.updates[0] = true;
    let mut marks: [Vec<u16>; 24] = Default::default();
    marks[0] = vec![0x3b7, 0, 0x3b7];
    marks[23].push(0xfff);
    decorated.prepend_terrain_updates(POS, -4, &marks).unwrap();
    assert_eq!(
        decorated.post_processing,
        [REPEATED, LOW, REPEATED, HIGH, HIGH, REPEATED, LOW]
    );
    assert!(!decorated.volume.cells.updates.contains(&true));

    let chunk =
        ChunkData::from_decorated(POS, -4, &decorated, &[], None, &registry, "carved").unwrap();
    let bytes = nbt::write_file(&chunk.preview_nbt()).unwrap();
    let saved = nbt::read_file(&bytes, Limits::default()).unwrap();
    let mut sections = vec![Tag::List(vec![]); 24];
    sections[0] = Tag::List([0x3b7, 0, 0x3b7, 0x3b7, 0].map(Tag::Short).into());
    sections[23] = Tag::List(vec![Tag::Short(0xfff); 2]);
    assert_eq!(saved.get("PostProcessing"), Some(&Tag::List(sections)));
    let restored = ChunkData::from_nbt(saved).unwrap();
    assert_eq!(
        restored.fluid_post_positions().unwrap(),
        [REPEATED, LOW, REPEATED, REPEATED, LOW, HIGH, HIGH]
    );
}

#[test]
fn empty_terrain_leaves_features_and_ticks_alone() {
    let mut decorated = target(vec![LOW, HIGH, LOW]);
    let tick = SpringTick::immediate(LOW, 1);
    decorated.fluid_ticks.push(tick);
    decorated.volume.cells.updates[0] = true;
    decorated
        .prepend_terrain_updates(POS, -4, &Default::default())
        .unwrap();
    assert_eq!(decorated.post_processing, [LOW, HIGH, LOW]);
    assert_eq!(decorated.fluid_ticks, [tick]);
    assert!(!decorated.volume.cells.updates[0]);
}

#[test]
fn invalid_marks_and_geometry_leave_target_intact() {
    let mut decorated = target(vec![LOW]);
    decorated.volume.cells.updates[0] = true;
    let mut marks: [Vec<u16>; 24] = Default::default();
    marks[0].push(0);
    marks[23].push(4096);
    assert!(decorated.prepend_terrain_updates(POS, -4, &marks).is_err());
    marks[23].clear();
    assert!(decorated.prepend_terrain_updates(POS, 0, &marks).is_err());
    let overflow = ChunkPos::new(i32::MAX, POS.z);
    assert!(
        decorated
            .prepend_terrain_updates(overflow, -4, &marks)
            .is_err()
    );
    decorated.volume.biomes.pop();
    assert!(decorated.prepend_terrain_updates(POS, -4, &marks).is_err());
    decorated.volume.biomes.push([0; 64]);
    assert_eq!(decorated.post_processing, [LOW]);
    for invalid in [
        [-33, 0, -48],
        [-32, 320, -48],
        [-32, -65, -48],
        [-32, 0, -32],
    ] {
        decorated.post_processing.push(invalid);
        assert!(decorated.prepend_terrain_updates(POS, -4, &marks).is_err());
        assert_eq!(decorated.post_processing, [LOW, invalid]);
        decorated.post_processing.pop();
    }
    assert!(decorated.volume.cells.updates[0]);
}

#[test]
fn activation_bound_counts_duplicates_and_later_effects_together() {
    let mut decorated = target(vec![HIGH]);
    decorated.volume.cells.updates[0] = true;
    let mut marks: [Vec<u16>; 24] = Default::default();
    marks[0] = vec![0; 24 * 4096];
    assert!(decorated.prepend_terrain_updates(POS, -4, &marks).is_err());
    assert_eq!(decorated.post_processing, [HIGH]);
    assert!(decorated.volume.cells.updates[0]);
    marks[0].pop();
    decorated.prepend_terrain_updates(POS, -4, &marks).unwrap();
    assert_eq!(decorated.post_processing.len(), 24 * 4096);
    assert_eq!(decorated.post_processing.last(), Some(&HIGH));
    assert!(!decorated.volume.cells.updates[0]);
}
