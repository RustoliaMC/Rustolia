//! Scheduled ticks from the exposed faces of a freshly placed tree.
//! The ordinary shape pass supplies the traversal and the two live positions.

use super::{Grid, Pos, Tree};
use crate::terrain::ore::{GeneratedBlockTick, GenerationFloor, SpringTick, liquids::Source};
use std::collections::HashSet;

#[derive(Clone, Copy)]
struct Side<'a> {
    pos: Pos,
    state: u32,
    name: &'a str,
    // The tree's existing state table stores zero for blocks preventing
    // decay, 1..=7 for leaves, and None for unrelated states.
    distance: Option<u8>,
    source: bool,
}

// A leaf can be exposed on multiple faces. Suppress repeated requests in
// this pass without sorting them. ChunkData coalesces across all features
// by position and registry key, including earlier ticks from another tree.
#[derive(Default)]
pub(super) struct Pending {
    blocks: HashSet<(Pos, u32)>,
    fluids: HashSet<(Pos, u32)>,
}

impl Pending {
    pub(super) fn for_run(floors: &[GenerationFloor]) -> Option<Self> {
        (!floors.is_empty()).then(Self::default)
    }

    pub(super) fn face(&mut self, tree: &Tree, grid: &mut Grid<'_, '_>, inside: Pos, outside: Pos) {
        let Some(registry) = grid.registry else {
            return;
        };
        let side = |pos| {
            let state = grid.template_state(pos);
            let index = state as usize;
            Side {
                pos,
                state,
                name: &registry.block_states()[index].name,
                distance: tree.states[index].distance,
                source: grid.decorator.states[index].plant.source != Source::Empty,
            }
        };
        let pair = [side(inside), side(outside)];
        self.enqueue(pair, &mut grid.block_ticks, &mut grid.fluid_ticks);
    }

