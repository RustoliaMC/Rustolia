//! HangingSignItem chooses between one wall candidate and the ceiling.
//! The same support predicates run again on the chunk owner at commit.
use super::{BlockState, Sign, order, redstone, segment};
use crate::play::world::hanging::{faces_x, full_down, supported};
use crate::registry::RegistrySnapshot;

pub(in crate::play::game::interaction) struct Placement {
    pub pos: [i32; 3],
    pub face: usize,
    pub replace_clicked: bool,
    pub rotation: [f32; 2],
    pub wet: bool,
    pub secondary: bool,
}

pub(super) fn chains(state: &BlockState, face: usize) -> bool {
    let name = state.name().to_string_lossy();
    if !Sign::is_hanging(&name) {
        return false;
    }
    if name.ends_with("_wall_hanging_sign") {
        // Hitting either editable side keeps normal sign interaction.
        face < 2 || (face >= 4) != faces_x(state)
    } else {
        face == 0
    }
}

fn aligned(above: &BlockState, x_axis: bool) -> bool {
    let name = above.name().to_string_lossy();
    if !Sign::is_hanging(&name) {
        return false;
    }
    if name.ends_with("_wall_hanging_sign") {
        return faces_x(above) == x_axis;
    }
    // RotationSegment.convertToDirection recognizes only exact cardinals.
    match above
        .property("rotation")
        .map(|v| v.to_string_lossy())
        .as_deref()
    {
        Some("0" | "8") | None => !x_axis,
        Some("4" | "12") => x_axis,
        _ => false,
    }
}

pub(in crate::play::game::interaction) fn placed(
    registry: &RegistrySnapshot,
    item: &str,
    context: Placement,
    read: impl Fn([i32; 3]) -> Option<BlockState>,
) -> Option<BlockState> {
    let Placement {
        pos,
        face,
        replace_clicked,
        rotation,
        wet,
        secondary,
    } = context;
    let order = order((!replace_clicked).then_some(face), rotation)?;
    let wood = item.strip_suffix("_hanging_sign")?;
    let water = if wet { "true" } else { "false" };
    // WallHangingSignBlock excludes the clicked face's axis even when
    // replacing the clicked block. The plank is supported at its ends.
    let wall = order
        .into_iter()
        .filter(|&d| d >= 2 && d / 2 != face / 2)
        .find_map(|d| {
            let state = BlockState::new(format!("{wood}_wall_hanging_sign"))
                .with_property("facing", ["south", "north", "east", "west"][d - 2])
                .with_property("waterlogged", water);
            supported(registry, pos, &state, &read).then_some(state)
        });
    for side in order {
        if side >= 2 && wall.is_some() {
            return wall;
        }
        if side != 1 {
            continue;
        }
        let Some(above) = read(redstone::offset(pos, 1)) else {
            continue;
        };
        let heading = (f64::from(rotation[0]) / 90. + 0.5).floor() as i32 & 3;
        let attached =
            secondary || (!full_down(registry, &above) && !aligned(&above, heading & 1 != 0));
        let angle = if attached {
            segment(rotation[0])
        } else {
            (heading ^ 2) * 4
        };
        let state = BlockState::new(item)
            .with_property("rotation", angle.to_string())
            .with_property("attached", if attached { "true" } else { "false" })
            .with_property("waterlogged", water);
        if supported(registry, pos, &state, &read) {
            return Some(state);
        }
    }
    None
}
