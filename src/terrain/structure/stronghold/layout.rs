//! StrongholdStructure.generatePieces and StrongholdPieces. The mutable
//! weight pool, last successful selection and pending list belong to one
//! generation attempt, so separate region owners never share them.
use crate::nbt::{Compound, Tag};
use crate::random::{LegacyRandomSource, RandomSource, WorldgenRandom};
use crate::region::ChunkPos;
use Kind::*;

type Box3 = [i32; 6];
type Pos = [i32; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Start,
    Straight,
    Prison,
    Left,
    Right,
    Room,
    StraightStairs,
    Stairs,
    Five,
    Chest,
    Library,
    Portal,
    Filler,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Door {
    Opening,
    Wood,
    Grates,
    Iron,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub(super) kind: Kind,
    pub(super) bb: Box3,
    /// Horizontal data values: south, west, north, east.
    pub(super) face: usize,
    pub(super) depth: i32,
    pub(super) door: Door,
    pub(super) left: bool,
    pub(super) right: bool,
    pub(super) left_high: bool,
    pub(super) right_high: bool,
    pub(super) room_type: i32,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Start => "minecraft:shstart",
            Straight => "minecraft:shs",
            Prison => "minecraft:shph",
            Left => "minecraft:shlt",
            Right => "minecraft:shrt",
            Room => "minecraft:shrc",
            StraightStairs => "minecraft:shssd",
            Stairs => "minecraft:shsd",
            Five => "minecraft:sh5c",
            Chest => "minecraft:shcc",
            Library => "minecraft:shli",
            Portal => "minecraft:shpr",
            Filler => "minecraft:shfc",
        }
    }

    // BoundingBox.orientBox offsets relative to the entrance, then spans.
    fn dimensions(self) -> [i32; 5] {
        match self {
            Start => [0, 0, 5, 11, 5],
            Straight | Chest => [-1, -1, 5, 5, 7],
            Prison => [-1, -1, 9, 5, 11],
            Left | Right => [-1, -1, 5, 5, 5],
            Room => [-4, -1, 11, 7, 11],
            StraightStairs => [-1, -7, 5, 11, 8],
            Stairs => [-1, -7, 5, 11, 5],
            Five => [-4, -3, 10, 9, 11],
            Library => [-4, -1, 14, 11, 15],
            Portal => [-4, -1, 11, 8, 16],
            Filler => [-1, -1, 5, 5, 4],
        }
    }
}

fn orient([x, y, z]: Pos, face: usize, [dx, dy, w, h, d]: [i32; 5]) -> Box3 {
    let [x0, z0, x1, z1] = match face {
        0 => [x + dx, z, x + dx + w - 1, z + d - 1],
        1 => [x - d + 1, z + dx, x, z + dx + w - 1],
        2 => [x + dx, z - d + 1, x + dx + w - 1, z],
        _ => [x, z + dx, x + d - 1, z + dx + w - 1],
    };
    [x0, y + dy, z0, x1, y + dy + h - 1, z1]
}

impl Piece {
    fn new(kind: Kind, bb: Box3, face: usize, depth: i32) -> Self {
        Self {
            kind,
            bb,
            face,
            depth,
            door: Door::Opening,
            left: false,
            right: false,
            left_high: false,
            right_high: false,
            room_type: 0,
        }
    }

    fn intersects(&self, bb: Box3) -> bool {
        (0..3).all(|i| self.bb[i] <= bb[i + 3] && self.bb[i + 3] >= bb[i])
    }

    pub(super) fn world(&self, [x, y, z]: Pos) -> Pos {
        let [x0, y0, z0, x1, _, z1] = self.bb;
        match self.face {
            0 => [x0 + x, y0 + y, z0 + z],
            1 => [x1 - z, y0 + y, z0 + x],
            2 => [x0 + x, y0 + y, z1 - z],
            _ => [x0 + z, y0 + y, z0 + x],
        }
    }

    pub(super) fn length(&self) -> i32 {
        let i = if self.face.is_multiple_of(2) { 2 } else { 0 };
        self.bb[i + 3] - self.bb[i] + 1
    }

    pub(super) fn tall(&self) -> bool {
        self.bb[4] - self.bb[1] >= 6
    }

