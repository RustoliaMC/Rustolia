//! SpreadingSnowyBlock and SnowyBlock. Both grass and mycelium spread to
//! ordinary dirt. Podzol shares only the snowy shape update.
use super::*;
use crate::random::RandomSource;
use std::borrow::Cow;

pub(super) fn ticks(state: &BlockState) -> bool {
    *state.name() == "minecraft:grass_block" || *state.name() == "minecraft:mycelium"
}

fn snowy(above: &BlockState) -> bool {
    // BlockTags.SNOW
    *above.name() == "minecraft:snow"
        || *above.name() == "minecraft:snow_block"
        || *above.name() == "minecraft:powder_snow"
}

fn cover<'a>(patch: &'a Patch<'_>, pos @ [x, y, z]: Pos) -> Option<Cow<'a, BlockState>> {
    let chunk = patch.terrain.get(&cell(pos))?;
    if y == 319 {
        Some(Cow::Owned(BlockState::new("minecraft:void_air")))
    } else {
        chunk.block(x, y + 1, z).map(Cow::Borrowed)
    }
}

pub(super) fn update_shape(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if (ticks(state) || *state.name() == "minecraft:podzol")
        && let Some(above) = cover(patch, pos)
    {
        let snow = snowy(&above);
        if snow != state.property("snowy").is_some_and(|s| *s == "true") {
            patch.set(
                pos,
                state
                    .clone()
                    .with_property("snowy", if snow { "true" } else { "false" }),
            )?;
        }
    }
    Ok(())
}

fn survives(
    registry: &RegistrySnapshot,
    state: &BlockState,
    above: &BlockState,
    spreading: bool,
) -> Option<bool> {
    if *above.name() == "minecraft:air"
        || (*above.name() == "minecraft:snow" && above.property("layers").is_none_or(|n| *n == "1"))
    {
        return Some(true);
    }
    let to = registry.block_id(above)?;
    let meta = registry.block_metadata(to)?;
    if meta.has_fluid {
        // FluidState.isFull tests amount 8, including falling flows and
        // waterlogged blocks. Even a shallow water flow prevents spreading.
        let fluid = registry.fluid_state(meta.fluid_state)?;
        if fluid
            .pairs()
            .find(|(key, _)| *key == "level")
            .is_none_or(|(_, amount)| amount == "8")
            || spreading
                && matches!(
                    fluid.name.as_str(),
                    "minecraft:water" | "minecraft:flowing_water"
                )
        {
            return Some(false);
        }
    }
    // LightEngine.getLightDampeningInto(UP). Grass and mycelium both
    // supply an empty light face, so only sided covers need a shape test.
    Some(
        meta.opacity < 15
            && !(meta.can_occlude
                && meta.uses_shape_for_light_occlusion
                && registry.light_blocked(registry.block_id(state)?, to, 1)?),
    )
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let Some(alive) =
        cover(patch, pos).and_then(|above| survives(patch.registry, state, &above, false))
    else {
        return Ok(());
    };
    if !alive {
        if patch.allow_decay(pos, state, Some(BlockState::new("minecraft:dirt"))) {
            soil::to_dirt(patch, pos)?;
        }
        return Ok(());
    }
    if !patch
        .sim
        .reload
        .get(patch.sim.disable_grass_light_checks, |s| {
            s.disable_grass_light_checks
        })
    {
        let (sky, block) =
            patch
                .light
                .threshold::<9>(&patch.terrain, patch.registry, [x, y + 1, z], true)?;
        let (day, weather) = patch.sim.clock.climate();
        let dark = crate::mobs::sky_darkening(day, weather.rain, weather.thunder);
        if sky.saturating_sub(dark).max(block) < 9 {
            return Ok(());
        }
    }
    for _ in 0..4 {
        let target @ [tx, ty, tz] = [
            x + random.next_bounded(3) - 1,
            y + random.next_bounded(5) - 3,
            z + random.next_bounded(3) - 1,
        ];
        // Canvas skips unloaded neighbors without rerolling the offset.
        if target == pos
            || patch
                .terrain
                .get(&cell(target))
                .and_then(|chunk| chunk.block(tx, ty, tz))
                .is_none_or(|s| *s.name() != "minecraft:dirt")
        {
            continue;
        }
        let Some(above) = cover(patch, target) else {
            continue;
        };
        if survives(patch.registry, state, &above, true) == Some(true) {
            let snow = if snowy(&above) { "true" } else { "false" };
            patch.set(target, state.clone().with_property("snowy", snow))?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn seeded_spread_across_loaded_edge_and_cover_changes() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    crops::with_owner(Default::default(), |patch| {
        // Seed 65 visits (+1,0,0) and (+1,0,-1) on draws one and three.
        let mut rng = LegacyRandomSource::new(65);
        let pos = [47, 63, 40];
        let target = [48, 63, 40];
        let wet = [48, 63, 39];
        let dirt = BlockState::new("minecraft:dirt");
        let grass = BlockState::new("minecraft:grass_block");
        patch.set(target, dirt.clone())?;
        patch.set(wet, dirt.clone())?;
        patch.set([48, 64, 40], BlockState::new("minecraft:snow"))?;
        patch.set(
            [48, 64, 39],
            BlockState::new("minecraft:water").with_property("level", "1"),
        )?;
        random_tick(patch, pos, &grass, &mut rng)?;
        assert_eq!(
            patch.block(target),
            Some(grass.clone().with_property("snowy", "true"))
        );
        assert_eq!(patch.block(wet), Some(dirt.clone()));
        let after = rng.state();
        patch.set([48, 64, 40], BlockState::new("minecraft:air"))?;
        let state = patch.block(target).unwrap();
        update_shape(patch, target, &state)?;
        assert_eq!(
            patch.block(target),
            Some(grass.clone().with_property("snowy", "false"))
        );
        patch.set(
            [48, 64, 40],
            BlockState::new("minecraft:snow").with_property("layers", "2"),
        )?;
        random_tick(patch, target, &grass, &mut rng)?;
        assert_eq!(patch.block(target), Some(dirt));
        assert_eq!(rng.state(), after);

        let mycelium = BlockState::new("minecraft:mycelium");
        patch.set(pos, mycelium.clone())?;
        patch.terrain.remove(&cell(target));
        rng.set_seed(65);
        random_tick(patch, pos, &mycelium, &mut rng)?;
        assert_eq!(rng.state(), after);
        assert_eq!(patch.block(target), None);
        Ok(())
    })
}
