//! CavePlacements and SpeleothemUtils share the same column and tip rules
//! for sulfur and pointed dripstone.
use super::*;

mod cluster;
mod large;

enum Kind {
    Pointed,
    Cluster,
    Large,
}

pub(in crate::terrain::ore) struct Speleothem {
    kind: Kind,
    sulfur: bool,
    replaceable: Vec<u32>,
    stone: Vec<u32>,
    base_block: u32,
    base: u32,
    tip_block: u32,
    tips: [[[u32; 5]; 2]; 2],
    water_block: u32,
    water: u32,
    lava: u32,
}

impl Speleothem {
    pub(in crate::terrain::ore) const NAMES: [&str; 5] = [
        "minecraft:pointed_dripstone",
        "minecraft:sulfur_spike",
        "minecraft:dripstone_cluster",
        "minecraft:sulfur_spike_cluster",
        "minecraft:large_dripstone",
    ];

    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [count, square, height, modifiers @ .., biome] = list(&row["placement"])? else {
            return Err(invalid("missing speleothem placement"));
        };
        let count = Count::read(count)?;
        let definition = &row["definition"];
        let name = text(&row["name"])?;
        let kind = match (name, &count) {
            (
                "minecraft:sulfur_spike" | "minecraft:pointed_dripstone",
                Count::Uniform(192, 256),
            ) if definition["type"] == "minecraft:simple_random_selector" => {
                validate_pointed(row, modifiers)?;
                Kind::Pointed
            }
            (
                "minecraft:sulfur_spike_cluster" | "minecraft:dripstone_cluster",
                Count::Uniform(48, 96),
            ) if definition["type"] == "minecraft:speleothem_cluster" && modifiers.is_empty() => {
                Kind::Cluster
            }
            ("minecraft:large_dripstone", Count::Uniform(10, 48))
                if definition["type"] == "minecraft:large_dripstone" && modifiers.is_empty() =>
            {
                Kind::Large
            }
            _ => return Err(invalid("unsupported speleothem feature")),
        };
        if square["type"] != "minecraft:in_square"
            || height["type"] != "minecraft:height_range"
            || height["height"]["type"] != "minecraft:uniform"
            || height["height"]["min_inclusive"]["above_bottom"] != 0
            || height["height"]["max_inclusive"]["absolute"] != 256
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unsupported speleothem distribution"));
        }
        let sulfur = name.starts_with("minecraft:sulfur");
        let (base, tip, substrate) = if sulfur {
            (
                "minecraft:sulfur",
                "minecraft:sulfur_spike",
                "minecraft:sulfur_spike_replaceable_blocks",
            )
        } else {
            (
                "minecraft:dripstone_block",
                "minecraft:pointed_dripstone",
                "minecraft:dripstone_replaceable_blocks",
            )
        };
        let mut tips = [[[0; 5]; 2]; 2];
        for (dir, vertical) in ["down", "up"].into_iter().enumerate() {
            for (fluid, wet) in ["false", "true"].into_iter().enumerate() {
                for (i, part) in ["tip", "tip_merge", "frustum", "middle", "base"]
                    .into_iter()
                    .enumerate()
                {
                    tips[dir][fluid][i] = registry
                        .block_state_id(
                            tip,
                            &[
                                ("vertical_direction", vertical),
                                ("thickness", part),
                                ("waterlogged", wet),
                            ],
                        )
                        .ok_or_else(|| invalid("missing speleothem state"))?;
                }
            }
        }
        let config = Self {
            kind,
            sulfur,
            tips,
            replaceable: tag(root, registry, substrate)?,
            stone: tag(root, registry, "minecraft:base_stone_overworld")?,
            base_block: block_id(registry, base)?,
            base: state(registry, base)?,
            tip_block: block_id(registry, tip)?,
            water_block: block_id(registry, "minecraft:water")?,
            water: state(registry, "minecraft:water")?,
            lava: block_id(registry, "minecraft:lava")?,
        };
        Ok((
            count,
            Placement::Range(Height {
                low: -64,
                high: 256,
                plateau: None,
            }),
            Feature::Speleothem(Box::new(config)),
        ))
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        origin: Pos,
        biomes: &[bool],
    ) -> bool {
        // Pointed variants put an extra count and offset *before* biome.
        if matches!(self.kind, Kind::Pointed) {
            let mut success = false;
            for _ in 0..random.next_int_inclusive(1, 5) {
                let mut pos = origin;
                for (n, (deviation, limit)) in pos.iter_mut().zip([(3., 10.), (0.6, 2.), (3., 10.)])
                {
                    let offset = random.next_gaussian() as f32 * deviation;
                    *n += offset.clamp(-limit, limit) as i32;
                }
                if biomes[grid.biome(pos)] {
                    success |= self.pointed(grid, random, pos);
                }
            }
            return success;
        }
        if !biomes[grid.biome(origin)] || !self.empty(grid, origin) {
            return false;
        }
        if matches!(self.kind, Kind::Large) {
            self.large(grid, random, origin)
        } else {
            self.cluster(grid, random, origin);
            true
        }
    }

    fn empty(&self, grid: &Grid, pos: Pos) -> bool {
        let cell = grid.state(pos);
        cell.air || cell.block == self.water_block
    }

    fn edge(&self, grid: &Grid, mut pos: Pos, dy: i32, range: i32) -> Option<i32> {
        for _ in 1..range {
            if !self.empty(grid, pos) {
                break;
            }
            pos[1] += dy;
        }
        (!self.empty(grid, pos)).then_some(pos[1])
    }

    fn is_base(&self, grid: &Grid, pos: Pos) -> bool {
        let id = grid.state(pos).block;
        id == self.base_block || self.replaceable.contains(&id)
    }

    fn place_base(&self, grid: &mut Grid, pos: Pos) -> bool {
        if !self.replaceable.contains(&grid.state(pos).block) {
            return false;
        }
        grid.set(pos, self.base);
        true
    }

    fn grow(&self, grid: &mut Grid, mut base: Pos, dy: i32, height: i32, merge: bool) {
        if !self.is_base(grid, base) {
            return;
        }
        for i in 0..height {
            base[1] += dy;
            let part = match height - i {
                1 => usize::from(merge),
                2 => 2,
                _ if i == 0 => 4,
                _ => 3,
            };
            let wet = grid.state(base).plant.water;
            grid.set(base, self.tips[usize::from(dy > 0)][usize::from(wet)][part]);
        }
    }

    fn pointed(&self, grid: &mut Grid, random: &mut Random, mut pos: Pos) -> bool {
        let dy = if random.next_bounded(2) == 0 { -1 } else { 1 };
        for _ in 0..12 {
            let state = grid.state(pos);
            if !(state.plant.air_tag || state.block == self.water_block) {
                return false;
            }
            pos[1] += dy;
            if grid.index(pos).is_none() {
                return false;
            }
            if grid.state(pos).legacy_solid {
                pos[1] -= dy;
                let [x, y, z] = pos;
                let dir = match (
                    self.is_base(grid, [x, y + 1, z]),
                    self.is_base(grid, [x, y - 1, z]),
                ) {
                    (true, true) => {
                        if random.next_boolean() {
                            -1
                        } else {
                            1
                        }
                    }
                    (true, false) => -1,
                    (false, true) => 1,
                    _ => return false,
                };
                let base = [x, y - dir, z];
                self.place_base(grid, base);
                for [dx, dz] in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
                    if random.next_float() > 0.7 {
                        continue;
                    }
                    let mut p = [x + dx, y - dir, z + dz];
                    self.place_base(grid, p);
                    for _ in 0..2 {
                        if random.next_float() > 0.5 {
                            break;
                        }
                        let face = random.next_bounded(6) as usize;
                        p[[1, 2, 0][face / 2]] += if face & 1 == 0 { -1 } else { 1 };
                        self.place_base(grid, p);
                    }
                }
                let tall = random.next_float() < 0.2 && self.empty(grid, [x, y + dir, z]);
                self.grow(grid, base, dir, 1 + i32::from(tall), false);
                return true;
            }
        }
        false
    }
}

