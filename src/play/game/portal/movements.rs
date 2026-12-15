//! The connection can accept several moves between region ticks. Keep the
//! path until LivingEntity.aiStep would run the inside-block callbacks.
use crate::chunk::ChunkData;
use crate::play::roster::PlayerGeometry;
use crate::play::world::{View, gateway::PortalBlock};
use crate::region::ChunkPos;
use std::collections::VecDeque;
use std::sync::Arc;

type Point = [f64; 3];

#[derive(Default)]
pub(in crate::play::game) struct Movements {
    steps: VecDeque<(Point, Point)>,
    combined: bool,
}

impl Movements {
    pub(in crate::play::game) fn clear(&mut self) {
        self.steps.clear();
        self.combined = false;
    }

    pub(in crate::play::game) fn record(&mut self, from: Point, to: Point) {
        if from == to {
            return;
        }
        if self.steps.back().is_some_and(|&(_, last)| from != last) {
            self.clear();
        }
        // Entity.addMovementThisTick combines its two oldest entries.
        if self.steps.len() >= 100 {
            let (start, _) = self.steps.pop_front().unwrap();
            self.steps.front_mut().unwrap().0 = start;
            self.combined = true;
        }
        self.steps.push_back((from, to));
    }

    pub(in crate::play::game) fn collect(
        &mut self,
        view: &View,
        current: Point,
        stance: PlayerGeometry,
        cells: &mut Vec<([i32; 3], PortalBlock)>,
    ) {
        if self.steps.back().is_none_or(|&(_, last)| current != last) {
            self.clear();
            // A stationary body uses BlockPos.betweenClosed, X-fastest.
            cells.sort_unstable_by_key(|&([x, y, z], _)| (z, y, x));
            return;
        }
        cells.clear();
        let mut column: Option<Arc<ChunkData>> = None;
        let mut combined = std::mem::take(&mut self.combined);
        for (from, to) in self.steps.drain(..) {
            let visit = |pos @ [x, y, z]: [i32; 3], end| {
                let key = ChunkPos::new(x >> 4, z >> 4);
                if column.as_ref().is_none_or(|chunk| chunk.pos() != key) {
                    column = view.chunk(key);
                }
                let Some(state) = column.as_ref().and_then(|chunk| chunk.block(x, y, z)) else {
                    return;
                };
                let kind = if *state.name() == "minecraft:nether_portal" {
                    PortalBlock::Nether
                } else if end && *state.name() == "minecraft:end_portal" {
                    PortalBlock::End
                } else if *state.name() == "minecraft:end_gateway" {
                    PortalBlock::Gateway
                } else {
                    return;
                };
                if !cells.iter().any(|&(cell, _)| cell == pos) {
                    cells.push((pos, kind));
                }
            };
            if combined {
                crate::portal::visit_segment(from, to, stance.body(to), visit);
                combined = false;
            } else {
                crate::portal::visit_movement(from, to, stance.body(to), visit);
            }
        }
    }
}
