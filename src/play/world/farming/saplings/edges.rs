//! Shape updates at the boundary of TreeFeature's visited voxels.
use super::*;

pub(super) fn repair(tree: &mut Capture<'_, '_>, low: Pos, high: Pos, visited: &HashSet<Pos>) {
    let mut updates = Vec::new();
    for (pos, replacement) in &tree.changes {
        if !visited.contains(pos) || (0..3).any(|i| pos[i] < low[i] || pos[i] > high[i]) {
            continue;
        }
        // The distance frontier can include old leaves and logs. Only a
        // captured write that replaced one half can orphan the other.
        let Some(before) = tree.patch.block(*pos) else {
            continue;
        };
        let (neighbor, expected) = match before.property("half") {
            Some(half) if *half == "lower" => (offset(*pos, 1), "upper"),
            Some(half) if *half == "upper" => (offset(*pos, 0), "lower"),
            _ => continue,
        };
        if before.name() == replacement.name()
            || visited.contains(&neighbor)
            || tree.indices.contains_key(&neighbor)
        {
            continue;
        }
        // In #replaceable_by_trees only DoublePlantBlock has upper/lower
        // halves. Doors and other paired blocks must remain untouched.
        if let Some(mate) = tree.block(neighbor)
            && mate.name() == before.name()
            && mate.property("half").is_some_and(|half| *half == expected)
            && tree.info(neighbor).is_some_and(|info| info.replaceable)
        {
            let [x, y, z] = neighbor;
            updates.push(([1, z, x, y.max(pos[1])], neighbor));
        }
    }
    // DiscreteVoxelShape.forAllFaces sweeps Z, Y, X. VineBlock ignores
    // notifications from below, so skip the top face of each tree voxel.
    for &pos in visited {
        if (0..3).any(|i| pos[i] < low[i] || pos[i] > high[i]) {
            continue;
        }
        let [x, y, z] = pos;
        for (face, key) in [
            (2, [0, x, y, z]),
            (3, [0, x, y, z + 1]),
            (0, [1, z, x, y]),
            (4, [2, y, z, x]),
            (5, [2, y, z, x + 1]),
        ] {
            let neighbor = offset(pos, face);
            if !visited.contains(&neighbor)
                && tree
                    .block(neighbor)
                    .is_some_and(|s| *s.name() == "minecraft:vine")
            {
                updates.push((key, neighbor));
            }
        }
    }
    // A vine may receive multiple updates. Each reads earlier writes but
    // does not recursively notify the next block down.
    updates.sort_unstable();
    for (_, pos) in updates {
        let Some(state) = tree.block(pos) else {
            continue;
        };
        if *state.name() == "minecraft:vine" {
            let next = update_vine(tree, pos, state);
            if &next != state {
                tree.set(pos, next);
            }
        } else if state.property("half").is_some() {
            tree.set(pos, BlockState::new("minecraft:air"));
        }
    }
}

fn update_vine(tree: &Capture<'_, '_>, pos: Pos, state: &BlockState) -> BlockState {
    let mut next = state.clone();
    let mut attached = false;
    for (face, name) in [
        (1, "up"),
        (2, "north"),
        (5, "east"),
        (3, "south"),
        (4, "west"),
    ] {
        if state.property(name).is_none_or(|v| *v != "true") {
            continue;
        }
        // VineBlock.getUpdatedState explicitly checks DOWN at the block
        // above, so MultifaceBlock tests that neighbor's UP face.
        let support = if face == 1 { 1 } else { face ^ 1 };
        let solid = tree
            .block(offset(pos, face))
            .and_then(|s| tree.patch.registry.chunk_metadata(s))
            .is_some_and(|m| m.full_collision || m.sturdy_faces & (1 << support) != 0);
        if solid
            || (face != 1
                && tree.block(offset(pos, 1)).is_some_and(|above| {
                    *above.name() == "minecraft:vine"
                        && above.property(name).is_some_and(|v| *v == "true")
                }))
        {
            attached = true;
        } else {
            next = next.with_property(name, "false");
        }
    }
    if attached {
        next
    } else {
        BlockState::new("minecraft:air")
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn tree_edges_recheck_vine_faces_without_cascading() -> io::Result<()> {
    crops::with_owner(Default::default(), |patch| {
        let mut bare = BlockState::new("minecraft:vine");
        for side in ["north", "east", "south", "west", "up"] {
            bare = bare.with_property(side, "false");
        }
        let attached = bare
            .clone()
            .with_property("north", "true")
            .with_property("up", "true");
        patch.set([40, 65, 40], attached.clone().with_property("west", "true"))?;
        // UP checks the top of the slab above, even though its bottom is empty.
        patch.set(
            [40, 66, 40],
            BlockState::new("minecraft:stone_slab")
                .with_property("type", "top")
                .with_property("waterlogged", "false"),
        )?;
        patch.set([41, 65, 40], bare.clone())?; // Notified only from below.
        let east = bare.clone().with_property("east", "true");
        patch.set([42, 65, 40], east.clone())?;
        patch.set([42, 66, 40], east.clone())?;
        patch.set([43, 66, 40], BlockState::new("minecraft:stone"))?;
        let west = bare.with_property("west", "true");
        patch.set([44, 65, 40], west.clone())?;
        patch.set([44, 64, 40], west)?;

        let mut tree = Capture::new(patch, "dark_oak", false);
        let logs = [[45, 65, 40], [42, 65, 39], [41, 64, 40], [40, 65, 39]];
        for at in logs {
            tree.log(at, 1);
        }
        repair(&mut tree, [40, 64, 39], [45, 65, 40], &HashSet::from(logs));
        // Z before X. The east face hangs from the vine above. Losing the
        // unsupported west face does not immediately strip the vine below.
        assert_eq!(
            tree.changes[logs.len()..],
            [
                ([40, 65, 40], attached),
                ([44, 65, 40], BlockState::new("minecraft:air"))
            ]
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn tree_edges_remove_only_the_matching_unwritten_half() -> io::Result<()> {
    crops::with_owner(Default::default(), |patch| {
        let registry = patch.registry;
        let half = |name: &str, part: &str| {
            let id = registry.default_block_state(name).unwrap();
            registry
                .block_state(id)
                .unwrap()
                .pairs()
                .fold(BlockState::new(name), |s, (key, value)| {
                    s.with_property(key, value)
                })
                .with_property("half", part)
        };
        for (x, lower, upper) in [
            (40, "minecraft:tall_grass", "minecraft:tall_grass"),
            (41, "minecraft:tall_seagrass", "minecraft:tall_seagrass"),
            (42, "minecraft:sunflower", "minecraft:large_fern"),
            (43, "minecraft:oak_door", "minecraft:oak_door"),
        ] {
            patch.set([x, 64, 40], half(lower, "lower"))?;
            patch.set([x, 65, 40], half(upper, "upper"))?;
        }
        let mut tree = Capture::new(patch, "birch", false);
        let cuts = [[41, 65, 40], [40, 64, 40], [42, 64, 40], [43, 64, 40]];
        for pos in cuts {
            tree.log(pos, 1);
        }
        repair(&mut tree, [40, 64, 40], [43, 65, 40], &HashSet::from(cuts));
        // StructureTemplate writes DoublePlantBlock.updateShape's AIR even
        // for tall seagrass. Any water refill is a subsequent fluid update.
        let air = BlockState::new("minecraft:air");
        assert_eq!(
            tree.changes[cuts.len()..],
            [([40, 65, 40], air.clone()), ([41, 64, 40], air)]
        );
        Ok(())
    })
}