fn validate_pointed(row: &Value, modifiers: &[Value]) -> io::Result<()> {
    let [count, offset] = modifiers else {
        return Err(invalid("missing pointed speleothem offsets"));
    };
    if !matches!(Count::read(count)?, Count::Uniform(1, 5)) || offset["type"] != "minecraft:offset"
    {
        return Err(invalid("unexpected pointed speleothem offsets"));
    }
    for (axis, limit, deviation) in [("x", 10, 3.), ("y", 2, 0.6), ("z", 10, 3.)] {
        let spread = &offset[axis];
        if spread["type"] != "minecraft:clamped_normal"
            || spread["min_inclusive"] != -limit
            || spread["max_inclusive"] != limit
            || spread["mean"].as_f64() != Some(0.)
            || spread["deviation"].as_f64().map(|n| n as f32) != Some(deviation)
        {
            return Err(invalid("invalid pointed speleothem distribution"));
        }
    }
    let options = list(&row["options"])?;
    if options.len() != 2 {
        return Err(invalid("missing speleothem choices"));
    }
    for (option, direction) in options.iter().zip(["down", "up"]) {
        let [scan, offset] = list(&option["placement"])? else {
            return Err(invalid("missing speleothem scan"));
        };
        if option["definition"]["type"] != "minecraft:speleothem"
            || scan["type"] != "minecraft:environment_scan"
            || scan["direction_of_search"] != direction
            || scan["max_steps"] != 12
            || offset["type"] != "minecraft:offset"
            || offset["y"] != if direction == "down" { 1 } else { -1 }
        {
            return Err(invalid("invalid speleothem scan"));
        }
    }
    Ok(())
}
