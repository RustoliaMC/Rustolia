//! Frozen-biome features and the final snow and freeze pass. The feature
//! order is shared with trees, springs and ore deposits, even across chunks.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{int, list, text};
use serde_json::{Value, json};

mod iceberg;
mod snow;

pub const VANILLA_FROST: &str = "target/registry/frost.bin";

type Pos = [i32; 3];
const SIDES: [Pos; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

pub(super) enum Frost {
    Snow(Box<snow::Snow>),
    Spike { ice: Ice, replace: Vec<u32> },
    BlueIce(Ice),
    Iceberg { ice: Ice, material: u32 },
}

pub(super) struct Ice {
    water: u32,
    layer: u32,
    snow: u32,
    ice: u32,
    blue: u32,
    packed: u32,
    water_state: u32,
    snow_state: u32,
    packed_state: u32,
    blue_state: u32,
}

fn state(registry: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    registry
        .default_block_state(name)
        .ok_or_else(|| invalid(format!("missing frost state {name}")))
}

fn tag(root: &Value, registry: &RegistrySnapshot, name: &str) -> io::Result<Vec<u32>> {
    list(&root["tags"][name])?
        .iter()
        .map(|v| block_id(registry, text(v)?))
        .collect()
}

impl Ice {
    fn read(registry: &RegistrySnapshot) -> io::Result<Self> {
        Ok(Self {
            water: block_id(registry, "minecraft:water")?,
            layer: block_id(registry, "minecraft:snow")?,
            snow: block_id(registry, "minecraft:snow_block")?,
            ice: block_id(registry, "minecraft:ice")?,
            packed: block_id(registry, "minecraft:packed_ice")?,
            blue: block_id(registry, "minecraft:blue_ice")?,
            water_state: state(registry, "minecraft:water")?,
            snow_state: state(registry, "minecraft:snow_block")?,
            packed_state: state(registry, "minecraft:packed_ice")?,
            blue_state: state(registry, "minecraft:blue_ice")?,
        })
    }

    fn blue_ice(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos) -> bool {
        let origin = [x, y, z];
        if y >= grid.sea_level
            || (grid.state(origin).block != self.water
                && grid.state([x, y - 1, z]).block != self.water)
            || !SIDES[1..]
                .iter()
                .any(|&[dx, dy, dz]| grid.state([x + dx, y + dy, z + dz]).block == self.packed)
        {
            return false;
        }
        grid.set(origin, self.blue_state);
        for _ in 0..200 {
            let dy = random.next_bounded(5) - random.next_bounded(6);
            let spread = if dy < 2 { 3 + dy / 2 } else { 3 };
            let mut offset = || random.next_bounded(spread) - random.next_bounded(spread);
            let pos = [x + offset(), y + dy, z + offset()];
            let current = grid.state(pos);
            if (current.air || [self.water, self.packed, self.ice].contains(&current.block))
                && SIDES.iter().any(|&[dx, dy, dz]| {
                    grid.state([pos[0] + dx, pos[1] + dy, pos[2] + dz]).block == self.blue
                })
            {
                grid.set(pos, self.blue_state);
            }
        }
        true
    }

    fn spike(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, mut y, z]: Pos,
        replace: &[u32],
    ) -> bool {
        while grid.air([x, y, z]) && y > grid.decorator.min_y + 2 {
            y -= 1;
        }
        if grid.state([x, y, z]).block != self.snow {
            return false;
        }
        y += random.next_bounded(4);
        let height = random.next_bounded(4) + 7;
        let width = height / 4 + random.next_bounded(2);
        if width > 1 && random.next_bounded(60) == 0 {
            y += 10 + random.next_bounded(30);
        }
        let allowed = |grid: &Grid, pos| grid.air(pos) || replace.contains(&grid.state(pos).block);
        for dy in 0..height {
            let scale = (1. - dy as f32 / height as f32) * width as f32;
            let radius = scale.ceil() as i32;
            for dx in -radius..=radius {
                let u = dx.abs() as f32 - 0.25;
                for dz in -radius..=radius {
                    let v = dz.abs() as f32 - 0.25;
                    if ((dx != 0 || dz != 0) && u * u + v * v > scale * scale)
                        || ((dx.abs() == radius || dz.abs() == radius)
                            && random.next_float() > 0.75)
                    {
                        continue;
                    }
                    let top = [x + dx, y + dy, z + dz];
                    if allowed(grid, top) {
                        grid.set(top, self.packed_state);
                    }
                    let bottom = [x + dx, y - dy, z + dz];
                    if dy != 0 && radius > 1 && allowed(grid, bottom) {
                        grid.set(bottom, self.packed_state);
                    }
                }
            }
        }
        let pillar = (width - 1).clamp(0, 1);
        for dx in -pillar..=pillar {
            for dz in -pillar..=pillar {
                let mut pos = [x + dx, y - 1, z + dz];
                let mut run = if dx.abs() == 1 && dz.abs() == 1 {
                    random.next_bounded(5)
                } else {
                    50
                };
                while pos[1] > 50 && (allowed(grid, pos) || grid.state(pos).block == self.packed) {
                    grid.set(pos, self.packed_state);
                    pos[1] -= 1;
                    run -= 1;
                    if run <= 0 {
                        pos[1] -= random.next_bounded(5) + 1;
                        run = random.next_bounded(5);
                    }
                }
            }
        }
        true
    }
}

