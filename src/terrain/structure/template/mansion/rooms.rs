//! Interior templates are anchored at the west wall of the selected
//! origin cell. A room without a corridor door uses a secret template.
use super::*;

impl Layout<'_> {
    pub(super) fn interior(&mut self, plan: &Plan) {
        for (level, rooms) in plan.floors.iter().enumerate() {
            let grid = if level == 2 { &plan.top } else { &plan.base };
            let ground = level == 0;
            let height = [0, 8, 19][level];
            let west = if ground {
                "carpet_west_1"
            } else {
                "carpet_west_2"
            };
            let south = if ground {
                "carpet_south_1"
            } else {
                "carpet_south_2"
            };
            for p in points().filter(|&p| grid.get(p) == CORRIDOR) {
                let pos = p.at(height);
                self.add("corridor_floor", pos, 0);
                for (side, name, x, y, z) in [
                    (N, "carpet_north", 1, 1, 0),
                    (E, "carpet_east", 5, 1, 1),
                    (S, south, -1, 0, 5),
                    (W, west, -1, 0, -1),
                ] {
                    let q = p.step(side);
                    if grid.get(q) == CORRIDOR || rooms.get(q) & CARPET != 0 {
                        self.add(name, shift(pos, x, y, z), 0);
                    }
                }
            }
            let wall = if ground {
                "indoors_wall_1"
            } else {
                "indoors_wall_2"
            };
            let door = if ground {
                "indoors_door_1"
            } else {
                "indoors_door_2"
            };
            for p in points() {
                let landing = level == 2 && grid.get(p) == LANDING;
                if grid.get(p) != ROOM && !landing {
                    continue;
                }
                let flags = rooms.get(p);
                let id = flags & ID;
                let hallway = landing && flags & CARPET != 0;
                let mut entrance = None;
                if flags & DOOR != 0 {
                    let choices = SIDES
                        .into_iter()
                        .filter(|&d| grid.get(p.step(d)) == CORRIDOR)
                        .collect::<Vec<_>>();
                    if !choices.is_empty() {
                        entrance =
                            Some(choices[self.random.next_bounded(choices.len() as i32) as usize]);
                    }
                }
                if entrance.is_none() && flags & ORIGIN != 0 {
                    entrance = Some(UP);
                }
                let pos = shift(p.at(height), -1, 0, 0);
                for (side, x, z, r) in [(W, 0, 0, 0), (E, 8, 0, 0), (S, 7, 7, 1), (N, 7, -1, 1)] {
                    let q = p.step(side);
                    let place = if matches!(side, W | S) {
                        grid.house(q) && rooms.get(q) & ID != id
                    } else {
                        grid.get(q) == CORRIDOR && !hallway
                    };
                    if place {
                        self.add(
                            if entrance == Some(side) { door } else { wall },
                            shift(pos, x, 0, z),
                            r,
                        );
                    }
                }
                let Some(dir) = entrance else {
                    continue;
                };
                match flags & TYPE {
                    SINGLE => self.single(pos, ground, dir),
                    DOUBLE => {
                        if let Some(side) = rooms.neighbor(p) {
                            self.double_room(pos, ground, dir, side, flags & STAIRS != 0);
                        }
                    }
                    SQUARE if dir == UP => self.add("2x2_s1", shift(pos, 1, 0, 0), 0),
                    SQUARE => {
                        let mut side = (dir + 1) % 4;
                        if rooms.get(p.step(side)) & ID != id {
                            side = (side + 2) % 4;
                        }
                        self.square_room(pos, ground, dir, side);
                    }
                    _ => {}
                }
            }
        }
    }

    fn variant(&mut self, prefix: &str, n: i32) -> String {
        format!("{prefix}{}", self.random.next_bounded(n) + 1)
    }

    fn single(&mut self, pos: Pos, ground: bool, door: usize) {
        // The ordinary room draw precedes the secret room draw.
        let mut name = self.variant(if ground { "1x1_a" } else { "1x1_b" }, 5);
        let (r, x, z) = match door {
            E => (0, 1, 0),
            S => (1, 7, 0),
            W => (2, 7, 6),
            N => (3, 1, 6),
            _ => {
                name = self.variant("1x1_as", 4);
                (0, 1, 0)
            }
        };
        self.add(&name, shift(pos, x, 0, z), r);
    }

    fn double_room(&mut self, pos: Pos, ground: bool, door: usize, side: usize, stairs: bool) {
        use Mirror::*;
        // The unrotated long axis is local Z. Mirroring is applied before the turn.
        let (x, z, r, m) = match (door, side) {
            (E, S) => (1, 0, 0, None),
            (E, N) => (1, 6, 0, LeftRight),
            (W, N) => (7, 6, 2, None),
            (W, S) => (7, 0, 0, FrontBack),
            (S, E) => (1, 0, 1, LeftRight),
            (S, W) => (7, 0, 1, None),
            (N, W) => (7, 6, 1, FrontBack),
            (N, E) => (1, 6, 3, None),
            (S, N) => (1, -8, 0, None),
            (N, S) => (7, 14, 2, None),
            (W, E) | (UP, E) => (15, 0, 1, None),
            (E, W) => (-7, 6, 3, None),
            (UP, S) => (1, 0, 0, None),
            _ => return,
        };
        let front = (door + 2) % 4 == side;
        let name = if door == UP {
            if ground {
                self.variant("1x2_s", 2)
            } else {
                self.variant("1x2_se", 1)
            }
        } else if ground {
            if front {
                self.variant("1x2_b", 5)
            } else {
                self.variant("1x2_a", 9)
            }
        } else if stairs {
            if front {
                "1x2_d_stairs".into()
            } else {
                "1x2_c_stairs".into()
            }
        } else if front {
            self.variant("1x2_d", 5)
        } else {
            self.variant("1x2_c", 4)
        };
        self.mirrored(&name, shift(pos, x, 0, z), r, m);
    }

    fn square_room(&mut self, pos: Pos, ground: bool, door: usize, side: usize) {
        use Mirror::*;
        let (x, z, r, m) = match (door, side) {
            (E, S) => (-7, 0, 0, None),
            (E, N) => (-7, 6, 0, LeftRight),
            (N, E) => (1, 14, 3, None),
            (N, W) => (7, 14, 3, LeftRight),
            (S, W) => (7, -8, 1, None),
            (S, E) => (1, -8, 1, LeftRight),
            (W, N) => (15, 6, 2, None),
            (W, S) => (15, 0, 0, FrontBack),
            _ => return,
        };
        let name = if ground {
            self.variant("2x2_a", 4)
        } else {
            self.variant("2x2_b", 5)
        };
        self.mirrored(&name, shift(pos, x, 0, z), r, m);
    }
}
