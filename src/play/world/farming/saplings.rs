//! TreeGrower on writable, owner-local chunks. Capture all writes before
//! publishing so clearance failure or a missing neighbor leaves the
//! original sapling intact, even when the crown crosses a chunk corner.
use super::*;
use crate::random::RandomSource;
use crate::terrain::trees::{self, Foliage, LeafWorld, TreeWorld};
use std::cell::Cell;

mod azalea;
mod bees;
pub(super) use azalea::fertilize_azalea;
#[cfg(test)]
mod comparison;
mod edges;
mod fungus;
pub(super) use fungus::fertilize_fungus;
mod growth;
mod jungle;
pub(super) mod mangrove;
mod podzol;
mod poplar;
mod rules;

#[cfg(test)]
pub(super) use growth::advance;
pub(super) use growth::{bonemeal, random_tick};
pub(in crate::play::world) use rules::Rules;

const OAK: &str = "minecraft:oak_sapling";
const BIRCH: &str = "minecraft:birch_sapling";
const SPRUCE: &str = "minecraft:spruce_sapling";
const JUNGLE: &str = "minecraft:jungle_sapling";
const ACACIA: &str = "minecraft:acacia_sapling";
const DARK_OAK: &str = "minecraft:dark_oak_sapling";
const PALE_OAK: &str = "minecraft:pale_oak_sapling";
const POPLAR: &str = "minecraft:poplar_sapling";
const CHERRY: &str = "minecraft:cherry_sapling";

pub(super) fn is_sapling(name: &str) -> bool {
    matches!(
        name,
        OAK | BIRCH | SPRUCE | JUNGLE | ACACIA | DARK_OAK | PALE_OAK | CHERRY | POPLAR
    )
}

pub(super) fn ticks(state: &BlockState) -> bool {
    *state.name() == mangrove::ID
        || state
            .name()
            .as_utf16()
            .ends_with(&b"_sapling".map(u16::from))
            && is_sapling(&state.name().to_string_lossy())
}

fn has_flowers(patch: &Patch<'_>, [x, y, z]: Pos) -> Option<bool> {
    let mut complete = true;
    for dz in -2..=2 {
        for dy in -1..=1 {
            for dx in -2..=2 {
                let p = [x + dx, y + dy, z + dz];
                if !patch.sim.dimension.build_range().contains(&p[1]) {
                    continue;
                }
                let Some(state) = patch
                    .terrain
                    .get(&cell(p))
                    .and_then(|c| c.block(p[0], p[1], p[2]))
                else {
                    complete = false;
                    continue;
                };
                if patch.sim.trees.info(patch.registry, state)?.flower {
                    return Some(true);
                }
            }
        }
    }
    complete.then_some(false)
}

// As with CraftBukkit capturedBlockStates, updates retain the position
// of the first write and the block state of the last one.
struct Capture<'a, 'sim> {
    patch: &'a Patch<'sim>,
    reject_vines: bool,
    unavailable: Cell<bool>,
    indices: HashMap<Pos, usize>,
    changes: Vec<(Pos, BlockState)>,
    logs: [BlockState; 3],
    leaves: [BlockState; 2],
}

impl<'a, 'sim> Capture<'a, 'sim> {
    fn new(patch: &'a Patch<'sim>, species: &str, reject_vines: bool) -> Self {
        Self::with_palette(
            patch,
            reject_vines,
            ["x", "y", "z"].map(|axis| {
                BlockState::new(format!("minecraft:{species}_log")).with_property("axis", axis)
            }),
            ["false", "true"].map(|wet| {
                BlockState::new(format!("minecraft:{species}_leaves"))
                    .with_property("distance", "7")
                    .with_property("persistent", "false")
                    .with_property("waterlogged", wet)
            }),
        )
    }

    fn with_palette(
        patch: &'a Patch<'sim>,
        reject_vines: bool,
        logs: [BlockState; 3],
        leaves: [BlockState; 2],
    ) -> Self {
        Self {
            patch,
            reject_vines,
            unavailable: Cell::new(false),
            indices: HashMap::new(),
            changes: Vec::new(),
            logs,
            leaves,
        }
    }

    fn block(&self, pos @ [x, y, z]: Pos) -> Option<&BlockState> {
        if let Some(&index) = self.indices.get(&pos) {
            return Some(&self.changes[index].1);
        }
        let state = self
            .patch
            .terrain
            .get(&cell(pos))
            .and_then(|c| c.block(x, y, z));
        if state.is_none() && self.patch.sim.dimension.build_range().contains(&y) {
            self.unavailable.set(true);
        }
        state
    }

