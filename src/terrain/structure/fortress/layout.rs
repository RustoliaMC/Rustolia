//! Nether fortress piece selection. Each in-progress start owns its weights
//! and limits, including the previous piece shared by both branch pools.
use super::*;
use Kind::*;
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    Bridge,
    Crossing,
    Room,
    Stairs,
    Throne,
    Entrance,
    Corridor,
    Junction,
    Right,
    Left,
    Ramp,
    Balcony,
    Stalk,
    Filler,
}
#[derive(Debug, Copy, Clone)]
pub(super) struct Piece {
    pub(super) kind: Kind,
    pub(super) bb: [i32; 6],
    pub(super) face: usize,
    pub(super) depth: i32,
    pub(super) chest: bool,
    pub(super) seed: i32,
}
impl Kind {
    pub(super) const FIXED: [Self; 13] = [
        Bridge, Crossing, Room, Stairs, Throne, Entrance, Corridor, Junction, Right, Left, Ramp,
        Balcony, Stalk,
    ];
    pub(super) fn id(self) -> &'static str {
        match self {
            Bridge => "minecraft:nebs",
            Crossing => "minecraft:nebcr",
            Room => "minecraft:nerc",
            Stairs => "minecraft:nesr",
            Throne => "minecraft:nemt",
            Entrance => "minecraft:nece",
            Corridor => "minecraft:nesc",
            Junction => "minecraft:nescsc",
            Right => "minecraft:nescrt",
            Left => "minecraft:nesclt",
            Ramp => "minecraft:neccs",
            Balcony => "minecraft:nectb",
            Stalk => "minecraft:necsr",
            Filler => "minecraft:nebef",
        }
    }
    // Local horizontal and vertical offsets followed by width, height, length.
    pub(super) fn dimensions(self) -> [i32; 5] {
        match self {
            Bridge => [-1, -3, 5, 10, 19],
            Crossing => [-8, -3, 19, 10, 19],
            Room => [-2, 0, 7, 9, 7],
            Stairs => [-2, 0, 7, 11, 7],
            Throne => [-2, 0, 7, 8, 9],
            Entrance | Stalk => [-5, -3, 13, 14, 13],
            Corridor | Junction | Right | Left => [-1, 0, 5, 7, 5],
            Ramp => [-1, -7, 5, 14, 10],
            Balcony => [-3, 0, 9, 7, 9],
            Filler => [-1, -3, 5, 10, 8],
        }
    }
    fn bounds(self, [x, y, z]: Pos, face: usize) -> [i32; 6] {
        let [dx, dy, w, h, d] = self.dimensions();
        let [x0, z0, x1, z1] = match face {
            0 => [x + dx, z, x + dx + w - 1, z + d - 1],
            1 => [x - d + 1, z + dx, x, z + dx + w - 1],
            2 => [x + dx, z - d + 1, x + dx + w - 1, z],
            _ => [x, z + dx, x + d - 1, z + dx + w - 1],
        };
        [x0, y + dy, z0, x1, y + dy + h - 1, z1]
    }
}
impl Piece {
    pub(super) fn world(&self, [x, y, z]: Pos) -> Pos {
        let [x0, y0, z0, x1, _, z1] = self.bb;
        match self.face {
            0 => [x0 + x, y0 + y, z0 + z],
            1 => [x1 - z, y0 + y, z0 + x],
            2 => [x0 + x, y0 + y, z1 - z],
            _ => [x0 + z, y0 + y, z0 + x],
        }
    }
    pub(super) fn nbt(&self, placed: bool) -> Tag {
        let mut c = Compound::new();
        c.insert("BB", Tag::IntArray(self.bb.to_vec()));
        c.insert("id", Tag::String(self.kind.id().into()));
        c.insert("O", Tag::Int(self.face as i32));
        if self.kind == Filler {
            c.insert("Seed", Tag::Int(self.seed));
        }
        c.insert("GD", Tag::Int(self.depth));
        if matches!(self.kind, Left | Right) {
            c.insert("Chest", Tag::Byte(i8::from(self.chest && !placed)));
        }
        if self.kind == Throne {
            c.insert("Mob", Tag::Byte(i8::from(placed)));
        }
        Tag::Compound(c)
    }
}

// Entries are (piece type, weight, placement limit). Bridge and Corridor
// are unrestricted, but cannot keep a pool alive once all limits are hit.
const BRIDGES: [(Kind, i32, u8); 6] = [
    (Bridge, 30, 0),
    (Crossing, 10, 4),
    (Room, 10, 4),
    (Stairs, 10, 3),
    (Throne, 5, 2),
    (Entrance, 5, 1),
];
const CASTLE: [(Kind, i32, u8); 7] = [
    (Corridor, 25, 0),
    (Junction, 15, 5),
    (Right, 5, 10),
    (Left, 5, 10),
    (Ramp, 10, 3),
    (Balcony, 7, 2),
    (Stalk, 5, 2),
];

struct Layout {
    pieces: Vec<Piece>,
    pending: Vec<usize>,
    counts: [u8; 13],
    previous: Option<Kind>,
    rng: WorldgenRandom<LegacyRandomSource>,
}