    pub(super) fn nbt(&self, placed: bool) -> Tag {
        let mut tag = Compound::new();
        tag.insert("id", Tag::String(self.kind.id().into()));
        tag.insert("BB", Tag::IntArray(self.bb.to_vec()));
        tag.insert("O", Tag::Int(self.face as i32));
        tag.insert("GD", Tag::Int(self.depth));
        let door = match self.door {
            Door::Opening => "OPENING",
            Door::Wood => "WOOD_DOOR",
            Door::Grates => "GRATES",
            Door::Iron => "IRON_DOOR",
        };
        tag.insert("EntryDoor", Tag::String(door.into()));
        match self.kind {
            Start | Stairs => {
                tag.insert("Source", Tag::Byte((self.kind == Start).into()));
            }
            Straight => {
                tag.insert("Left", Tag::Byte(self.left.into()));
                tag.insert("Right", Tag::Byte(self.right.into()));
            }
            Five => {
                tag.insert("leftLow", Tag::Byte(self.left.into()));
                tag.insert("leftHigh", Tag::Byte(self.left_high.into()));
                tag.insert("rightLow", Tag::Byte(self.right.into()));
                tag.insert("rightHigh", Tag::Byte(self.right_high.into()));
            }
            Room => {
                tag.insert("Type", Tag::Int(self.room_type));
            }
            Chest => {
                tag.insert("Chest", Tag::Byte(placed.into()));
            }
            Library => {
                tag.insert("Tall", Tag::Byte(self.tall().into()));
            }
            Portal => {
                tag.insert("Mob", Tag::Byte(placed.into()));
            }
            Filler => {
                tag.insert("Steps", Tag::Int(self.length()));
            }
            Left | Right | Prison | StraightStairs => {}
        }
        Tag::Compound(tag)
    }
}

// Weight, maximum count (zero is unlimited), minimum generation depth.
const POOL: [(Kind, i32, u8, i32); 11] = [
    (Straight, 40, 0, 1),
    (Prison, 5, 5, 1),
    (Left, 20, 0, 1),
    (Right, 20, 0, 1),
    (Room, 10, 6, 1),
    (StraightStairs, 5, 5, 1),
    (Stairs, 5, 5, 1),
    (Five, 5, 4, 1),
    (Chest, 5, 4, 1),
    (Library, 10, 2, 5),
    (Portal, 20, 1, 6),
];

struct Layout {
    rng: WorldgenRandom<LegacyRandomSource>,
    pieces: Vec<Piece>,
    pending: Vec<usize>,
    counts: [u8; POOL.len()],
    previous: Option<Kind>,
}

pub(super) fn build(mut seed: i64, source: ChunkPos, flat: bool) -> Vec<Piece> {
    let x = source.x * 16 + 2;
    let z = source.z * 16 + 2;
    loop {
        let mut rng = WorldgenRandom::new(LegacyRandomSource::new(0));
        rng.set_large_feature_seed(seed, source.x, source.z);
        // Direction.Plane.HORIZONTAL draws in north, east, south, west order.
        let face = [2, 3, 0, 1][rng.next_bounded(4) as usize];
        let root = Piece::new(Start, [x, 64, z, x + 4, 74, z + 4], face, 0);
        let mut layout = Layout {
            rng,
            pieces: vec![root],
            pending: Vec::new(),
            counts: [0; POOL.len()],
            previous: None,
        };
        layout.children(root);
        while !layout.pending.is_empty() {
            let slot = layout.rng.next_bounded(layout.pending.len() as i32) as usize;
            let index = layout.pending.remove(slot);
            layout.children(layout.pieces[index]);
        }
        layout.move_below_sea_level(flat);
        if layout.pieces.iter().any(|p| p.kind == Portal) {
            return layout.pieces;
        }
        seed = seed.wrapping_add(1);
    }
}

impl Layout {
    // StrongholdStructure uses the generator's own minimum and sea level.
    fn move_below_sea_level(&mut self, flat: bool) {
        let (minimum, ceiling) = if flat { (0, -63 - 10) } else { (-64, 63 - 10) };
        let low = self.pieces.iter().map(|p| p.bb[1]).min().unwrap();
        let high = self.pieces.iter().map(|p| p.bb[4]).max().unwrap();
        let mut top = high - low + 1 + minimum + 1;
        if top < ceiling {
            top += self.rng.next_bounded(ceiling - top);
        }
        let shift = top - high;
        for piece in &mut self.pieces {
            piece.bb[1] += shift;
            piece.bb[4] += shift;
        }
    }

