//! PistonBaseBlock and PistonStructureResolver. The move order is part
//! of both the block event and the reverse publication of affected cells.
use super::*;
use crate::level::BorderState;
use std::ops::Range;

mod reaction;
use reaction::Reaction;

pub(crate) const MOVING: &str = "minecraft:moving_piston";
pub(crate) const HEAD: &str = "minecraft:piston_head";
pub(crate) const STICKY: &str = "minecraft:sticky_piston";
pub(crate) const NORMAL: &str = "minecraft:piston";
const LIMIT: usize = 12;

pub(crate) fn base(name: &str) -> bool {
    matches!(name, NORMAL | STICKY)
}

pub(crate) fn extended(state: &BlockState) -> bool {
    prop(state, "extended") == "true"
}

pub(crate) fn placed(item: &str, rotation: [f32; 2]) -> crate::chunk::BlockState {
    crate::chunk::BlockState::new(item)
        .with_property("facing", NAMES[placement::nearest(rotation)[0] ^ 1])
        .with_property("extended", "false")
}

pub(crate) fn body(sticky: bool, dir: usize, out: bool) -> crate::chunk::BlockState {
    crate::chunk::BlockState::new(if sticky { STICKY } else { NORMAL })
        .with_property("facing", NAMES[dir])
        .with_property("extended", boolean(out))
}

pub(crate) fn head(sticky: bool, dir: usize, short: bool) -> crate::chunk::BlockState {
    moving(sticky, dir, HEAD).with_property("short", boolean(short))
}

pub(crate) fn moving(sticky: bool, dir: usize, name: &str) -> crate::chunk::BlockState {
    crate::chunk::BlockState::new(name)
        .with_property("facing", NAMES[dir])
        .with_property("type", if sticky { "sticky" } else { "normal" })
}

pub(crate) fn matches_head(arm: &BlockState, sticky: bool, dir: usize) -> bool {
    arm.name == HEAD && direction(arm) == dir && (prop(arm, "type") == "sticky") == sticky
}

pub(crate) fn signal(v: &Signals<'_>, pos: Pos, dir: usize) -> Option<bool> {
    v.checked(|v| {
        (0..6).any(|d| d != dir && v.signal(offset(pos, d), d, true) > 0)
            || v.signal(pos, 0, true) > 0
            || (1..6).any(|d| v.signal(offset(offset(pos, 1), d), d, true) > 0)
    })
}

#[derive(Default)]
pub(crate) struct Plan {
    pub moved: Vec<Pos>,
    pub broken: Vec<Pos>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Obstacle {
    Blocked,
    Unavailable,
}
use Obstacle::*;

/// Never treat an absent owner cell as air: even a side branch could
/// contain a sticky member that changes the total beyond the push limit.
pub(crate) struct Resolver<'a> {
    pub registry: &'a RegistrySnapshot,
    pub read: &'a dyn Fn(Pos) -> Option<u32>,
    pub border: BorderState,
    pub border_limit: i32,
    pub height: Range<i32>,
    pub base: Pos,
    pub facing: usize,
    pub extending: bool,
}

#[derive(Clone, Copy)]
struct Cell {
    reaction: Reaction,
    sticky: Option<bool>,
}

impl Cell {
    fn sticks(self, other: Cell) -> bool {
        match (self.sticky, other.sticky) {
            (None, None) => false,
            (Some(x), Some(y)) => x == y,
            _ => true,
        }
    }
}

