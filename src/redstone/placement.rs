//! Placement and neighbor-dependent shapes for directional blocks.
use super::{NAMES, Pos, direction, offset, prop};
use crate::chunk::BlockState;
use crate::physics::sin_cos_degrees;
use crate::registry::BlockState as RegisteredState;

// Direction.orderedByNearest prefers Z to X on a tie. Y loses a tie
// with the first horizontal axis but wins a tie with the second.
pub(crate) fn nearest([yaw, pitch]: [f32; 2]) -> [usize; 6] {
    let (x, z) = sin_cos_degrees(-yaw);
    let (y, horizontal) = sin_cos_degrees(pitch);
    let dx = if x > 0. { 5 } else { 4 };
    let dy = usize::from(y < 0.);
    let dz = if z > 0. { 3 } else { 2 };
    let (first, second) = if x.abs() > z.abs() {
        (dx, dz)
    } else {
        (dz, dx)
    };
    let [a, b, c] = if y.abs() > x.abs().max(z.abs()) * horizontal {
        [dy, first, second]
    } else if x.abs().min(z.abs()) * horizontal > y.abs() {
        [first, second, dy]
    } else {
        [first, dy, second]
    };
    [a, b, c, c ^ 1, b ^ 1, a ^ 1]
}

pub(crate) fn lightning_rod(name: &str, face: usize, wet: bool) -> BlockState {
    BlockState::new(name)
        .with_property("facing", NAMES[face])
        .with_property("powered", "false")
        .with_property("waterlogged", if wet { "true" } else { "false" })
}

pub(crate) fn control(
    name: &str,
    pos: Pos,
    clicked: usize,
    rotation: [f32; 2],
    sturdy_faces: impl Fn(Pos) -> u8,
) -> Option<BlockState> {
    // BlockPlaceContext moves the side toward the clicked block to the
    // front, preserving the order of the other five candidates.
    let primary = clicked ^ 1;
    let supported = |d| sturdy_faces(offset(pos, d)) & (1 << (d ^ 1)) != 0;
    let support = if supported(primary) {
        primary
    } else {
        nearest(rotation)
            .into_iter()
            .find(|&d| d != primary && supported(d))?
    };
    let (attachment, facing) = if support < 2 {
        let heading = (f64::from(rotation[0]) / 90. + 0.5).floor() as i32 & 3;
        (
            if support == 0 { "floor" } else { "ceiling" },
            ["south", "west", "north", "east"][heading as usize],
        )
    } else {
        ("wall", NAMES[support ^ 1])
    };
    Some(
        BlockState::new(name)
            .with_property("face", attachment)
            .with_property("facing", facing)
            .with_property("powered", "false"),
    )
}

/// StandingAndWallBlockItem preselects the first viable horizontal wall.
/// A horizontal candidate can therefore use another wall that ranks after
/// the floor in the original looking order.
pub(crate) fn torch(
    pos: Pos,
    clicked: usize,
    rotation: [f32; 2],
    faces: impl Fn(Pos) -> (u8, u8),
) -> Option<BlockState> {
    let primary = clicked ^ 1;
    let mut order = nearest(rotation);
    let i = order.iter().position(|&d| d == primary)?;
    order[..=i].rotate_right(1);
    let wall = order
        .into_iter()
        .find(|&d| d >= 2 && faces(offset(pos, d)).0 & (1 << (d ^ 1)) != 0);
    for d in order {
        if d == 0 && faces(offset(pos, 0)).1 & 2 != 0 {
            return Some(BlockState::new("minecraft:redstone_torch").with_property("lit", "true"));
        }
        if d >= 2
            && let Some(side) = wall
        {
            return Some(
                BlockState::new("minecraft:redstone_wall_torch")
                    .with_property("facing", NAMES[side ^ 1])
                    .with_property("lit", "true"),
            );
        }
    }
    None
}

fn diode(name: &str, yaw: f32) -> BlockState {
    let heading = (f64::from(yaw) / 90. + 0.5).floor() as i32 & 3;
    BlockState::new(name)
        .with_property(
            "facing",
            ["north", "east", "south", "west"][heading as usize],
        )
        .with_property("powered", "false")
}

pub(crate) fn repeater(yaw: f32) -> BlockState {
    diode("minecraft:repeater", yaw)
        .with_property("delay", "1")
        .with_property("locked", "false")
}