    fn info(&self, pos: Pos) -> Option<&rules::Info> {
        self.patch
            .sim
            .trees
            .info(self.patch.registry, self.block(pos)?)
    }

    fn set(&mut self, pos: Pos, state: BlockState) {
        if !self.patch.sim.dimension.build_range().contains(&pos[1]) {
            self.unavailable.set(true);
            return;
        }
        // Level.setBlock checks the current captured state before recording
        // a write. Paper's allowPermanentBlockBreakExploits defaults to false.
        let Some(current) = self.block(pos) else {
            return;
        };
        let id = current.name();
        if [
            "minecraft:barrier",
            "minecraft:bedrock",
            "minecraft:end_portal_frame",
            "minecraft:end_portal",
            "minecraft:end_gateway",
            "minecraft:command_block",
            "minecraft:repeating_command_block",
            "minecraft:chain_command_block",
            "minecraft:structure_block",
            "minecraft:jigsaw",
        ]
        .into_iter()
        .any(|name| id.as_utf16().len() == name.len() && *id == name)
        {
            return;
        }
        match self.indices.entry(pos) {
            std::collections::hash_map::Entry::Occupied(slot) => {
                self.changes[*slot.get()].1 = state
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(self.changes.len());
                self.changes.push((pos, state));
            }
        }
    }

    fn writable(&self) -> bool {
        !self.unavailable.get()
            && self.changes.iter().all(|&(p, _)| {
                !self.patch.writing.contains(&cell(p))
                    && self
                        .patch
                        .block(p)
                        .and_then(|state| self.patch.registry.chunk_metadata(&state))
                        .is_some_and(|meta| !meta.has_block_entity)
            })
    }
}

impl TreeWorld for Capture<'_, '_> {
    fn min_y(&self) -> i32 {
        self.patch.sim.dimension.build_range().start
    }
    fn max_y(&self) -> i32 {
        self.patch.sim.dimension.build_range().end
    }
    fn clear(&self, pos: Pos) -> bool {
        // The clearance row above a tree can reach the build ceiling.
        if pos[1] >= self.max_y() {
            return true;
        }
        self.info(pos).is_some_and(|info| {
            (info.replaceable || info.log)
                && !(self.reject_vines
                    && self
                        .block(pos)
                        .is_some_and(|b| *b.name() == "minecraft:vine"))
        })
    }
    fn replaceable(&self, pos: Pos) -> bool {
        self.info(pos).is_some_and(|info| info.replaceable)
    }
    fn soil(&mut self, pos: Pos) -> bool {
        if self.info(pos).is_none_or(|info| info.keep_soil) {
            return false;
        }
        // TreeFeature adds this position to the trunk set even when
        // Level.setBlock subsequently declines the dirt replacement.
        self.set(pos, BlockState::new("minecraft:dirt"));
        true
    }
    fn log(&mut self, pos: Pos, axis: usize) {
        self.set(pos, self.logs[axis].clone());
    }
    fn leaf(&mut self, pos: Pos) -> bool {
        let Some(info) = self.info(pos).filter(|m| m.replaceable && !m.persistent) else {
            return false;
        };
        self.set(pos, self.leaves[usize::from(info.water)].clone());
        true
    }
}

impl trees::dark_oak::World for Capture<'_, '_> {
    fn air_or_leaves(&self, pos: Pos) -> bool {
        self.info(pos).is_some_and(|info| info.air || info.leaves)
    }
}

impl LeafWorld for Capture<'_, '_> {
    fn distance(&self, pos: Pos) -> Option<u8> {
        self.info(pos)?.distance
    }
    fn set_distance(&mut self, pos: Pos, value: u8) {
        if matches!(self.distance(pos), Some(1..=7))
            && let Some(state) = self.block(pos)
        {
            self.set(pos, leaves::with_distance(state, value));
        }
    }
}

