//! CropBlock, StemBlock, NetherWartBlock, SugarCaneBlock and CactusBlock growth with
//! the pinned Spigot growth modifiers (100) and Paper column heights (3).
use super::*;
use crate::random::RandomSource;

const HEIGHT: i32 = 3;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Crop {
    Ordinary,
    Stem,
    Beetroot,
    Torchflower,
    Cocoa,
    Wart,
    Cane,
    Cactus,
}

impl Crop {
    fn max_age(self) -> u8 {
        match self {
            Self::Ordinary | Self::Stem => 7,
            Self::Beetroot | Self::Wart => 3,
            Self::Torchflower | Self::Cocoa => 2,
            Self::Cane | Self::Cactus => 15,
        }
    }
}

fn crop_kind(name: &str) -> Option<Crop> {
    Some(match name {
        "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" => Crop::Ordinary,
        "minecraft:melon_stem" | "minecraft:pumpkin_stem" => Crop::Stem,
        "minecraft:beetroots" => Crop::Beetroot,
        "minecraft:torchflower_crop" => Crop::Torchflower,
        "minecraft:cocoa" => Crop::Cocoa,
        "minecraft:nether_wart" => Crop::Wart,
        "minecraft:sugar_cane" => Crop::Cane,
        "minecraft:cactus" => Crop::Cactus,
        _ => return None,
    })
}

fn growing(state: &BlockState) -> Option<(Crop, u8)> {
    let crop = crop_kind(&state.name().to_string_lossy())?;
    let age = match state.property("age").map(|value| value.as_utf16()) {
        None => 0,
        Some(&[digit @ 48..=57]) => digit as u8 - b'0',
        Some(&[49, digit @ 48..=53]) => 10 + (digit as u8 - b'0'),
        _ => return None,
    };
    // Mature stems and columns keep ticking to add fruit or a segment.
    (age < crop.max_age()
        || age == crop.max_age() && matches!(crop, Crop::Cane | Crop::Cactus | Crop::Stem))
    .then_some((crop, age))
}

pub(super) fn ticks(state: &BlockState) -> bool {
    bamboo::ticks(state)
        || growing(state).is_some()
        || nether::nylium(state)
        || vines::ticks(state)
        || garden::ticks(state)
        || garden::pitcher::ticks(state)
        || (*state.name() == chorus::FLOWER && state.property("age").is_none_or(|a| *a != "5"))
}

fn aged(state: &BlockState, age: u8) -> BlockState {
    if *state.name() == "minecraft:cocoa" && state.property("facing").is_none() {
        state
            .clone()
            .with_property("facing", "north")
            .with_property("age", age.to_string())
    } else if *state.name() == "minecraft:torchflower_crop" && age == 2 {
        BlockState::new("minecraft:torchflower")
    } else {
        state.clone().with_property("age", age.to_string())
    }
}

// A cancelled BlockGrowEvent prevents the proposed edit. Whether the
// caller resets its age or consumes the meal is specific to the plant.
fn grow(patch: &mut Patch<'_>, pos: Pos, state: BlockState) -> io::Result<bool> {
    let Some(next) = fire::grow_proposal(patch, pos, state) else {
        return Ok(false);
    };
    patch.set(pos, next)?;
    Ok(true)
}

pub(super) fn growth_speed(
    patch: &Patch<'_>,
    [x, y, z]: [i32; 3],
    state: &BlockState,
) -> Option<f32> {
    let mut speed = 1.;
    let (mut horizontal, mut vertical, mut diagonal) = (false, false, false);
    for dx in -1..=1 {
        for dz in -1..=1 {
            let center = dx == 0 && dz == 0;
            // Farmland is the sole member of minecraft:grows_crops.
            if y > -64 {
                let below = patch.block([x + dx, y - 1, z + dz])?;
                if *below.name() == "minecraft:farmland" {
                    let soil = if soil::moisture(&below) > 0 { 3. } else { 1. };
                    speed += if center { soil } else { soil / 4. };
                }
            }
            if !center && patch.block([x + dx, y, z + dz])?.name() == state.name() {
                horizontal |= dz == 0;
                vertical |= dx == 0;
                diagonal |= dx != 0 && dz != 0;
            }
        }
    }
    Some(if diagonal || horizontal && vertical {
        speed / 2.
    } else {
        speed
    })
}

