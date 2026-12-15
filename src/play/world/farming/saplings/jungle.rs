//! Mega jungle runs TrunkVineDecorator followed by LeaveVineDecorator.
use super::*;

pub(super) fn decorate(
    tree: &mut Capture<'_, '_>,
    trunks: &[Pos],
    leaves: &[Pos],
    random: &mut impl RandomSource,
    decorations: &mut HashSet<Pos>,
    leaf_chance: f32,
) {
    let mut bare = BlockState::new("minecraft:vine");
    for side in ["up", "north", "east", "south", "west"] {
        bare = bare.with_property(side, "false");
    }
    // Visit west, east, north, south with the attachment facing the source.
    let vines = [(4, "east"), (5, "west"), (2, "south"), (3, "north")]
        .map(|(face, side)| (face, bare.clone().with_property(side, "true")));
    for (positions, hanging) in [(trunks, false), (leaves, true)] {
        // TreeDecorator.Context sorts distinct positions by Y after Java
        // HashSet iteration. Multiple crowns may have written the same leaf.
        let mut seen = HashSet::with_capacity(positions.len());
        let mut ordered = positions.to_vec();
        ordered.retain(|&pos| seen.insert(pos));
        trees::decorator_order(&mut ordered);
        let max_length = if hanging { 5 } else { 1 };
        for pos in ordered {
            for (face, vine) in &vines {
                let attempt = if hanging {
                    random.next_float() < leaf_chance
                } else {
                    random.next_bounded(3) > 0
                };
                if !attempt {
                    continue;
                }
                let mut at = offset(pos, *face);
                // Each roll precedes the air check, even inside the trunk.
                // Leaf vines can continue into four more air blocks below.
                for _ in 0..max_length {
                    if tree.info(at).is_none_or(|state| !state.air) {
                        break;
                    }
                    tree.set(at, vine.clone());
                    decorations.insert(at);
                    at = offset(at, 0);
                }
            }
        }
    }
}
