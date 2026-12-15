//! EnderDragonFight.spawnExitPortal and EndPodiumFeature on a stable End
//! snapshot. The fight, not terrain decoration, chooses when to place one.
use super::{BlockState, Pos, Unavailable};
use crate::level::BuiltinDimension;
use crate::registry::RegistrySnapshot;

#[derive(Debug)]
pub struct Step {
    pub pos: Pos,
    pub state: BlockState,
    /// Level.destroyBlock(..., true, null) precedes this placement.
    pub destroy: bool,
}

/// Reuse a saved location, even if the terrain has been changed since.
pub fn location(
    saved: Option<Pos>,
    registry: &RegistrySnapshot,
    mut block: impl FnMut(Pos) -> Option<BlockState>,
) -> Result<Pos, Unavailable> {
    let bounds = BuiltinDimension::End.build_range();
    if let Some([x, y, z]) = saved {
        return Ok([x, y.max(bounds.start + 1), z]);
    }
    for y in bounds.rev() {
        let pos = [0, y, 0];
        let state = block(pos).ok_or(Unavailable(pos))?;
        let meta = registry.chunk_metadata(&state).ok_or(Unavailable(pos))?;
        if !meta.motion_blocking_no_leaves {
            continue;
        }
        // After the first heightmap hit the fight walks through bedrock,
        // stopping even on an air gap directly underneath it.
        let mut floor = y;
        if *state.name() == "minecraft:bedrock" {
            while floor > 63 {
                floor -= 1;
                let at = [0, floor, 0];
                if *block(at).ok_or(Unavailable(at))?.name() != "minecraft:bedrock" {
                    break;
                }
            }
        }
        return Ok([0, floor.max(1), 0]);
    }
    Ok([0, 1, 0])
}

/// Preserve the write order, including overwrites by the pillar and torches.
/// The active variant skips some unchanged blocks. Its drop check reads
/// each such cell only once, before any pillar or torch overwrites.
pub fn plan(
    anchor: Pos,
    active: bool,
    mut block: impl FnMut(Pos) -> Option<BlockState>,
) -> Result<Vec<Step>, Unavailable> {
    let [x, y, z] = anchor;
    if x.unsigned_abs() > 29_999_996
        || z.unsigned_abs() > 29_999_996
        || !BuiltinDimension::End.build_range().contains(&y)
        || y == 0
    {
        return Err(Unavailable(anchor));
    }
    let mut steps = Vec::with_capacity(153);
    // betweenClosed advances X first. closerThan uses 3D distance, so
    // none of the offsets above 3 in the feature's 32-high scan qualify.
    for dz in -3..=3 {
        for dy in -1..=3 {
            for dx in -3..=3 {
                let distance = dx * dx + dy * dy + dz * dz;
                if distance > 12 {
                    continue;
                }
                let pos = [x + dx, y + dy, z + dz];
                let inner = distance <= 6;
                let name = match dy {
                    -1 if inner => "minecraft:bedrock",
                    -1 => "minecraft:end_stone",
                    0 if !inner => "minecraft:bedrock",
                    0 if active => "minecraft:end_portal",
                    _ => "minecraft:air",
                };
                let destroy = active && name != "minecraft:bedrock";
                if destroy && *block(pos).ok_or(Unavailable(pos))?.name() == name {
                    continue;
                }
                steps.push(Step {
                    pos,
                    state: BlockState::new(name),
                    destroy,
                });
            }
        }
    }
    for dy in 0..4 {
        steps.push(Step {
            pos: [x, y + dy, z],
            state: BlockState::new("minecraft:bedrock"),
            destroy: false,
        });
    }
    for (dx, dz, facing) in [
        (0, -1, "north"),
        (1, 0, "east"),
        (0, 1, "south"),
        (-1, 0, "west"),
    ] {
        steps.push(Step {
            pos: [x + dx, y + 2, z + dz],
            state: BlockState::new("minecraft:wall_torch").with_property("facing", facing),
            destroy: false,
        });
    }
    Ok(steps)
}
