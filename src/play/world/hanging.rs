//! HangingSignItem checks ceiling center support, or either end of a
//! lateral plank. Run the same rules before and after owner dispatch.
use super::*;
use crate::chunk::Sign;
use crate::redstone::offset;

pub(in crate::play) fn faces_x(state: &BlockState) -> bool {
    matches!(
        state
            .property("facing")
            .map(|v| v.to_string_lossy())
            .as_deref(),
        Some("east" | "west")
    )
}

pub(in crate::play) fn full_down(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    // CeilingHangingSignBlock tests the collision shape here, not the
    // support mask. Every full bottom slice in the pinned toAabbs()
    // export has a single box spanning the entire unit square.
    registry.chunk_metadata(state).is_some_and(|meta| {
        meta.collision.iter().any(|b| {
            b.min[1] <= 1.0e-7
                && b.max[1] > 1.0e-7
                && b.min[0] == 0.
                && b.min[2] == 0.
                && b.max[0] == 1.
                && b.max[2] == 1.
        })
    })
}

pub(in crate::play) fn supported(
    registry: &RegistrySnapshot,
    pos: [i32; 3],
    state: &BlockState,
    read: impl Fn([i32; 3]) -> Option<BlockState>,
) -> bool {
    let name = state.name().to_string_lossy();
    if !Sign::is_hanging(&name) {
        return false;
    }
    if !name.ends_with("_wall_hanging_sign") {
        return read(offset(pos, 1))
            .and_then(|s| registry.chunk_metadata(&s))
            .is_some_and(|meta| meta.center_support_faces & 1 != 0);
    }
    // WallHangingSignBlock.canPlace checks the clockwise end first.
    // This is a placement constraint. Its inherited canSurvive is true.
    let first = match state
        .property("facing")
        .map(|v| v.to_string_lossy())
        .as_deref()
        .unwrap_or("north")
    {
        "north" => 5,
        "east" => 3,
        "south" => 4,
        "west" => 2,
        _ => return false,
    };
    [first, first ^ 1].into_iter().any(|dir| {
        let Some(other) = read(offset(pos, dir)) else {
            return false;
        };
        let id = other.name().to_string_lossy();
        if id.ends_with("_wall_hanging_sign") && Sign::is_hanging(&id) {
            faces_x(&other) == faces_x(state)
        } else {
            registry
                .chunk_metadata(&other)
                .is_some_and(|meta| meta.sturdy_faces & (1 << (dir ^ 1)) != 0)
        }
    })
}
