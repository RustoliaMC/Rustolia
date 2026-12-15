//! MangroveRootPlacer, UpwardsBranchingTrunkPlacer and RandomSpreadFoliagePlacer.
use super::*;
use serde_json::json;

use crate::terrain::trees::mangrove::{self, Site};

pub(super) struct Mangrove {
    tall: bool,
    logs_through: Vec<u32>,
    roots_through: Vec<u32>,
    mud: [u32; 2],
    roots: [u32; 2],
    muddy: u32,
    carpet: u32,
}

impl Mangrove {
    pub(super) fn read(
        def: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        height: Pos,
    ) -> io::Result<Self> {
        let tall = match height {
            [4, 1, 9] => true,
            [2, 1, 4] => false,
            _ => return Err(invalid("unsupported mangrove height")),
        };
        let trunk = &def["trunk_placer"];
        let foliage = &def["foliage_placer"];
        let roots = &def["root_placer"];
        let placement = &roots["mangrove_root_placement"];
        let above = &roots["above_root_placement"];
        let uniform = |min: i32, max: i32| json!({"type":"minecraft:uniform","min_inclusive":min,"max_inclusive":max});
        if trunk["extra_branch_steps"] != uniform(1, if tall { 6 } else { 4 })
            || float(&trunk["place_branch_per_log_probability"])? != 0.5
            || trunk["extra_branch_length"] != uniform(0, 1)
            || foliage["radius"] != 3
            || foliage["offset"] != 0
            || foliage["foliage_height"] != 2
            || foliage["leaf_placement_attempts"] != 70
            || roots["type"] != "minecraft:mangrove_root_placer"
            || roots["trunk_offset_y"] != (if tall { uniform(3, 7) } else { uniform(1, 3) })
            || roots["root_provider"]["id"] != "minecraft:mangrove_roots"
            || placement["max_root_width"] != 8
            || placement["max_root_length"] != 15
            || float(&placement["random_skew_chance"])? != 0.2
            || above["above_root_provider"]["id"] != "minecraft:moss_carpet"
            || float(&above["above_root_placement_chance"])? != 0.5
            || def["minimum_size"]["limit"] != (if tall { 3 } else { 2 })
            || def["minimum_size"]["upper_size"] != 2
        {
            return Err(invalid("unsupported mangrove shape"));
        }
        let blocks = |key: &str| {
            list(&root["tags"][key])?
                .iter()
                .map(|item| block_id(registry, text(item)?))
                .collect::<io::Result<Vec<_>>>()
        };
        let wet = |v| {
            registry
                .block_state_id("minecraft:mangrove_roots", &[("waterlogged", v)])
                .ok_or_else(|| invalid("missing mangrove root"))
        };
        Ok(Self {
            tall,
            logs_through: blocks("minecraft:mangrove_logs_can_grow_through")?,
            roots_through: blocks("minecraft:mangrove_roots_can_grow_through")?,
            mud: [
                block_id(registry, "minecraft:mud")?,
                block_id(registry, "minecraft:muddy_mangrove_roots")?,
            ],
            roots: [wet("false")?, wet("true")?],
            muddy: common::state(&placement["muddy_roots_provider"], registry)?,
            carpet: common::state(&above["above_root_provider"], registry)?,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep independent operation inputs explicit in the existing interface"
    )]
    pub(super) fn grow(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        origin: Pos,
        log: u32,
        leaves: [u32; 2],
        roots: &mut HashSet<Pos>,
    ) -> Option<(Vec<Pos>, Vec<Pos>)> {
        let mut site = Natural {
            tree,
            grid,
            config: self,
            log,
            leaves,
        };
        mangrove::grow(&mut site, self.tall, random, origin, roots)
    }
}

struct Natural<'a, 'b, 'c> {
    tree: &'a Tree,
    grid: &'a mut Grid<'b, 'c>,
    config: &'a Mangrove,
    log: u32,
    leaves: [u32; 2],
}

impl Site for Natural<'_, '_, '_> {
    fn build_range(&self) -> std::ops::Range<i32> {
        let d = self.grid.decorator;
        d.min_y..d.min_y + d.height as i32
    }
    fn trunk_clear(&self, p: Pos) -> bool {
        let state = self.tree.info(self.grid, p);
        state.log
            || state.replaceable
            || self.config.logs_through.contains(&self.grid.state(p).block)
    }
    fn root_ok(&self, p: Pos) -> bool {
        self.tree.info(self.grid, p).replaceable
            || self
                .config
                .roots_through
                .contains(&self.grid.state(p).block)
    }
    fn place_log(&mut self, p: Pos) -> bool {
        if !self.tree.info(self.grid, p).replaceable
            && !self.config.logs_through.contains(&self.grid.state(p).block)
        {
            return false;
        }
        self.grid.set(p, self.log);
        true
    }
    fn root(&mut self, p: Pos, random: &mut impl RandomSource, roots: &mut HashSet<Pos>) {
        let state = self.grid.state(p);
        if self.config.mud.contains(&state.block) {
            self.grid.set(p, self.config.muddy);
            roots.insert(p);
        } else if self.root_ok(p) {
            self.grid
                .set(p, self.config.roots[usize::from(state.plant.water)]);
            roots.insert(p);
            let above = [p[0], p[1] + 1, p[2]];
            if random.next_float() < 0.5 && self.grid.air(above) {
                self.grid.set(above, self.config.carpet);
                roots.insert(above);
            }
        }
    }
    fn leaf(&mut self, p: Pos) -> bool {
        let info = self.tree.info(self.grid, p);
        if !info.replaceable || info.persistent {
            return false;
        }
        let wet = self.grid.state(p).water;
        self.grid.set(p, self.leaves[usize::from(wet)]);
        true
    }
}
