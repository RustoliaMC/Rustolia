//! AlterGroundDecorator for mega spruce and mega pine.
use super::*;

pub(super) fn decorate(
    tree: &mut Capture<'_, '_>,
    trunks: &[Pos],
    random: &mut impl RandomSource,
    decorations: &mut HashSet<Pos>,
) {
    // Neither feature has roots. GiantTrunkPlacer includes every soil
    // replacement in the trunk set, which can change the lowest layer.
    let mut logs = trunks.to_vec();
    trees::decorator_order(&mut logs);
    trees::giant::alter_ground(&logs, random, |pos, dy| {
        let Some(info) = tree.info(pos) else {
            return true;
        };
        if info.podzol {
            if decorations.insert(pos) {
                set_podzol(tree, pos);
            }
            return true;
        }
        dy < 0 && !info.air
    });
}

fn set_podzol(tree: &mut Capture<'_, '_>, pos @ [x, y, z]: Pos) {
    // Snow above a decorated block is always outside the tree shape.
    // Apply SnowyBlock's upward edge update to the captured state.
    let snowy = tree.block([x, y + 1, z]).is_some_and(|above| {
        *above.name() == "minecraft:snow"
            || *above.name() == "minecraft:snow_block"
            || *above.name() == "minecraft:powder_snow"
    });
    tree.set(
        pos,
        BlockState::new("minecraft:podzol")
            .with_property("snowy", if snowy { "true" } else { "false" }),
    );
}