pub(crate) fn comparator(yaw: f32) -> BlockState {
    diode("minecraft:comparator", yaw).with_property("mode", "compare")
}

pub(crate) fn observer(rotation: [f32; 2]) -> BlockState {
    // ObserverBlock watches the nearest looking direction, including up
    // and down. The face of the clicked block does not affect this choice.
    BlockState::new("minecraft:observer")
        .with_property("facing", NAMES[nearest(rotation)[0]])
        .with_property("powered", "false")
}

/// TrapDoorBlock uses the clicked face on a side attachment. When the
/// clicked cell itself is replaceable, it uses the player's heading.
pub(crate) fn trapdoor(
    name: &str,
    face: usize,
    hit_y: f64,
    yaw: f32,
    replacing: bool,
    waterlogged: bool,
) -> BlockState {
    let (facing, top) = if !replacing && face >= 2 {
        (NAMES[face], hit_y > 0.5)
    } else {
        let heading = (f64::from(yaw) / 90.0 + 0.5).floor() as i32 & 3;
        (
            ["north", "east", "south", "west"][heading as usize],
            face != 1,
        )
    };
    BlockState::new(name)
        .with_property("facing", facing)
        .with_property("half", if top { "top" } else { "bottom" })
        .with_property("open", "false")
        .with_property("powered", "false")
        .with_property("waterlogged", super::boolean(waterlogged))
}

fn counter_clockwise(facing: usize) -> Option<usize> {
    Some(match facing {
        2 => 4, // north to west
        3 => 5, // south to east
        4 => 3, // west to south
        5 => 2, // east to north
        _ => return None,
    })
}

/// DoorBlock.getHinge counts full collision shapes in both neighboring
/// columns. A lower door next to the new door can force a double door.
pub(super) fn door_facing(
    view: &super::Signals<'_>,
    pos: Pos,
    yaw: f32,
    [x, z]: [f64; 2],
) -> Option<(&'static str, &'static str)> {
    let heading = (f64::from(yaw) / 90. + 0.5).floor() as i32 & 3;
    let facing = [3, 4, 2, 5][heading as usize];
    let left = counter_clockwise(facing)?;
    let column = |d| {
        let at = offset(pos, d);
        let id = (view.read)(at)?;
        let neighbor = view.registry.block_state(id)?;
        let lower =
            super::kind(&neighbor.name) == super::Kind::Door && !super::door::upper(neighbor);
        let solid = u8::from(view.registry.block_metadata(id)?.full_collision)
            + u8::from(
                view.registry
                    .block_metadata((view.read)(offset(at, 1))?)?
                    .full_collision,
            );
        Some((lower, solid))
    };
    let (left_door, left_solid) = column(left)?;
    let (right_door, right_solid) = column(left ^ 1)?;
    let right = if left_door && !right_door || right_solid > left_solid {
        true
    } else if right_door && !left_door || left_solid > right_solid {
        false
    } else {
        match facing {
            2 => x > 0.5,
            3 => x < 0.5,
            4 => z < 0.5,
            5 => z > 0.5,
            _ => unreachable!(),
        }
    };
    Some((NAMES[facing], if right { "right" } else { "left" }))
}

/// StairBlock.getStairsShape checks outer corners first. The side guard
/// stops a parallel flight from being cut short by a perpendicular stair.
/// An unavailable neighbor leaves the current shape undecided.
pub(crate) fn stair_shape<'a>(
    pos: Pos,
    state: &RegisteredState,
    read: impl Fn(Pos) -> Option<&'a RegisteredState>,
) -> Option<&'static str> {
    let facing = direction(state);
    let left = counter_clockwise(facing)?;
    let same_half =
        |s: &RegisteredState| s.name.ends_with("_stairs") && prop(s, "half") == prop(state, "half");
    for (side, outer) in [(facing, true), (facing ^ 1, false)] {
        let neighbor = read(offset(pos, side))?;
        if !same_half(neighbor) {
            continue;
        }
        let turn = direction(neighbor);
        if turn / 2 == facing / 2 {
            continue;
        }
        let guard = read(offset(pos, if outer { turn ^ 1 } else { turn }))?;
        if same_half(guard) && direction(guard) == facing {
            continue;
        }
        return Some(match (outer, turn == left) {
            (true, true) => "outer_left",
            (true, false) => "outer_right",
            (false, true) => "inner_left",
            (false, false) => "inner_right",
        });
    }
    Some("straight")
}