impl WorldAccess {
    /// Publish a Bukkit tree capture only if each selected block still
    /// matches the terrain used by the capture and belongs to this owner.
    pub fn plugin_place_tree(
        &self,
        pos: Pos,
        edits: &[(Pos, u32, u32)],
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};
        let pose = crate::auxiliary::EntityPose { pos: pos.map(f64::from), ..Default::default() };
        let store = self.plugin_spawn_store(pose)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let ground = self.ground.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let ground = ground.get().ok_or(Unavailable)?;
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        let mut patch = Patch::new(sim, &chunks, ground);
        for &(pos, expected, next) in edits {
            let key = cell(pos);
            if !self.live.owns_full_columns(std::iter::once(key)) {
                return Err(WrongOwner);
            }
            Self::validate_plugin_spawn_column(&chunks, key)?;
            let old = patch.block(pos).ok_or(Unavailable)?;
            if patch.registry.block_id(&old) != Some(expected) {
                return Ok(false);
            }
            let state = patch.registry.block_state(next).ok_or(Unavailable)?;
            let new = state.pairs().fold(BlockState::new(state.name.as_str()), |block, (key, value)| {
                block.with_property(key, value)
            });
            patch.set(pos, new).map_err(|_| Unavailable)?;
        }
        let batch = patch.finish(&chunks).map_err(|_| Unavailable)?;
        let flow = self.liquid.upgrade();
        let circuit = self.circuit.upgrade();
        batch.publish(sim, &mut chunks, ground, flow.as_ref().and_then(|v| v.get()),
            circuit.as_ref().and_then(|v| v.get())).map_err(|_| Unavailable)?;
        Ok(true)
    }

    pub(crate) fn plugin_generate_tree(
        &self,
        pos: Pos,
        feature: &str,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;
        const FEATURES: &[&str] = &[
            "minecraft:oak", "minecraft:fancy_oak", "minecraft:birch", "minecraft:spruce",
            "minecraft:jungle_tree_no_vine", "minecraft:acacia", "minecraft:cherry",
            "minecraft:red_poplar", "minecraft:orange_poplar", "minecraft:yellow_poplar",
            "minecraft:mega_spruce", "minecraft:mega_pine", "minecraft:mega_jungle_tree",
            "minecraft:dark_oak", "minecraft:pale_oak_bonemeal",
        ];
        let Some(feature) = FEATURES.iter().copied().find(|&name| name == feature) else {
            return Ok(false);
        };
        let pose = crate::auxiliary::EntityPose { pos: pos.map(f64::from), ..Default::default() };
        let store = self.plugin_spawn_store(pose)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let ground = self.ground.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let ground = ground.get().ok_or(Unavailable)?;
        let mut patch = {
            let chunks = store.try_lock().map_err(|_| Unavailable)?;
            Self::validate_plugin_spawn_column(&chunks, cell(pos))?;
            Patch::new(sim, &chunks, ground)
        };
        // Growth events may re-enter block editing. Never publish a stale
        // capture or write a neighboring column owned by another region.
        let before = patch.terrain.clone();
        if !precipitation::with_level_random(|rng| place(&mut patch, pos, pos, feature, rng))
            .map_err(|_| Unavailable)?
        {
            return Ok(false);
        }
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        let batch = patch.finish(&chunks).map_err(|_| Unavailable)?;
        for key in batch.updated.keys() {
            Self::validate_plugin_spawn_column(&chunks, *key)?;
            if !self.live.owns(*key)
                || !before.get(key).is_some_and(|old| Arc::ptr_eq(old, &chunks[key].chunk.read().unwrap()))
            {
                return Ok(false);
            }
        }
        let flow = self.liquid.upgrade();
        let circuit = self.circuit.upgrade();
        batch.publish(sim, &mut chunks, ground, flow.as_ref().and_then(|v| v.get()),
            circuit.as_ref().and_then(|v| v.get())).map_err(|_| Unavailable)?;
        Ok(true)
    }
}

