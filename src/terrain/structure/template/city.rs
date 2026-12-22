//! End city piece layout. Each recursive branch is assembled separately.
//! The first intersecting older piece controls admission of the entire branch.
use super::*;

pub const VANILLA_CITIES: &str = "target/registry/cities.bin";
const SET: &str = "minecraft:end_cities";

pub struct CityCatalog {
    pub(super) templates: BTreeMap<String, Template>,
    pub(super) solid: Vec<bool>,
}

#[derive(Clone, Copy)]
pub(super) struct CityPiece<'a> {
    pub solid: &'a [bool],
    pub tag: i32,
    pub overwrite: bool,
}

impl<'a> StructurePlan<'a> {
    pub fn end_city_start(
        &self,
        terrain: &TerrainSampler,
        source: ChunkPos,
    ) -> io::Result<Option<TemplateStart<'a>>> {
        if !self.uses(terrain)
            || source.x.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
            || source.z.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK + 9
        {
            return Err(invalid("incompatible terrain sampler or End city source"));
        }
        let Some(set) = self.set(SET) else {
            return Ok(None);
        };
        if !self.matches(set, source) {
            return Ok(None);
        }
        let [entry] = set.entries.as_slice() else {
            return Err(invalid("unsupported End city selection"));
        };
        let kind = TemplateKind::EndCity;
        if entry.name != kind.name() || terrain.preset() != BiomePreset::End {
            return Err(invalid("invalid End city settings"));
        }
        let catalog = self
            .cities
            .ok_or_else(|| invalid("missing End city templates"))?;
        let x = (source.x << 4) + 7;
        let z = (source.z << 4) + 7;
        // End biome selection is independent of altitude.
        let mut resolver = self.sampler.resolver();
        if !entry.accepts_biome(resolver.biome_quart([x >> 2, 0, z >> 2])) {
            return Ok(None);
        }
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(self.seed, source.x, source.z);
        let rotation = random.next_bounded(4) as usize;
        let [dx, dz] = [[5, 5], [-5, 5], [-5, -5], [5, -5]][rotation];
        let mut y = 127;
        for [u, v] in [[x, z], [x + dx, z], [x, z + dz], [x + dx, z + dz]] {
            let top = terrain
                .base_column(u, v)
                .iter()
                .rposition(|b| b.block != BaseBlock::Air);
            let Some(top) = top.filter(|&h| h >= 60) else {
                return Ok(None);
            };
            y = y.min(top as i32);
        }
        let mut layout = Layout {
            catalog,
            random,
            ship: false,
        };
        let pieces = layout.build([x, y, z], rotation);
        let start = TemplateStart {
            kind,
            source,
            seed: self.seed,
            step: entry.step,
            index: entry.index,
            pieces,
        };
        Ok(self.permit_template(&start).then_some(start))
    }
}

enum Branch {
    Tower,
    Fat,
    House(Pos),
    Bridge,
}
struct Layout<'a> {
    catalog: &'a CityCatalog,
    random: WorldgenRandom<LegacyRandomSource>,
    ship: bool,
}

const TOWER: [(usize, Pos); 4] = [
    (0, [1, -1, 0]),
    (1, [6, -1, 1]),
    (3, [0, -1, 5]),
    (2, [5, -1, 6]),
];
const FAT: [(usize, Pos); 4] = [
    (0, [4, -1, 0]),
    (1, [12, -1, 4]),
    (3, [0, -1, 8]),
    (2, [8, -1, 12]),
];

