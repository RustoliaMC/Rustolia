//! Features sorted by the five pinned End biome settings. Spike layouts use
//! a separate legacy RNG, while crystal yaw uses the counted feature stream.
use super::compile::block_id;
use super::*;
use crate::nbt::{Compound, Tag};
use crate::random::LegacyRandomSource;
use crate::registry::RegistrySnapshot;
use crate::terrain::read::{list, text};
use serde_json::{Value, json};

pub const VANILLA_END_FEATURES: &str = "target/registry/end_features.bin";
pub(super) const NAMES: [&str; 5] = [
    "minecraft:end_island_decorated",
    "minecraft:end_gateway_return",
    "minecraft:end_spike",
    "minecraft:chorus_plant",
    "minecraft:end_platform",
];
type Pos = [i32; 3];
const SPAWN: Pos = [100, 50, 0];
const PLATFORM: Pos = [SPAWN[0], SPAWN[1] - 1, SPAWN[2]];

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct GeneratedGateway {
    pub pos: Pos,
}

impl GeneratedGateway {
    /// Full metadata for the known, exact return gateway. The independently
    /// placed gateways with delayed exit search use a different definition.
    pub fn to_nbt(self) -> Compound {
        let [x, y, z] = self.pos;
        let mut tag = Compound::new();
        tag.insert("z", Tag::Int(z));
        tag.insert("id", Tag::String("minecraft:end_gateway".into()));
        tag.insert("ExactTeleport", Tag::Byte(1));
        tag.insert("Age", Tag::Long(0));
        tag.insert("y", Tag::Int(y));
        tag.insert("x", Tag::Int(x));
        tag.insert("exit_portal", Tag::IntArray(SPAWN.to_vec()));
        tag.insert("components", Tag::Compound(Compound::new()));
        tag
    }
}

/// Deferred entity spawn at the horizontal center of the fire block.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct GeneratedCrystal {
    pub pos: Pos,
    pub yaw_bits: u32,
}

impl GeneratedCrystal {
    pub fn request_nbt(self) -> Compound {
        let mut tag = Compound::new();
        tag.insert("id", Tag::String("minecraft:end_crystal".into()));
        tag.insert("block", Tag::IntArray(self.pos.to_vec()));
        tag.insert("yaw", Tag::Float(self.yaw_bits));
        tag.insert("generated_by_dragon_fight", Tag::Byte(1));
        tag
    }
}

pub(super) struct End(Kind);

enum Kind {
    Island(u32),
    Gateway { block: u32, bedrock: u32 },
    Platform(u32),
    Spike(Spike),
    Chorus(Chorus),
}

fn state(registry: &RegistrySnapshot, id: &str) -> io::Result<u32> {
    registry
        .default_block_state(id)
        .ok_or_else(|| invalid("missing End state"))
}

