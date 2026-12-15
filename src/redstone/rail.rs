//! RailState connections and PoweredRailBlock's directional search.
//! Only placement and switched three-way junctions reconnect their neighbors.
use super::*;

pub(crate) const DETECTOR: &str = "minecraft:detector_rail";
pub(super) const NORMAL: &str = "minecraft:rail";

pub(crate) fn rail(name: &str) -> bool {
    matches!(
        name,
        NORMAL | DETECTOR | "minecraft:powered_rail" | "minecraft:activator_rail"
    )
}

pub(crate) fn detector_bounds([x, y, z]: Pos) -> crate::registry::CollisionBox {
    let [x, y, z] = [x, y, z].map(f64::from);
    crate::registry::CollisionBox {
        min: [x + 0.2, y, z + 0.2],
        max: [x + 1. - 0.2, y + 1. - 0.2, z + 1. - 0.2],
    }
}

pub(crate) fn placement(name: &str, yaw: f32, wet: bool) -> crate::chunk::BlockState {
    let placed = crate::chunk::BlockState::new(name)
        .with_property(
            "shape",
            if gate::heading(yaw) >= 4 {
                "east_west"
            } else {
                "north_south"
            },
        )
        .with_property("waterlogged", boolean(wet));
    if name == NORMAL {
        placed
    } else {
        placed.with_property("powered", "false")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    NorthSouth,
    EastWest,
    AscendingEast,
    AscendingWest,
    AscendingNorth,
    AscendingSouth,
    SouthEast,
    SouthWest,
    NorthWest,
    NorthEast,
}
use Shape::*;

pub(crate) fn shape(state: &BlockState) -> Shape {
    match prop(state, "shape") {
        "east_west" => EastWest,
        "ascending_east" => AscendingEast,
        "ascending_west" => AscendingWest,
        "ascending_north" => AscendingNorth,
        "ascending_south" => AscendingSouth,
        "south_east" => SouthEast,
        "south_west" => SouthWest,
        "north_west" => NorthWest,
        "north_east" => NorthEast,
        _ => NorthSouth,
    }
}

impl Shape {
    pub(super) fn name(self) -> &'static str {
        match self {
            NorthSouth => "north_south",
            EastWest => "east_west",
            AscendingEast => "ascending_east",
            AscendingWest => "ascending_west",
            AscendingNorth => "ascending_north",
            AscendingSouth => "ascending_south",
            SouthEast => "south_east",
            SouthWest => "south_west",
            NorthWest => "north_west",
            NorthEast => "north_east",
        }
    }

    pub(super) fn uphill(self) -> Option<usize> {
        match self {
            AscendingNorth => Some(2),
            AscendingSouth => Some(3),
            AscendingWest => Some(4),
            AscendingEast => Some(5),
            _ => None,
        }
    }

    fn directions(self) -> [usize; 2] {
        match self {
            NorthSouth | AscendingNorth | AscendingSouth => [2, 3],
            EastWest | AscendingEast | AscendingWest => [4, 5],
            SouthEast => [5, 3],
            SouthWest => [4, 3],
            NorthWest => [4, 2],
            NorthEast => [5, 2],
        }
    }

    pub(super) fn connections(self, pos: Pos) -> [(usize, Pos); 2] {
        self.directions().map(|d| {
            let base = offset(pos, d);
            (
                d,
                if self.uphill() == Some(d) {
                    offset(base, 1)
                } else {
                    base
                },
            )
        })
    }

    fn slope(self, v: &Signals<'_>, pos: Pos) -> Self {
        let above = |d| {
            v.state(offset(offset(pos, d), 1))
                .is_some_and(|s| rail(&s.name))
        };
        // RailState checks both ends and the second match wins.
        match self {
            NorthSouth if above(3) => AscendingSouth,
            NorthSouth if above(2) => AscendingNorth,
            EastWest if above(4) => AscendingWest,
            EastWest if above(5) => AscendingEast,
            _ => self,
        }
    }
}