fn growth_roll(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    // cropsIgnoreLightCheck changes survival only. Growth still
    // requires raw brightness nine, before drawing the chance.
    if patch.brightness(pos)? < 9 {
        return Ok(false);
    }
    let Some(speed) = growth_speed(patch, pos, state) else {
        return Ok(false);
    };
    Ok(f64::from(random.next_float()) < 1. / f64::from(25. / speed + 1.).floor())
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos: [i32; 3],
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if bamboo::is_bamboo(state) {
        return bamboo::random_tick(patch, pos, state, random);
    }
    if *state.name() == chorus::FLOWER {
        return chorus::random_tick(patch, pos, state, random);
    }
    if garden::ticks(state) {
        return garden::random_tick(patch, pos, state, random);
    }
    if *state.name() == garden::pitcher::ID {
        return garden::pitcher::random_tick(patch, pos, state, random);
    }
    if nether::nylium(state) {
        return nether::decay(patch, pos, state);
    }
    if let Some(vine) = vines::kind(state) {
        return vine.random_tick(patch, pos, state, random);
    }
    let Some((crop, age)) = growing(state) else {
        return Ok(());
    };
    let advance = match crop {
        Crop::Cane | Crop::Cactus => return column_tick(patch, pos, state, age, crop, random),
        Crop::Wart => random.next_float() < 0.1,
        Crop::Cocoa => precipitation::with_level_random(|r| Ok(r.next_float() < 0.2))?,
        _ => {
            if matches!(crop, Crop::Beetroot | Crop::Torchflower) && random.next_bounded(3) == 0 {
                return Ok(());
            }
            growth_roll(patch, pos, state, random)?
        }
    };
    if advance {
        if crop == Crop::Stem && age == 7 {
            return stems::fruit(patch, pos, state, random, false);
        }
        grow(patch, pos, aged(state, age + 1))?;
    }
    Ok(())
}

pub(super) fn air(patch: &Patch<'_>, pos: [i32; 3]) -> bool {
    pos[1] >= 320
        || patch
            .block(pos)
            .and_then(|state| patch.registry.chunk_metadata(&state))
            .is_some_and(|meta| meta.is_air)
}

// No growth rule distinguishes heights greater than the Paper limit.
fn segments(patch: &Patch<'_>, [x, y, z]: [i32; 3], state: &BlockState, step: i32) -> i32 {
    let mut count = 0;
    while count < HEIGHT
        && patch
            .block([x, y + step * (count + 1), z])
            .is_some_and(|s| s.name() == state.name())
    {
        count += 1;
    }
    count
}

// Placement checks the base separately. When growing from an existing
// cactus it is already valid. An unknown side cannot prove safety, but
// another known obstruction still rules growth out.
pub(super) fn cactus_survives(patch: &Patch<'_>, [x, y, z]: [i32; 3]) -> Option<bool> {
    if y >= 320 {
        return Some(true);
    }
    let mut complete = true;
    for [dx, dz] in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
        let Some(neighbor) = patch.block([x + dx, y, z + dz]) else {
            complete = false;
            continue;
        };
        let meta = patch.registry.chunk_metadata(&neighbor)?;
        if patch.solid(&neighbor)?
            || matches!(
                patch.registry.fluid_state(meta.fluid_state)?.name.as_str(),
                "minecraft:lava" | "minecraft:flowing_lava"
            )
        {
            return Some(false);
        }
    }
    // BlockState.liquid() is distinct from a waterlogged state.
    if y < 319
        && matches!(
            patch
                .block([x, y + 1, z])?
                .name()
                .to_string_lossy()
                .as_str(),
            "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
        )
    {
        return Some(false);
    }
    complete.then_some(true)
}

