//! Corridor carving and room grouping use the same source stream as
//! the subsequent floor, room and stair template choices.
use super::*;

pub(super) const N: usize = 0;
pub(super) const E: usize = 1;
pub(super) const S: usize = 2;
pub(super) const W: usize = 3;
pub(super) const UP: usize = 4;
pub(super) const SIDES: [usize; 4] = [N, E, S, W];

pub(super) const CORRIDOR: i32 = 1;
pub(super) const ROOM: i32 = 2;
pub(super) const LANDING: i32 = 3;
const BLOCKED: i32 = 5;
pub(super) const SINGLE: i32 = 1 << 16;
pub(super) const DOUBLE: i32 = 2 << 16;
pub(super) const SQUARE: i32 = 4 << 16;
pub(super) const TYPE: i32 = 15 << 16;
pub(super) const ID: i32 = 0xffff;
pub(super) const ORIGIN: i32 = 1 << 20;
pub(super) const DOOR: i32 = 1 << 21;
pub(super) const STAIRS: i32 = 1 << 22;
pub(super) const CARPET: i32 = 1 << 23;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Point(pub i32, pub i32);
impl Point {
    pub(super) fn step(self, dir: usize) -> Self {
        let (dx, dz) = [(0, -1), (1, 0), (0, 1), (-1, 0)][dir % 4];
        Self(self.0 + dx, self.1 + dz)
    }
    pub(super) fn at(self, y: i32) -> Pos {
        [(self.0 - 8) * 8, y, (self.1 - 4) * 8]
    }
}

pub(super) fn points() -> impl Iterator<Item = Point> {
    (0..11).flat_map(|z| (0..11).map(move |x| Point(x, z)))
}
pub(super) struct Grid([[i32; 11]; 11]);

impl Grid {
    fn new() -> Self {
        Self([[0; 11]; 11])
    }
    pub(super) fn get(&self, Point(x, z): Point) -> i32 {
        self.0
            .get(z as usize)
            .and_then(|row| row.get(x as usize))
            .copied()
            .unwrap_or(BLOCKED)
    }
    fn set(&mut self, Point(x, z): Point, v: i32) {
        if let Some(cell) = self
            .0
            .get_mut(z as usize)
            .and_then(|row| row.get_mut(x as usize))
        {
            *cell = v;
        }
    }
    fn put(&mut self, p: Point, v: i32) {
        if self.get(p) == 0 {
            self.set(p, v);
        }
    }
    pub(super) fn house(&self, p: Point) -> bool {
        (1..=4).contains(&self.get(p))
    }
    pub(super) fn neighbor(&self, p: Point) -> Option<usize> {
        let id = self.get(p) & ID;
        SIDES.into_iter().find(|&d| self.get(p.step(d)) & ID == id)
    }

    fn corridor(&mut self, p: Point, d: usize, depth: i32, rng: &mut Rng) {
        if depth == 0 {
            return;
        }
        self.set(p, CORRIDOR);
        let front = p.step(d);
        self.put(front, CORRIDOR);
        for _ in 0..8 {
            let next = (rng.next_bounded(4) as usize + 2) % 4;
            if next == (d + 2) % 4 || next == E && rng.next_boolean() {
                continue;
            }
            let q = front.step(next);
            if self.get(q) == 0 && self.get(q.step(next)) == 0 {
                self.corridor(q, next, depth - 1, rng);
                break;
            }
        }
        for side in [d + 1, d + 3] {
            self.put(p.step(side), ROOM);
            self.put(front.step(side), ROOM);
            self.put(p.step(side).step(side), ROOM);
        }
        self.put(front.step(d), ROOM);
    }

    fn clean(&mut self) {
        loop {
            let mut touched = false;
            for p in points() {
                if self.get(p) != 0 {
                    continue;
                }
                let count = SIDES.into_iter().filter(|&d| self.house(p.step(d))).count();
                if count >= 3
                    || count == 2
                        && SIDES
                            .into_iter()
                            .filter(|&d| self.house(p.step(d).step(d + 1)))
                            .count()
                            <= 1
                {
                    self.set(p, ROOM);
                    touched = true;
                }
            }
            if !touched {
                return;
            }
        }
    }