    fn enqueue(
        &mut self,
        [inside, outside]: [Side<'_>; 2],
        blocks: &mut Vec<GeneratedBlockTick>,
        fluids: &mut Vec<SpringTick>,
    ) {
        // StructureTemplate.updateShapeAtEdge calls the occupied voxel
        // first, then the adjacent block. These callbacks do not replace
        // either state. ProtoChunkTicks records generation delays as zero.
        for (here, other) in [(inside, outside), (outside, inside)] {
            let (block, fluid) = match here.distance {
                Some(distance @ 1..=7) => {
                    // Only an already distance-one leaf facing a decay
                    // preventer can omit the block tick. Water is independent.
                    (distance != 1 || other.distance != Some(0), here.source)
                }
                _ => match here.name {
                    "minecraft:sand" | "minecraft:red_sand" | "minecraft:gravel" => (true, false),
                    "minecraft:mangrove_roots" => (false, here.source),
                    "minecraft:water" | "minecraft:lava" => {
                        let bubble = here.name == "minecraft:water"
                            && here.source
                            && other.pos[1] < here.pos[1]
                            && matches!(
                                other.name,
                                "minecraft:magma_block" | "minecraft:soul_sand"
                            );
                        (bubble, here.source || other.source)
                    }
                    _ => continue,
                },
            };
            if fluid && self.fluids.insert((here.pos, here.state)) {
                // Retain this state's fluid ID, including a flowing liquid
                // beside a source or the water held by a wet leaf.
                fluids.push(SpringTick::immediate(here.pos, here.state));
            }
            if block && self.blocks.insert((here.pos, here.state)) {
                blocks.push(GeneratedBlockTick {
                    pos: here.pos,
                    id: here.name.to_owned(),
                    delay: 0,
                    priority: 0,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const LEAF: Side<'static> = Side {
        pos: [-1, 65, 0],
        state: 1,
        name: "minecraft:spruce_leaves",
        distance: Some(1),
        source: false,
    };
    const LOG: Side<'static> = Side {
        pos: [0, 65, 0],
        state: 2,
        name: "minecraft:spruce_log",
        distance: Some(0),
        source: false,
    };

    #[test]
    fn only_bound_generation_runs_tree_ticks() {
        assert!(Pending::for_run(&[]).is_none());
        let maps = vec![Arc::new(crate::terrain::GenerationHeights::flat(63)); 25];
        assert!(Pending::for_run(&maps).is_some());
    }

    #[test]
    fn a_wet_leaf_can_request_water_before_its_first_block_tick() {
        let wet = Side {
            source: true,
            ..LEAF
        };
        let mut ticks = Pending::default();
        let (mut blocks, mut fluids) = (Vec::new(), Vec::new());
        ticks.enqueue([wet, LOG], &mut blocks, &mut fluids);
        assert!(blocks.is_empty());
        assert_eq!(fluids, [SpringTick::immediate(wet.pos, wet.state)]);
        let other = Side {
            pos: [-1, 65, 1],
            state: 3,
            name: "minecraft:azalea_leaves",
            distance: Some(2),
            ..LEAF
        };
        // The outside leaf also receives the reversed face callback.
        ticks.enqueue([other, wet], &mut blocks, &mut fluids);
        ticks.enqueue([wet, other], &mut blocks, &mut fluids);
        assert_eq!(fluids.len(), 1);
        assert_eq!(blocks.len(), 2);
        for (tick, expected) in blocks.iter().zip([other, wet]) {
            assert_eq!(tick.pos, expected.pos);
            assert_eq!(tick.id, expected.name);
            assert_eq!((tick.delay, tick.priority), (0, 0));
        }
    }

    #[test]
    fn a_more_distant_leaf_still_ticks_next_to_a_log() {
        let far = Side {
            distance: Some(3),
            ..LEAF
        };
        let mut ticks = Pending::default();
        let (mut blocks, mut fluids) = (Vec::new(), Vec::new());
        ticks.enqueue([LOG, far], &mut blocks, &mut fluids);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].pos, far.pos);
        assert!(fluids.is_empty());
    }

    #[test]
    fn wet_root_requests_coalesce_on_either_side_of_a_face() {
        let mut pending = Pending::default();
        let mut blocks = Vec::new();
        let mut fluids = Vec::new();
        let root = Side {
            name: "minecraft:mangrove_roots",
            distance: None,
            ..LEAF
        };
        pending.enqueue([root, LOG], &mut blocks, &mut fluids);
        assert!(fluids.is_empty());
        let wet = Side {
            source: true,
            ..root
        };
        pending.enqueue([LOG, wet], &mut blocks, &mut fluids);
        pending.enqueue([wet, LOG], &mut blocks, &mut fluids);
        assert!(blocks.is_empty());
        assert_eq!(fluids, [SpringTick::immediate(wet.pos, wet.state)]);
    }

    #[test]
    fn water_over_bubble_support_uses_both_proto_queues() {
        let water = Side {
            name: "minecraft:water",
            distance: None,
            source: true,
            ..LEAF
        };
        for name in ["minecraft:magma_block", "minecraft:soul_sand"] {
            let side = Side {
                name,
                distance: None,
                ..LOG
            };
            let below = Side {
                pos: [-1, 64, 0],
                ..side
            };
            let mut pending = Pending::default();
            let mut blocks = Vec::new();
            let mut fluids = Vec::new();
            pending.enqueue([side, water], &mut blocks, &mut fluids);
            assert!(blocks.is_empty());
            pending.enqueue([water, below], &mut blocks, &mut fluids);
            assert_eq!(fluids, [SpringTick::immediate(water.pos, water.state)]);
            assert_eq!(blocks.len(), 1);
            assert_eq!(blocks[0].id, water.name);
            assert_eq!(blocks[0].pos, water.pos);
            assert_eq!(blocks[0].delay, 0);
        }
    }

    #[test]
    fn fringe_sand_and_source_water_are_independent() {
        let sand = Side {
            name: "minecraft:sand",
            distance: None,
            ..LOG
        };
        let water = Side {
            name: "minecraft:water",
            distance: None,
            ..LEAF
        };
        let mut ticks = Pending::default();
        let (mut blocks, mut fluids) = (Vec::new(), Vec::new());
        ticks.enqueue([sand, water], &mut blocks, &mut fluids);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].id, sand.name);
        assert_eq!(blocks[0].delay, 0);
        assert!(fluids.is_empty());
        let source = Side {
            name: "minecraft:water",
            source: true,
            state: 4,
            ..sand
        };
        ticks.enqueue([source, water], &mut blocks, &mut fluids);
        assert_eq!(
            fluids,
            [
                SpringTick::immediate(source.pos, source.state),
                SpringTick::immediate(water.pos, water.state),
            ]
        );
    }
}