fn column_tick(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: [i32; 3],
    state: &BlockState,
    age: u8,
    crop: Crop,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let above = [x, y + 1, z];
    if !air(patch, above) {
        return Ok(());
    }
    let tall = 1 + segments(patch, pos, state, -1) >= HEIGHT;
    if tall && (crop == Crop::Cane || age == 15) {
        return Ok(());
    }
    if age == 15 {
        if crop == Crop::Cactus && patch.cactus_check_survival_before_growth {
            match cactus_survives(patch, above) {
                None => return Ok(()),
                Some(false) => {
                    patch.break_cactus(above, state)?;
                    patch.set(pos, aged(state, 0))?;
                    return Ok(());
                }
                Some(true) => {}
            }
        }
        // SugarCaneBlock always resets the old tip. CactusBlock tests
        // whether the growth event actually allowed the new segment.
        let grew = !patch.sim.dimension.build_range().contains(&above[1])
            || grow(patch, above, aged(state, 0))?;
        if !grew && crop == Crop::Cactus {
            return Ok(());
        }
        patch.set(pos, aged(state, 0))?;
    } else {
        if age == 8 && crop == Crop::Cactus {
            let Some(survives) = cactus_survives(patch, above) else {
                return Ok(());
            };
            let chance = if tall { 0.25 } else { 0.1 };
            if survives
                && random.next_double() <= chance
                && patch.sim.dimension.build_range().contains(&above[1])
            {
                grow(patch, above, BlockState::new("minecraft:cactus_flower"))?;
            }
        }
        patch.set(pos, aged(state, age + 1))?;
    }
    Ok(())
}

fn field_crop(state: &BlockState) -> Option<(Crop, u8)> {
    growing(state)
        .filter(|(crop, _)| matches!(crop, Crop::Ordinary | Crop::Beetroot | Crop::Torchflower))
}

pub(in crate::play::world) fn farmer_target(state: &crate::registry::BlockState) -> bool {
    let Some(crop @ (Crop::Ordinary | Crop::Beetroot | Crop::Torchflower)) = crop_kind(&state.name)
    else {
        return false;
    };
    state
        .pairs()
        .find(|(key, _)| *key == "age")
        .and_then(|(_, value)| value.parse::<u8>().ok())
        .is_some_and(|age| age < crop.max_age())
}

fn field_bonemeal_age(crop: Crop, age: u8, random: &mut impl RandomSource) -> u8 {
    let increase = match crop {
        Crop::Torchflower => 1,
        Crop::Beetroot => random.next_int_inclusive(2, 5) / 3,
        _ => random.next_int_inclusive(2, 5),
    };
    (age + increase as u8).min(crop.max_age())
}

pub(in crate::play::world) fn farmer_bonemeal(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    ground: &ground::Ground,
    pos: Pos,
    state: &BlockState,
) -> io::Result<Option<BlockState>> {
    let Some((crop, age)) = field_crop(state) else {
        return Ok(None);
    };
    let next_age = precipitation::with_level_random(|rng| Ok(field_bonemeal_age(crop, age, rng)))?;
    if sim.fire_events.is_some() {
        let patch = Patch::new(sim, chunks, ground);
        return Ok(field_growth(&patch, pos, state, age, next_age));
    }
    Ok((next_age != age).then(|| aged(state, next_age)))
}

fn field_growth(
    patch: &Patch<'_>,
    pos: Pos,
    state: &BlockState,
    age: u8,
    next_age: u8,
) -> Option<BlockState> {
    if next_age == age && patch.sim.fire_events.is_none() {
        return None;
    }
    fire::grow_proposal(patch, pos, aged(state, next_age))
}