fn nearby<'a>(v: &'a Signals<'_>, pos: Pos) -> Option<(Pos, &'a BlockState)> {
    [pos, offset(pos, 1), offset(pos, 0)]
        .into_iter()
        .find_map(|at| v.state(at).filter(|s| rail(&s.name)).map(|s| (at, s)))
}

// removeSoftConnections compares only x/z after probing all three y
// levels. A neighbor with two reciprocal ends cannot accept a third.
fn available(v: &Signals<'_>, at: Pos, back: usize) -> Option<(Pos, [bool; 4], bool)> {
    let (pos, state) = nearby(v, at)?;
    let mut links = [false; 4];
    for (dir, other) in shape(state).connections(pos) {
        if nearby(v, other).is_some_and(|(_, s)| shape(s).directions().contains(&(dir ^ 1))) {
            links[dir - 2] = true;
        }
    }
    if !links[back - 2] && links.iter().filter(|&&b| b).count() == 2 {
        return None;
    }
    links[back - 2] = true;
    Some((pos, links, state.name == NORMAL))
}

fn curve([n, s, w, e]: [bool; 4], signal: bool) -> Shape {
    match (if signal { n } else { !s }, if signal { w } else { !e }) {
        (true, true) => NorthWest,
        (true, false) => NorthEast,
        (false, true) => SouthWest,
        (false, false) => SouthEast,
    }
}

pub(super) fn junction(v: &Signals<'_>, pos: Pos) -> bool {
    (2..6)
        .filter(|&d| nearby(v, offset(pos, d)).is_some())
        .count()
        == 3
}

pub(super) fn place(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<Shape> {
    let links = [2, 3, 4, 5].map(|d| available(v, offset(pos, d), d ^ 1).is_some());
    let [n, s, w, e] = links;
    let selected = match (n || s, w || e) {
        (true, false) => NorthSouth,
        (false, true) => EastWest,
        (true, true) if state.name == NORMAL => {
            // At a junction the unpowered tie order is SE, SW, NE, NW.
            // A rising edge reverses that order. A lone curve needs no read.
            let signal = ((n && s) || (w && e)) && v.powered_at(pos)?;
            curve(links, signal)
        }
        (true, true) => shape(state),
        (false, false) => return Some(shape(state)),
    };
    Some(selected.slope(v, pos))
}

pub(super) fn connect(v: &Signals<'_>, endpoint: Pos, dir: usize) -> Option<(Pos, Shape)> {
    let (pos, links, normal) = available(v, endpoint, dir ^ 1)?;
    let [n, s, w, e] = links;
    let selected = if normal && (n || s) && (w || e) {
        curve(links, false)
    } else if w || e {
        EastWest
    } else {
        NorthSouth
    };
    Some((pos, selected.slope(v, pos)))
}

// The current slope determines whether to step up *instead of* trying
// the next cell and the cell below it. Activator rails never conduct
// into powered rails, even on the same axis.
fn search(v: &Signals<'_>, pos: Pos, state: &BlockState, dir: usize, depth: u8) -> bool {
    if depth >= 8 {
        return false;
    }
    let at = offset(pos, dir);
    let test = |candidate| {
        v.state(candidate).is_some_and(|next| {
            next.name == state.name
                && powered(next)
                && shape(next).directions().contains(&dir)
                && (v.best(candidate, true) > 0 || search(v, candidate, next, dir, depth + 1))
        })
    };
    if shape(state).uphill() == Some(dir) {
        test(offset(at, 1))
    } else {
        test(at) || test(offset(at, 0))
    }
}

pub(super) fn receives(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<bool> {
    let forward = if shape(state).directions()[0] == 2 {
        3
    } else {
        4
    };
    v.checked(|v| {
        v.best(pos, true) > 0
            || search(v, pos, state, forward, 0)
            || search(v, pos, state, forward ^ 1, 0)
    })
}

pub(super) fn supported(v: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<bool> {
    if !v.supported(pos, state)? {
        return Some(false);
    }
    let Some(dir) = shape(state).uphill() else {
        return Some(true);
    };
    let base = (v.read)(offset(pos, dir))?;
    Some(v.registry.block_metadata(base)?.rigid_support_faces & 2 != 0)
}
