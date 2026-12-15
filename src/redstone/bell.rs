//! BellBlock uses the player heading on vertical placement and points
//! toward the clicked support on walls, including the vertical fallback.
use super::*;

pub(crate) fn placement(
    registry: &RegistrySnapshot,
    pos: Pos,
    clicked: usize,
    yaw: f32,
    read: impl Fn(Pos) -> Option<u32>,
) -> Option<crate::chunk::BlockState> {
    let supports = |dir: usize| {
        let m = registry.block_metadata(read(offset(pos, dir))?)?;
        let mask = if dir == 1 {
            m.center_support_faces
        } else {
            m.sturdy_faces
        };
        Some(mask & (1 << (dir ^ 1)) != 0)
    };
    let (facing, attachment) = if clicked < 2 {
        if !supports(clicked ^ 1)? {
            return None;
        }
        (
            gate::heading(yaw),
            if clicked == 0 { "ceiling" } else { "floor" },
        )
    } else {
        let attach = if supports(clicked ^ 1)? {
            if supports(clicked)? {
                "double_wall"
            } else {
                "single_wall"
            }
        } else if supports(0)? {
            "floor"
        } else if supports(1)? {
            "ceiling"
        } else {
            return None;
        };
        (clicked ^ 1, attach)
    };
    Some(
        crate::chunk::BlockState::new("minecraft:bell")
            .with_property("attachment", attachment)
            .with_property("facing", NAMES[facing])
            .with_property("powered", "false"),
    )
}

fn connection(state: &BlockState) -> usize {
    match prop(state, "attachment") {
        "floor" => 0,
        "ceiling" => 1,
        _ => direction(state),
    }
}

pub(super) fn supported(view: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<bool> {
    let dir = connection(state);
    let block = |d| (view.read)(offset(pos, d)).and_then(|id| view.registry.block_metadata(id));
    if dir == 1 {
        return Some(block(1)?.center_support_faces & 1 != 0);
    }
    let main = block(dir)?.sturdy_faces & (1 << (dir ^ 1)) != 0;
    if !main || dir == 0 {
        return Some(main);
    }
    let opposite = block(dir ^ 1)?.sturdy_faces & (1 << dir) != 0;
    Some(opposite == (prop(state, "attachment") == "double_wall"))
}

pub(super) fn shape(view: &Signals<'_>, pos: Pos, state: &BlockState, from: usize) -> Option<u32> {
    let at = offset(pos, from);
    let meta = view.registry.block_metadata((view.read)(at)?)?;
    let facing = direction(state);
    let attach = prop(state, "attachment");
    let connection = connection(state);
    let sturdy = |dir: usize| meta.sturdy_faces & (1u8 << dir) != 0;
    if connection == from
        && attach != "double_wall"
        && !(if from == 1 {
            meta.center_support_faces & 1 != 0
        } else {
            sturdy(from ^ 1)
        })
    {
        return view.registry.default_block_state("minecraft:air");
    }
    if from / 2 != facing / 2 {
        return None;
    }
    let (attach, facing) = match attach {
        "double_wall" if !sturdy(from) => ("single_wall", from ^ 1),
        "single_wall" if connection ^ 1 == from && sturdy(facing) => ("double_wall", facing),
        _ => return None,
    };
    view.registry.block_state_id(
        &state.name,
        &[
            ("attachment", attach),
            ("facing", NAMES[facing]),
            ("powered", prop(state, "powered")),
        ],
    )
}