impl End {
    pub(super) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let biome = json!({"type":"minecraft:biome"});
        let square = json!({"type":"minecraft:in_square"});
        let surface = json!({"type":"minecraft:heightmap","heightmap":"MOTION_BLOCKING"});
        let rarity = |chance: i32| json!({"type":"minecraft:rarity_filter","chance":chance});
        let (id, settings, filters, count, placement, kind) = match text(&row["name"])? {
            "minecraft:end_island_decorated" => (
                "small_end_islands",
                json!({"type":"minecraft:end_island"}),
                json!([rarity(14),{"type":"minecraft:count","count":{"type":"minecraft:weighted_list",
                    "distribution":[{"data":1,"weight":3},{"data":2,"weight":1}]}},square,
                    {"type":"minecraft:height_range","height":{"type":"minecraft:uniform",
                        "min_inclusive":{"absolute":55},"max_inclusive":{"absolute":70}}},biome]),
                Count::EndIslands,
                Placement::Range(Height {
                    low: 55,
                    high: 70,
                    plateau: None,
                }),
                Kind::Island(state(registry, "minecraft:end_stone")?),
            ),
            "minecraft:end_gateway_return" => (
                "end_highlands",
                json!({"type":"minecraft:end_gateway","exit":SPAWN,"exact":true}),
                json!([rarity(700),square,surface,{"type":"minecraft:offset","x":0,"z":0,
                    "y":{"type":"minecraft:uniform","min_inclusive":3,"max_inclusive":9}},biome]),
                Count::Rare(700),
                Placement::EndSurface { gateway: true },
                Kind::Gateway {
                    block: state(registry, "minecraft:end_gateway")?,
                    bedrock: state(registry, "minecraft:bedrock")?,
                },
            ),
            "minecraft:end_spike" => (
                "the_end",
                json!({"type":"minecraft:end_spike","spikes":[]}),
                json!([biome]),
                Count::Fixed(1),
                Placement::ChunkOrigin,
                Kind::Spike(Spike::read(registry)?),
            ),
            "minecraft:chorus_plant" => (
                "end_highlands",
                json!({"type":"minecraft:chorus_plant"}),
                json!([{"type":"minecraft:count","count":{"type":"minecraft:uniform",
                    "min_inclusive":0,"max_inclusive":4}},square,surface,biome]),
                Count::Uniform(0, 4),
                Placement::EndSurface { gateway: false },
                Kind::Chorus(Chorus::read(registry, root)?),
            ),
            "minecraft:end_platform" => (
                "the_end",
                json!({"type":"minecraft:end_platform"}),
                json!([{"type":"minecraft:fixed_placement","positions":[PLATFORM]},biome]),
                Count::Fixed(1),
                Placement::Fixed(PLATFORM),
                Kind::Platform(state(registry, "minecraft:obsidian")?),
            ),
            _ => return Err(invalid("unknown End feature")),
        };
        if row["definition"] != settings
            || row["placement"] != filters
            || row["biomes"] != json!([format!("minecraft:{id}")])
        {
            return Err(invalid("unsupported End placement"));
        }
        Ok((count, placement, Feature::End(Box::new(Self(kind)))))
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, p: Pos) -> bool {
        match &self.0 {
            Kind::Island(stone) => island(grid, random, p, *stone),
            Kind::Gateway { block, bedrock } => gateway(grid, p, *block, *bedrock),
            Kind::Platform(obsidian) => platform(grid, p, *obsidian),
            Kind::Spike(spike) => spike.place(grid, random, p),
            Kind::Chorus(chorus) => return chorus.place(grid, random, p),
        }
        true
    }
}

fn island(grid: &mut Grid, random: &mut Random, origin: Pos, stone: u32) {
    island_cells(random, origin, |pos| {
        grid.set(pos, stone);
    });
}

pub(crate) fn island_cells(
    random: &mut impl crate::random::RandomSource,
    [x, mut y, z]: Pos,
    mut place: impl FnMut(Pos),
) {
    // Half-block units preserve the fractional radius and inclusive edges.
    let mut diameter = 8 + 2 * random.next_bounded(3);
    while diameter > 1 {
        let radius = (diameter + 1) / 2;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if 4 * (dx * dx + dz * dz) <= (diameter + 2).pow(2) {
                    place([x + dx, y, z + dz]);
                }
            }
        }
        diameter -= 1 + 2 * random.next_bounded(2);
        y -= 1;
    }
}

impl GeneratedGateway {
    // EndGatewayFeature uses the same structure for exact return portals
    // during decoration and the delayed portals awarded by the fight.
    pub(crate) fn blocks<T: Copy>(
        self,
        block: T,
        bedrock: T,
        air: T,
    ) -> impl Iterator<Item = (Pos, T)> {
        let [x, y, z] = self.pos;
        (-1..=1).flat_map(move |dz| {
            (-2i32..=2).flat_map(move |dy| {
                (-1..=1).map(move |dx| {
                    let id = match dy.abs() {
                        0 if dx == 0 && dz == 0 => block,
                        1 if dx == 0 || dz == 0 => bedrock,
                        2 if dx == 0 && dz == 0 => bedrock,
                        _ => air,
                    };
                    ([x + dx, y + dy, z + dz], id)
                })
            })
        })
    }
}

fn gateway(grid: &mut Grid, pos: Pos, block: u32, bedrock: u32) {
    let gateway = GeneratedGateway { pos };
    for (at, id) in gateway.blocks(block, bedrock, 0) {
        grid.set(at, id);
    }
    if grid.index(pos).is_some() {
        grid.gateways.push(gateway);
    }
}

