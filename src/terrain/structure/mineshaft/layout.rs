//! MineshaftPieces builds depth first. Side tunnels consume an extra level
//! of depth, so replacing recursion with breadth-first sampling changes both
//! the graph and every subsequent random choice.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Room,
    Crossing {
        upper: bool,
    },
    Stairs,
    Corridor {
        sections: i32,
        rails: bool,
        spiders: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Face {
    South,
    West,
    North,
    East,
}
use Face::*;

pub(super) type Bounds = [i32; 6];
pub(super) const SIDES: [Face; 4] = [North, South, West, East];

impl Face {
    pub(super) fn along_x(self) -> bool {
        matches!(self, East | West)
    }

    fn opposite(self) -> Self {
        match self {
            North => South,
            South => North,
            East => West,
            West => East,
        }
    }

    fn out(self, [x, y, z, x1, _, z1]: Bounds, side: i32, up: i32) -> Pos {
        let y = y + up;
        match self {
            North => [x + side, y, z - 1],
            South => [x + side, y, z1 + 1],
            West => [x - 1, y, z + side],
            East => [x1 + 1, y, z + side],
        }
    }

    fn bounds(self, [x, y, z]: Pos, last: i32, lo: i32, hi: i32, pad: i32) -> Bounds {
        match self {
            North => [x - pad, y + lo, z - last, x + 2 + pad, y + hi, z],
            South => [x - pad, y + lo, z, x + 2 + pad, y + hi, z + last],
            West => [x - last, y + lo, z - pad, x, y + hi, z + 2 + pad],
            East => [x, y + lo, z - pad, x + last, y + hi, z + 2 + pad],
        }
    }

    fn entrance(self, room: Bounds, mut child: Bounds) -> Bounds {
        let axis = if self.along_x() { 0 } else { 2 };
        child[axis] = if matches!(self, West | North) {
            room[axis]
        } else {
            room[3 + axis] - 1
        };
        child[axis + 3] = child[axis] + 1;
        child
    }
}

#[derive(Clone, Copy)]
pub(super) struct Piece {
    pub bb: Bounds,
    pub face: Face,
    pub kind: Kind,
    depth: i32,
}

impl Piece {
    pub(super) fn world(self, [x, y, z]: Pos) -> Pos {
        if matches!(self.kind, Kind::Crossing { .. } | Kind::Room) {
            return [x, y, z];
        }
        let [x0, y0, z0, x1, _, z1] = self.bb;
        match self.face {
            North => [x0 + x, y0 + y, z1 - z],
            South => [x0 + x, y0 + y, z0 + z],
            West => [x1 - z, y0 + y, z0 + x],
            East => [x0 + z, y0 + y, z0 + x],
        }
    }

    pub(super) fn nbt(&self, mesa: bool, entrances: &[Bounds], spawner: bool, stock: bool) -> Tag {
        let mut tag = Compound::new();
        let orientation = if matches!(self.kind, Kind::Crossing { .. } | Kind::Room) {
            -1
        } else {
            self.face as i32
        };
        tag.insert("BB", Tag::IntArray(self.bb.to_vec()));
        tag.insert("O", Tag::Int(orientation));
        tag.insert("GD", Tag::Int(self.depth));
        tag.insert("MST", Tag::Int(mesa.into()));
        let id = match self.kind {
            Kind::Room => {
                tag.insert(
                    "Entrances",
                    Tag::List(
                        entrances
                            .iter()
                            .map(|b| Tag::IntArray(b.to_vec()))
                            .collect(),
                    ),
                );
                "minecraft:msroom"
            }
            Kind::Crossing { upper } => {
                tag.insert("tf", Tag::Byte(upper.into()));
                // Stock writes a horizontal direction byte. Orientation O
                // remains an int, including the sentinel for a crossing.
                let direction = if stock {
                    Tag::Byte(self.face as i8)
                } else {
                    Tag::Int(self.face as i32)
                };
                tag.insert("D", direction);
                "minecraft:mscrossing"
            }
            Kind::Stairs => "minecraft:msstairs",
            Kind::Corridor {
                rails,
                spiders,
                sections,
            } => {
                tag.insert("hr", Tag::Byte(rails.into()));
                tag.insert("sc", Tag::Byte(spiders.into()));
                tag.insert("hps", Tag::Byte(spawner.into()));
                tag.insert("Num", Tag::Int(sections));
                "minecraft:mscorridor"
            }
        };
        tag.insert("id", Tag::String(id.into()));
        Tag::Compound(tag)
    }
}

#[derive(Clone)]
pub(super) struct Graph {
    pub pieces: Vec<Piece>,
    pub entrances: Vec<Bounds>,
    pub bounds: Bounds,
    random: WorldgenRandom<LegacyRandomSource>,
}

impl Graph {
    pub(super) fn build(seed: i64, source: ChunkPos) -> Self {
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(seed, source.x, source.z);
        random.next_double();
        let x = source.x * 16 + 2;
        let z = source.z * 16 + 2;
        let bounds = [
            x,
            50,
            z,
            x + 7 + random.next_bounded(6),
            54 + random.next_bounded(6),
            z + 7 + random.next_bounded(6),
        ];
        let first = Piece {
            bb: bounds,
            face: South,
            depth: 0,
            kind: Kind::Room,
        };
        let mut graph = Self {
            pieces: vec![first],
            entrances: vec![],
            bounds,
            random,
        };
        let space = (bounds[4] - bounds[1] - 3).max(1);
        for face in SIDES {
            let side = if face.along_x() { 2 } else { 0 };
            let span = bounds[side + 3] - bounds[side] + 1;
            let mut at = 0;
            while at < span {
                at += graph.random.next_bounded(span);
                if at + 3 > span {
                    break;
                }
                let pos = face.out(bounds, at, 1 + graph.random.next_bounded(space));
                if let Some(child) = graph.attach(pos, face, 0) {
                    graph.entrances.push(face.entrance(bounds, child));
                }
                at += 4;
            }
        }
        graph
    }

    pub(super) fn adjust(&mut self, terrain: &TerrainSampler, mesa: bool) -> i32 {
        let settings = terrain.settings();
        let level = settings.sea_level;
        let bounds = self.bounds;
        let dy = if mesa {
            let center = |i: usize| bounds[i] + (bounds[i + 3] - bounds[i] + 1) / 2;
            let top = terrain.base_height(center(0), center(2), |b| b != BaseBlock::Air);
            let target = if top <= level {
                level
            } else {
                level + self.random.next_bounded(top - level + 1)
            };
            target - center(1)
        } else {
            let mut top = bounds[4] - bounds[1] + 1 + terrain.generator_min_y() + 1;
            if top < level - 10 {
                top += self.random.next_bounded(level - 10 - top);
            }
            top - bounds[4]
        };
        for bb in self
            .pieces
            .iter_mut()
            .map(|p| &mut p.bb)
            .chain(&mut self.entrances)
            .chain([&mut self.bounds])
        {
            bb[1] += dy;
            bb[4] += dy;
        }
        dy
    }

    fn clear(&self, b: Bounds) -> bool {
        !self
            .pieces
            .iter()
            .any(|p| (0..3).all(|i| p.bb[i] <= b[i + 3] && p.bb[i + 3] >= b[i]))
    }

    fn attach(&mut self, at: Pos, face: Face, parent: i32) -> Option<Bounds> {
        let start = self.pieces[0].bb;
        if parent > 8 || at[0].abs_diff(start[0]) > 80 || at[2].abs_diff(start[2]) > 80 {
            return None;
        }
        let depth = parent + 1;
        let (kind, bb) = match self.random.next_bounded(100) {
            80.. => {
                let upper = self.random.next_bounded(4) == 0;
                (
                    Kind::Crossing { upper },
                    face.bounds(at, 4, 0, if upper { 6 } else { 2 }, 1),
                )
            }
            70..=79 => (Kind::Stairs, face.bounds(at, 8, -5, 2, 0)),
            _ => {
                let length = 2 + self.random.next_bounded(3);
                let (sections, bb) = (1..=length).rev().find_map(|n| {
                    let bb = face.bounds(at, n * 5 - 1, 0, 2, 0);
                    self.clear(bb).then_some((n, bb))
                })?;
                let rails = self.random.next_bounded(3) == 0;
                let spiders = !rails && self.random.next_bounded(23) == 0;
                (
                    Kind::Corridor {
                        sections,
                        rails,
                        spiders,
                    },
                    bb,
                )
            }
        };
        if !matches!(kind, Kind::Corridor { .. }) && !self.clear(bb) {
            return None;
        }
        self.pieces.push(Piece {
            bb,
            kind,
            face,
            depth,
        });
        for i in 0..3 {
            self.bounds[i] = self.bounds[i].min(bb[i]);
            self.bounds[3 + i] = self.bounds[3 + i].max(bb[3 + i]);
        }
        match kind {
            Kind::Room => unreachable!(),
            Kind::Stairs => {
                self.attach(face.out(bb, 0, 0), face, depth);
            }
            Kind::Crossing { upper } => {
                for dir in SIDES {
                    if dir != face.opposite() {
                        self.attach(dir.out(bb, 1, 0), dir, depth);
                    }
                }
                if upper {
                    for dir in [North, West, East, South] {
                        if self.random.next_boolean() {
                            self.attach(dir.out(bb, 1, 4), dir, depth);
                        }
                    }
                }
            }
            Kind::Corridor { sections, .. } => {
                let side = if face.along_x() {
                    [North, South]
                } else {
                    [West, East]
                };
                let end = self.random.next_bounded(4);
                let up = self.random.next_bounded(3) - 1;
                let (next, shift) = if end <= 1 {
                    (face, 0)
                } else {
                    (
                        side[(end - 2) as usize],
                        if matches!(face, South | East) {
                            sections * 5 - 4
                        } else {
                            0
                        },
                    )
                };
                self.attach(next.out(bb, shift, up), next, depth);
                if depth < 8 {
                    let mut shift = 3;
                    while shift + 3 < sections * 5 {
                        if let Some(dir) = side.get(self.random.next_bounded(5) as usize) {
                            self.attach(dir.out(bb, shift, 0), *dir, depth + 1);
                        }
                        shift += 5;
                    }
                }
            }
        }
        Some(bb)
    }
}

#[test]
fn crossing_direction_tag_is_a_byte_only_in_stock_starts() {
    for face in SIDES {
        let piece = Piece {
            bb: [0, -2, 3, 4, 5, 6],
            face,
            kind: Kind::Crossing { upper: true },
            depth: 7,
        };
        for (stock, tag) in [
            (true, Tag::Byte(face as i8)),
            (false, Tag::Int(face as i32)),
        ] {
            let Tag::Compound(data) = piece.nbt(false, &[], false, stock) else {
                panic!("expected a crossing");
            };
            assert_eq!(data.get("D"), Some(&tag));
            assert_eq!(data.get("O"), Some(&Tag::Int(-1)));
        }
    }
}
