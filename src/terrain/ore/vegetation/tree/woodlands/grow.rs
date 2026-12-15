use super::*;
use crate::terrain::trees::{self, TreeWorld};

struct WoodlandWorld<'a, 'g, 'c> {
    tree: &'a Tree,
    grid: &'a mut Grid<'g, 'c>,
    logs: [u32; 3],
    leaves: [u32; 2],
    reject_vines: bool,
}

impl trees::dark_oak::World for WoodlandWorld<'_, '_, '_> {
    fn air_or_leaves(&self, pos: Pos) -> bool {
        self.grid.air(pos) || self.tree.info(self.grid, pos).leaf.is_some()
    }
}

impl trees::poplar::World for WoodlandWorld<'_, '_, '_> {
    fn fresh_leaf(&self, pos: Pos) -> bool {
        self.grid.state_id(pos) == self.leaves[0]
    }
}

impl TreeWorld for WoodlandWorld<'_, '_, '_> {
    fn min_y(&self) -> i32 {
        self.grid.decorator.min_y
    }

    fn max_y(&self) -> i32 {
        self.min_y() + self.grid.decorator.height as i32
    }

    fn clear(&self, pos: Pos) -> bool {
        let state = self.tree.info(self.grid, pos);
        (state.replaceable || state.log) && !(self.reject_vines && state.vine)
    }

    fn replaceable(&self, pos: Pos) -> bool {
        self.tree.info(self.grid, pos).replaceable
    }

    fn soil(&mut self, pos: Pos) -> bool {
        if self.tree.info(self.grid, pos).keep_soil {
            return false;
        }
        self.grid.set(pos, self.tree.soil);
        true
    }

    fn log(&mut self, pos: Pos, axis: usize) {
        self.grid.set(pos, self.logs[axis]);
    }

    fn leaf(&mut self, pos: Pos) -> bool {
        let state = self.tree.info(self.grid, pos);
        if state.persistent || !state.replaceable {
            return false;
        }
        let wet = self.grid.state(pos).water;
        self.grid.set(pos, self.leaves[usize::from(wet)]);
        true
    }
}

impl Standing {
    pub(super) fn place(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        origin: Pos,
        logs: [u32; 3],
    ) -> bool {
        let mut world = WoodlandWorld {
            tree,
            grid,
            logs,
            leaves: self.leaves,
            reject_vines: !self.shape.ignore_vines(),
        };
        let mut decorations = HashSet::new();
        let result = match self.shape {
            Shape::Single(foliage) => trees::grow(&mut world, random, origin, self.height, foliage),
            Shape::Giant { pine } => trees::giant::grow(&mut world, random, origin, pine),
            Shape::DarkOak => trees::dark_oak::grow(&mut world, random, origin),
            Shape::Poplar => trees::poplar::grow(&mut world, random, origin),
            Shape::Bush => trees::jungle::bush(&mut world, random, origin),
            Shape::MegaJungle => trees::jungle::grow(&mut world, random, origin),
            Shape::Mangrove(ref placement) => placement.grow(
                tree,
                grid,
                random,
                origin,
                logs[1],
                self.leaves,
                &mut decorations,
            ),
        };
        let Some((trunks, mut leaves)) = result else {
            return false;
        };
        if !self.decorators.is_empty() {
            let mut logs = trunks.clone();
            decorator_order(&mut logs);
            // Fancy crowns can overlap. Decorators receive each leaf once.
            let mut unique = HashSet::new();
            leaves.retain(|&p| unique.insert(p));
            decorator_order(&mut leaves);
            for d in &self.decorators {
                d.place(tree, grid, random, &logs, &leaves, &mut decorations);
            }
        }
        tree.finish(grid, &trunks, &leaves, decorations);
        true
    }
}

// Village trees select a configured tree directly. They share the
// woodland soil, clearance, leaf-distance and edge passes but have no
// selector rolls, fallen variants, bees or other decorators.
impl Tree {
    pub(in crate::terrain::ore::vegetation) fn village_tree(
        &self,
        grid: &mut Grid,
        registry: &RegistrySnapshot,
        random: &mut Random,
        name: &str,
        origin: Pos,
    ) -> io::Result<()> {
        let [x, y, z] = origin;
        if !grid.state([x, y - 1, z]).plant.vegetation {
            return Ok(());
        }
        let (wood, height, foliage) = match name {
            "minecraft:oak" => ("oak", [4, 2, 0], Foliage::Blob),
            "minecraft:acacia" => ("acacia", [5, 2, 2], Foliage::Acacia),
            "minecraft:spruce" => ("spruce", [5, 2, 1], Foliage::Spruce),
            "minecraft:pine" => ("spruce", [6, 4, 0], Foliage::Pine),
            _ => return Err(invalid("unknown village tree")),
        };
        let log = format!("minecraft:{wood}_log");
        let axis = |axis| {
            registry
                .block_state_id(&log, &[("axis", axis)])
                .ok_or_else(|| invalid("missing village log"))
        };
        let log = [axis("x")?, axis("y")?, axis("z")?];
        let leaf = format!("minecraft:{wood}_leaves");
        let leaves = |wet| {
            registry
                .block_state_id(
                    &leaf,
                    &[
                        ("distance", "7"),
                        ("persistent", "false"),
                        ("waterlogged", wet),
                    ],
                )
                .ok_or_else(|| invalid("missing village leaves"))
        };
        let tree = Standing {
            height,
            shape: Shape::Single(foliage),
            leaves: [leaves("false")?, leaves("true")?],
            decorators: vec![],
        };
        tree.place(self, grid, random, origin, log);
        Ok(())
    }
}
