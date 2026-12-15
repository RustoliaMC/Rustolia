//! RespawnAnchorBlock.isWaterThatWouldFlow reads fluid state, including
//! waterlogged blocks and falling water. An unowned cell is never dry air.
use super::*;
use crate::fluids::{FluidState, Fluids};
use crate::redstone::{Pos, offset};

fn protected(pos: Pos, fluid: impl Fn(Pos) -> Option<FluidState>) -> bool {
    let water = |p| fluid(p).filter(|state| state.kind.water());
    water(offset(pos, 1)).is_some()
        || [2, 5, 3, 4].into_iter().any(|face| {
            let side = offset(pos, face);
            water(side).is_some_and(|state| {
                state.kind.source() || (state.amount >= 2 && water(offset(side, 0)).is_none())
            })
        })
}

pub(super) fn ready(
    pos: Pos,
    registry: &RegistrySnapshot,
    fluids: &Fluids,
    chunks: &Chunks,
    live: &TickWorld,
) -> Option<bool> {
    let key = |[x, _, z]: Pos| ChunkPos::new(x >> 4, z >> 4);
    // Radius 5 reaches ten blocks for entities. Their eye and bounding
    // box samples still fit within the neighboring eight chunks.
    let center = key(pos);
    if !(-1..=1).all(|dx| {
        (-1..=1).all(|dz| {
            let cell = ChunkPos::new(center.x + dx, center.z + dz);
            live.owns(cell)
                && chunks
                    .get(&cell)
                    .is_some_and(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
        })
    }) {
        return None;
    }
    Some(protected(pos, |p @ [x, y, z]| {
        let chunk = chunks.get(&key(p))?.chunk.read().unwrap();
        fluids.state(registry.block_id(chunk.block(x, y, z)?)?)
    }))
}

#[test]
fn protected_anchor_uses_source_depth_and_adjacent_water_below() {
    use crate::fluids::FluidKind::*;
    let pos = [-1, 65, 0];
    let fluid = |kind, amount| FluidState {
        kind,
        amount,
        falling: false,
    };
    let source = fluid(Water, 8);
    let thin = fluid(FlowingWater, 1);
    let flow = fluid(FlowingWater, 2);
    assert!(!protected(pos, |_| None));
    for (face, state, below, expected) in [
        (1, thin, None, true),
        (0, source, None, false),
        (2, source, Some(source), true),
        (3, thin, None, false),
        (4, flow, None, true),
        (5, flow, Some(thin), false),
        (5, fluid(Lava, 8), None, false),
        (
            5,
            FluidState {
                falling: true,
                ..fluid(FlowingWater, 8)
            },
            None,
            true,
        ),
    ] {
        let at = offset(pos, face);
        assert_eq!(
            protected(pos, |p| if p == at {
                Some(state)
            } else if p == offset(at, 0) {
                below
            } else {
                None
            }),
            expected
        );
    }
}