impl Resolver<'_> {
    fn movement(&self) -> usize {
        self.facing ^ usize::from(!self.extending)
    }

    pub(crate) fn inside(&self, [x, y, z]: Pos) -> bool {
        self.height.contains(&y)
            && [x, z]
                .into_iter()
                .zip(self.border.edges(self.border_limit))
                .all(|(coord, [min, max])| (min..max).contains(&f64::from(coord)))
    }

    fn cell(&self, p: Pos) -> Result<Cell, Obstacle> {
        // moveBlocks removes the old head before resolving a sticky pull.
        if !self.height.contains(&p[1]) || !self.extending && p == offset(self.base, self.facing) {
            return Ok(Cell {
                reaction: Reaction::Air,
                sticky: None,
            });
        }
        let id = (self.read)(p).ok_or(Unavailable)?;
        let state = self.registry.block_state(id).ok_or(Blocked)?;
        Ok(Cell {
            reaction: reaction::reaction(self.registry, id, state),
            sticky: match state.name.as_str() {
                "minecraft:slime_block" => Some(true),
                "minecraft:honey_block" => Some(false),
                _ => None,
            },
        })
    }

    fn can_move(&self, p: Pos, cell: Cell, pop: bool, connection: usize) -> bool {
        let mut target = offset(p, self.movement());
        if cell.reaction == Reaction::Air {
            target[1] = p[1];
        }
        if !self.inside(p) || !self.inside(target) {
            return false;
        }
        match cell.reaction {
            Reaction::Block => false,
            Reaction::Air | Reaction::Move => true,
            Reaction::Pop => pop,
            Reaction::Push => self.movement() == connection,
        }
    }

    pub(crate) fn resolve(&self) -> Result<Plan, Obstacle> {
        let front = offset(self.base, self.facing);
        if !self.inside(front) || !self.inside(self.base) {
            return Err(Blocked);
        }
        let start = if self.extending {
            front
        } else {
            offset(front, self.facing)
        };
        let initial = self.cell(start)?;
        let mut plan = Plan::default();
        if !self.can_move(start, initial, false, self.facing) {
            if self.extending && initial.reaction == Reaction::Pop {
                plan.broken.push(start);
                return Ok(plan);
            }
            return Err(Blocked);
        }
        self.line(start, self.movement(), &mut plan)?;
        let mut i = 0;
        while i < plan.moved.len() {
            self.branches(plan.moved[i], &mut plan)?;
            i += 1;
        }
        Ok(plan)
    }

    fn line(&self, start: Pos, connection: usize, plan: &mut Plan) -> Result<(), Obstacle> {
        let movement = self.movement();
        let mut cell = self.cell(start)?;
        if cell.reaction == Reaction::Air
            || !self.can_move(start, cell, false, connection)
            || start == self.base
            || plan.moved.contains(&start)
        {
            return Ok(());
        }
        let first = plan.moved.len();
        if first == LIMIT {
            return Err(Blocked);
        }
        let mut back = start;
        let mut count = 1;
        while cell.sticky.is_some() {
            let p = offset(back, movement ^ 1);
            let next = self.cell(p)?;
            if next.reaction == Reaction::Air
                || !cell.sticks(next)
                || !self.can_move(p, next, false, movement ^ 1)
                || p == self.base
            {
                break;
            }
            back = p;
            cell = next;
            count += 1;
            if first + count > LIMIT {
                return Err(Blocked);
            }
        }
        // Add the whole stuck tail farthest-first, then walk forward.
        loop {
            plan.moved.push(back);
            if back == start {
                break;
            }
            back = offset(back, movement);
        }
        let mut p = start;
        loop {
            p = offset(p, movement);
            if let Some(index) = plan.moved.iter().position(|&other| other == p) {
                // Reorder the newly added line before the collision and
                // visit each sticky branch in that prefix again.
                if index >= first {
                    return Err(Blocked);
                }
                let added = plan.moved.len() - first;
                plan.moved[index..].rotate_right(added);
                for i in 0..=index + added {
                    self.branches(plan.moved[i], plan)?;
                }
                return Ok(());
            }
            let next = self.cell(p)?;
            if next.reaction == Reaction::Air {
                return Ok(());
            }
            if p == self.base || !self.can_move(p, next, true, movement) {
                return Err(Blocked);
            }
            if next.reaction == Reaction::Pop {
                plan.broken.push(p);
                return Ok(());
            }
            if plan.moved.len() >= LIMIT {
                return Err(Blocked);
            }
            plan.moved.push(p);
        }
    }

    fn branches(&self, pos: Pos, plan: &mut Plan) -> Result<(), Obstacle> {
        let origin = self.cell(pos)?;
        if origin.sticky.is_some() {
            for d in 0..6 {
                if d / 2 != self.movement() / 2 {
                    let at = offset(pos, d);
                    if origin.sticks(self.cell(at)?) {
                        self.line(at, d, plan)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::WorldBorder;

    fn resolve(
        registry: &RegistrySnapshot,
        extending: bool,
        read: impl Fn(Pos) -> u32,
    ) -> Result<Plan, Obstacle> {
        Resolver {
            registry,
            read: &|p| Some(read(p)),
            border: WorldBorder::default().at(0),
            border_limit: WorldBorder::MAX_CENTER_COORDINATE as i32,
            height: -64..320,
            base: [0; 3],
            facing: 5,
            extending,
        }
        .resolve()
    }

    #[test]
    fn configured_border_blocks_push_and_pull_across_the_absolute_edge() {
        let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
        let read = |[x, _, _]: Pos| Some(u32::from(x == 7 || x == 8));
        let mut piston = Resolver {
            registry: &registry,
            read: &read,
            border: WorldBorder::default().at(0),
            border_limit: 8,
            height: -64..320,
            base: [6, 0, 0],
            facing: 5,
            extending: true,
        };
        assert!(matches!(piston.resolve(), Err(Blocked)));
        piston.extending = false;
        assert!(matches!(piston.resolve(), Err(Blocked)));
        piston.border_limit = 9;
        assert_eq!(piston.resolve().unwrap().moved, [[8, 0, 0]]);
    }

    #[test]
    fn twelve_moved_blocks_leave_room_for_a_breakable_end() {
        let registry = crate::registry::terrain_registry(&["minecraft:stone", "minecraft:torch"]);
        let line = |end| {
            resolve(&registry, true, |[x, _, _]| match x {
                1..=12 => 1,
                13 => end,
                _ => 0,
            })
        };
        assert_eq!(line(0).unwrap().moved.len(), 12);
        assert!(matches!(line(1), Err(Blocked)));
        let plan = line(2).unwrap();
        assert_eq!(plan.moved.len(), 12);
        assert_eq!(plan.broken, [[13, 0, 0]]);
    }

    #[test]
    fn sticky_branches_share_the_limit_and_ignore_the_other_material() {
        let registry = crate::registry::terrain_registry(&[
            "minecraft:slime_block",
            "minecraft:honey_block",
            "minecraft:stone",
        ]);
        for sticky in [1, 2] {
            let branch = |side, length| {
                resolve(&registry, true, |p| match p {
                    [1, 0, 0] => sticky,
                    [1, 1, 0] => side,
                    [x, 0, 0] if (2..=length).contains(&x) => 3,
                    _ => 0,
                })
            };
            assert_eq!(branch(3 - sticky, 12).unwrap().moved.len(), 12);
            assert_eq!(branch(sticky, 11).unwrap().moved.len(), 12);
            assert!(matches!(branch(3, 12), Err(Blocked)));
        }
    }

    #[test]
    fn breakables_pop_only_on_extension_and_obstacles_never_move() {
        for name in [
            "torch",
            "poppy",
            "repeater",
            "comparator",
            "snow",
            "brittle_ice",
            "ice_crystal",
            "icicle",
        ] {
            let registry = crate::registry::terrain_registry(&[&format!("minecraft:{name}")]);
            assert_eq!(
                resolve(&registry, true, |_| 1).unwrap().broken,
                [[1, 0, 0]],
                "{name}"
            );
            assert!(matches!(resolve(&registry, false, |_| 1), Err(Blocked)));
        }
        for name in [
            "obsidian",
            "crying_obsidian",
            "bedrock",
            "reinforced_deepslate",
            "moving_piston",
            "piston_head",
        ] {
            let registry = crate::registry::terrain_registry(&[&format!("minecraft:{name}")]);
            for extending in [true, false] {
                assert!(
                    matches!(resolve(&registry, extending, |_| 1), Err(Blocked)),
                    "{name}"
                );
            }
        }
    }

    #[test]
    #[ignore = "uses the assembled block registry"]
    fn block_entities_and_extended_bases_cannot_be_pushed_or_pulled() {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let air = registry.default_block_state("minecraft:air").unwrap();
        for extending in [true, false] {
            let start = if extending { [1, 0, 0] } else { [2, 0, 0] };
            let plan = |id| resolve(&registry, extending, |p| if p == start { id } else { air });
            for name in ["minecraft:chest", "minecraft:hopper", "minecraft:furnace"] {
                assert!(matches!(
                    plan(registry.default_block_state(name).unwrap()),
                    Err(Blocked)
                ));
            }
            for name in [NORMAL, STICKY] {
                let id = registry.default_block_state(name).unwrap();
                assert_eq!(plan(id).unwrap().moved, [start]);
                assert!(matches!(
                    plan(change(
                        &registry,
                        registry.block_state(id).unwrap(),
                        "extended",
                        "true"
                    )),
                    Err(Blocked)
                ));
            }
        }
    }
}