    fn divide(&self, rooms: &mut Grid, rng: &mut Rng) {
        let mut candidates = points()
            .filter(|&p| self.get(p) == ROOM)
            .collect::<Vec<_>>();
        for n in (2..=candidates.len()).rev() {
            candidates.swap(n - 1, rng.next_bounded(n as i32) as usize);
        }
        let mut id = 10;
        for p in candidates {
            if rooms.get(p) != 0 {
                continue;
            }
            let Point(x, z) = p;
            let free = |p| self.get(p) == ROOM && rooms.get(p) == 0;
            let (mut corner, mut kind) = (p, SINGLE);
            for (dx, dz) in [(1, 1), (-1, 1), (-1, -1)] {
                if free(Point(x + dx, z)) && free(Point(x, z + dz)) && free(Point(x + dx, z + dz)) {
                    corner = Point(x + dx, z + dz);
                    kind = SQUARE;
                    break;
                }
            }
            if kind == SINGLE
                && let Some(q) = [E, S, W, N]
                    .map(|d| p.step(d))
                    .into_iter()
                    .find(|&q| free(q))
            {
                corner = q;
                kind = DOUBLE;
            }
            let (x0, x1, z0, z1) = (
                x.min(corner.0),
                x.max(corner.0),
                z.min(corner.1),
                z.max(corner.1),
            );
            let a = if rng.next_boolean() { x0 } else { x1 };
            let b = if rng.next_boolean() { z0 } else { z1 };
            let (c, d) = (x0 + x1 - a, z0 + z1 - b);
            let door = [Point(a, b), Point(c, d), Point(c, b), Point(a, d)]
                .into_iter()
                .find(|&q| SIDES.into_iter().any(|s| self.get(q.step(s)) == CORRIDOR));
            for v in z0..=z1 {
                for u in x0..=x1 {
                    rooms.set(Point(u, v), kind | id);
                }
            }
            let origin = door.unwrap_or(Point(x0, z0));
            rooms.set(
                origin,
                kind | id | ORIGIN | if door.is_some() { DOOR } else { 0 },
            );
            id += 1;
        }
    }

    fn attic(&self, second: &mut Grid, top: &mut Grid, rng: &mut Rng) -> Grid {
        let mut upper = Self::new();
        let options = points()
            .filter(|&p| second.get(p) & (TYPE | DOOR) == DOUBLE | DOOR)
            .collect::<Vec<_>>();
        if options.is_empty() {
            return Self([[BLOCKED; 11]; 11]);
        }
        let start = options[rng.next_bounded(options.len() as i32) as usize];
        let end = start.step(second.neighbor(start).unwrap());
        for p in points() {
            if !self.house(p) {
                upper.set(p, BLOCKED);
            } else if p == start || p == end {
                upper.set(p, LANDING);
            }
        }
        top.set(end, CARPET);
        let exits = SIDES
            .into_iter()
            .filter(|&d| upper.get(end.step(d)) == 0)
            .collect::<Vec<_>>();
        if exits.is_empty() {
            return Self([[BLOCKED; 11]; 11]);
        }
        second.set(start, second.get(start) | STAIRS);
        let d = exits[rng.next_bounded(exits.len() as i32) as usize];
        upper.corridor(end.step(d), d, 4, rng);
        upper.clean();
        upper
    }
}

pub(super) struct Plan {
    pub base: Grid,
    pub top: Grid,
    pub floors: [Grid; 3],
}

impl Plan {
    pub(super) fn new(rng: &mut Rng) -> Self {
        let mut base = Grid::new();
        for p in points() {
            let value = match p {
                Point(_, 0 | 1 | 9 | 10) | Point(9 | 10, 2..=7) => BLOCKED,
                Point(7 | 8, 4 | 5) => LANDING,
                Point(6, 4 | 5) => ROOM,
                Point(8, 2 | 3 | 6 | 7) | Point(6, 3 | 6) => CORRIDOR,
                _ => 0,
            };
            base.set(p, value);
        }
        for (x, z, n) in [(7, 2, 6), (7, 7, 6), (5, 3, 3), (5, 6, 3)] {
            base.corridor(Point(x, z), W, n, rng);
        }
        base.clean();
        let [mut a, mut b, mut c] = std::array::from_fn(|_| Grid::new());
        for rooms in [&mut a, &mut b] {
            base.divide(rooms, rng);
            rooms.set(Point(8, 4), CARPET);
            rooms.set(Point(8, 5), CARPET);
        }
        let top = base.attic(&mut b, &mut c, rng);
        top.divide(&mut c, rng);
        Self {
            base,
            top,
            floors: [a, b, c],
        }
    }
}
