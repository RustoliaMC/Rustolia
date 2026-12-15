//! BendingTrunkPlacer and RandomSpreadFoliagePlacer for rooted azalea trees.
use super::*;

pub(in crate::terrain::ore::vegetation) struct Azalea {
    tree: Arc<Tree>,
    grows_on: Vec<u32>,
    dirt: u32,
    leaves: [[u32; 2]; 2],
}

impl Azalea {
    pub(in crate::terrain::ore::vegetation) fn read(
        tree: Arc<Tree>,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let tag = |name: &str| {
            list(&root["tags"][name])?
                .iter()
                .map(|id| block_id(registry, text(id)?))
                .collect::<io::Result<Vec<_>>>()
        };
        let mut leaves = [[0; 2]; 2];
        for (i, id) in [
            "minecraft:azalea_leaves",
            "minecraft:flowering_azalea_leaves",
        ]
        .into_iter()
        .enumerate()
        {
            for (j, wet) in ["false", "true"].into_iter().enumerate() {
                leaves[i][j] = registry
                    .block_state_id(
                        id,
                        &[
                            ("distance", "7"),
                            ("waterlogged", wet),
                            ("persistent", "false"),
                        ],
                    )
                    .ok_or_else(|| invalid("missing azalea leaf state"))?;
            }
        }
        Ok(Self {
            tree,
            grows_on: tag("minecraft:azalea_grows_on")?,
            dirt: registry
                .default_block_state("minecraft:rooted_dirt")
                .ok_or_else(|| invalid("missing rooted dirt"))?,
            leaves,
        })
    }

    pub(in crate::terrain::ore::vegetation) fn allowed(
        &self,
        grid: &Grid,
        pos @ [x, y, z]: Pos,
    ) -> bool {
        self.tree.info(grid, pos).replaceable
            && self.grows_on.contains(&grid.state([x, y - 1, z]).block)
    }

    pub(in crate::terrain::ore::vegetation) fn grow(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> bool {
        let tree = &self.tree;
        let min = grid.decorator.min_y;
        let range = min..min + grid.decorator.height as i32;
        let Some((points, attachments)) =
            crate::terrain::trees::azalea::trunk([x, y, z], range, random, |p| {
                let state = tree.info(grid, p);
                !state.vine && (state.replaceable || state.log)
            })
        else {
            return false;
        };
        let soil = [x, y - 1, z];
        grid.set(soil, self.dirt);
        let mut logs = vec![soil];
        for pos in points {
            if tree.info(grid, pos).replaceable {
                grid.set(pos, tree.trunk);
                logs.push(pos);
            }
        }
        let foliage = tree.spread_leaves(grid, random, attachments, 50, |random, wet| {
            self.leaves[usize::from(random.next_bounded(4) == 3)][usize::from(wet)]
        });
        tree.finish(grid, &logs, &foliage, HashSet::new());
        true
    }
}
