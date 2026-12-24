//! Rail connection graph and neighbor updates.

pub use crate::block_state::enums::RailShape;
use crate::block_state::property::EnumValue;

use super::{
    BlockPos, Direction, HORIZONTAL, relative,
    transform::{Mirror, Rotation},
};
use Direction::{East, North, South, West};
use RailShape::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailKind {
    Normal,
    Powered,
    Detector,
    Activator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailBlockState {
    pub kind: RailKind,
    pub shape: RailShape,
    pub powered: bool,
    pub waterlogged: bool,
}

impl RailBlockState {
    pub const fn is_straight(self) -> bool {
        !matches!(self.kind, RailKind::Normal)
    }
}

/// Writes may synchronously trigger updates and replace either rail.
pub trait RailWorld {
    fn rail_at(&self, pos: BlockPos) -> Option<RailBlockState>;
    fn set_rail_and_update(&mut self, pos: BlockPos, state: RailBlockState);
}

#[derive(Clone, Debug)]
pub struct RailState {
    pos: BlockPos,
    state: RailBlockState,
    connections: Vec<BlockPos>,
}

fn endpoints(shape: RailShape) -> [(Direction, bool); 2] {
    match shape {
        NorthSouth => [(North, false), (South, false)],
        EastWest => [(West, false), (East, false)],
        AscendingEast => [(West, false), (East, true)],
        AscendingWest => [(West, true), (East, false)],
        AscendingNorth => [(North, true), (South, false)],
        AscendingSouth => [(North, false), (South, true)],
        SouthEast => [(East, false), (South, false)],
        SouthWest => [(West, false), (South, false)],
        NorthWest => [(West, false), (North, false)],
        NorthEast => [(East, false), (North, false)],
    }
}

/// Transform both ends without losing which end is raised on a slope.
pub(crate) fn transform_shape(shape: RailShape, mirror: Mirror, rotation: Rotation) -> RailShape {
    let [first, second] = endpoints(shape)
        .map(|(direction, raised)| (rotation.rotate(mirror.mirror(direction)), raised));
    RailShape::ALL
        .iter()
        .copied()
        .find(|&shape| {
            let ends = endpoints(shape);
            ends == [first, second] || ends == [second, first]
        })
        .expect("every transformed rail shape has two matching endpoints")
}

fn nearby(world: &impl RailWorld, pos: BlockPos) -> Option<RailState> {
    [
        Some(pos),
        relative(pos, Direction::Up),
        relative(pos, Direction::Down),
    ]
    .into_iter()
    .flatten()
    .find_map(|at| world.rail_at(at).map(|state| RailState::new(at, state)))
}

fn slope(world: &impl RailWorld, pos: BlockPos, shape: RailShape) -> RailShape {
    let above = |side| {
        relative(pos, side)
            .and_then(|at| relative(at, Direction::Up))
            .is_some_and(|at| world.rail_at(at).is_some())
    };
    match shape {
        NorthSouth if above(South) => AscendingSouth,
        NorthSouth if above(North) => AscendingNorth,
        EastWest if above(West) => AscendingWest,
        EastWest if above(East) => AscendingEast,
        _ => shape,
    }
}

fn curve([n, e, s, w]: [bool; 4]) -> Option<RailShape> {
    match (n, e, s, w) {
        (false, true, true, false) => Some(SouthEast),
        (false, false, true, true) => Some(SouthWest),
        (true, false, false, true) => Some(NorthWest),
        (true, true, false, false) => Some(NorthEast),
        _ => None,
    }
}

impl RailState {
    pub fn new(pos: BlockPos, state: RailBlockState) -> Self {
        let mut rail = Self {
            pos,
            state,
            connections: Vec::with_capacity(2),
        };
        rail.update_connections(state.shape);
        rail
    }

    pub const fn position(&self) -> BlockPos {
        self.pos
    }
    pub fn connections(&self) -> &[BlockPos] {
        &self.connections
    }
    pub fn get_state(&self, world: &impl RailWorld) -> Option<RailBlockState> {
        world.rail_at(self.pos)
    }
    pub fn is_valid(&self, world: &impl RailWorld) -> bool {
        self.get_state(world)
            .is_some_and(|live| live.kind == self.state.kind)
    }

    fn update_connections(&mut self, shape: RailShape) {
        self.connections.clear();
        self.connections
            .extend(endpoints(shape).into_iter().filter_map(|(side, raised)| {
                let adjacent = relative(self.pos, side)?;
                if raised {
                    relative(adjacent, Direction::Up)
                } else {
                    Some(adjacent)
                }
            }));
    }

    pub fn has_connection(&self, [x, _, z]: BlockPos) -> bool {
        self.connections.iter().any(|at| at[0] == x && at[2] == z)
    }

    pub fn remove_soft_connections(&mut self, world: &impl RailWorld) {
        self.connections.retain_mut(|connection| {
            let Some(rail) =
                nearby(world, *connection).filter(|rail| rail.has_connection(self.pos))
            else {
                return false;
            };
            *connection = rail.pos;
            true
        });
    }

    pub fn count_potential_connections(&self, world: &impl RailWorld) -> usize {
        HORIZONTAL
            .into_iter()
            .filter(|side| {
                relative(self.pos, *side)
                    .and_then(|at| nearby(world, at))
                    .is_some()
            })
            .count()
    }

    pub fn can_connect_to(&self, rail: &Self) -> bool {
        self.has_connection(rail.pos) || self.connections.len() != 2
    }

    pub fn connect_to(&mut self, world: &mut impl RailWorld, rail: &Self) {
        if !self.is_valid(world) || !rail.is_valid(world) {
            return;
        }
        self.connections.push(rail.pos);
        let links = HORIZONTAL
            .map(|side| relative(self.pos, side).is_some_and(|at| self.has_connection(at)));
        let [n, e, s, w] = links;
        let axis = if e || w { EastWest } else { NorthSouth };
        let shape = if self.state.is_straight() {
            axis
        } else {
            curve(links).unwrap_or(axis)
        };
        self.state.shape = if n || e || s || w {
            slope(world, self.pos, shape)
        } else {
            shape
        };
        world.set_rail_and_update(self.pos, self.state);
    }

    pub fn place(
        &mut self,
        world: &mut impl RailWorld,
        powered: bool,
        force_update: bool,
        default_shape: RailShape,
    ) -> &mut Self {
        let links = HORIZONTAL.map(|side| {
            let Some(mut rail) = relative(self.pos, side).and_then(|at| nearby(world, at)) else {
                return false;
            };
            rail.remove_soft_connections(world);
            rail.can_connect_to(self)
        });
        let [n, e, s, w] = links;
        let straight = self.state.is_straight();
        let shape = match (n || s, e || w) {
            (true, false) => Some(NorthSouth),
            (false, true) => Some(EastWest),
            (true, true) if straight => Some(default_shape),
            (true, true) => curve(links).or_else(|| {
                let curves = [
                    (s && e, SouthEast),
                    (s && w, SouthWest),
                    (n && e, NorthEast),
                    (n && w, NorthWest),
                ];
                let preferred = if powered {
                    curves.into_iter().rev().find(|(fits, _)| *fits)
                } else {
                    curves.into_iter().find(|(fits, _)| *fits)
                };
                Some(preferred.map_or(default_shape, |(_, shape)| shape))
            }),
            (false, false) => None,
        };
        self.state.shape = shape.map_or(default_shape, |shape| slope(world, self.pos, shape));
        self.update_connections(self.state.shape);
        if force_update || self.get_state(world) != Some(self.state) {
            world.set_rail_and_update(self.pos, self.state);
            if !self.is_valid(world) {
                return self;
            }
            for &connection in &self.connections {
                let Some(mut rail) = nearby(world, connection).filter(|rail| rail.is_valid(world))
                else {
                    continue;
                };
                rail.remove_soft_connections(world);
                if rail.can_connect_to(self) {
                    rail.connect_to(world, self);
                }
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct World {
        rails: HashMap<BlockPos, RailBlockState>,
        writes: Vec<BlockPos>,
        removed_on_update: Option<BlockPos>,
    }

    impl RailWorld for World {
        fn rail_at(&self, pos: BlockPos) -> Option<RailBlockState> {
            self.rails.get(&pos).copied()
        }
        fn set_rail_and_update(&mut self, pos: BlockPos, state: RailBlockState) {
            self.writes.push(pos);
            if self.removed_on_update == Some(pos) {
                self.rails.remove(&pos);
            } else {
                self.rails.insert(pos, state);
            }
        }
    }

    fn normal(shape: RailShape) -> RailBlockState {
        RailBlockState {
            kind: RailKind::Normal,
            shape,
            powered: false,
            waterlogged: false,
        }
    }

    #[test]
    fn straight_curve_slope_and_forced_updates() {
        let origin = [0, 0, 0];
        let mut world = World::default();
        let mut rail = RailState::new(origin, normal(NorthSouth));
        world.rails.insert([0, 0, -1], normal(NorthSouth));
        assert_eq!(
            rail.place(&mut world, false, false, NorthSouth)
                .get_state(&world),
            Some(normal(NorthSouth))
        );
        world.rails.insert([1, 0, 0], normal(EastWest));
        assert_eq!(
            rail.place(&mut world, false, false, NorthSouth)
                .get_state(&world),
            Some(normal(NorthEast))
        );
        world.rails.remove(&[0, 0, -1]);
        world.rails.remove(&[1, 0, 0]);
        world.rails.insert([1, 1, 0], normal(EastWest));
        world.rails.insert([-1, 1, 0], normal(EastWest));
        assert_eq!(
            rail.place(&mut world, false, false, NorthSouth)
                .get_state(&world),
            Some(normal(AscendingWest))
        );
        world.writes.clear();
        rail.place(&mut world, false, false, NorthSouth);
        assert!(world.writes.is_empty());
        rail.place(&mut world, false, true, NorthSouth);
        assert_eq!(world.writes[0], origin);
    }

    #[test]
    fn switch_priority_and_reentrant_invalidation() {
        let origin = [0; 3];
        let mut world = World::default();
        for side in [North, South, East] {
            let pos = relative(origin, side).unwrap();
            let shape = if side == East { EastWest } else { NorthSouth };
            world.rails.insert(pos, normal(shape));
        }
        let mut rail = RailState::new(origin, normal(NorthSouth));
        rail.place(&mut world, false, false, NorthSouth);
        assert_eq!(world.rail_at(origin), Some(normal(SouthEast)));
        rail.place(&mut world, true, false, NorthSouth);
        assert_eq!(world.rail_at(origin), Some(normal(NorthEast)));
        world.writes.clear();
        world.removed_on_update = Some(origin);
        rail.place(&mut world, false, true, NorthSouth);
        assert_eq!(world.writes, [origin]);
        assert!(!rail.is_valid(&world));
    }
}
