//! StemBlock fruit placement and AttachedStemBlock neighbor updates.
use super::*;
use crate::random::RandomSource;

struct Stem {
    growing: &'static str,
    attached: &'static str,
    fruit: &'static str,
}

const STEMS: [Stem; 2] = [
    Stem {
        growing: "minecraft:melon_stem",
        attached: "minecraft:attached_melon_stem",
        fruit: "minecraft:melon",
    },
    Stem {
        growing: "minecraft:pumpkin_stem",
        attached: "minecraft:attached_pumpkin_stem",
        fruit: "minecraft:pumpkin",
    },
];

// Direction.Plane.HORIZONTAL order differs from Direction's wire IDs.
const HORIZONTAL: [(&str, usize); 4] = [("north", 2), ("east", 5), ("south", 3), ("west", 4)];

pub(super) fn candidates(pos: Pos, state: &BlockState) -> Option<[Pos; 4]> {
    STEMS
        .iter()
        .any(|s| *state.name() == s.growing)
        .then(|| HORIZONTAL.map(|(_, face)| offset(pos, face)))
}

pub(super) fn survives(patch: &Patch<'_>, pos: Pos) -> bool {
    // Both attached and growing stems use supports_stem_crops.
    patch
        .block(offset(pos, 0))
        .is_some_and(|s| *s.name() == "minecraft:farmland")
}

pub(super) fn fruit(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    bonemeal: bool,
) -> io::Result<()> {
    // Try exactly one direction, even if the selected neighbor is obstructed.
    let (facing, face) = HORIZONTAL[random.next_bounded(4) as usize];
    let target = offset(pos, face);
    // An unavailable or protected destination leaves the stem mature.
    if (bonemeal && patch.blocked_fruit.contains(&target))
        || patch.writing.contains(&cell(pos))
        || !crops::air(patch, target)
    {
        return Ok(());
    }
    let Some(base) = patch.block(offset(target, 0)) else {
        return Ok(());
    };
    // supports_stem_fruit delegates to supports_vegetation.
    if *base.name() != "minecraft:farmland"
        && !plant::substrate_overworld(&base.name().to_string_lossy())
    {
        return Ok(());
    }
    if let Some(stem) = STEMS.iter().find(|s| *state.name() == s.growing)
        && let Some(fruit) = fire::grow_proposal(patch, target, BlockState::new(stem.fruit))
        && patch.set(target, fruit)?
    {
        patch.set(
            pos,
            BlockState::new(stem.attached).with_property("facing", facing),
        )?;
    }
    Ok(())
}

pub(super) fn update_shape(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    let Some(stem) = STEMS.iter().find(|s| *state.name() == s.attached) else {
        return Ok(());
    };
    let facing = state.property("facing");
    let Some((_, face)) = HORIZONTAL
        .into_iter()
        .find(|&(name, _)| facing.is_none_or(|f| *f == name))
    else {
        return Ok(());
    };
    // An unloaded neighbor is not evidence of a harvested fruit.
    if patch
        .block(offset(pos, face))
        .is_some_and(|s| *s.name() != stem.fruit)
    {
        patch.set(pos, BlockState::new(stem.growing).with_property("age", "7"))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn seeded_stem_bonemeal_can_place_fruit_in_the_next_chunk() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    crops::with_owner(Default::default(), |patch| {
        let pos = [47, 64, 40];
        let east = [48, 64, 40];
        let stem = |age| BlockState::new("minecraft:melon_stem").with_property("age", age);
        assert_ne!(cell(pos), cell(east));
        assert!(candidates(pos, &stem("3")).unwrap().contains(&east));
        patch.set(
            offset(pos, 0),
            BlockState::new("minecraft:farmland").with_property("moisture", "7"),
        )?;
        // Seed 1 matures the stem, passes the growth roll and selects east.
        patch.blocked_fruit.push(east);
        for blocked in [true, false] {
            patch.set(pos, stem("3"))?;
            assert!(crops::bonemeal(
                patch,
                pos,
                &stem("3"),
                &mut LegacyRandomSource::new(1)
            )?);
            if blocked {
                assert_eq!(patch.block(pos), Some(stem("7")));
                assert!(crops::air(patch, east));
                patch.blocked_fruit.clear();
            }
        }
        assert_eq!(patch.block(east), Some(BlockState::new("minecraft:melon")));
        assert_eq!(
            patch.block(pos),
            Some(BlockState::new("minecraft:attached_melon_stem").with_property("facing", "east"))
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn seeded_stems_attach_and_recover_after_harvest() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    crops::with_owner(Default::default(), |patch| {
        for (x, seed, stem) in [
            (38, "melon_seeds", &STEMS[0]),
            (42, "pumpkin_seeds", &STEMS[1]),
        ] {
            let pos = [x, 64, 40];
            let east = offset(pos, 5);
            let west = offset(pos, 4);
            let below = offset(pos, 0);
            let farm = BlockState::new("minecraft:farmland").with_property("moisture", "7");
            let growing = |age| BlockState::new(stem.growing).with_property("age", age);
            let attached = |face| BlockState::new(stem.attached).with_property("facing", face);
            assert!(!survives(patch, pos));
            patch.set(below, farm.clone())?;
            assert_eq!(
                plant::plant(patch, below, &farm, 1, &Item::new(seed, 1)?)?,
                Some(pos)
            );
            assert_eq!(patch.block(pos), Some(growing("0")));

            // Seed 1 gives +4 ages, then 0.10047 < 1/7, then east.
            patch.set(pos, growing("3"))?;
            let mut random = LegacyRandomSource::new(1);
            assert!(crops::bonemeal(patch, pos, &growing("3"), &mut random)?);
            assert_eq!(patch.block(east), Some(BlockState::new(stem.fruit)));
            assert_eq!(patch.block(pos), Some(attached("east")));
            assert!(!crops::ticks(&attached("east")));
            patch.set(east, BlockState::new("minecraft:air"))?;
            patch.check_support(pos)?;
            assert_eq!(patch.block(pos), Some(growing("7")));
            assert!(crops::ticks(&growing("7")));
            assert!(!crops::bonemeal(patch, pos, &growing("7"), &mut random)?);

            // Seed 4096 tries west. Stone fails without trying another face.
            for base in ["stone", "dirt"] {
                patch.set(
                    offset(west, 0),
                    BlockState::new(format!("minecraft:{base}")),
                )?;
                random.set_seed(4096);
                crops::random_tick(patch, pos, &growing("7"), &mut random)?;
                if base == "stone" {
                    assert_eq!(patch.block(pos), Some(growing("7")));
                    assert!(crops::air(patch, west));
                }
            }
            assert_eq!(patch.block(west), Some(BlockState::new(stem.fruit)));
            assert_eq!(patch.block(pos), Some(attached("west")));
        }
        Ok(())
    })
}
