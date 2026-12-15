//! FenceBlock and IronBarsBlock use the same four arms but different
//! connection rules. Faces point from the block being shaped to its neighbor.
use super::{NAMES, boolean, change, prop};
use crate::chunk::BlockState;
use crate::registry::RegistrySnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Wood,
    NetherBrick,
    Bars,
}

// Inputs are registry names. Check the pinned families against UPDATE_TAGS
// below instead of rescanning the packet on every neighbor notification.
fn family(name: &str) -> Option<Family> {
    match name.strip_prefix("minecraft:")? {
        "nether_brick_fence" => Some(Family::NetherBrick),
        id if id.ends_with("_fence") => Some(Family::Wood),
        "glass_pane" => Some(Family::Bars),
        id if id.ends_with("_stained_glass_pane") || id.ends_with("_bars") => Some(Family::Bars),
        _ => None,
    }
}

pub(crate) fn supports(item: &str) -> bool {
    family(item).is_some()
}

// Block.isExceptionForConnection excludes even full supporting faces.
fn exception(name: &str) -> bool {
    name.ends_with("_leaves")
        || name.ends_with("shulker_box")
        || matches!(
            name,
            "minecraft:barrier"
                | "minecraft:carved_pumpkin"
                | "minecraft:jack_o_lantern"
                | "minecraft:melon"
                | "minecraft:pumpkin"
        )
}

fn connects(registry: &RegistrySnapshot, kind: Family, face: usize, neighbor: u32) -> Option<bool> {
    let state = registry.block_state(neighbor)?;
    let name = &state.name;
    let sturdy = registry.block_metadata(neighbor)?.sturdy_faces;
    if sturdy & (1 << (face ^ 1)) != 0 && !exception(name) || family(name) == Some(kind) {
        return Some(true);
    }
    if kind == Family::Bars {
        return Some(name.ends_with("_wall"));
    }
    if !name.ends_with("_fence_gate") {
        return Some(false);
    }
    Some(super::gate::connects(state, face))
}

/// The caller checks the replaced fluid for Fluids.WATER. Missing horizontal
/// neighbors defer placement instead of leaving an unverified arm detached.
pub(crate) fn placement(
    registry: &RegistrySnapshot,
    item: &str,
    wet: bool,
    mut read: impl FnMut(usize) -> Option<u32>,
) -> Option<BlockState> {
    let kind = family(item)?;
    registry.default_block_state(item)?;
    let mut state = BlockState::new(item).with_property("waterlogged", boolean(wet));
    let faces = match kind {
        Family::Bars => [2, 3, 4, 5],
        _ => [2, 5, 3, 4],
    };
    for face in faces {
        let arm = connects(registry, kind, face, read(face)?)?;
        state = state.with_property(NAMES[face], boolean(arm));
    }
    Some(state)
}

/// updateShape changes only the requested arm. The owner schedules a water
/// tick on all six faces of a waterlogged block, even if the ID is unchanged.
pub(crate) fn update(
    registry: &RegistrySnapshot,
    id: u32,
    face: usize,
    neighbor: u32,
) -> Option<u32> {
    let state = registry.block_state(id)?;
    let kind = family(&state.name)?;
    let key = *NAMES.get(face)?;
    if face < 2 {
        return Some(id);
    }
    let value = boolean(connects(registry, kind, face, neighbor)?);
    if prop(state, key) == value {
        return Some(id);
    }
    Some(change(registry, state, key, value))
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn connection_families_match_canvas_tags() -> std::io::Result<()> {
    const BLOCK: &str = "minecraft:block";
    const TAGS: [&str; 7] = [
        "minecraft:fences",
        "minecraft:wooden_fences",
        "minecraft:fence_gates",
        "minecraft:bars",
        "minecraft:walls",
        "minecraft:leaves",
        "minecraft:shulker_boxes",
    ];
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let tags = registry.selected_tag_ids(|table, key| table == BLOCK && TAGS.contains(&key))?;
    for (id, name) in registry.entries(BLOCK).unwrap().iter().enumerate() {
        let [fence, wood, gate, bars, wall, leaves, shulker] =
            TAGS.map(|tag| tags[&(BLOCK, tag)].contains(&(id as u32)));
        let kind = family(name);
        assert_eq!(kind == Some(Family::Wood), wood, "{name}");
        assert_eq!(kind == Some(Family::NetherBrick), fence && !wood, "{name}");
        assert_eq!(
            kind == Some(Family::Bars),
            bars || name.ends_with("_pane"),
            "{name}"
        );
        assert_eq!(name.ends_with("_fence_gate"), gate, "{name}");
        assert_eq!(name.ends_with("_wall"), wall, "{name}");
        assert_eq!(name.ends_with("_leaves"), leaves, "{name}");
        assert_eq!(name.ends_with("shulker_box"), shulker, "{name}");
    }
    Ok(())
}