    fn children(&mut self, p: Piece) {
        let front = p.face;
        let (left, right) = if front.is_multiple_of(2) {
            (1, 3)
        } else {
            (2, 0)
        };
        match p.kind {
            Start | Stairs | StraightStairs | Chest | Prison => self.attach(p, front, 1, 1),
            Straight => {
                self.attach(p, front, 1, 1);
                if p.left {
                    self.attach(p, left, 2, 1);
                }
                if p.right {
                    self.attach(p, right, 2, 1);
                }
            }
            Left | Right => {
                let toward_min = (p.kind == Left) == matches!(front, 2 | 3);
                self.attach(p, if toward_min { left } else { right }, 1, 1);
            }
            Room => {
                self.attach(p, front, 4, 1);
                self.attach(p, left, 4, 1);
                self.attach(p, right, 4, 1);
            }
            Five => {
                // addChildren reverses the vertical offsets for west and north.
                let (low, high) = if matches!(front, 1 | 2) {
                    (5, 3)
                } else {
                    (3, 5)
                };
                self.attach(p, front, 5, 1);
                if p.left {
                    self.attach(p, left, 1, low);
                }
                if p.left_high {
                    self.attach(p, left, 7, high);
                }
                if p.right {
                    self.attach(p, right, 1, low);
                }
                if p.right_high {
                    self.attach(p, right, 7, high);
                }
            }
            Filler | Portal | Library => {}
        }
    }

    fn attach(&mut self, parent: Piece, face: usize, off: i32, up: i32) {
        if parent.depth > 50 {
            return;
        }
        let [x, y, z, x1, _, z1] = parent.bb;
        let foot = match face {
            0 => [x + off, y + up, z1 + 1],
            1 => [x - 1, y + up, z + off],
            2 => [x + off, y + up, z - 1],
            _ => [x1 + 1, y + up, z + off],
        };
        let root = self.pieces[0].bb;
        if (foot[0] - root[0]).abs() > 112 || (foot[2] - root[2]).abs() > 112 {
            return;
        }
        if let Some(piece) = self.select(foot, face, parent.depth + 1, parent.kind == Start) {
            self.pending.push(self.pieces.len());
            self.pieces.push(piece);
        }
    }

    fn select(&mut self, foot: Pos, face: usize, depth: i32, imposed: bool) -> Option<Piece> {
        let mut weight = 0;
        let mut limited = false;
        for (index, &(_, value, limit, _)) in POOL.iter().enumerate() {
            if limit == 0 || self.counts[index] < limit {
                limited |= limit > 0;
                weight += value;
            }
        }
        if !limited {
            return None;
        }
        // The forced first crossing uses neither a quota nor previousPiece.
        if imposed && let Some(piece) = self.trial(Five, foot, face, depth) {
            return Some(piece);
        }
        for _ in 0..5 {
            let mut roll = self.rng.next_bounded(weight);
            for (index, &(kind, value, limit, min_depth)) in POOL.iter().enumerate() {
                if limit != 0 && self.counts[index] >= limit {
                    continue;
                }
                roll -= value;
                if roll >= 0 {
                    continue;
                }
                if self.previous == Some(kind) || depth < min_depth {
                    break;
                }
                // A collision falls through to the next entry on the same roll.
                if let Some(piece) = self.trial(kind, foot, face, depth) {
                    self.previous = Some(kind);
                    if limit != 0 {
                        self.counts[index] += 1;
                    }
                    return Some(piece);
                }
            }
        }
        self.filler(foot, face, depth)
    }

    fn trial(&mut self, kind: Kind, foot: Pos, face: usize, depth: i32) -> Option<Piece> {
        let mut bb = orient(foot, face, kind.dimensions());
        if bb[1] <= 10 {
            return None;
        }
        if self.pieces.iter().any(|p| p.intersects(bb)) {
            if kind != Library {
                return None;
            }
            bb[4] = bb[1] + 5;
            if self.pieces.iter().any(|p| p.intersects(bb)) {
                return None;
            }
        }
        let mut piece = Piece::new(kind, bb, face, depth);
        if kind != Portal {
            piece.door = match self.rng.next_bounded(5) {
                2 => Door::Wood,
                3 => Door::Grates,
                4 => Door::Iron,
                _ => Door::Opening,
            };
        }
        match kind {
            Straight => {
                piece.left = self.rng.next_bounded(2) == 0;
                piece.right = self.rng.next_bounded(2) == 0;
            }
            Room => piece.room_type = self.rng.next_bounded(5),
            Five => {
                piece.left = self.rng.next_boolean();
                piece.left_high = self.rng.next_boolean();
                piece.right = self.rng.next_boolean();
                piece.right_high = self.rng.next_bounded(3) > 0;
            }
            _ => {}
        }
        Some(piece)
    }

    fn filler(&self, foot: Pos, face: usize, depth: i32) -> Option<Piece> {
        let mut dims = Filler.dimensions();
        let full = orient(foot, face, dims);
        let first = self.pieces.iter().find(|p| p.intersects(full))?;
        if full[1] <= 1 || first.bb[1] != full[1] {
            return None;
        }
        // The last slice intentionally extends into the first collision.
        for length in [2, 1] {
            dims[4] = length;
            if !first.intersects(orient(foot, face, dims)) {
                dims[4] += 1;
                return Some(Piece::new(Filler, orient(foot, face, dims), face, depth));
            }
        }
        None
    }
}
