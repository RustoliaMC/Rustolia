//! Noise-warped shell and crack fields. Java walks the 33³ bounding cube in
//! X-fast order, collecting crystal candidates before testing their neighbors.
use super::*;
use crate::noise::{Noise, NormalNoise};
use crate::random::LegacyRandomSource;

const SIDES: [Pos; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];
const DIRECTIONS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

pub(in crate::terrain::ore) struct Geode {
    layers: [u32; 4],
    protected: Vec<u32>,
    invalid: Vec<u32>,
    crystals: Vec<[[u32; 2]; 6]>,
    fluid: Vec<Option<u32>>,
    source_water: u32,
    falling_water: Vec<u32>,
    noise: NormalNoise,
}

fn adjacent(pos: Pos, direction: Pos) -> Pos {
    std::array::from_fn(|i| pos[i] + direction[i])
}

impl Geode {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [range] = pipeline(row, 24)? else {
            return Err(invalid("invalid geode placement"));
        };
        let def = &row["definition"];
        let blocks = &def["blocks"];
        // The codec omits defaults. Reject different layer or crack settings
        // instead of interpreting unknown datapack parameters as vanilla.
        if row["name"] != "minecraft:amethyst_geode"
            || range["type"] != "minecraft:height_range"
            || range["height"]
                != json!({"type":"minecraft:uniform","min_inclusive":{"above_bottom":6},"max_inclusive":{"absolute":30}})
            || def.as_object().is_none_or(|o| o.len() != 7)
            || def["layers"] != json!({})
            || def["crack"] != json!({"generate_crack_chance":0.95})
            || def["use_alternate_layer0_chance"] != json!(0.083)
            || def["outer_wall_distance"]
                != json!({"type":"minecraft:uniform","min_inclusive":4,"max_inclusive":6})
            || def["invalid_blocks_threshold"] != 1
            || blocks["filling_provider"] != json!({"id":"minecraft:air"})
            || blocks["cannot_replace"] != "#minecraft:features_cannot_replace"
            || blocks["invalid_blocks"] != "#minecraft:geode_invalid_blocks"
        {
            return Err(invalid("unsupported amethyst geode"));
        }
        let provider = |key: &str, name: &str| {
            if blocks[key]["id"] != name {
                return Err(invalid("unsupported geode layer"));
            }
            common::state(&blocks[key], registry)
        };
        let layers = [
            provider("inner_layer_provider", "minecraft:amethyst_block")?,
            provider(
                "alternate_inner_layer_provider",
                "minecraft:budding_amethyst",
            )?,
            provider("middle_layer_provider", "minecraft:calcite")?,
            provider("outer_layer_provider", "minecraft:smooth_basalt")?,
        ];
        let mut crystals = vec![];
        for crystal in list(&blocks["inner_placements"])? {
            let name = text(crystal)?;
            if !matches!(
                name,
                "minecraft:small_amethyst_bud"
                    | "minecraft:medium_amethyst_bud"
                    | "minecraft:large_amethyst_bud"
                    | "minecraft:amethyst_cluster"
            ) {
                return Err(invalid("unknown crystal type"));
            }
            let mut states = [[0; 2]; 6];
            for (dir, pair) in DIRECTIONS.iter().zip(&mut states) {
                for (wet, slot) in ["false", "true"].iter().zip(pair) {
                    *slot = registry
                        .block_state_id(name, &[("facing", dir), ("waterlogged", wet)])
                        .ok_or_else(|| invalid("missing crystal state"))?;
                }
            }
            crystals.push(states);
        }
        if crystals.len() != 4 {
            return Err(invalid("incomplete geode crystal set"));
        }
        let source_water = state(registry, "minecraft:water")?;
        let lava = state(registry, "minecraft:lava")?;
        let mut falling_water = vec![];
        let mut fluid = Vec::with_capacity(registry.block_states().len());
        for (id, s) in registry.block_states().iter().enumerate() {
            let meta = registry
                .block_metadata(id as u32)
                .ok_or_else(|| invalid("missing geode metadata"))?;
            if s.name == "minecraft:water"
                && s.pairs()
                    .any(|(k, v)| k == "level" && v.parse::<u8>().is_ok_and(|n| n >= 8))
            {
                falling_water.push(id as u32);
            }
            let tick = if meta.has_fluid {
                let fluid = registry
                    .fluid_state(meta.fluid_state)
                    .ok_or_else(|| invalid("unknown geode fluid"))?;
                match fluid.name.as_str() {
                    "minecraft:water" | "minecraft:flowing_water" => Some(source_water),
                    "minecraft:lava" | "minecraft:flowing_lava" => Some(lava),
                    _ => return Err(invalid("unsupported geode fluid")),
                }
            } else {
                None
            };
            fluid.push(tick);
        }
        let geode = Self {
            layers,
            crystals,
            source_water,
            falling_water,
            fluid,
            invalid: tag(root, registry, "minecraft:geode_invalid_blocks")?,
            protected: tag(root, registry, "minecraft:features_cannot_replace")?,
            noise: NormalNoise::create_parity(-4, &[1.])
                .map_err(|_| invalid("invalid geode noise"))?,
        };
        Ok((
            Count::Rare(24),
            Placement::Range(Height {
                low: -58,
                high: 30,
                plateau: None,
            }),
            Feature::Geode(Box::new(geode)),
        ))
    }

    fn set(&self, grid: &mut Grid, pos: Pos, state: u32) {
        if !self.protected.contains(&grid.state(pos).block) {
            grid.set(pos, state);
        }
    }

    fn crack(&self, grid: &mut Grid, pos: Pos) {
        self.set(grid, pos, 0);
        for dir in SIDES {
            let p = adjacent(pos, dir);
            if let Some(state) = self.fluid[grid.state_id(p) as usize] {
                grid.fluid_ticks.push(SpringTick::immediate(p, state));
            }
        }
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        origin: Pos,
    ) -> bool {
        let n = 3 + random.next_bounded(2);
        let noise = self
            .noise
            .create(&mut WorldgenRandom::new(LegacyRandomSource::new(
                grid.decorator.seed,
            )));
        let adjustment = f64::from(n) / 6.;
        let [inner, middle, outer] = [2.2, 3.2, 4.2].map(|v| 1. / (v + adjustment).sqrt());
        let filling = 1. / 1.7f64.sqrt();
        let crack_size =
            1. / (2. + random.next_double() / 2. + if n > 3 { adjustment } else { 0. }).sqrt();
        let cracked = f64::from(random.next_float()) < 0.95;
        let mut invalid_count = 0;
        let mut points = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let pos = origin.map(|v| v + 4 + random.next_bounded(3));
            if grid.air(pos) || self.invalid.contains(&grid.state(pos).block) {
                invalid_count += 1;
                if invalid_count > 1 {
                    return false;
                }
            }
            points.push((pos, 1 + random.next_bounded(2)));
        }
        let crack_points = if cracked {
            let side = random.next_bounded(4);
            let offset = n * 2 + 1;
            let dx = if side == 0 || side == 2 { offset } else { 0 };
            let dz = if side == 1 || side == 2 { offset } else { 0 };
            Some([7, 5, 1].map(|dy| (adjacent(origin, [dx, dy, dz]), 2)))
        } else {
            None
        };
        let mut candidates = vec![];
        for dz in -16..=16 {
            for dy in -16..=16 {
                for dx in -16..=16 {
                    let p = adjacent(origin, [dx, dy, dz]);
                    let [x, y, z] = p.map(f64::from);
                    let warp = f64::from(noise.get(x, y, z)) * 0.05;
                    let influence = |&(point, extra): &(Pos, i32)| {
                        let [a, b, c]: Pos = std::array::from_fn(|i| p[i] - point[i]);
                        1. / f64::from(a * a + b * b + c * c + extra).sqrt() + warp
                    };
                    let shell = points.iter().map(influence).sum::<f64>();
                    if shell < outer {
                        continue;
                    }
                    if shell >= filling {
                        self.set(grid, p, 0);
                    } else if crack_points
                        .as_ref()
                        .is_some_and(|crack| crack.iter().map(influence).sum::<f64>() >= crack_size)
                    {
                        self.crack(grid, p);
                    } else if shell >= inner {
                        let alternate = f64::from(random.next_float()) < 0.083;
                        self.set(grid, p, self.layers[usize::from(alternate)]);
                        if alternate && f64::from(random.next_float()) < 0.35 {
                            candidates.push(p);
                        }
                    } else {
                        let state = self.layers[if shell >= middle { 2 } else { 3 }];
                        self.set(grid, p, state);
                    }
                }
            }
        }
        for pos in candidates {
            let choices = &self.crystals[random.next_bounded(self.crystals.len() as i32) as usize];
            for (dir, states) in SIDES.iter().zip(choices) {
                let p = adjacent(pos, *dir);
                let id = grid.state_id(p);
                let water = id == self.source_water;
                if water || grid.air(p) || self.falling_water.contains(&id) {
                    self.set(grid, p, states[usize::from(water)]);
                    break;
                }
            }
        }
        true
    }
}
