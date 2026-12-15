//! Oak, fancy oak, birch and cherry use the 5% decorator on flower variants.
use super::Pos;
use crate::random::RandomSource;
use crate::terrain::{GeneratedNest, trees};

pub(super) fn choose(
    logs: &[Pos],
    leaves: &[Pos],
    air: impl Fn(Pos) -> bool,
    random: &mut impl RandomSource,
) -> Option<Pos> {
    let mut logs = logs.to_vec();
    trees::decorator_order(&mut logs);
    // Only the first leaf's height matters, even for overlapping crowns.
    let lowest_leaf = leaves.iter().map(|p| p[1]).min();
    GeneratedNest::site(&logs, lowest_leaf, 0.05, air, random)
}

/// CapturedBlockState.addBees runs after approval with the level RNG.
pub(super) fn populate(pos: Pos, random: &mut impl RandomSource) -> GeneratedNest {
    GeneratedNest::populate(pos, random)
}

#[test]
fn sapling_nest_site_clearance_and_captured_occupants() {
    use crate::chunk::{BlockState, ChunkData};
    use crate::nbt::Tag;
    use crate::random::LegacyRandomSource;
    use crate::region::ChunkPos;

    // Two same-height logs whose spread-hash order differs from insertion.
    let logs = [[8, 65, 8], [9, 65, 8], [8, 64, 8]];
    let leaves = [[8, 68, 8], [8, 66, 8], [8, 66, 8]];
    let mut random = LegacyRandomSource::new(4640);
    let air = |p| !logs.contains(&p);
    assert_eq!(
        choose(&logs, &leaves, air, &mut random.clone()),
        Some([9, 65, 9])
    );
    // Block the south exit of the first candidate.
    let clear = |p| air(p) && p != [9, 65, 10];
    let pos = choose(&logs, &leaves, clear, &mut random).unwrap();
    assert_eq!(pos, [8, 65, 9]);
    assert_eq!(random.next_int(), -464_972_374);
    let nest = populate(pos, &mut LegacyRandomSource::new(0));
    assert_eq!(nest.ticks_in_hive, [159, 379, 64]);

    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(0, 0), 4, 1, &[], "minecraft:plains").unwrap();
    assert!(chunk.install_nest(nest.clone()).is_err());
    let state = BlockState::new("minecraft:bee_nest")
        .with_property("facing", "south")
        .with_property("honey_level", "0");
    let [x, y, z] = pos;
    chunk.set_block(x, y, z, state).unwrap();
    let revision = chunk.block_revision();
    chunk.install_nest(nest.clone()).unwrap();
    assert_eq!(chunk.block_revision(), revision);
    let mut restored = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert!(restored.install_nest(nest.clone()).is_err());
    assert_eq!(
        restored.block_entities().unwrap(),
        [Tag::Compound(nest.to_nbt())]
    );
}
