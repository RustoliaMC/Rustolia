//! Local piece coordinates rotate with the building. Clip every operation
//! to this destination chunk, including the portions outside the piece box.
use super::*;
use Material::*;
use rooms::Cell;

#[derive(Copy, Clone)]
pub(super) enum Material {
    Gray,
    Brick,
    Dark,
    Lamp,
    Gold,
    Sponge,
    Water,
    Air,
    Flood,
    Ceiling,
}

pub(super) struct Builder<'a> {
    start: &'a Start,
    level: site::Level<'a>,
    ticks: &'a mut Vec<SpringTick>,
    palette: [u32; 8],
    clip: [i32; 4],
    offset: Pos,
    pub(super) elders: Vec<Compound>,
}

impl<'a> Builder<'a> {
    pub(super) fn new(
        start: &'a Start,
        registry: &'a RegistrySnapshot,
        cells: &'a mut SurfaceChunk,
        chunk: ChunkPos,
        ticks: &'a mut Vec<SpringTick>,
        placement: Option<crate::terrain::structure::SurfacePlacement<'a>>,
    ) -> io::Result<Self> {
        let id = |name| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing monument block state"))
        };
        let palette = [
            id("minecraft:prismarine")?,
            id("minecraft:prismarine_bricks")?,
            id("minecraft:dark_prismarine")?,
            id("minecraft:sea_lantern")?,
            id("minecraft:gold_block")?,
            id("minecraft:wet_sponge")?,
            id("minecraft:water")?,
            id("minecraft:air")?,
        ];
        let [west, _, north, ..] = monument_box(start.source);
        let (dx, dz) = ((chunk.x << 4) - west, (chunk.z << 4) - north);
        let (x, z) = match start.direction {
            0 => (dx, 42 - dz),
            1 => (dz, dx),
            2 => (dx, dz),
            _ => (dz, 42 - dx),
        };
        let mut level = site::Level::new(cells, registry)?;
        level.placement = placement;
        Ok(Self {
            start,
            level,
            ticks,
            palette,
            clip: [x, z, x + 15, z + 15],
            offset: [0; 3],
            elders: vec![],
        })
    }

    pub(super) fn room(&mut self, room: &Room, layout: &Layout, rng: &mut impl RandomSource) {
        self.offset = room.origin;
        if !self.intersects(0, 0, room.width - 1, room.depth - 1) {
            return;
        }
        let i = room.index;
        let a = layout.cells[i];
        let at = |n| layout.cells[i + n];
        match room.shape {
            Shape::Entry => self.entry(a),
            Shape::Core => self.core(),
            Shape::X => self.double_x(i >= 25, a, at(1)),
            Shape::Y => self.double_y(i >= 25, a, at(25)),
            Shape::Z => self.double_z(i >= 25, a, at(5)),
            Shape::XY => self.double_xy(i >= 25, a, at(1), at(25), at(26)),
            Shape::YZ => self.double_yz(i >= 25, a, at(5), at(25), at(30)),
            Shape::Simple(design) => self.simple(i >= 25, a, design, rng),
            Shape::Sponge => self.sponges(i >= 25, a, rng),
            Shape::Wing(design) => self.wing_room(design),
            Shape::Penthouse => self.penthouse(),
        }
    }

    pub(super) fn intersects(&self, x: i32, z: i32, x1: i32, z1: i32) -> bool {
        let [u, _, v] = self.offset;
        let [a, b, c, d] = self.clip;
        x + u <= c && z + v <= d && x1 + u >= a && z1 + v >= b
    }
    fn world(&self, [x, y, z]: Pos) -> Pos {
        let [u, h, v] = self.offset;
        self.start.world([x + u, y + h, z + v])
    }
    pub(super) fn elder(&mut self, x: i32, y: i32, z: i32) {
        if self.intersects(x, z, x, z) {
            let mut request = StructureSpawn {
                id: "minecraft:elder_guardian",
                block: self.world([x, y, z]),
            }
            .request_nbt();
            if self.level.spawn(&mut request) {
                self.elders.push(request);
            }
        }
    }
    pub(super) fn support(&mut self, x: i32, z: i32) {
        if !self.intersects(x, z, x, z) {
            return;
        }
        let mut pos = self.world([x, 0, z]);
        let brick = self.palette[Brick as usize];
        self.level.set(pos, brick);
        pos[1] -= 1;
        while pos[1] > -63 && self.level.replaceable(pos) {
            self.level.set(pos, brick);
            pos[1] -= 1;
        }
    }
    pub(super) fn fill(&mut self, material: Material, [x0, y0, z0, x1, y1, z1]: [i32; 6]) {
        let [a, b, c, d] = self.clip;
        let [u, _, v] = self.offset;
        let x0 = x0.max(a - u);
        let x1 = x1.min(c - u);
        let z0 = z0.max(b - v);
        let z1 = z1.min(d - v);
        if x1 < x0 || z1 < z0 {
            return;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    let pos = self.world([x, y, z]);
                    let block = match material {
                        Flood => {
                            if matches!(
                                self.level.name(self.level.get(pos)),
                                "minecraft:water"
                                    | "minecraft:ice"
                                    | "minecraft:packed_ice"
                                    | "minecraft:blue_ice"
                            ) {
                                continue;
                            }
                            if pos[1] >= 63 { Air } else { Water }
                        }
                        Ceiling => {
                            if self.level.get(pos) != self.palette[Water as usize] {
                                continue;
                            }
                            Gray
                        }
                        other => other,
                    };
                    let state = self.palette[block as usize];
                    self.level.set(pos, state);
                    if matches!(block, Water) {
                        self.ticks.push(SpringTick::immediate(pos, state));
                    }
                }
            }
        }
    }
    pub(super) fn point(&mut self, m: Material, x: i32, y: i32, z: i32) {
        self.fill(m, [x, y, z, x, y, z]);
    }
    pub(super) fn floor(&mut self, x: i32, z: i32, cell: Cell) {
        if !cell.open(rooms::DOWN) {
            self.fill(Gray, [x, 0, z, x + 7, 0, z + 7]);
            return;
        }
        for off in [0, 5] {
            self.fill(Gray, [x + off, 0, z, x + off + 2, 0, z + 7]);
            self.fill(Gray, [x + 3, 0, z + off, x + 4, 0, z + off + 2]);
        }
        for off in [2, 5] {
            self.fill(Brick, [x + 3, 0, z + off, x + 4, 0, z + off]);
            self.fill(Brick, [x + off, 0, z + 3, x + off, 0, z + 4]);
        }
    }
}
