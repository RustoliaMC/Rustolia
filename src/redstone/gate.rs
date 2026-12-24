//! FenceGateBlock. Facing is the direction of travel through the gate.
//! Only walls on the perpendicular axis lower the gate into the wall.
use super::*;

pub(crate) fn heading(yaw: f32) -> usize {
    let index = (f64::from(yaw) / 90. + 0.5).floor() as i32 & 3;
    [3, 4, 2, 5][index as usize]
}

pub(super) fn side(facing: usize) -> usize {
    if facing < 4 { 4 } else { 2 }
}

pub(crate) fn connects(state: &BlockState, from: usize) -> bool {
    from & !1 == side(direction(state))
}

fn wall(name: &str) -> bool {
    name.starts_with("minecraft:") && name.ends_with("_wall")
}

fn in_wall(view: &Signals<'_>, pos: Pos, facing: usize) -> Option<bool> {
    let first = side(facing);
    let at = |dir| view.state(offset(pos, dir)).map(|s| wall(&s.name));
    // One confirmed wall suffices. Removing IN_WALL requires both reads.
    match (at(first), at(first ^ 1)) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

fn state_id(
    registry: &RegistrySnapshot,
    name: &str,
    facing: usize,
    in_wall: bool,
    open: bool,
    powered: bool,
) -> Option<u32> {
    registry.block_state_id(
        name,
        &[
            ("facing", NAMES[facing]),
            ("in_wall", boolean(in_wall)),
            ("open", boolean(open)),
            ("powered", boolean(powered)),
        ],
    )
}

fn placed(view: &Signals<'_>, pos: Pos, name: &str, facing: usize) -> Option<u32> {
    if kind(name) != Kind::Gate || !(-64..320).contains(&pos[1]) {
        return None;
    }
    // No floor attachment or waterlogged property. Ordinary block-item
    // replacement still applies, including the one-layer snow exception.
    let id = (view.read)(pos)?;
    let meta = view.registry.block_metadata(id)?;
    let existing = view.registry.block_state(id)?;
    let replaceable = if existing.name == "minecraft:snow" {
        prop(existing, "layers") == "1"
    } else {
        meta.is_air || meta.replaceable
    };
    if meta.has_block_entity || !replaceable {
        return None;
    }
    let on = view.powered_at(pos)?;
    state_id(
        view.registry,
        name,
        facing,
        in_wall(view, pos, facing)?,
        on,
        on,
    )
}

pub(crate) fn placement(view: &Signals<'_>, pos: Pos, name: &str, yaw: f32) -> Option<u32> {
    placed(view, pos, name, heading(yaw))
}

pub(crate) fn matches_placement(view: &Signals<'_>, pos: Pos, state: &BlockState) -> bool {
    placed(view, pos, &state.name, direction(state)).and_then(|id| view.registry.block_state(id))
        == Some(state)
}

pub(super) fn shape(view: &Signals<'_>, pos: Pos, from: usize) -> Option<u32> {
    let id = (view.read)(pos)?;
    let state = view.registry.block_state(id)?;
    if kind(&state.name) != Kind::Gate || !connects(state, from) {
        return Some(id);
    }
    let next = boolean(in_wall(view, pos, direction(state))?);
    Some(if prop(state, "in_wall") == next {
        id
    } else {
        change(view.registry, state, "in_wall", next)
    })
}

pub(super) fn open(state: &BlockState) -> bool {
    prop(state, "open") == "true"
}

pub(super) fn toggle(
    registry: &RegistrySnapshot,
    state: &BlockState,
    player: usize,
) -> Option<u32> {
    let facing = direction(state);
    // Reverse only while opening directly against the stored direction.
    let next = if !open(state) && facing == (player ^ 1) {
        player
    } else {
        facing
    };
    state_id(
        registry,
        &state.name,
        next,
        prop(state, "in_wall") == "true",
        !open(state),
        powered(state),
    )
}

pub(super) fn power(registry: &RegistrySnapshot, state: &BlockState, on: bool) -> Option<u32> {
    if powered(state) == on {
        return None;
    }
    state_id(
        registry,
        &state.name,
        direction(state),
        prop(state, "in_wall") == "true",
        on,
        on,
    )
}

pub(super) fn sound(registry: &RegistrySnapshot, state: &BlockState, opening: bool) -> u32 {
    let name = match state.name.as_str() {
        "minecraft:bamboo_fence_gate" => "bamboo_wood_fence_gate",
        "minecraft:cherry_fence_gate" => "cherry_wood_fence_gate",
        "minecraft:warped_fence_gate" | "minecraft:crimson_fence_gate" => "nether_wood_fence_gate",
        _ => "fence_gate",
    };
    let action = if opening { "open" } else { "close" };
    registry
        .id(
            "minecraft:sound_event",
            &format!("minecraft:block.{name}.{action}"),
        )
        .expect("pinned fence gate sound")
}

#[test]
fn gate_tags_and_wall_updates_across_a_loaded_edge() {
    use chain::{Action, Effect};
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let tags = |key| registry.tag_ids("minecraft:block", key).unwrap().unwrap();
    let walls = tags("minecraft:walls");
    let gates = tags("minecraft:fence_gates");
    for (i, name) in registry
        .entries("minecraft:block")
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(wall(name), walls.contains(&(i as u32)), "{name}");
        assert_eq!(
            kind(name) == Kind::Gate,
            gates.contains(&(i as u32)),
            "{name}"
        );
    }

    let at = [47, 64, 42];
    let east = offset(at, 5);
    let air = registry.default_block_state("minecraft:air").unwrap();
    let wall = registry
        .default_block_state("minecraft:brick_wall")
        .unwrap();
    let gate = state_id(
        &registry,
        "minecraft:oak_fence_gate",
        3,
        false,
        false,
        false,
    )
    .unwrap();
    let lowered = change(
        &registry,
        registry.block_state(gate).unwrap(),
        "in_wall",
        "true",
    );
    for (current, neighbor, expected) in [
        (gate, Some(wall), Some(lowered)),
        (lowered, Some(air), Some(gate)),
        (lowered, None, None),
    ] {
        let read = |p| {
            if p == at {
                Some(current)
            } else if p == east {
                neighbor
            } else {
                Some(air)
            }
        };
        let view = Signals {
            registry: &registry,
            read: &read,
            analog: &|_| Some(0),
            disabled: false,
        };
        let action = Action::Shape(east);
        let mut event = |_: &chain::Batch, _: Pos, _: u8, _: u8| -> i32 {
            panic!("shape fired a redstone event")
        };
        let busy = view.propagate_guarded(&[action], 512, &mut event, &mut |p| p != at);
        assert!(busy.effects.is_empty());
        let batch = view.propagate(&[action], 512, &mut event);
        let mut effects: Vec<_> = expected.map(|id| Effect::Set(at, id)).into_iter().collect();
        if neighbor == Some(wall) {
            let connected = change(
                &registry,
                registry.block_state(wall).unwrap(),
                "west",
                "low",
            );
            effects.push(Effect::Set(east, connected));
        }
        assert_eq!(batch.effects, effects);
    }
}
