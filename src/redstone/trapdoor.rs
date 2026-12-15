//! TrapDoorBlock distinguishes the physical hinge from the last power
//! sample. A hand toggle can close a powered trapdoor until the next edge.
use super::*;

pub(crate) fn by_hand(state: &BlockState) -> bool {
    state.name != "minecraft:iron_trapdoor"
}

pub(super) fn open(state: &BlockState) -> bool {
    prop(state, "open") == "true"
}

pub(super) fn wet(state: &BlockState) -> bool {
    prop(state, "waterlogged") == "true"
}

pub(crate) fn signal(registry: &RegistrySnapshot, state: &BlockState, on: bool) -> u32 {
    registry
        .block_state_id(
            &state.name,
            &[
                ("facing", prop(state, "facing")),
                ("half", prop(state, "half")),
                ("open", boolean(on)),
                ("powered", boolean(on)),
                ("waterlogged", prop(state, "waterlogged")),
            ],
        )
        .expect("pinned trapdoor properties")
}

pub(super) fn sound(registry: &RegistrySnapshot, state: &BlockState, opening: bool) -> u32 {
    let material = match state.name.as_str() {
        "minecraft:iron_trapdoor" => "iron",
        "minecraft:cherry_trapdoor" => "cherry_wood",
        "minecraft:bamboo_trapdoor" => "bamboo_wood",
        "minecraft:crimson_trapdoor" | "minecraft:warped_trapdoor" => "nether_wood",
        name if name.ends_with("copper_trapdoor") => "copper",
        _ => "wooden",
    };
    let action = if opening { "open" } else { "close" };
    registry
        .id(
            "minecraft:sound_event",
            &format!("minecraft:block.{material}_trapdoor.{action}"),
        )
        .expect("pinned trapdoor sound")
}
