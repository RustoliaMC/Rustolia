//! TreeFeature uses block tags for clearance and soil, then checks the
//! actual target state for persistent foliage and source water.
use crate::chunk::BlockState;
use crate::chunk_wire::ChunkIds;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

#[derive(Clone, Copy, Default)]
pub(super) struct Info {
    pub(super) air: bool,
    pub(super) leaves: bool,
    pub(super) replaceable: bool,
    pub(super) log: bool,
    pub(super) mangrove_log: bool,
    pub(super) mangrove_root: bool,
    pub(super) keep_soil: bool,
    pub(super) podzol: bool,
    pub(super) water: bool,
    pub(super) persistent: bool,
    pub(super) distance: Option<u8>,
    pub(super) flower: bool,
}

pub(in crate::play::world) struct Rules {
    states: Vec<Info>,
}

impl Rules {
    pub(in crate::play::world) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        const BLOCK: &str = "minecraft:block";
        const REPLACEABLE: &str = "minecraft:replaceable_by_trees";
        const MANGROVE_LOGS: &str = "minecraft:mangrove_logs_can_grow_through";
        const MANGROVE_ROOTS: &str = "minecraft:mangrove_roots_can_grow_through";
        const LOGS: &str = "minecraft:logs";
        const SOIL: &str = "minecraft:cannot_replace_below_tree_trunk";
        const PODZOL: &str = "minecraft:beneath_tree_podzol_replaceable";
        const PREVENTS_DECAY: &str = "minecraft:prevents_nearby_leaf_decay";
        const LEAVES: &str = "minecraft:leaves";
        const FLOWERS: &str = "minecraft:flowers";
        let tags = registry.selected_tag_ids(|table, key| {
            table == BLOCK
                && matches!(
                    key,
                    REPLACEABLE
                        | LOGS
                        | SOIL
                        | PODZOL
                        | PREVENTS_DECAY
                        | LEAVES
                        | FLOWERS
                        | MANGROVE_LOGS
                        | MANGROVE_ROOTS
                )
        })?;
        let members = |key: &'static str| {
            tags.get(&(BLOCK, key))
                .ok_or_else(|| invalid("missing sapling block tag"))
        };
        let blocks = registry
            .entries(BLOCK)
            .ok_or_else(|| invalid("missing block registry"))?;
        let mut flags = vec![Info::default(); blocks.len()];
        for &id in members(REPLACEABLE)? {
            flags[id as usize].replaceable = true;
        }
        for &id in members(MANGROVE_LOGS)? {
            flags[id as usize].mangrove_log = true;
        }
        for &id in members(MANGROVE_ROOTS)? {
            flags[id as usize].mangrove_root = true;
        }
        for &id in members(LOGS)? {
            flags[id as usize].log = true;
        }
        for &id in members(SOIL)? {
            flags[id as usize].keep_soil = true;
        }
        for &id in members(PODZOL)? {
            flags[id as usize].podzol = true;
        }
        for &id in members(PREVENTS_DECAY)? {
            flags[id as usize].distance = Some(0);
        }
        for &id in members(FLOWERS)? {
            flags[id as usize].flower = true;
        }

        for &id in members(LEAVES)? {
            flags[id as usize].leaves = true;
        }
        let mut states = Vec::with_capacity(registry.block_states().len());
        for (id, state) in registry.block_states().iter().enumerate() {
            let block = registry
                .id(BLOCK, &state.name)
                .ok_or_else(|| invalid("unknown sapling target"))?;
            let meta = registry
                .block_metadata(id as u32)
                .ok_or_else(|| invalid("missing sapling target metadata"))?;
            let mut info = flags[block as usize];
            info.air = meta.is_air;
            info.replaceable |= meta.is_air;
            for (property, value) in state.pairs() {
                match property {
                    "persistent" => info.persistent = value == "true",
                    // LeavesBlock.getOptionalDistanceAt gives logs precedence.
                    // Scaffolding has a separate property also named distance.
                    "distance" if info.distance.is_none() && info.leaves => {
                        info.distance = Some(
                            value
                                .parse::<u8>()
                                .ok()
                                .filter(|d| (1..=7).contains(d))
                                .ok_or_else(|| invalid("invalid leaf distance"))?,
                        );
                    }
                    _ => {}
                }
            }
            // Fluids.WATER is the source type, including waterlogged blocks.
            info.water = registry
                .fluid_state(meta.fluid_state)
                .is_some_and(|fluid| fluid.name == "minecraft:water");
            states.push(info);
        }
        Ok(Self { states })
    }

    pub(super) fn info(&self, registry: &RegistrySnapshot, state: &BlockState) -> Option<&Info> {
        self.states.get(registry.block_id(state)? as usize)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn tree_soil_keeps_permanent_blocks_without_aborting_the_trunk() -> io::Result<()> {
    use super::{Capture, Foliage, crops, trees};
    use crate::random::LegacyRandomSource;

    crops::with_owner(Default::default(), |patch| {
        let root = [40, 64, 40];
        let soil = [40, 63, 40];
        for name in [
            "minecraft:bedrock",
            "minecraft:barrier",
            "minecraft:end_portal_frame",
            "minecraft:stone",
        ] {
            patch.set(soil, BlockState::new(name))?;
            let mut tree = Capture::new(patch, "oak", false);
            let (trunks, _) = trees::grow(
                &mut tree,
                &mut LegacyRandomSource::new(0),
                root,
                [4, 2, 0],
                Foliage::Blob,
            )
            .unwrap();
            assert!(tree.writable() && trunks.contains(&soil));
            assert!(*tree.block(root).unwrap().name() == "minecraft:oak_log");
            let replaced = name == "minecraft:stone";
            assert_eq!(tree.indices.contains_key(&soil), replaced);
            let expected = if replaced { "minecraft:dirt" } else { name };
            assert!(*tree.block(soil).unwrap().name() == expected);
        }
        let mut tree = Capture::new(patch, "oak", false);
        tree.set([40, 320, 40], BlockState::new("minecraft:oak_log"));
        assert!(!tree.writable() && tree.changes.is_empty());
        Ok(())
    })
}