pub(super) fn build(mut rng: WorldgenRandom<LegacyRandomSource>, source: ChunkPos) -> Vec<Piece> {
    let face = [2, 3, 0, 1][rng.next_bounded(4) as usize];
    let x = source.x * 16 + 2;
    let z = source.z * 16 + 2;
    let root = Piece {
        kind: Crossing,
        bb: [x, 64, z, x + 18, 73, z + 18],
        face,
        depth: 0,
        chest: false,
        seed: 0,
    };
    let mut layout = Layout {
        pieces: vec![root],
        pending: Vec::new(),
        counts: [0; 13],
        previous: None,
        rng,
    };
    layout.children(root);
    while !layout.pending.is_empty() {
        let slot = layout.rng.next_bounded(layout.pending.len() as i32) as usize;
        let i = layout.pending.remove(slot);
        layout.children(layout.pieces[i]);
    }
    let bottom = layout.pieces.iter().map(|p| p.bb[1]).min().unwrap();
    let top = layout.pieces.iter().map(|p| p.bb[4]).max().unwrap();
    let span = 70 - 48 - (top - bottom);
    let shift = 48 - bottom
        + if span > 1 {
            layout.rng.next_bounded(span)
        } else {
            0
        };
    for p in &mut layout.pieces {
        p.bb[1] += shift;
        p.bb[4] += shift;
    }
    layout.pieces
}

impl Layout {
    fn children(&mut self, parent: Piece) {
        let front = parent.face;
        let (left, right) = if front.is_multiple_of(2) {
            (1, 3)
        } else {
            (2, 0)
        };
        match parent.kind {
            Crossing | Room | Junction => {
                let (off, up) = match parent.kind {
                    Crossing => (8, 3),
                    Room => (2, 0),
                    _ => (1, 0),
                };
                for face in [front, left, right] {
                    self.attach(parent, face, off, up, parent.kind == Junction);
                }
            }
            Bridge => self.attach(parent, front, 1, 3, false),
            Stairs => self.attach(parent, right, 2, 6, false),
            Corridor | Ramp => self.attach(parent, front, 1, 0, true),
            Left => self.attach(parent, left, 1, 0, true),
            Right => self.attach(parent, right, 1, 0, true),
            Balcony => {
                let off = if matches!(front, 1 | 2) { 5 } else { 1 };
                for face in [left, right] {
                    let castle = self.rng.next_bounded(8) > 0;
                    self.attach(parent, face, off, 0, castle);
                }
            }
            Entrance | Stalk => {
                self.attach(parent, front, 5, 3, true);
                if parent.kind == Stalk {
                    self.attach(parent, front, 5, 11, true);
                }
            }
            Throne | Filler => {}
        }
    }
    fn attach(&mut self, parent: Piece, face: usize, off: i32, up: i32, castle: bool) {
        let [x, y, z, x1, _, z1] = parent.bb;
        let foot = match face {
            0 => [x + off, y + up, z1 + 1],
            1 => [x - 1, y + up, z + off],
            2 => [x + off, y + up, z - 1],
            _ => [x1 + 1, y + up, z + off],
        };
        let origin = self.pieces[0].bb;
        if (foot[0] - origin[0]).abs() > 112 || (foot[2] - origin[2]).abs() > 112 {
            // A successful end filler here still consumes its random seed.
            // generateAndAddPiece returns it without adding it to the builder.
            self.trial(Filler, foot, face, parent.depth);
            return;
        }
        let depth = parent.depth + 1;
        let child = self
            .select(foot, face, depth, castle)
            .or_else(|| self.trial(Filler, foot, face, depth));
        if let Some(p) = child {
            self.pending.push(self.pieces.len());
            self.pieces.push(p);
        }
    }
    fn select(&mut self, foot: Pos, face: usize, depth: i32, castle: bool) -> Option<Piece> {
        let pool: &[_] = if castle { &CASTLE } else { &BRIDGES };
        if depth > 30
            || !pool
                .iter()
                .any(|&(kind, _, limit)| self.counts[kind as usize] < limit)
        {
            return None;
        }
        let mut total = 0;
        for &(kind, weight, limit) in pool {
            if limit == 0 || self.counts[kind as usize] < limit {
                total += weight;
            }
        }
        for _ in 0..5 {
            let mut draw = self.rng.next_bounded(total);
            for &(kind, weight, limit) in pool {
                if limit > 0 && self.counts[kind as usize] >= limit {
                    continue;
                }
                draw -= weight;
                if draw >= 0 {
                    continue;
                }
                if self.previous == Some(kind) && !matches!(kind, Bridge | Corridor | Ramp) {
                    break;
                }
                // A collision continues down the remaining weighted list.
                if let Some(child) = self.trial(kind, foot, face, depth) {
                    self.previous = Some(kind);
                    if limit > 0 {
                        self.counts[kind as usize] += 1;
                    }
                    return Some(child);
                }
            }
        }
        None
    }
    fn trial(&mut self, kind: Kind, foot: Pos, face: usize, depth: i32) -> Option<Piece> {
        let bb = kind.bounds(foot, face);
        if bb[1] <= 10
            || self
                .pieces
                .iter()
                .any(|p| (0..3).all(|i| bb[i] <= p.bb[i + 3] && bb[i + 3] >= p.bb[i]))
        {
            return None;
        }
        let chest = matches!(kind, Left | Right) && self.rng.next_bounded(3) == 0;
        let seed = if kind == Filler {
            self.rng.next_int()
        } else {
            0
        };
        Some(Piece {
            kind,
            bb,
            face,
            depth,
            chest,
            seed,
        })
    }
}
