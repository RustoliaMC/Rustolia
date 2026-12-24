//! Budding amethyst samples one adjacent face per successful random roll.
use super::*;
use crate::blocks_extra::{
    Direction,
    natural::{
        AmethystClusterBlock, AmethystGrowth, AmethystNeighbor, AmethystStage, BuddingAmethystBlock,
    },
    water::WaterloggedBlock,
};
use crate::random::RandomSource;

pub(super) const BUDDING: &str = "minecraft:budding_amethyst";
const STAGES: [(AmethystStage, &str); 4] = [
    (AmethystStage::Small, "minecraft:small_amethyst_bud"),
    (AmethystStage::Medium, "minecraft:medium_amethyst_bud"),
    (AmethystStage::Large, "minecraft:large_amethyst_bud"),
    (AmethystStage::Cluster, "minecraft:amethyst_cluster"),
];
const FACES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

fn neighbor(registry: &RegistrySnapshot, state: &BlockState) -> AmethystNeighbor {
    if registry.is_air(state) {
        return AmethystNeighbor::Air;
    }
    if *state.name() == "minecraft:water" && state.property("level").is_none_or(|v| *v == "0") {
        return AmethystNeighbor::FullWater;
    }
    let Some((stage, _)) = STAGES.iter().find(|(_, name)| *state.name() == *name) else {
        return AmethystNeighbor::Other;
    };
    let Some(state) = state.expanded_state(registry) else {
        return AmethystNeighbor::Other;
    };
    let Some(facing) = Direction::ALL
        .into_iter()
        .zip(FACES)
        .find_map(|(direction, name)| {
            state
                .property("facing")
                .is_some_and(|v| *v == name)
                .then_some(direction)
        })
    else {
        return AmethystNeighbor::Other;
    };
    AmethystNeighbor::Bud(AmethystClusterBlock {
        stage: *stage,
        facing,
        waterlogged: state.property("waterlogged").is_some_and(|v| *v == "true"),
    })
}

pub(super) fn random_tick(
    p: &mut Patch<'_>,
    pos: Pos,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let Some((target, growth)) = BuddingAmethystBlock::random_tick(pos, random, |at| {
        p.block(at)
            .map_or(AmethystNeighbor::Other, |s| neighbor(p.registry, &s))
    }) else {
        return Ok(());
    };
    let (AmethystGrowth::Spread(bud) | AmethystGrowth::Grow(bud)) = growth;
    let new = BlockState::new(STAGES[bud.stage as usize].1)
        .with_property("facing", FACES[bud.facing as usize])
        .with_property(
            "waterlogged",
            if bud.source().is_some() {
                "true"
            } else {
                "false"
            },
        );
    let approved = match growth {
        AmethystGrowth::Spread(_) => fire::spread_proposal(p, pos, target, new),
        AmethystGrowth::Grow(_) => fire::grow_proposal(p, target, new),
    };
    if let Some(state) = approved {
        p.set(target, state)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn seeded_budding_amethyst_advances_waterlogged_stages() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    crops::with_owner(Default::default(), |p| {
        let pos = [40, 68, 40];
        let seed = (0..100)
            .find(|&seed| {
                let mut rng = LegacyRandomSource::new(seed);
                rng.next_bounded(5) == 0 && rng.next_bounded(6) == 1
            })
            .unwrap();
        let target = offset(pos, 1);
        p.set(pos, BlockState::new(BUDDING))?;
        p.set(target, BlockState::new("minecraft:water"))?;
        for (_, expected) in STAGES {
            random_tick(p, pos, &mut LegacyRandomSource::new(seed))?;
            let state = p.block(target).unwrap();
            assert_eq!(*state.name(), expected);
            assert_eq!(*state.property("waterlogged").unwrap(), "true");
            assert_eq!(*state.property("facing").unwrap(), "up");
        }
        let cluster = p.block(target);
        random_tick(p, pos, &mut LegacyRandomSource::new(seed))?;
        assert_eq!(p.block(target), cluster);
        Ok(())
    })
}