fn platform(grid: &mut Grid, [x, y, z]: Pos, obsidian: u32) {
    for dz in -2..=2 {
        for dx in -2..=2 {
            for dy in -1..=2 {
                let p = [x + dx, y + dy, z + dz];
                let id = if dy == -1 { obsidian } else { 0 };
                if grid.state_id(p) != id {
                    grid.set(p, id);
                }
            }
        }
    }
}

struct Spike {
    obsidian: u32,
    bedrock: u32,
    fire: u32,
    bars: [u32; 16],
}

const SIDES: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

fn facing<const N: usize>(
    registry: &RegistrySnapshot,
    name: &str,
    up_down: bool,
) -> io::Result<[u32; N]> {
    let mut states = [0; N];
    for (bits, id) in states.iter_mut().enumerate() {
        let value = |mask: usize| if bits & mask == 0 { "false" } else { "true" };
        let props = [
            ("north", value(1)),
            ("east", value(2)),
            ("south", value(4)),
            ("west", value(8)),
            ("down", value(16)),
            ("up", value(32)),
        ];
        let mut pairs = props[..4].to_vec();
        if up_down {
            pairs.extend_from_slice(&props[4..]);
        } else {
            pairs.push(("waterlogged", "false"));
        }
        *id = registry
            .block_state_id(name, &pairs)
            .ok_or_else(|| invalid("missing End connection state"))?;
    }
    Ok(states)
}

// floor(42 * [cos(a), sin(a)]) with a starting at -2π. Pinning the
// ten points also preserves Java's negative rounding at -π.
pub(crate) const SPIKE_CENTERS: [[i32; 2]; 10] = [
    [42, 0],
    [33, 24],
    [12, 39],
    [-13, 39],
    [-34, 24],
    [-42, -1],
    [-34, -25],
    [-13, -40],
    [12, -40],
    [33, -25],
];

impl Spike {
    fn read(registry: &RegistrySnapshot) -> io::Result<Self> {
        Ok(Self {
            obsidian: state(registry, "minecraft:obsidian")?,
            bedrock: state(registry, "minecraft:bedrock")?,
            fire: state(registry, "minecraft:fire")?,
            bars: facing(registry, "minecraft:iron_bars", false)?,
        })
    }

    fn place(&self, grid: &mut Grid, random: &mut Random, [x, _, z]: Pos) {
        let Some((index, &[cx, cz])) = SPIKE_CENTERS
            .iter()
            .enumerate()
            .find(|(_, p)| p[0] >> 4 == x >> 4 && p[1] >> 4 == z >> 4)
        else {
            return;
        };
        let key = LegacyRandomSource::new(grid.decorator.seed).next_long() & 65535;
        let mut layout = LegacyRandomSource::new(key);
        let mut sizes = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        for n in (2..=10).rev() {
            sizes.swap(n - 1, layout.next_bounded(n as i32) as usize);
        }
        let size = sizes[index];
        let height = 76 + 3 * size;
        self.structure([cx, height, cz], size, |p, id| grid.set(p, id));
        let pos = [cx, height + 1, cz];
        grid.crystals.push(GeneratedCrystal {
            pos,
            yaw_bits: (random.next_float() * 360.0).to_bits(),
        });
        grid.set([cx, height, cz], self.bedrock);
        grid.set(pos, self.fire);
    }

    fn structure(&self, [cx, height, cz]: Pos, size: i32, mut set: impl FnMut(Pos, u32)) {
        let radius = 2 + size / 3;
        // BlockPos.betweenClosed advances X, then Y, then Z.
        for dz in -radius..=radius {
            for y in 0..=height + 10 {
                for dx in -radius..=radius {
                    let inside = dx * dx + dz * dz <= radius * radius + 1;
                    let p = [cx + dx, y, cz + dz];
                    if inside && y < height {
                        set(p, self.obsidian);
                    } else if y > 65 {
                        set(p, 0);
                    }
                }
            }
        }
        if matches!(size, 1 | 2) {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=3 {
                        let ex = dx.abs() == 2 || dy == 3;
                        let ez = dz.abs() == 2 || dy == 3;
                        if ex || ez {
                            let bits = usize::from(ex && dz != -2)
                                | (usize::from(ez && dx != 2) << 1)
                                | (usize::from(ex && dz != 2) << 2)
                                | (usize::from(ez && dx != -2) << 3);
                            set([cx + dx, height + dy, cz + dz], self.bars[bits]);
                        }
                    }
                }
            }
        }
    }
}

