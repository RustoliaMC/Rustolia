use super::super::comparisons::{block, canvas, take};
use super::super::crops::with_owner;
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::random::{LegacyRandomSource, RandomSource};
use std::collections::BTreeMap;

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn sapling_growth_and_obstructions_match_canvas() -> io::Result<()> {
    let trace = canvas(
        "parity/farming/saplings.gradle",
        ":canvas-server:rustoliaSaplingTrace",
    )?;
    with_owner(Default::default(), move |patch| {
        let flat = patch.terrain.clone();
        let registry = patch.registry;
        let mut rows = trace.lines();
        // Track each new grower separately from the original singles.
        const GROUPS: usize = 10;
        let mut counts = [[0; 2]; GROUPS];
        let mut total_edits = [0; GROUPS];
        let mut podzol = [0; GROUPS];
        let mut nests = 0;
        let mut vines = 0;
        while let Some(line) = rows.next() {
            let mut fields = line.split_ascii_whitespace();
            assert_eq!(fields.next(), Some("tree"));
            let grower = fields.next().unwrap();
            let (group, species) = match grower {
                "mega_spruce" => (1, "spruce"),
                "mega_pine" => (2, "spruce"),
                "acacia" => (3, "acacia"),
                "dark_oak" => (4, "dark_oak"),
                "pale_oak" => (5, "pale_oak"),
                "cherry" => (6, "cherry"),
                "cherry_bees" => (7, "cherry"),
                "jungle" => (8, "jungle"),
                "mega_jungle" => (9, "jungle"),
                "oak" | "birch" | "spruce" => (0, grower),
                _ => panic!("unknown grower {grower}"),
            };
            let mut random = LegacyRandomSource::new(take(&mut fields));
            let y: i32 = take(&mut fields);
            let blocked: i32 = take(&mut fields);
            let success: bool = take(&mut fields);
            let next: i64 = take(&mut fields);
            let count: usize = take(&mut fields);
            let mega_spruce = matches!(grower, "mega_spruce" | "mega_pine");
            // An incomplete square prevents either oak from growing but
            // still allows the triggering jungle sapling to grow alone.
            let explicit_site = matches!(species, "dark_oak" | "pale_oak" | "jungle");
            let (corner, stages) = if mega_spruce || explicit_site {
                (take::<i32>(&mut fields), take::<i32>(&mut fields))
            } else {
                (0, 1)
            };
            let planted = if explicit_site {
                take::<i32>(&mut fields)
            } else if mega_spruce {
                15
            } else {
                1
            };
            let obstruction_x = if explicit_site || matches!(species, "acacia" | "cherry") {
                take::<i32>(&mut fields)
            } else {
                0
            };
            let obstruction = if explicit_site {
                block(registry, &mut fields)
            } else {
                BlockState::new("minecraft:stone")
            };
            assert_eq!(fields.next(), None, "{line}");
            assert!(
                (0..4).contains(&corner) && planted & stages & (1 << corner) != 0,
                "{line}"
            );

            // Restore the same flat chunks before every grower invocation.
            // Bits 0..3 enumerate the 2x2 square in NW, NE, SW, SE order.
            patch.terrain.clone_from(&flat);
            let at = |i: i32| [47 + (i & 1), y, 47 + (i >> 1)];
            let sapling = BlockState::new(format!("minecraft:{species}_sapling"));
            for i in 0..4 {
                if planted & (1 << i) == 0 {
                    continue;
                }
                let [x, _, z] = at(i);
                if y != 64 {
                    assert!(patch.set(
                        [x, y - 1, z],
                        BlockState::new("minecraft:grass_block").with_property("snowy", "false"),
                    )?);
                }
                let stage = if stages & (1 << i) == 0 { "0" } else { "1" };
                assert!(patch.set(at(i), sapling.clone().with_property("stage", stage))?);
            }
            let pos @ [x, _, z] = at(corner);
            if grower == "cherry_bees" {
                assert!(patch.set([x + 2, y, z + 2], BlockState::new("minecraft:dandelion"))?);
            }
            if blocked > 0 {
                let at = [x + obstruction_x, y + blocked, z];
                if *obstruction.name() == "minecraft:vine"
                    && obstruction.property("west").is_some_and(|v| *v == "true")
                {
                    assert!(patch.set(
                        [at[0] - 1, at[1], at[2]],
                        BlockState::new("minecraft:oak_log").with_property("axis", "y"),
                    )?);
                }
                assert!(patch.set(at, obstruction)?);
            }
            let state = sapling.with_property("stage", "1");
            patch.batch = Default::default();
            advance(patch, pos, &state, &mut random)?;
            assert_eq!(patch.block(pos).as_ref() != Some(&state), success, "{line}");
            assert_eq!(random.next_long(), next, "random stream {line}");

            // Both implementations may revisit a block or restore the sapling.
            // Compare only final registry states, including unexpected edits.
            let id_at = |at| registry.block_id(&patch.block(at).unwrap()).unwrap();
            let mut edits = BTreeMap::new();
            for edit in &patch.batch.edits {
                edits.entry(edit.pos).or_insert(&edit.old);
            }
            edits.retain(|&at, old| id_at(at) != registry.block_id(old).unwrap());
            for _ in 0..count {
                let mut row = rows.next().unwrap().split_ascii_whitespace();
                let at = std::array::from_fn(|_| take::<i32>(&mut row));
                let expected: u32 = take(&mut row);
                assert_eq!(row.next(), None);
                let actual = id_at(at);
                assert_eq!(
                    actual,
                    expected,
                    "{at:?} {line} {:?} vs {:?}",
                    registry.block_state(actual),
                    registry.block_state(expected)
                );
                assert!(edits.remove(&at).is_some(), "missing edit {at:?} {line}");
                match registry.block_state(expected).unwrap().name.as_str() {
                    "minecraft:podzol" => podzol[group] += 1,
                    "minecraft:bee_nest" => {
                        assert_eq!(grower, "cherry_bees");
                        nests += 1;
                    }
                    "minecraft:vine" => {
                        assert_eq!(grower, "mega_jungle");
                        vines += 1;
                    }
                    _ => {}
                }
            }
            assert!(edits.is_empty(), "extra edits {line} {edits:?}");
            counts[group][usize::from(success)] += 1;
            total_edits[group] += count;
        }
        // Original singles, mega spruce, mega pine, acacia, dark oak,
        // pale oak, cherry, cherry with a flower, single and mega jungle.
        assert_eq!(
            counts,
            [
                [8, 37],
                [2, 6],
                [2, 6],
                [3, 16],
                [5, 14],
                [5, 9],
                [4, 18],
                [0, 4],
                [3, 13],
                [4, 17]
            ]
        );
        assert_eq!(
            total_edits,
            [
                3_234, 2_760, 1_712, 1_344, 2_346, 1_501, 5_167, 1_432, 851, 10_717
            ]
        );
        assert_eq!(podzol, [0, 608, 576, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(nests, 3);
        assert_eq!(vines, 4_211);
        Ok(())
    })
}
