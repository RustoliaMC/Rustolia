//! AzaleaBlock has a direct TreeGrower, without a sapling age stage.
use super::*;

pub(in crate::play::world::farming) fn fertilize_azalea(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    const FEATURE: &str = "minecraft:azalea_tree";
    let range = patch.sim.dimension.build_range();
    if !range.contains(&(pos[1] + 6))
        || patch
            .block(offset(pos, 1))
            .and_then(|s| patch.registry.chunk_metadata(&s))
            .is_none_or(|m| m.has_fluid)
    {
        return Ok(false);
    }
    if f64::from(random.next_float()) >= 0.45 {
        return Ok(true);
    }
    random.next_bounded(1); // TreeGrower.AZALEA single-entry list
    let mut tree = Capture::new(patch, "oak", true);
    tree.set(pos, BlockState::new("minecraft:air"));
    let Some((points, attachments)) = trees::azalea::trunk(pos, range, random, |p| tree.clear(p))
    else {
        return if tree.writable() {
            patch.grow_tree(pos, FEATURE, vec![(pos, state.clone())], true)
        } else {
            Ok(false)
        };
    };
    let dirt = offset(pos, 0);
    tree.set(dirt, BlockState::new("minecraft:rooted_dirt"));
    let mut logs = vec![dirt];
    for p in points {
        if tree.replaceable(p) {
            tree.log(p, 1);
            logs.push(p);
        }
    }
    let leaves = trees::spread_leaves(random, attachments, 50, |p, random| {
        let Some(info) = tree.info(p).filter(|m| m.replaceable && !m.persistent) else {
            return false;
        };
        let name = if random.next_bounded(4) == 3 {
            "minecraft:flowering_azalea_leaves"
        } else {
            "minecraft:azalea_leaves"
        };
        let next = BlockState::new(name)
            .with_property("distance", "7")
            .with_property("persistent", "false")
            .with_property("waterlogged", if info.water { "true" } else { "false" });
        tree.set(p, next);
        true
    });
    let (low, high, visited) = trees::distances(&mut tree, &logs, &leaves, HashSet::new());
    edges::repair(&mut tree, low, high, &visited);
    if !tree.writable() {
        return Ok(false);
    }
    let changes = tree.changes;
    patch.grow_tree(pos, FEATURE, changes, false)
}
