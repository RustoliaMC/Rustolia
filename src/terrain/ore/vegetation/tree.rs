//! Straight-trunk swamp oaks with blob foliage and hanging vines. Decorator
//! order matters because its RNG tests every side of each registered leaf.
mod azalea;
pub(super) use azalea::Azalea;
mod edges;
mod woodlands;
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{float, int, list, text};
use crate::terrain::trees::{LeafWorld, Pos, decorator_order, distances};
use serde_json::Value;
use std::collections::HashSet;
pub(in crate::terrain) use woodlands::CampFeature;
pub(in crate::terrain::ore) use woodlands::Woodland;

struct TreeState {
    replaceable: bool,
    log: bool,
    support: u8,
    solid_render: bool,
    double_plant_upper: Option<bool>,
    vine: bool,
    persistent: bool,
    keep_soil: bool,
    distance: Option<u8>,
    leaf: Option<Box<[u32; 7]>>,
}

pub(in crate::terrain::ore) struct Tree {
    states: Vec<TreeState>,
    carpet: woodlands::CarpetStates,
    height: [i32; 3],
    trunk: u32,
    soil: u32,
    leaves: [u32; 2],
    radius: i32,
    layers: i32,
    vines: [u32; 4],
    probability: f32,
}

impl Tree {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        woodlands: bool,
    ) -> io::Result<Arc<Tree>> {
        let [count, square, water, map, biome, survive] = list(&row["placement"])? else {
            return Err(invalid("invalid tree placement"));
        };
        let [first, last] = list(&count["count"]["distribution"])? else {
            return Err(invalid("invalid tree frequency"));
        };
        if row["name"] != "minecraft:trees_swamp"
            || count["type"] != "minecraft:count"
            || count["count"]["type"] != "minecraft:weighted_list"
            || first["data"] != 2
            || first["weight"] != 9
            || last["data"] != 3
            || last["weight"] != 1
            || square["type"] != "minecraft:in_square"
            || water["type"] != "minecraft:surface_water_depth_filter"
            || water["max_water_depth"] != 2
            || map["type"] != "minecraft:heightmap"
            || map["heightmap"] != "OCEAN_FLOOR"
            || biome["type"] != "minecraft:biome"
            || survive["type"] != "minecraft:block_predicate_filter"
            || survive["predicate"]["type"] != "minecraft:would_survive"
            || survive["predicate"]["state"] != "minecraft:oak_sapling"
        {
            return Err(invalid("unsupported tree placement"));
        }
        let def = &row["definition"];
        let trunk = &def["trunk_placer"];
        let foliage = &def["foliage_placer"];
        let [vine] = list(&def["decorators"])? else {
            return Err(invalid("missing tree decorator"));
        };
        let soil = &root["providers"]["minecraft:soil_beneath_tree"];
        let [rule] = list(&soil["rules"])? else {
            return Err(invalid("missing tree soil rule"));
        };
        if trunk["type"] != "minecraft:straight_trunk_placer"
            || foliage["type"] != "minecraft:blob_foliage_placer"
            || foliage["offset"] != 0
            || def["minimum_size"]
                != serde_json::json!({"type":"minecraft:two_layers_feature_size"})
            || def["ignore_vines"] != false
            || def.get("root_placer").is_some()
            || vine["type"] != "minecraft:leave_vine"
            || def["below_trunk_provider"] != "minecraft:soil_beneath_tree"
            || rule["if_true"]["type"] != "minecraft:not"
            || rule["if_true"]["predicate"]["tag"] != "minecraft:cannot_replace_below_tree_trunk"
            || def["foliage_provider"]["id"] != "minecraft:oak_leaves"
        {
            return Err(invalid("unsupported swamp tree definition"));
        }
        let height = [
            int(&trunk["base_height"])?,
            int(&trunk["height_rand_a"])?,
            int(&trunk["height_rand_b"])?,
        ];
        let radius = int(&foliage["radius"])?;
        let layers = int(&foliage["height"])?;
        let probability = float(&vine["probability"])?;
        if !(1..=16).contains(&height[0])
            || !(0..=8).contains(&height[1])
            || !(0..=8).contains(&height[2])
            || !(1..=4).contains(&radius)
            || !(1..=6).contains(&layers)
            || !(0.0..=1.0).contains(&probability)
        {
            return Err(invalid("invalid swamp tree bounds"));
        }
        let tag = |name: &str| {
            list(&root["tags"][format!("minecraft:{name}")])?
                .iter()
                .map(|v| block_id(registry, text(v)?))
                .collect::<io::Result<Vec<_>>>()
        };
        let keep_soil = tag("cannot_replace_below_tree_trunk")?;
        let replaceable = tag("replaceable_by_trees")?;
        let logs = tag("logs")?;
        let prevents_decay = tag("prevents_nearby_leaf_decay")?;
        let leaves = tag("leaves")?;
        let mut states = Vec::with_capacity(registry.block_states().len());
        for (id, state) in registry.block_states().iter().enumerate() {
            let block = block_id(registry, &state.name)?;
            let mut distance = prevents_decay.contains(&block).then_some(0);
            let mut leaf = None;
            if leaves.contains(&block) {
                let current = state
                    .pairs()
                    .find(|(key, _)| *key == "distance")
                    .and_then(|(_, v)| v.parse::<u8>().ok())
                    .filter(|n| (1..=7).contains(n))
                    .ok_or_else(|| invalid("invalid leaf distance"))?;
                distance = Some(current);
                let mut ids = [0; 7];
                for (i, cell) in ids.iter_mut().enumerate() {
                    let d = (i + 1).to_string();
                    let pairs = state
                        .pairs()
                        .map(|(key, val)| (key, if key == "distance" { d.as_str() } else { val }))
                        .collect::<Vec<_>>();
                    *cell = registry
                        .block_state_id(&state.name, &pairs)
                        .ok_or_else(|| invalid("missing leaf distance"))?;
                }
                leaf = Some(Box::new(ids));
            }
            let meta = registry
                .block_metadata(id as u32)
                .ok_or_else(|| invalid("unknown tree state"))?;
            states.push(TreeState {
                solid_render: meta.solid_render,
                // Keep the original RVEG 1 edge behavior for existing saves.
                double_plant_upper: (woodlands
                    && matches!(
                        state.name.as_str(),
                        "minecraft:tall_grass"
                            | "minecraft:sunflower"
                            | "minecraft:lilac"
                            | "minecraft:rose_bush"
                            | "minecraft:peony"
                            | "minecraft:large_fern"
                    ))
                .then(|| {
                    state
                        .pairs()
                        .any(|(key, value)| key == "half" && value == "upper")
                }),
                // MultifaceBlock allows either full support or full collision.
                support: (0..6).fold(meta.sturdy_faces, |mask, i| {
                    if mask & (1 << i) == 0 && meta.full_collision_face(i) {
                        mask | (1 << i)
                    } else {
                        mask
                    }
                }),
                replaceable: registry.block_metadata(id as u32).is_some_and(|m| m.is_air)
                    || replaceable.contains(&block),
                log: logs.contains(&block),
                vine: state.name == "minecraft:vine",
                persistent: state.pairs().any(|(k, v)| k == "persistent" && v == "true"),
                keep_soil: keep_soil.contains(&block),
                distance,
                leaf,
            });
        }
        let mut vines = [0; 4];
        for (i, side) in ["east", "west", "south", "north"].iter().enumerate() {
            let properties = ["up", "east", "west", "south", "north"]
                .map(|key| (key, if key == *side { "true" } else { "false" }));
            vines[i] = registry
                .block_state_id("minecraft:vine", &properties)
                .ok_or_else(|| invalid("missing vine side"))?;
        }
        let dry = common::state(&def["foliage_provider"], registry)?;
        let wet = registry
            .block_state_id(
                "minecraft:oak_leaves",
                &[
                    ("distance", "7"),
                    ("persistent", "false"),
                    ("waterlogged", "true"),
                ],
            )
            .ok_or_else(|| invalid("missing wet leaves"))?;
        let tree = Self {
            states,
            carpet: woodlands::CarpetStates::read(registry)?,
            height,
            radius,
            layers,
            vines,
            probability,
            trunk: common::state(&def["trunk_provider"], registry)?,
            soil: common::state(&rule["then"], registry)?,
            leaves: [dry, wet],
        };
        Ok(Arc::new(tree))
    }

    fn info(&self, grid: &Grid, pos: Pos) -> &TreeState {
        let id = grid
            .index(pos)
            .map_or(0, |(chunk, cell)| grid.chunks[chunk].cells.states[cell]);
        &self.states[id as usize]
    }

    pub(in crate::terrain::ore) fn supports_face(
        &self,
        grid: &Grid,
        pos: Pos,
        side: usize,
    ) -> bool {
        self.info(grid, pos).support & (1 << side) != 0
    }

    /// RandomSpreadFoliagePlacer. The state provider is sampled only for
    /// valid leaf positions, including repeat visits to nonpersistent leaves.
    fn spread_leaves(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        attachments: Vec<Pos>,
        attempts: i32,
        mut choose: impl FnMut(&mut Random, bool) -> u32,
    ) -> Vec<Pos> {
        crate::terrain::trees::spread_leaves(random, attachments, attempts, |p, random| {
            let info = self.info(grid, p);
            if !info.replaceable || info.persistent {
                return false;
            }
            let wet = grid.state(p).water;
            grid.set(p, choose(random, wet));
            true
        })
    }

    /// VinesFeature examines UP before the horizontal faces. It attaches to
    /// exactly the first solid face, without continuing downward like a tree vine.
    pub(in crate::terrain::ore) fn vine(&self, grid: &mut Grid, pos: Pos, up: u32) -> bool {
        if !grid.state(pos).air {
            return false;
        }
        let [x, y, z] = pos;
        for (neighbour, face, state) in [
            ([x, y + 1, z], 0, up),
            ([x, y, z - 1], 3, self.vines[3]),
            ([x, y, z + 1], 2, self.vines[2]),
            ([x - 1, y, z], 5, self.vines[1]),
            ([x + 1, y, z], 4, self.vines[0]),
        ] {
            if self.info(grid, neighbour).support & (1 << face) != 0 {
                grid.set(pos, state);
                return true;
            }
        }
        false
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> bool {
        let soil = [x, y - 1, z];
        if !grid.state(soil).plant.vegetation {
            return false;
        }
        let [base, a, b] = self.height;
        let height = base + random.next_bounded(a + 1) + random.next_bounded(b + 1);
        if y <= grid.decorator.min_y
            || y + height + 1 > grid.decorator.min_y + grid.decorator.height as i32
        {
            return false;
        }
        for dy in 0..=height + 1 {
            let r = i32::from(dy >= 1);
            for dx in -r..=r {
                for dz in -r..=r {
                    let info = self.info(grid, [x + dx, y + dy, z + dz]);
                    if !(info.replaceable || info.log) || info.vine {
                        return false;
                    }
                }
            }
        }
        let mut trunks = vec![];
        if !self.info(grid, soil).keep_soil {
            grid.set(soil, self.soil);
            trunks.push(soil);
        }
        for dy in 0..height {
            let pos = [x, y + dy, z];
            if self.info(grid, pos).replaceable {
                grid.set(pos, self.trunk);
                trunks.push(pos);
            }
        }
        let mut leaves = vec![];
        for dy in (-self.layers..=0).rev() {
            let r = (self.radius - 1 - dy / 2).max(0);
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs() == r && dz.abs() == r && (random.next_bounded(2) == 0 || dy == 0) {
                        continue;
                    }
                    let pos = [x + dx, y + height + dy, z + dz];
                    let info = self.info(grid, pos);
                    if !info.persistent && info.replaceable {
                        let wet = grid.state(pos).water;
                        grid.set(pos, self.leaves[usize::from(wet)]);
                        leaves.push(pos);
                    }
                }
            }
        }
        if trunks.is_empty() && leaves.is_empty() {
            return false;
        }
        self.decorate(grid, random, &trunks, &mut leaves);
        true
    }

    fn decorate(&self, grid: &mut Grid, random: &mut Random, trunks: &[Pos], leaves: &mut [Pos]) {
        decorator_order(leaves);
        let mut vines = HashSet::new();
        self.leaf_vines(grid, random, leaves, self.probability, &mut vines);
        self.finish(grid, trunks, leaves, vines);
    }

    fn leaf_vines(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        leaves: &[Pos],
        probability: f32,
        vines: &mut HashSet<Pos>,
    ) {
        for &[x, y, z] in leaves.iter() {
            for (i, [dx, dz]) in [[-1, 0], [1, 0], [0, -1], [0, 1]].into_iter().enumerate() {
                if random.next_float() >= probability {
                    continue;
                }
                for drop in 0..=4 {
                    let point = [x + dx, y - drop, z + dz];
                    if !grid.air(point) {
                        break;
                    }
                    grid.set(point, self.vines[i]);
                    vines.insert(point);
                }
            }
        }
    }

    fn finish(&self, grid: &mut Grid, trunks: &[Pos], leaves: &[Pos], decorations: HashSet<Pos>) {
        let (low, high, visited) = distances(
            &mut LeafGrid { tree: self, grid },
            trunks,
            leaves,
            decorations,
        );
        self.shape_edges(grid, low, high, &visited);
    }

    // A new canopy can cut an older hanging vine. Check both sides of
    // exposed voxel faces in Java's three axis cycles, without recursively
    // notifying the next block down.
    fn shape_edges(&self, grid: &mut Grid, low: Pos, high: Pos, shape: &HashSet<Pos>) {
        let mut ticks = edges::Pending::for_run(grid.generation_floors);
        for [a, b, c] in [[0, 1, 2], [2, 0, 1], [1, 2, 0]] {
            let mut pos = low;
            for i in low[a]..=high[a] {
                pos[a] = i;
                for j in low[b]..=high[b] {
                    pos[b] = j;
                    let mut last = false;
                    for k in low[c]..=high[c] + 1 {
                        pos[c] = k;
                        let full = shape.contains(&pos);
                        if full != last {
                            let mut prev = pos;
                            prev[c] -= 1;
                            if c != 1 {
                                self.check_vine(grid, pos);
                            } else {
                                // A leaf or branch replacing just one half
                                // of a tall plant also removes its other half.
                                if self.info(grid, pos).double_plant_upper == Some(true)
                                    && (self.info(grid, prev).double_plant_upper != Some(false)
                                        || grid.state(prev).block != grid.state(pos).block)
                                {
                                    grid.set(pos, 0);
                                }
                                if self.info(grid, prev).double_plant_upper == Some(false)
                                    && (self.info(grid, pos).double_plant_upper != Some(true)
                                        || grid.state(prev).block != grid.state(pos).block)
                                {
                                    grid.set(prev, 0);
                                }
                            }
                            self.check_vine(grid, prev);
                            let [inside, outside] = if full { [pos, prev] } else { [prev, pos] };
                            if let Some(pending) = &mut ticks {
                                pending.face(self, grid, inside, outside);
                            }
                            self.carpet.update(self, grid, inside);
                            self.carpet.update(self, grid, outside);
                        }
                        last = full;
                    }
                }
            }
        }
    }

    fn check_vine(&self, grid: &mut Grid, [x, y, z]: Pos) {
        let id = |p| {
            grid.index(p)
                .map_or(0, |(chunk, cell)| grid.chunks[chunk].cells.states[cell])
        };
        let current = id([x, y, z]);
        if !self.states[current as usize].vine {
            return;
        }
        let Some(i) = self.vines.iter().position(|&v| v == current) else {
            return;
        };
        let [dx, dz, opposite] = [[1, 0, 4], [-1, 0, 5], [0, 1, 2], [0, -1, 3]][i];
        if id([x, y + 1, z]) != current
            && self.info(grid, [x + dx, y, z + dz]).support & (1 << opposite) == 0
        {
            grid.set([x, y, z], 0);
        }
    }
}

struct LeafGrid<'a, 'g, 'c> {
    tree: &'a Tree,
    grid: &'a mut Grid<'g, 'c>,
}

impl LeafWorld for LeafGrid<'_, '_, '_> {
    fn distance(&self, pos: Pos) -> Option<u8> {
        self.tree.info(self.grid, pos).distance
    }

    fn set_distance(&mut self, pos: Pos, value: u8) {
        if let Some(ids) = &self.tree.info(self.grid, pos).leaf {
            self.grid.set(pos, ids[usize::from(value) - 1]);
        }
    }
}
