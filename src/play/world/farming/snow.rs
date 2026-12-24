//! SnowLayerBlock survival, placement and random melting.
use super::*;

const SNOW: &str = "minecraft:snow";

pub(super) fn layers(state: &BlockState) -> Option<u8> {
    if *state.name() != SNOW {
        return None;
    }
    match state.property("layers").map(|value| value.as_utf16()) {
        None => Some(1),
        Some(&[digit @ 49..=56]) => Some(digit as u8 - b'0'),
        _ => None,
    }
}

pub(super) fn layer(n: u8) -> BlockState {
    debug_assert!((1..=8).contains(&n));
    BlockState::new(SNOW).with_property("layers", n.to_string())
}

pub(super) fn survives(patch: &Patch<'_>, pos: Pos) -> bool {
    let Some(below) = patch.block(offset(pos, 0)) else {
        return false;
    };
    // Pinned cannot_support_snow_layer and support_override_snow_layer tags
    // take precedence over the full upper collision face.
    match below.name().to_string_lossy().as_str() {
        "minecraft:ice" | "minecraft:packed_ice" | "minecraft:barrier" => false,
        "minecraft:honey_block" | "minecraft:soul_sand" | "minecraft:mud" => true,
        SNOW => layers(&below) == Some(8),
        _ => patch
            .registry
            .chunk_metadata(&below)
            .is_some_and(|meta| meta.full_collision || meta.sturdy_faces & 2 != 0),
    }
}

pub(super) fn random_tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if patch
        .sim
        .reload
        .get(patch.sim.disable_snow_light_checks, |s| {
            s.disable_snow_light_checks
        })
        || layers(state).is_none()
    {
        return Ok(());
    }
    let (_, block) = patch
        .light
        .threshold::<12>(&patch.terrain, patch.registry, pos, false)?;
    if block > 11 {
        let air = BlockState::new("minecraft:air");
        if patch.allow_decay(pos, state, Some(air.clone())) {
            // The snow loot table requires a harvesting entity, absent on melt.
            if patch.set(pos, air)? {
                patch
                    .batch
                    .vibrations
                    .push((pos, "minecraft:block_destroy", None));
            }
        }
    }
    Ok(())
}

pub(super) fn plant(
    patch: &mut Patch<'_>,
    against: Pos,
    state: &BlockState,
    face: usize,
) -> io::Result<Option<Pos>> {
    if face >= 6 {
        return Ok(None);
    }
    // BlockPlaceContext tests the clicked block first. Only its top face
    // stacks snow in place. An adjacent stack accepts any clicked face.
    let next_layers = |old: &BlockState, clicked: bool| {
        if *old.name() == SNOW {
            let n = layers(old)?;
            (n < 8 && (!clicked || face == 1)).then_some(n + 1)
        } else {
            plant::replaceable(patch.registry, old).then_some(1)
        }
    };
    let (pos, next) = if let Some(n) = next_layers(state, true) {
        (against, n)
    } else {
        let pos = offset(against, face);
        let Some(n) = patch.block(pos).and_then(|old| next_layers(&old, false)) else {
            return Ok(None);
        };
        (pos, n)
    };
    if !survives(patch, pos) || !patch.set(pos, layer(next))? {
        return Ok(None);
    }
    Ok(Some(pos))
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn cancelled_leaf_decay_and_snow_melt_leave_no_drops() -> io::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SNOW_POS: Pos = [40, 64, 40];
    const LEAF_POS: Pos = [40, 66, 40];
    let calls = AtomicUsize::new(0);
    let settings = crate::play::PlaySettings {
        decay_events: Some(Arc::new(move |event| {
            let [x, y, z] = event.pos;
            assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
            let attempt = calls.fetch_add(1, Ordering::Relaxed);
            if attempt == 0 {
                assert_eq!(event.pos, LEAF_POS);
                assert_eq!(event.old, BlockState::new("minecraft:oak_leaves"));
                assert_eq!(event.fade, None);
                return false;
            }
            assert_eq!(event.pos, SNOW_POS);
            assert_eq!(event.old, layer(3));
            assert_eq!(event.fade, Some(BlockState::new("minecraft:air")));
            attempt == 2
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let snow = layer(3);
        let leaf = BlockState::new("minecraft:oak_leaves");
        patch.set(LEAF_POS, leaf.clone())?;
        patch.set(SNOW_POS, snow.clone())?;
        patch.set(offset(SNOW_POS, 5), BlockState::new("minecraft:glowstone"))?;
        let edits = patch.batch.edits.len();
        leaves::random_tick(patch, LEAF_POS, &leaf)?;
        random_tick(patch, SNOW_POS, &snow)?;
        assert_eq!(patch.block(LEAF_POS), Some(leaf));
        assert_eq!(patch.block(SNOW_POS).as_ref(), Some(&snow));
        assert_eq!(patch.batch.edits.len(), edits);
        random_tick(patch, SNOW_POS, &snow)?;
        assert_eq!(
            patch.block(SNOW_POS),
            Some(BlockState::new("minecraft:air"))
        );
        assert_eq!(patch.batch.edits.len(), edits + 1);
        assert!(patch.drops.is_empty());
        Ok(())
    })
}