pub(super) fn bonemeal(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: [i32; 3],
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    if bamboo::is_bamboo(state) {
        return bamboo::bonemeal(patch, pos, state, random);
    }
    let Some((crop, age)) = growing(state) else {
        return Ok(false);
    };
    if matches!(crop, Crop::Ordinary | Crop::Beetroot | Crop::Torchflower) {
        let next_age = field_bonemeal_age(crop, age, random);
        if let Some(next) = field_growth(patch, pos, state, age, next_age) {
            patch.set(pos, next)?;
        }
        return Ok(true);
    }
    let increase = match crop {
        Crop::Cactus => return Ok(false),
        Crop::Cane => {
            if !patch.settings.sugar_cane_bonemealable {
                return Ok(false);
            }
            let above = segments(patch, pos, state, 1);
            let height = 1 + above + segments(patch, pos, state, -1);
            let top = y + above;
            if height >= HEIGHT || top >= 319 || !air(patch, [x, top + 1, z]) {
                return Ok(false);
            }
            // Canvas extends from the top even when a lower segment was
            // clicked. Unlike a natural growth tick it preserves the old age.
            let count = (1 + random.next_bounded(2)).min(HEIGHT - height);
            for dy in 0..count {
                let growth = [x, top + dy + 1, z];
                let source = [x, top + dy, z];
                if !patch.sim.dimension.build_range().contains(&growth[1])
                    || !air(patch, growth)
                    || !patch
                        .block(source)
                        .is_some_and(|s| s.name() == state.name())
                {
                    break;
                }
                if let Some(next) = fire::spread_proposal(patch, source, growth, aged(state, 0))
                    && patch.set(growth, next)?
                {
                    patch.happy(source);
                }
            }
            return Ok(true);
        }
        Crop::Wart if !patch.settings.nether_wart_bonemealable => return Ok(false),
        Crop::Wart => random.next_int_inclusive(1, 3),
        Crop::Cocoa => 1,
        Crop::Stem if age == 7 => return Ok(false),
        Crop::Stem => random.next_int_inclusive(2, 5),
        Crop::Ordinary | Crop::Beetroot | Crop::Torchflower => unreachable!(),
    };
    let next_age = (age + increase as u8).min(crop.max_age());
    let next = aged(state, next_age);
    grow(patch, pos, next.clone())?;
    // StemBlock.performBonemeal immediately random-ticks a newly mature stem.
    if crop == Crop::Stem && next_age == 7 && growth_roll(patch, pos, &next, random)? {
        stems::fruit(patch, pos, &next, random, true)?;
    }
    if crop == Crop::Wart {
        patch.happy(pos);
    }
    Ok(true)
}

