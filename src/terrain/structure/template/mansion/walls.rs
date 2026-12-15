//! Walk the outside perimeter clockwise with the house on the right.
//! Positions are local until Layout::add applies the global rotation.
use super::*;

struct Wall {
    pos: Pos,
    turn: usize,
    name: &'static str,
}
impl Wall {
    fn offset(&self, x: i32, z: i32) -> Pos {
        let (x, z) = rotate(x, z, self.turn);
        shift(self.pos, x, 0, z)
    }
    fn segment(&mut self, b: &mut Layout<'_>) {
        b.add(self.name, self.offset(7, 0), self.turn);
        self.pos = self.offset(0, 8);
    }
    fn walk(
        &mut self,
        b: &mut Layout<'_>,
        grid: &Grid,
        mut p: Point,
        end: Point,
    ) -> io::Result<()> {
        let mut d = S;
        // Each step advances to a new cell or turns over one outer edge.
        for _ in 0..(4 * 11 * 11) {
            let q = p.step(d);
            let mut straight = true;
            if !grid.house(q) {
                b.add("wall_corner", self.offset(0, -1), self.turn);
                self.pos = self.offset(6, -8);
                self.turn = (self.turn + 1) % 4;
                d = (d + 1) % 4;
            } else if grid.house(q.step(d + 3)) {
                self.pos = self.offset(8, 6);
                self.turn = (self.turn + 3) % 4;
                p = q;
                d = (d + 3) % 4;
                straight = false;
            } else {
                p = q;
            }
            if p == end && d == S {
                return Ok(());
            }
            if straight {
                self.segment(b);
            }
        }
        Err(invalid("invalid mansion perimeter"))
    }
}

impl Layout<'_> {
    pub(super) fn exterior(&mut self, plan: &Plan) -> io::Result<()> {
        self.add("entrance", [-9, 0, 0], 0);
        let mut first = Wall {
            pos: [0, 0, 16],
            turn: 0,
            name: "wall_flat",
        };
        let mut second = Wall {
            pos: [0, 8, 16],
            turn: 0,
            name: "wall_window",
        };
        first.walk(self, &plan.base, Point(8, 5), Point(8, 4))?;
        second.walk(self, &plan.base, Point(8, 5), Point(8, 4))?;
        if let Some(p) = (0..11)
            .flat_map(|z| (0..11).rev().map(move |x| Point(x, z)))
            .find(|&p| plan.top.house(p))
        {
            let [x, y, z] = p.at(19);
            let mut attic = Wall {
                pos: shift(first.pos, x, y, z),
                turn: first.turn,
                name: "wall_window",
            };
            attic.segment(self);
            attic.walk(self, &plan.top, p, p)?;
        }
        self.roof(16, &plan.base, Some(&plan.top));
        self.roof(27, &plan.top, None);
        Ok(())
    }

    fn roof(&mut self, height: i32, grid: &Grid, above: Option<&Grid>) {
        let exposed = |p: Point| grid.house(p) && !above.is_some_and(|g| g.house(p));
        for p in points().filter(|&p| exposed(p)) {
            let pos = p.at(height);
            self.add("roof", shift(pos, 0, 3, 0), 0);
            for (d, x, z, r) in [(E, 6, 0, 0), (W, 0, 7, 2), (N, -1, 0, 3), (S, 6, 6, 1)] {
                if !grid.house(p.step(d)) {
                    self.add("roof_front", shift(pos, x, 0, z), r);
                }
            }
        }
        if let Some(upper) = above {
            for p in points().filter(|&p| grid.house(p) && upper.house(p)) {
                let pos = p.at(height);
                for (d, x, z, r) in [(E, 7, 0, 0), (W, -1, 6, 2), (N, 0, -1, 3), (S, 6, 7, 1)] {
                    if !grid.house(p.step(d)) {
                        self.add("small_wall", shift(pos, x, 0, z), r);
                    }
                }
                for (d, s, x, z, r) in [
                    (E, N, 7, -2, 0),
                    (E, S, 8, 7, 1),
                    (W, N, -2, -1, 3),
                    (W, S, -1, 8, 2),
                ] {
                    if !grid.house(p.step(d)) && !grid.house(p.step(s)) {
                        self.add("small_wall_corner", shift(pos, x, 0, z), r);
                    }
                }
            }
        }
        for p in points().filter(|&p| exposed(p)) {
            let pos = p.at(height);
            for (side, end, outer, inner) in [
                (E, S, (6, 6, 0), (6, 5, 0)),
                (E, N, (6, 0, 3), (9, -2, 1)),
                (W, S, (0, 6, 1), (-3, 8, 3)),
                (W, N, (0, 0, 2), (0, 1, 2)),
            ] {
                if grid.house(p.step(side)) {
                    continue;
                }
                if !grid.house(p.step(end)) {
                    self.add("roof_corner", shift(pos, outer.0, 0, outer.1), outer.2);
                } else if grid.house(p.step(side).step(end)) {
                    self.add(
                        "roof_inner_corner",
                        shift(pos, inner.0, 0, inner.1),
                        inner.2,
                    );
                }
            }
        }
    }
}