impl<'a> Layout<'a> {
    fn build(&mut self, origin: Pos, rotation: usize) -> Vec<Piece<'a>> {
        let root = self.piece("base_floor", origin, rotation, true);
        let mut pieces = vec![root.clone()];
        let second = self.add(&mut pieces, &root, [-1, 0, -1], "second_floor_1", 0, false);
        let third = self.add(&mut pieces, &second, [-1, 4, -1], "third_floor_1", 0, false);
        let roof = self.add(&mut pieces, &third, [-1, 8, -1], "third_roof", 0, true);
        self.branch(&mut pieces, &roof, 1, Branch::Tower);
        pieces
    }

    fn piece(&self, name: &str, origin: Pos, rotation: usize, overwrite: bool) -> Piece<'a> {
        Piece {
            template: &self.catalog.templates[name],
            origin,
            rotation,
            base: Some(origin[1]),
            ruin: None,
            mirror: mansion::Mirror::None,
            city: Some(CityPiece {
                tag: 0,
                overwrite,
                solid: &self.catalog.solid,
            }),
        }
    }

    fn add(
        &self,
        out: &mut Vec<Piece<'a>>,
        parent: &Piece<'a>,
        offset: Pos,
        name: &str,
        turn: usize,
        overwrite: bool,
    ) -> Piece<'a> {
        let child = self.piece(
            name,
            parent.transform(offset),
            (parent.rotation + turn) % 4,
            overwrite,
        );
        out.push(child.clone());
        child
    }

    fn branch(
        &mut self,
        out: &mut Vec<Piece<'a>>,
        parent: &Piece<'a>,
        depth: i32,
        branch: Branch,
    ) -> bool {
        if depth > 8 {
            return false;
        }
        let mut children = Vec::new();
        let accepted = match branch {
            Branch::House(offset) => self.house(&mut children, parent, depth, offset),
            Branch::Tower => self.tower(&mut children, parent, depth),
            Branch::Fat => self.fat(&mut children, parent, depth),
            Branch::Bridge => self.bridge(&mut children, parent, depth),
        };
        if !accepted {
            return false;
        }
        let tag = self.random.next_int();
        for child in &mut children {
            child.city.as_mut().unwrap().tag = tag;
            let bb = child.bounds();
            let collision = out.iter().find(|old| {
                let other = old.bounds();
                (0..3).all(|i| bb[i] <= other[i + 3] && other[i] <= bb[i + 3])
            });
            if collision.is_some_and(|p| p.city.unwrap().tag != parent.city.unwrap().tag) {
                return false;
            }
        }
        out.extend(children);
        true
    }

    fn house(
        &mut self,
        out: &mut Vec<Piece<'a>>,
        parent: &Piece<'a>,
        depth: i32,
        offset: Pos,
    ) -> bool {
        let base = self.add(out, parent, offset, "base_floor", 0, true);
        let count = self.random.next_bounded(3);
        if count == 0 {
            self.add(out, &base, [-1, 4, -1], "base_roof", 0, true);
            return true;
        }
        let second = self.add(out, &base, [-1, 0, -1], "second_floor_2", 0, false);
        let roof = if count == 1 {
            self.add(out, &second, [-1, 8, -1], "second_roof", 0, false)
        } else {
            let third = self.add(out, &second, [-1, 4, -1], "third_floor_2", 0, false);
            self.add(out, &third, [-1, 8, -1], "third_roof", 0, true)
        };
        self.branch(out, &roof, depth + 1, Branch::Tower);
        true
    }

    fn bridges(
        &mut self,
        out: &mut Vec<Piece<'a>>,
        parent: &Piece<'a>,
        depth: i32,
        options: [(usize, Pos); 4],
    ) {
        for (turn, offset) in options {
            if self.random.next_boolean() {
                let end = self.add(out, parent, offset, "bridge_end", turn, true);
                self.branch(out, &end, depth + 1, Branch::Bridge);
            }
        }
    }

    fn tower(&mut self, out: &mut Vec<Piece<'a>>, parent: &Piece<'a>, depth: i32) -> bool {
        let offset = [
            3 + self.random.next_bounded(2),
            -3,
            3 + self.random.next_bounded(2),
        ];
        let base = self.add(out, parent, offset, "tower_base", 0, true);
        let mut top = self.add(out, &base, [0, 7, 0], "tower_piece", 0, true);
        let mut bridge = (self.random.next_bounded(3) == 0).then(|| top.clone());
        let height = 1 + self.random.next_bounded(3);
        for i in 0..height {
            top = self.add(out, &top, [0, 4, 0], "tower_piece", 0, true);
            if i + 1 < height && self.random.next_boolean() {
                bridge = Some(top.clone());
            }
        }
        if let Some(anchor) = bridge {
            self.bridges(out, &anchor, depth, TOWER);
        } else if depth != 7 {
            return self.branch(out, &top, depth + 1, Branch::Fat);
        }
        self.add(out, &top, [-1, 4, -1], "tower_top", 0, true);
        true
    }

    fn fat(&mut self, out: &mut Vec<Piece<'a>>, parent: &Piece<'a>, depth: i32) -> bool {
        let base = self.add(out, parent, [-3, 4, -3], "fat_tower_base", 0, true);
        let mut top = self.add(out, &base, [0, 4, 0], "fat_tower_middle", 0, true);
        for _ in 0..2 {
            if self.random.next_bounded(3) == 0 {
                break;
            }
            top = self.add(out, &top, [0, 8, 0], "fat_tower_middle", 0, true);
            self.bridges(out, &top, depth, FAT);
        }
        self.add(out, &top, [-2, 8, -2], "fat_tower_top", 0, true);
        true
    }

    fn bridge(&mut self, out: &mut Vec<Piece<'a>>, parent: &Piece<'a>, depth: i32) -> bool {
        let length = self.random.next_bounded(4) + 1;
        let mut last = self.add(out, parent, [0, 0, -4], "bridge_piece", 0, true);
        out.last_mut().unwrap().city.as_mut().unwrap().tag = -1;
        let mut rise = 0;
        for _ in 0..length {
            let (name, distance, next) = if self.random.next_boolean() {
                ("bridge_piece", 4, 0)
            } else if self.random.next_boolean() {
                ("bridge_steep_stairs", 4, 4)
            } else {
                ("bridge_gentle_stairs", 8, 4)
            };
            last = self.add(out, &last, [0, rise, -distance], name, 0, true);
            rise = next;
        }
        // A rejected enclosing branch still consumes the single ship choice.
        if !self.ship && self.random.next_bounded(10 - depth) == 0 {
            let offset = [
                -8 + self.random.next_bounded(8),
                rise,
                -70 + self.random.next_bounded(10),
            ];
            self.add(out, &last, offset, "ship", 0, true);
            self.ship = true;
        } else if !self.branch(out, &last, depth + 1, Branch::House([-3, rise + 1, -11])) {
            return false;
        }
        self.add(out, &last, [4, rise, 0], "bridge_end", 2, true);
        out.last_mut().unwrap().city.as_mut().unwrap().tag = -1;
        true
    }
}