impl Frost {
    pub(super) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let def = &row["definition"];
        let kind = text(&def["type"])?;
        let name = text(&row["name"])?;
        let placement = list(&row["placement"])?;
        let ice = Ice::read(registry)?;
        let (count, placement, feature) = match placement {
            [biome]
                if biome["type"] == "minecraft:biome"
                    && name == "minecraft:freeze_top_layer"
                    && kind == name =>
            {
                (
                    Count::Fixed(1),
                    Placement::ChunkOrigin,
                    Self::Snow(Box::new(snow::Snow::read(root, registry)?)),
                )
            }
            [rare, square, biome]
                if kind == "minecraft:iceberg"
                    && rare["type"] == "minecraft:rarity_filter"
                    && square["type"] == "minecraft:in_square"
                    && biome["type"] == "minecraft:biome" =>
            {
                let (chance, material) = match name {
                    "minecraft:iceberg_packed" if def["state"] == "minecraft:packed_ice" => {
                        (16, ice.packed_state)
                    }
                    "minecraft:iceberg_blue" if def["state"] == "minecraft:blue_ice" => {
                        (200, ice.blue_state)
                    }
                    _ => return Err(invalid("unsupported iceberg material")),
                };
                if int(&rare["chance"])? != chance {
                    return Err(invalid("unsupported iceberg frequency"));
                }
                (
                    Count::Rare(chance),
                    Placement::InSquare,
                    Self::Iceberg { ice, material },
                )
            }
            [count, square, range, biome]
                if count["type"] == "minecraft:count"
                    && square["type"] == "minecraft:in_square"
                    && biome["type"] == "minecraft:biome" =>
            {
                match kind {
                    "minecraft:spike"
                        if name == "minecraft:ice_spike"
                            && count["count"] == 3
                            && range["type"] == "minecraft:heightmap"
                            && range["heightmap"] == "MOTION_BLOCKING"
                            && def["state"] == "minecraft:packed_ice"
                            && def["can_place_on"]
                                == json!({"type":"minecraft:matching_blocks","blocks":"minecraft:snow_block"})
                            && def["can_replace"]
                                == json!({"type":"minecraft:matching_block_tag","tag":"minecraft:ice_spike_replaceable"}) =>
                    {
                        let replace = tag(root, registry, "minecraft:ice_spike_replaceable")?;
                        (
                            Count::Fixed(3),
                            Placement::Patch {
                                map: PlantMap::Motion,
                                rare: None,
                            },
                            Self::Spike { ice, replace },
                        )
                    }
                    "minecraft:blue_ice"
                        if name == kind
                            && count["count"]
                                == json!({"type":"minecraft:uniform","min_inclusive":0,"max_inclusive":19})
                            && range["type"] == "minecraft:height_range"
                            && range["height"]
                                == json!({"type":"minecraft:uniform","min_inclusive":{"absolute":30},"max_inclusive":{"absolute":61}}) =>
                    {
                        (
                            Count::Uniform(0, 19),
                            Placement::Range(Height {
                                low: 30,
                                high: 61,
                                plateau: None,
                            }),
                            Self::BlueIce(ice),
                        )
                    }
                    _ => return Err(invalid("unsupported frost conditions")),
                }
            }
            _ => return Err(invalid("unsupported frost placement")),
        };
        Ok((count, placement, Feature::Frost(feature)))
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, pos: Pos) -> bool {
        match self {
            Self::Snow(snow) => snow.place(grid, pos),
            Self::Spike { ice, replace } => ice.spike(grid, random, pos, replace),
            Self::BlueIce(ice) => ice.blue_ice(grid, random, pos),
            Self::Iceberg { ice, material } => ice.iceberg(grid, random, pos, *material),
        }
    }
}