#[cfg(test)]
pub(super) fn with_owner(
    settings: crate::play::PlaySettings,
    run: impl FnOnce(&mut Patch<'_>) -> io::Result<()> + Send + 'static,
) -> io::Result<()> {
    with_loaded_owner(settings, move |sim, chunks, ground| {
        run(&mut Patch::new(sim, chunks, ground))
    })
}

#[cfg(test)]
pub(in crate::play::world) fn with_loaded_owner(
    settings: crate::play::PlaySettings,
    run: impl FnOnce(&mobs::Simulation, &mut Chunks, &ground::Ground) -> io::Result<()> + Send + 'static,
) -> io::Result<()> {
    use crate::play::{CENTER, Roster, World, time};
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.cauldron_events = settings.cauldron_events.clone();
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    let simulation = world.mobs.clone();
    let ground = world.ground.clone();
    let result = world.call(CENTER, move |chunks| {
        run(simulation.get().unwrap(), chunks, ground.get().unwrap())
    })?;
    drop(view);
    executor.shutdown().unwrap();
    result
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn seeded_crop_growth_and_bonemeal_on_loaded_owner() -> io::Result<()> {
    use crate::play::PlaySettings;
    use crate::random::LegacyRandomSource;

    let settings = PlaySettings {
        farming: crate::config::Farming {
            crops_ignore_light_check: true,
            nether_wart_bonemealable: true,
            sugar_cane_bonemealable: true,
            ..Default::default()
        },
        cactus_check_survival_before_growth: true,
        ..Default::default()
    };
    with_owner(settings, |patch| {
        let plant =
            |name: &str, age: u8| BlockState::new(name).with_property("age", age.to_string());
        let mut rng = LegacyRandomSource::new(6144);
        let wheat = plant("minecraft:wheat", 3);
        let pos = [40, 64, 40];
        for x in 39..=41 {
            for z in 39..=41 {
                patch.set(
                    [x, 63, z],
                    BlockState::new("minecraft:farmland").with_property("moisture", "7"),
                )?;
            }
        }
        // Seed 6144 first draws 0.28135544. Nine moist blocks give 1/3,
        // falling to 1/6 for a diagonal competitor of the same crop.
        patch.set(pos, wheat.clone())?;
        patch.set([39, 64, 40], wheat.clone())?;
        random_tick(patch, pos, &wheat, &mut rng)?;
        assert_eq!(patch.block(pos), Some(plant("minecraft:wheat", 4)));
        patch.set(pos, wheat.clone())?;
        patch.set([39, 64, 39], wheat.clone())?;
        rng.set_seed(6144);
        random_tick(patch, pos, &wheat, &mut rng)?;
        assert_eq!(patch.block(pos), Some(wheat.clone()));
        let dark = [40, 42, 40];
        patch.set(
            [40, 41, 40],
            BlockState::new("minecraft:farmland").with_property("moisture", "7"),
        )?;
        patch.set(dark, wheat.clone())?;
        let before = rng.state();
        random_tick(patch, dark, &wheat, &mut rng)?;
        assert_eq!(rng.state(), before);

        // Beetroot rolls two, then divides by three. Torchflower's final
        // stage changes the block type without drawing a random increment.
        let beet = plant("minecraft:beetroots", 1);
        patch.set(pos, beet.clone())?;
        rng.set_seed(4096);
        assert!(bonemeal(patch, pos, &beet, &mut rng)?);
        assert_eq!(patch.block(pos), Some(beet));
        let bud = plant("minecraft:torchflower_crop", 1);
        patch.set(pos, bud.clone())?;
        let before = rng.state();
        assert!(bonemeal(patch, pos, &bud, &mut rng)?);
        assert_eq!(rng.state(), before);
        assert_eq!(
            patch.block(pos),
            Some(BlockState::new("minecraft:torchflower"))
        );
        for name in ["minecraft:carrots", "minecraft:potatoes"] {
            let late = plant(name, 6);
            patch.set(pos, late.clone())?;
            assert!(bonemeal(patch, pos, &late, &mut rng)?);
            assert_eq!(patch.block(pos), Some(plant(name, 7)));
            assert!(!ticks(&plant(name, 7)));
        }

        let wart = plant("minecraft:nether_wart", 1);
        patch.set([40, 63, 40], BlockState::new("minecraft:soul_sand"))?;
        patch.set(pos, wart.clone())?;
        rng.set_seed(4096);
        random_tick(patch, pos, &wart, &mut rng)?;
        assert_eq!(patch.block(pos), Some(plant("minecraft:nether_wart", 2)));
        patch.set(pos, wart.clone())?;
        rng.set_seed(2);
        assert!(bonemeal(patch, pos, &wart, &mut rng)?);
        assert_eq!(patch.block(pos), Some(plant("minecraft:nether_wart", 3)));
        let cane = plant("minecraft:sugar_cane", 12);
        patch.set([40, 63, 40], BlockState::new("minecraft:sand"))?;
        patch.set(
            [41, 63, 40],
            BlockState::new("minecraft:water").with_property("level", "0"),
        )?;
        let mature = plant("minecraft:sugar_cane", 15);
        patch.set(pos, mature.clone())?;
        random_tick(patch, pos, &mature, &mut rng)?;
        let young = plant("minecraft:sugar_cane", 0);
        assert_eq!(patch.block(pos), Some(young.clone()));
        assert_eq!(patch.block([40, 65, 40]), Some(young));
        patch.set([40, 65, 40], BlockState::new("minecraft:air"))?;
        patch.set(pos, cane.clone())?;
        rng.set_seed(0);
        assert!(bonemeal(patch, pos, &cane, &mut rng)?);
        assert!(!bonemeal(patch, pos, &cane, &mut rng)?);
        assert_eq!(patch.block(pos), Some(cane));
        assert_eq!(
            patch.block([40, 66, 40]),
            Some(plant("minecraft:sugar_cane", 0))
        );
        assert_eq!(patch.batch.happy, [pos, pos, [40, 65, 40]]);

        let tip = [44, 64, 40];
        let above = [44, 65, 40];
        let cactus = plant("minecraft:cactus", 8);
        patch.set([44, 63, 40], BlockState::new("minecraft:sand"))?;
        patch.set(tip, cactus.clone())?;
        rng.set_seed(4096);
        random_tick(patch, tip, &cactus, &mut rng)?;
        assert_eq!(
            patch.block(above),
            Some(BlockState::new("minecraft:cactus_flower"))
        );
        assert_eq!(patch.block(tip), Some(plant("minecraft:cactus", 9)));
        let mature = plant("minecraft:cactus", 15);
        patch.set(above, BlockState::new("minecraft:air"))?;
        patch.set([45, 65, 40], BlockState::new("minecraft:stone"))?;
        patch.set(tip, mature.clone())?;
        random_tick(patch, tip, &mature, &mut rng)?;
        assert!(air(patch, above));
        assert_eq!(patch.block(tip), Some(plant("minecraft:cactus", 0)));
        assert!(matches!(patch.batch.events.as_slice(), [(at, 2001, _)] if *at == above));
        assert!(
            matches!(patch.drops.as_slice(), [(ground::Source::Block(at), item)]
            if *at == above && item.id == "minecraft:cactus" && item.count == 1)
        );
        Ok(())
    })
}

#[test]
fn field_bonemeal_uses_all_four_beetroot_draws_and_fixed_torchflower_age() -> io::Result<()> {
    use crate::play::{FireAction, FireReply, PlaySettings};
    use crate::random::LegacyRandomSource;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let pos = [40, 70, 40];
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    with_owner(
        PlaySettings {
            fire_events: Some(Arc::new(move |event| {
                assert_eq!((event.source, event.pos), (pos, pos));
                assert!(matches!(event.action, FireAction::Grow(_)));
                seen.fetch_add(1, Ordering::Relaxed);
                FireReply::Cancel
            })),
            ..Default::default()
        },
        move |patch| {
            let beet = BlockState::new("minecraft:beetroots").with_property("age", "1");
            patch.set(pos, beet.clone())?;
            for draw in 2..=5 {
                let seed = (0..100_000)
                    .find(|seed| LegacyRandomSource::new(*seed).next_int_inclusive(2, 5) == draw)
                    .unwrap();
                let mut rng = LegacyRandomSource::new(seed);
                let age = field_bonemeal_age(Crop::Beetroot, 1, &mut rng);
                assert_eq!(age, 1 + (draw / 3) as u8);
                assert!(field_growth(patch, pos, &beet, 1, age).is_none());
                assert!(bonemeal(
                    patch,
                    pos,
                    &beet,
                    &mut LegacyRandomSource::new(seed)
                )?);
                assert_eq!(patch.block(pos).as_ref(), Some(&beet));
            }
            let mut rng = LegacyRandomSource::new(42);
            let before = rng.state();
            assert_eq!(field_bonemeal_age(Crop::Torchflower, 1, &mut rng), 2);
            assert_eq!(rng.state(), before);
            assert_eq!(
                aged(&BlockState::new("minecraft:torchflower_crop"), 2),
                BlockState::new("minecraft:torchflower")
            );
            assert_eq!(calls.load(Ordering::Relaxed), 8);
            Ok(())
        },
    )
}