fn place(
    patch: &mut Patch<'_>,
    pos: Pos,
    trigger: Pos,
    feature: &'static str,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    // Single saplings use the standing tree profiles. The 2x2 features
    // have dedicated trunk placers and share the four-state capture.
    let (species, shape) = match feature.strip_suffix("_bees_005").unwrap_or(feature) {
        "minecraft:oak" => ("oak", Some(([4, 2, 0], Foliage::Blob))),
        "minecraft:fancy_oak" => ("oak", Some(([3, 11, 0], Foliage::Fancy))),
        "minecraft:birch" => ("birch", Some(([5, 2, 0], Foliage::Blob))),
        "minecraft:spruce" => ("spruce", Some(([5, 2, 1], Foliage::Spruce))),
        "minecraft:jungle_tree_no_vine" => ("jungle", Some(([4, 8, 0], Foliage::Blob))),
        "minecraft:acacia" => ("acacia", Some(([5, 2, 2], Foliage::Acacia))),
        "minecraft:cherry" => ("cherry", Some(([7, 1, 0], Foliage::Cherry))),
        "minecraft:red_poplar" | "minecraft:orange_poplar" | "minecraft:yellow_poplar" => {
            ("poplar", None)
        }
        "minecraft:mega_spruce" | "minecraft:mega_pine" => ("spruce", None),
        "minecraft:mega_jungle_tree" => ("jungle", None),
        "minecraft:dark_oak" => ("dark_oak", None),
        "minecraft:pale_oak_bonemeal" => ("pale_oak", None),
        _ => return Ok(false),
    };
    let square = shape.is_none() && species != "poplar";
    let giant_conifer = square && species == "spruce";
    let mega_jungle = square && species == "jungle";
    let mut tree = Capture::new(patch, species, giant_conifer || mega_jungle);
    // Only the capture sees the four saplings disappear. If the feature
    // fails, each original stage remains unchanged in the world.
    tree.set(pos, BlockState::new("minecraft:air"));
    let generated = if species == "poplar" {
        tree.leaves = ["false", "true"].map(|wet| {
            BlockState::new(format!("{feature}_leaves"))
                .with_property("distance", "7")
                .with_property("persistent", "false")
                .with_property("waterlogged", wet)
        });
        trees::poplar::grow(&mut tree, random, pos)
    } else if let Some((height, foliage)) = shape {
        trees::grow(&mut tree, random, pos, height, foliage)
    } else {
        for [dx, dz] in [[1, 0], [0, 1], [1, 1]] {
            tree.set(
                [pos[0] + dx, pos[1], pos[2] + dz],
                BlockState::new("minecraft:air"),
            );
        }
        if giant_conifer {
            trees::giant::grow(&mut tree, random, pos, feature == "minecraft:mega_pine")
        } else if mega_jungle {
            trees::jungle::grow(&mut tree, random, pos)
        } else {
            trees::dark_oak::grow(&mut tree, random, pos)
        }
    };
    let Some((trunks, leaves)) = generated else {
        // TreeGrower.resetSaplings writes back into the existing capture.
        // UPDATE_NONE still notifies shapes at the original sapling layer,
        // even with no listener and no actual change to a block.
        if tree.writable() {
            let mut changes = tree.changes;
            for (at, state) in changes.iter_mut().take(if square { 4 } else { 1 }) {
                *state = patch
                    .block(*at)
                    .ok_or_else(|| invalid("missing captured sapling"))?;
            }
            patch.grow_tree(trigger, feature, changes, true)?;
        }
        return Ok(false);
    };
    let mut decorations = HashSet::new();
    if giant_conifer {
        podzol::decorate(&mut tree, &trunks, random, &mut decorations);
    } else if mega_jungle {
        jungle::decorate(&mut tree, &trunks, &leaves, random, &mut decorations, 0.25);
    } else if species == "poplar" {
        poplar::decorate(&mut tree, &trunks, random, &mut decorations);
    } else if feature.ends_with("_bees_005")
        && let Some(at) = bees::choose(
            &trunks,
            &leaves,
            |p| tree.block(p).is_some_and(|s| patch.registry.is_air(s)),
            random,
        )
    {
        tree.set(
            at,
            BlockState::new("minecraft:bee_nest")
                .with_property("facing", "south")
                .with_property("honey_level", "0"),
        );
        decorations.insert(at);
    }
    let (low, high, visited) = trees::distances(&mut tree, &trunks, &leaves, decorations);
    edges::repair(&mut tree, low, high, &visited);
    if !tree.writable() {
        return Ok(false);
    }
    let changes = tree.changes;
    patch.grow_tree(trigger, feature, changes, false)
}

pub(super) fn populate(patch: &mut Patch<'_>) -> io::Result<()> {
    // Capture records only the nest state. Populate at commit with the
    // worker's stream, separate from the random tick that selected a tree.
    for pos in patch.batch.nests.drain(..) {
        let nest = precipitation::with_level_random(|rng| Ok(bees::populate(pos, rng)))?;
        let chunk = patch
            .terrain
            .get_mut(&cell(pos))
            .ok_or_else(|| invalid("missing nest chunk"))?;
        Arc::make_mut(chunk).install_nest(nest)?;
    }
    Ok(())
}
