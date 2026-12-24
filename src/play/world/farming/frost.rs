//! ServerLevel.tickPrecipitation, Biome.shouldFreeze/shouldSnow and
//! IceBlock.randomTick. These checks ignore sky light, even at noon.
use super::*;

mod walker;

fn block_light(patch: &mut Patch<'_>, pos: Pos) -> io::Result<u8> {
    let (_, block) = patch.light.sample(&patch.terrain, patch.registry, pos)?;
    Ok(block)
}

fn water_edge(patch: &Patch<'_>, pos: Pos) -> io::Result<bool> {
    // LevelReader.isWaterAt includes flowing water and waterlogged blocks.
    // An unloaded cell alone cannot prove that an edge is exposed.
    for side in 2..6 {
        if let Some(neighbor) = patch.block(offset(pos, side))
            && !crate::fluids::containers::submerged(patch.registry, Some(&neighbor))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn form(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: BlockState,
    new: BlockState,
    player: Option<[u8; 16]>,
) -> io::Result<bool> {
    form_from(patch, pos, old, new, player, None)
}

pub(super) fn form_from(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: BlockState,
    new: BlockState,
    player: Option<[u8; 16]>,
    snow_golem: Option<(i32, crate::play::HitMob)>,
) -> io::Result<bool> {
    if patch.writing.contains(&cell(pos)) {
        return Ok(false);
    }
    let Some(handler) = &patch.sim.form_events else {
        return patch.set(pos, new);
    };
    let Some(owner) = patch.sim.owner.upgrade() else {
        return Ok(false);
    };
    let event = FormEvent {
        snow_golem,
        wither_rose: None,
        player,
        pos,
        old,
        new,
        chunk: patch.terrain[&cell(pos)].clone(),
        owner,
    };
    // CraftEventFactory places the edited snapshot. A block entity needs
    // its own creation path and cannot be installed by this state-only edit.
    let Some(state) = handler(event) else {
        return Ok(false);
    };
    if patch
        .registry
        .chunk_metadata(&state)
        .is_none_or(|m| m.has_block_entity)
    {
        return Ok(false);
    }
    patch.set(pos, state)
}

pub(super) fn precipitation(patch: &mut Patch<'_>, top: Pos, raining: bool) -> io::Result<()> {
    let max_height = if raining {
        patch.sim.clock.rules().max_snow_accumulation_height
    } else {
        0
    };
    precipitation_with_height(patch, top, raining, max_height)
}

pub(super) fn precipitation_with_height(
    patch: &mut Patch<'_>,
    top: Pos,
    raining: bool,
    max_height: i32,
) -> io::Result<()> {
    // Select the biome at top, but evaluate the water temperature one
    // block lower. Freezing does not require rain or a wet biome.
    let below = offset(top, 0);
    let bounds = patch.sim.dimension.build_range();
    if bounds.contains(&below[1])
        && let Some(water) = patch.block(below)
        && *water.name() == "minecraft:water"
        && water.property("level").is_none_or(|n| *n == "0")
        && matches!(
            patch
                .sim
                .precipitation_temperature(&patch.terrain, top, below),
            Some((_, false))
        )
        && water_edge(patch, below)?
        && block_light(patch, below)? < 10
    {
        form(patch, below, water, BlockState::new("minecraft:ice"), None)?;
    }

    if !raining || max_height <= 0 || !bounds.contains(&top[1]) {
        return Ok(());
    }
    let Some(state) = patch.block(top) else {
        return Ok(());
    };
    let layers = if patch.registry.is_air(&state) {
        0
    } else if let Some(n) = snow::layers(&state) {
        n
    } else {
        return Ok(());
    };
    if i32::from(layers) >= max_height.min(8)
        || patch
            .sim
            .precipitation_temperature(&patch.terrain, top, top)
            != Some((true, false))
        || !snow::survives(patch, top)
        || block_light(patch, top)? >= 10
    {
        return Ok(());
    }
    // ServerLevel displaces bodies before asking a plugin to form the next
    // layer. A veto changes the block outcome but leaves that lift intact.
    if patch.writing.contains(&cell(top)) {
        return Ok(());
    }
    let next = layers + 1;
    if layers > 0 {
        patch
            .sim
            .raise_snow(patch.ground, &patch.terrain, top, next);
        if patch.sim.form_events.is_some() {
            patch.sim.players.raise_snow_before_form(top, next);
        }
    }
    if form(patch, top, state, snow::layer(next), None)?
        && layers > 0
        && patch.sim.form_events.is_none()
    {
        patch.batch.snow_lifts.push((top, next));
    }
    Ok(())
}

// IceBlock.melt also handles the last age of FrostedIceBlock. The
// BlockFadeEvent sees this destination before the world is changed.
pub(super) fn melt_target(dimension: crate::level::BuiltinDimension) -> BlockState {
    if dimension.water_evaporates() {
        BlockState::new("minecraft:air")
    } else {
        BlockState::new("minecraft:water").with_property("level", "0")
    }
}

pub(super) fn melt(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if *state.name() != "minecraft:ice" {
        return Ok(());
    }
    let dampening = patch
        .registry
        .chunk_metadata(state)
        .ok_or_else(|| invalid("unknown ice state"))?
        .opacity;
    if block_light(patch, pos)? + dampening > 11 {
        let replacement = melt_target(patch.sim.dimension);
        let becomes_water = !patch.sim.dimension.water_evaporates();
        if patch.allow_decay(pos, state, Some(replacement.clone()))
            && patch.set(pos, replacement)?
            && becomes_water
        {
            patch
                .batch
                .vibrations
                .push((pos, "minecraft:block_destroy", None));
        }
    }
    Ok(())
}

#[test]
fn ice_fades_to_air_only_in_the_nether() {
    use crate::level::BuiltinDimension::{End, Nether, Overworld};
    assert_eq!(melt_target(Nether), BlockState::new("minecraft:air"));
    for dimension in [Overworld, End] {
        assert_eq!(
            melt_target(dimension),
            BlockState::new("minecraft:water").with_property("level", "0")
        );
    }
}

#[cfg(test)]
fn cold_column(patch: &mut Patch<'_>, top: Pos) -> io::Result<()> {
    let chunk = Arc::make_mut(patch.terrain.get_mut(&cell(top)).unwrap());
    // Cover all eight quart candidates BiomeManager can choose here.
    for x in [36, 40] {
        for y in [60, 64] {
            for z in [36, 40] {
                chunk
                    .set_biome(x, y, z, "minecraft:snowy_plains")
                    .map_err(io::Error::other)?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn formation_callbacks_see_live_states_and_control_ice_and_snow() -> io::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TOP: Pos = [40, 64, 40];
    let calls = AtomicUsize::new(0);
    let settings = crate::play::PlaySettings {
        form_events: Some(Arc::new(move |event| {
            assert_eq!(event.player, None);
            let [x, y, z] = event.pos;
            assert!(event.owner.owns(cell(event.pos)));
            assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
            let attempt = calls.fetch_add(1, Ordering::Relaxed);
            if attempt < 2 {
                assert_eq!(event.pos, offset(TOP, 0));
                assert_eq!(
                    event.old,
                    BlockState::new("minecraft:water").with_property("level", "0")
                );
                assert_eq!(event.new, BlockState::new("minecraft:ice"));
                return (attempt == 1).then(|| BlockState::new("minecraft:packed_ice"));
            }
            assert_eq!(event.pos, TOP);
            assert_eq!(event.old, BlockState::new("minecraft:air"));
            assert_eq!(event.new, snow::layer(1));
            match attempt {
                2 => None,
                3 => Some(BlockState::new("minecraft:chest")),
                4 => Some(snow::layer(3)),
                _ => unreachable!(),
            }
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        cold_column(patch, TOP)?;
        let below = offset(TOP, 0);
        let water = BlockState::new("minecraft:water").with_property("level", "0");
        patch.set(below, water.clone())?;
        precipitation(patch, TOP, false)?;
        assert_eq!(patch.block(below), Some(water));
        precipitation(patch, TOP, false)?;
        assert_eq!(
            patch.block(below),
            Some(BlockState::new("minecraft:packed_ice"))
        );
        patch.set(below, BlockState::new("minecraft:stone"))?;
        let edits = patch.batch.edits.len();
        for _ in 0..2 {
            precipitation(patch, TOP, true)?;
            assert_eq!(patch.batch.edits.len(), edits);
            assert_eq!(patch.block(TOP), Some(BlockState::new("minecraft:air")));
        }
        precipitation(patch, TOP, true)?;
        assert_eq!(patch.block(TOP), Some(snow::layer(3)));
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn natural_snow_lifts_only_after_an_existing_layer_grows() -> io::Result<()> {
    crops::with_owner(Default::default(), |patch| {
        let top = [40, 64, 40];
        cold_column(patch, top)?;
        patch.set(offset(top, 0), BlockState::new("minecraft:stone"))?;
        precipitation(patch, top, true)?;
        precipitation(patch, top, true)?;
        assert_eq!(patch.block(top), Some(snow::layer(1)));
        assert!(patch.batch.snow_lifts.is_empty());
        patch.writing.insert(cell(top));
        precipitation_with_height(patch, top, true, 2)?;
        assert!(patch.batch.snow_lifts.is_empty());
        patch.writing.remove(&cell(top));
        precipitation_with_height(patch, top, true, 2)?;
        precipitation_with_height(patch, top, true, 2)?;
        assert_eq!(patch.block(top), Some(snow::layer(2)));
        assert_eq!(patch.batch.snow_lifts, [(top, 2)]);
        Ok(())
    })
}
