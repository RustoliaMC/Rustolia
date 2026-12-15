//! SweetBerryBushBlock and CaveVines share player harvesting and its editable drops.
use super::{BlockState, Item, Patch, Pos, fire, ground, reward_random};
use crate::random::RandomSource;
use std::io;

fn age(state: &BlockState) -> Option<u8> {
    if *state.name() != "minecraft:sweet_berry_bush" {
        return None;
    }
    match state.property("age").map(|age| age.as_utf16()) {
        None => Some(0),
        Some(&[digit @ 48..=51]) => Some(digit as u8 - b'0'),
        _ => None,
    }
}

pub(super) fn ticks(state: &BlockState) -> bool {
    matches!(age(state), Some(0..=2))
}

fn grows(
    state: &BlockState,
    random: &mut impl RandomSource,
    brightness_above: impl FnOnce() -> io::Result<u8>,
) -> io::Result<bool> {
    // Spigot's default sweetBerryModifier is 100. Java draws first, even
    // in darkness, then checks raw light in the block above the bush.
    Ok(ticks(state) && random.next_float() < 100. / 500. && brightness_above()? >= 9)
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if grows(state, random, || patch.brightness([x, y + 1, z]))? {
        let next = state
            .clone()
            .with_property("age", (age(state).unwrap() + 1).to_string());
        if let Some(approved) = fire::grow_proposal(patch, pos, next) {
            patch.set(pos, approved)?;
        }
    }
    Ok(())
}

pub(super) fn bonemeal(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<bool> {
    let Some(current @ 0..=2) = age(state) else {
        return Ok(false);
    };
    patch.set(
        pos,
        state
            .clone()
            .with_property("age", (current + 1).to_string()),
    )
}

fn harvest(current: u8, random: &mut impl RandomSource) -> [u8; 2] {
    // Each nonempty pool gets its own popResource call, with no tool.
    [
        u8::from(current == 3),
        random.next_int_inclusive(1, 2) as u8,
    ]
}

pub(super) fn pick(
    patch: &mut Patch<'_>,
    player: [u8; 16],
    pos: Pos,
    state: &BlockState,
) -> io::Result<super::FarmResult> {
    use super::{FarmResult, cell};
    use crate::play::{EntityChangeBlockEvent, EntityChangeSource, HarvestEvent};
    if patch.block(pos).as_ref() != Some(state) {
        return Ok(FarmResult::Pass);
    }
    let (next, mut drops) = if let Some(current @ 2..=3) = age(state) {
        let drops = harvest(current, &mut reward_random()?)
            .into_iter()
            .filter(|&n| n != 0)
            .map(|n| Item::new("sweet_berries", n))
            .collect::<io::Result<Vec<_>>>()?;
        (state.clone().with_property("age", "1"), drops)
    } else if super::vines::berries(state) {
        let next = state.clone().with_property("berries", "false");
        if let Some(handler) = &patch.sim.entity_change_block_events {
            let Some(owner) = patch.sim.owner.upgrade() else {
                return Ok(FarmResult::Denied);
            };
            if !handler(EntityChangeBlockEvent {
                source: EntityChangeSource::Player(player),
                default_cancelled: false,
                pos,
                old: state.clone(),
                new: next.clone(),
                chunk: patch.terrain[&cell(pos)].clone(),
                owner,
            }) {
                return Ok(FarmResult::HarvestCancelled);
            }
        }
        (next, vec![Item::new("glow_berries", 1)?])
    } else {
        return Ok(FarmResult::Pass);
    };
    if let Some(handler) = &patch.sim.harvest_events {
        let Some(owner) = patch.sim.owner.upgrade() else {
            return Ok(FarmResult::Denied);
        };
        let Some(approved) = handler(HarvestEvent {
            player,
            hand: 0,
            pos,
            drops,
            chunk: patch.terrain[&cell(pos)].clone(),
            owner,
        }) else {
            return Ok(FarmResult::HarvestCancelled);
        };
        if approved
            .iter()
            .any(|item| crate::menu::metadata(patch.registry, item).is_err())
        {
            return Ok(FarmResult::HarvestCancelled);
        }
        drops = approved;
    }
    if !patch.set(pos, next)? {
        return Ok(FarmResult::Denied);
    }
    // Patch::finish applies block_drops without cancelling the age reset.
    patch.drops.extend(
        drops
            .into_iter()
            .map(|item| (ground::Source::Block(pos), item)),
    );
    Ok(FarmResult::Harvest)
}

#[test]
fn seeded_berry_growth_and_harvest_pools() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    let bush = |age: &str| BlockState::new("minecraft:sweet_berry_bush").with_property("age", age);
    let mut random = LegacyRandomSource::new(4096);
    assert!(grows(&bush("2"), &mut random, || Ok(9))?);
    let after = random.state();
    random.set_seed(4096);
    assert!(!grows(&bush("2"), &mut random, || Ok(8))?);
    assert_eq!(random.state(), after);
    assert!(!grows(&bush("3"), &mut random, || panic!("mature bush"))?);
    assert_eq!(random.state(), after);
    random.set_seed(0);
    assert!(!grows(&bush("0"), &mut random, || panic!("failed chance"))?);
    random.set_seed(4096);
    assert_eq!(harvest(2, &mut random), [0, 1]);
    random.set_seed(0);
    assert_eq!(harvest(3, &mut random), [1, 2]);
    Ok(())
}
