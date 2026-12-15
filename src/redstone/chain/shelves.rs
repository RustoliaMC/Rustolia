//! ShelfBlock and SideChainPartBlock. A part's name denotes its location
//! in the chain, so a LEFT end has a link to the right.
use super::*;

const LEFT: u8 = 1;
const RIGHT: u8 = 2;
const BOTH: u8 = LEFT | RIGHT;

fn links(state: &BlockState) -> u8 {
    match prop(state, "side_chain") {
        "right" => LEFT,
        "left" => RIGHT,
        "center" => BOTH,
        _ => 0,
    }
}

fn part(links: u8) -> &'static str {
    match links {
        LEFT => "right",
        RIGHT => "left",
        BOTH => "center",
        _ => "unconnected",
    }
}

fn sides(facing: usize) -> [(u8, usize); 2] {
    // Left when looking at the front of a shelf is clockwise from FACING.
    let left = match facing {
        2 => 5,
        3 => 4,
        4 => 2,
        _ => 3,
    };
    [(LEFT, left), (RIGHT, left ^ 1)]
}

fn compatible(neighbor: &BlockState, facing: usize) -> bool {
    kind(&neighbor.name) == Kind::WoodenShelf && powered(neighbor) && direction(neighbor) == facing
}

/// Traverse toward each end, retaining the front-facing hotbar order.
pub(crate) fn connected_shelves(
    registry: &RegistrySnapshot,
    read: &impl Fn(Pos) -> Option<u32>,
    pos: Pos,
    facing: usize,
) -> Vec<Pos> {
    let mut result = vec![pos];
    for (side, dir) in sides(facing) {
        let mut at = pos;
        for _ in 1..3 {
            at = offset(at, dir);
            let Some(state) = read(at)
                .and_then(|id| registry.block_state(id))
                .filter(|s| compatible(s, facing))
            else {
                break;
            };
            let next = links(state);
            if next & (BOTH ^ side) != 0 {
                if side == LEFT {
                    result.insert(0, at);
                } else {
                    result.push(at);
                }
            }
            if next != BOTH {
                break;
            }
        }
    }
    result
}

impl Chain<'_> {
    /// Try the existing chain to the left first, followed by the one
    /// on the right. Powering down splits a chain without joining the
    /// adjacent fragments to other powered shelves.
    pub(super) fn shelf_links(&mut self, pos: Pos, state: &BlockState, on: bool) {
        let registry = self.signals.registry;
        let face = direction(state);
        let mut own = 0;
        let mut length = 1;
        for (side, dir) in sides(face) {
            let at = offset(pos, dir);
            let Some(neighbor) = self
                .read(at)
                .and_then(|id| registry.block_state(id))
                .filter(|s| compatible(s, face))
            else {
                continue;
            };
            let other = BOTH ^ side;
            let current = links(neighbor);
            let next = if on {
                let n = connected_shelves(registry, &|p| self.read(p), at, face).len();
                if length + n > 3 || !(self.writable)(at) {
                    continue;
                }
                length += n;
                own |= side;
                current | other
            } else {
                if current & other == 0 || !(self.writable)(at) {
                    continue;
                }
                current & !other
            };
            if next != current {
                self.set(at, change(registry, neighbor, "side_chain", part(next)));
            }
        }
        if on && own != links(state) && (self.writable)(pos) {
            self.set(pos, change(registry, state, "side_chain", part(own)));
        }
    }

    pub(super) fn shelf_placed(&mut self, pos: Pos, state: &BlockState, old: Option<&BlockState>) {
        if !powered(state) {
            self.shelf_links(pos, state, false);
        } else if links(state) == 0
            && !old.is_some_and(|s| compatible(s, direction(state)) && links(s) != 0)
        {
            self.shelf_links(pos, state, true);
        }
    }

    pub(super) fn shelf_power(&mut self, pos: Pos, state: &BlockState) {
        let Some(on) = self.view(|v| v.powered_at(pos)) else {
            return;
        };
        if powered(state) == on || !self.binary(pos, on) {
            return;
        }
        let registry = self.signals.registry;
        let mut id = change(registry, state, "powered", boolean(on));
        if !on {
            id = change(
                registry,
                registry.block_state(id).unwrap(),
                "side_chain",
                "unconnected",
            );
        }
        self.set(pos, id);
        self.shelf_placed(pos, registry.block_state(id).unwrap(), Some(state));
        let (cue, event) = if on {
            ("minecraft:block.shelf.activate", "minecraft:block_activate")
        } else {
            (
                "minecraft:block.shelf.deactivate",
                "minecraft:block_deactivate",
            )
        };
        if let Some(id) = registry.id("minecraft:sound_event", cue) {
            self.batch.effects.push(Effect::Sound(
                pos,
                Sound {
                    id,
                    predicted: false,
                    volume: 1.,
                    pitch: 1.,
                },
            ));
        }
        self.batch.events.push((pos, event, false));
    }
}