/// DragonRespawnStage selects a single entry of the already seeded layout.
/// The caller supplies its crystal cell, one block above the cap.
pub(crate) fn spike_blocks(
    registry: &RegistrySnapshot,
    pos @ [x, y, z]: Pos,
    mut set: impl FnMut(Pos, u32),
) -> io::Result<()> {
    if !(77..=104).contains(&y) || (y - 77) % 3 != 0 || !SPIKE_CENTERS.contains(&[x, z]) {
        return Err(invalid("invalid End spike location"));
    }
    let spike = Spike::read(registry)?;
    let cap = [x, y - 1, z];
    spike.structure(cap, (y - 77) / 3, &mut set);
    set(cap, spike.bedrock);
    set(pos, spike.fire);
    Ok(())
}

struct Chorus {
    supports: Vec<u32>,
    plant: u32,
    flower: u32,
    mature: u32,
    stems: Box<[u32; 64]>,
}

impl Chorus {
    fn read(registry: &RegistrySnapshot, root: &Value) -> io::Result<Self> {
        let supports = list(&root["tags"]["minecraft:supports_chorus_plant"])?;
        if supports.is_empty() || supports.len() > 256 {
            return Err(invalid("invalid chorus support set"));
        }
        Ok(Self {
            supports: supports
                .iter()
                .map(|v| block_id(registry, text(v)?))
                .collect::<io::Result<_>>()?,
            plant: block_id(registry, "minecraft:chorus_plant")?,
            flower: block_id(registry, "minecraft:chorus_flower")?,
            mature: registry
                .block_state_id("minecraft:chorus_flower", &[("age", "5")])
                .ok_or_else(|| invalid("missing chorus flower age"))?,
            stems: Box::new(facing(registry, "minecraft:chorus_plant", true)?),
        })
    }

    fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos) -> bool {
        if !grid.air([x, y, z]) || !self.supports.contains(&grid.state([x, y - 1, z]).block) {
            return false;
        }
        self.stem(grid, [x, y, z]);
        self.grow(grid, random, [x, y, z], 0);
        true
    }

    fn stem(&self, grid: &mut Grid, [x, y, z]: Pos) {
        let connected = |p| {
            let id = grid.state(p).block;
            id == self.plant || id == self.flower
        };
        let mut bits = 0;
        for (index, [dx, dz]) in SIDES.into_iter().enumerate() {
            bits |= usize::from(connected([x + dx, y, z + dz])) << index;
        }
        let below = [x, y - 1, z];
        bits |=
            usize::from(connected(below) || self.supports.contains(&grid.state(below).block)) << 4;
        bits |= usize::from(connected([x, y + 1, z])) << 5;
        grid.set([x, y, z], self.stems[bits]);
    }

    fn grow(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos, depth: i32) {
        let height = 1 + random.next_bounded(4) + i32::from(depth == 0);
        for h in y + 1..=y + height {
            if !SIDES
                .into_iter()
                .all(|[dx, dz]| grid.air([x + dx, h, z + dz]))
            {
                return;
            }
            self.stem(grid, [x, h, z]);
            self.stem(grid, [x, h - 1, z]);
        }
        let top = y + height;
        let mut branched = false;
        // Four levels of single-block branches cannot reach the vanilla
        // horizontal spread limit of eight blocks.
        if depth < 4 {
            let tries = random.next_bounded(4) + i32::from(depth == 0);
            for _ in 0..tries {
                let [dx, dz] = SIDES[random.next_bounded(4) as usize];
                let p = [x + dx, top, z + dz];
                if grid.air(p)
                    && grid.air([p[0], top - 1, p[2]])
                    && SIDES.into_iter().all(|[sx, sz]| {
                        (sx == -dx && sz == -dz) || grid.air([p[0] + sx, top, p[2] + sz])
                    })
                {
                    branched = true;
                    self.stem(grid, p);
                    self.stem(grid, [x, top, z]);
                    self.grow(grid, random, p, depth + 1);
                }
            }
        }
        if !branched {
            grid.set([x, top, z], self.mature);
        }
    }
}
