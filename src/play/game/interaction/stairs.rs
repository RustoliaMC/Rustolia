use super::*;

pub(super) fn placement(
    session: &Session<'_>,
    id: &str,
    pos: [i32; 3],
    face: usize,
    hit_y: f64,
    yaw: f32,
    waterlogged: bool,
) -> Option<BlockState> {
    // Copied worlds do not run the neighbor shape updater.
    if session.world.copied() {
        return None;
    }
    let registry = session.registry;
    let heading = (f64::from(yaw) / 90.0 + 0.5).floor() as i32 & 3;
    let top = face == 0 || (face != 1 && hit_y > 0.5);
    let straight = BlockState::new(id)
        .with_property(
            "facing",
            ["south", "west", "north", "east"][heading as usize],
        )
        .with_property("half", if top { "top" } else { "bottom" })
        .with_property("waterlogged", if waterlogged { "true" } else { "false" })
        .with_property("shape", "straight");
    let state = registry.block_state(registry.block_id(&straight)?)?;
    let shape = redstone::placement::stair_shape(pos, state, |p| {
        registry.block_state(registry.block_id(&session.view.block(p)?)?)
    })?;
    Some(straight.with_property("shape", shape))
}
