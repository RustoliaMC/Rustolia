//! Torches, lanterns and ladders. Each one survives only while the block it
//! hangs from still offers the right kind of support.
use super::*;
use crate::redstone::offset;

const SIDES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

fn standing_torch(name: &str) -> bool {
    matches!(
        name,
        "minecraft:torch" | "minecraft:soul_torch" | "minecraft:copper_torch"
    )
}

fn wall_torch(name: &str) -> bool {
    matches!(
        name,
        "minecraft:wall_torch" | "minecraft:soul_wall_torch" | "minecraft:copper_wall_torch"
    )
}

pub(in crate::play) fn lantern(name: &str) -> bool {
    matches!(name, "minecraft:lantern" | "minecraft:soul_lantern")
        || (name.starts_with("minecraft:") && name.ends_with("copper_lantern"))
}

pub(in crate::play) fn carpet(name: &str) -> bool {
    name.starts_with("minecraft:")
        && name.ends_with("_carpet")
        && !matches!(name, "minecraft:moss_carpet" | "minecraft:pale_moss_carpet")
}

pub(in crate::play) fn amethyst(name: &str) -> bool {
    matches!(
        name,
        "minecraft:small_amethyst_bud"
            | "minecraft:medium_amethyst_bud"
            | "minecraft:large_amethyst_bud"
            | "minecraft:amethyst_cluster"
    )
}

pub(super) fn applies(name: &str) -> bool {
    carpet(name)
        || amethyst(name)
        || standing_torch(name)
        || wall_torch(name)
        || lantern(name)
        || name == "minecraft:ladder"
}

fn facing(state: &BlockState) -> usize {
    state
        .property("facing")
        .and_then(|value| SIDES.iter().position(|side| *value == *side))
        .unwrap_or(2)
}

/// Sturdy faces and center support faces of the block at `pos`.
fn support(patch: &Patch<'_>, pos: Pos) -> Option<(u8, u8)> {
    let state = patch.block(pos)?;
    let meta = patch.registry.chunk_metadata(&state)?;
    Some((meta.sturdy_faces, meta.center_support_faces))
}

/// An unloaded neighbor never uproots an existing block. The caller supplies
/// the answer for that case.
pub(super) fn survives(patch: &Patch<'_>, pos: Pos, state: &BlockState, unknown: bool) -> bool {
    let name = state.name().to_string_lossy();
    let held = if carpet(&name) {
        patch
            .block(offset(pos, 0))
            .and_then(|below| patch.registry.chunk_metadata(&below))
            .map(|meta| !meta.is_air)
    } else if standing_torch(&name) {
        support(patch, offset(pos, 0)).map(|(_, center)| center & (1 << 1) != 0)
    } else if lantern(&name) {
        if state.property("hanging").is_some_and(|v| *v == "true") {
            support(patch, offset(pos, 1)).map(|(_, center)| center & 1 != 0)
        } else {
            support(patch, offset(pos, 0)).map(|(_, center)| center & (1 << 1) != 0)
        }
    } else {
        // Wall torches and ladders face away from the block holding them.
        let side = facing(state);
        if side < 2 && !amethyst(&name) {
            return true;
        }
        support(patch, offset(pos, side ^ 1)).map(|(sturdy, _)| sturdy & (1 << side) != 0)
    };
    held.unwrap_or(unknown)
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn removed_support_detaches_carpet_and_waterlogged_buds() -> io::Result<()> {
    let settings = crate::play::PlaySettings {
        loot: Some(Arc::new(crate::loot::LootTables::load(
            crate::loot::VANILLA_LOOT,
        )?)),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let pos = [40, 65, 40];
        let air = BlockState::new("minecraft:air");
        for (side, facing) in SIDES.into_iter().enumerate() {
            let base = offset(pos, side ^ 1);
            let bud = BlockState::new("minecraft:small_amethyst_bud")
                .with_property("facing", facing)
                .with_property("waterlogged", "true");
            patch.set(base, BlockState::new("minecraft:stone"))?;
            patch.set(pos, bud.clone())?;
            assert!(plant::needs_support(&bud) && survives(patch, pos, &bud, false));
            patch.set(base, air.clone())?;
            patch.check_support(pos)?;
            assert_eq!(
                patch.block(pos),
                Some(BlockState::new("minecraft:water").with_property("level", "0"))
            );
        }
        let base = offset(pos, 0);
        patch.set(base, BlockState::new("minecraft:water"))?;
        let carpet = BlockState::new("minecraft:blue_carpet");
        patch.set(pos, carpet.clone())?;
        assert!(plant::needs_support(&carpet) && survives(patch, pos, &carpet, false));
        patch.set(base, air.clone())?;
        patch.check_support(pos)?;
        assert_eq!(patch.block(pos), Some(air));
        Ok(())
    })
}
