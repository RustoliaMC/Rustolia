use super::*;

impl trees::poplar::World for Capture<'_, '_> {
    fn fresh_leaf(&self, pos: Pos) -> bool {
        self.block(pos) == Some(&self.leaves[0])
    }
}

pub(super) fn decorate(
    tree: &mut Capture<'_, '_>,
    trunks: &[Pos],
    random: &mut impl RandomSource,
    decorations: &mut HashSet<Pos>,
) {
    let mut logs = trunks.to_vec();
    trees::decorator_order(&mut logs);
    trees::poplar::shelves(&logs, random, 0.4, |_, pos, i, _, random| {
        let Some(at) = tree.block(pos) else {
            return false;
        };
        if !tree
            .patch
            .registry
            .chunk_metadata(at)
            .is_some_and(|m| m.replaceable)
            || *at.name() == "minecraft:water"
            || (2..6).any(|d| {
                tree.block(offset(pos, d))
                    .is_some_and(|b| *b.name() == "minecraft:water")
            })
            || tree
                .block(offset(pos, 0))
                .is_some_and(|b| *b.name() == "minecraft:shelf_mushroom")
        {
            return false;
        }
        tree.set(
            pos,
            BlockState::new("minecraft:shelf_mushroom")
                .with_property("facing", ["north", "east", "south", "west"][i])
                .with_property("age", random.next_bounded(2).to_string()),
        );
        decorations.insert(pos);
        true
    });
}
