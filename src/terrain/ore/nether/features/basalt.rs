use super::*;

const SIDES: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

pub(super) struct Delta {
    lava: u32,
    magma: u32,
    protected: Vec<u32>,
}

impl Delta {
    pub(super) fn read(registry: &RegistrySnapshot, def: &Value) -> io::Result<Self> {
        if *def
            != json!({"type":"minecraft:delta_feature","size":uniform(3,7),
                "rim_size":uniform(0,2),"contents":"minecraft:lava","rim":"minecraft:magma_block"})
        {
            return Err(invalid("invalid Nether delta"));
        }
        let protected = [
            "lava",
            "bedrock",
            "nether_bricks",
            "nether_brick_fence",
            "nether_brick_stairs",
            "nether_wart",
            "chest",
            "spawner",
        ]
        .map(|s| block_id(registry, &format!("minecraft:{s}")))
        .into_iter()
        .collect::<io::Result<_>>()?;
        Ok(Self {
            lava: state(registry, "minecraft:lava")?,
            magma: state(registry, "minecraft:magma_block")?,
            protected,
        })
    }

    fn clear(&self, grid: &Grid, [x, y, z]: Pos) -> bool {
        !self.protected.contains(&grid.state([x, y, z]).block)
            && grid.air([x, y + 1, z])
            && !grid.air([x, y - 1, z])
            && SIDES
                .into_iter()
                .all(|[dx, dz]| !grid.air([x + dx, y, z + dz]))
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos) -> bool {
        let [sx, sz] = if random.next_double() < 0.9 {
            [random.next_bounded(3), random.next_bounded(3)]
        } else {
            [0, 0]
        };
        let [rx, rz] = [(); 2].map(|_| 3 + random.next_bounded(5));
        let mut placed = false;
        // Rim offsets can overlap earlier writes. Visit increasing Manhattan
        // distance, mirroring positive Z before advancing X.
        for depth in 0..=rx.max(rz) {
            let width = depth.min(rx);
            for dx in -width..=width {
                let dz = depth - dx.abs();
                if dz > rz {
                    continue;
                }
                for dz in [dz, -dz].into_iter().take(if dz == 0 { 1 } else { 2 }) {
                    let p = [x + dx, y, z + dz];
                    if !self.clear(grid, p) {
                        continue;
                    }
                    if sx != 0 && sz != 0 {
                        grid.set(p, self.magma);
                        placed = true;
                    }
                    let shifted = [x + dx + sx, y, z + dz + sz];
                    if self.clear(grid, shifted) {
                        grid.set(shifted, self.lava);
                        placed = true;
                    }
                }
            }
        }
        placed
    }
}

pub(super) struct Columns {
    large: bool,
    forbidden: Vec<u32>,
    lava: u32,
    basalt: u32,
    basalt_block: u32,
}

fn provider() -> Value {
    json!({"id":"minecraft:basalt","properties":{"axis":"y"}})
}

impl Columns {
    pub(super) fn read(
        registry: &RegistrySnapshot,
        root: &Value,
        def: &Value,
        large: bool,
    ) -> io::Result<Self> {
        let (reach, height) = if large {
            (uniform(2, 3), uniform(5, 10))
        } else {
            (json!(1), uniform(1, 4))
        };
        let cluster = |weight: i32, columns: i32, radius: i32| {
            json!({
            "weight":weight,"data":{"placement":[],"feature":{
                "type":"minecraft:stepped_column_cluster","block":provider(),
                "continue_through":{"type":"minecraft:matching_blocks","blocks":"minecraft:basalt"},
                "can_replace":{"type":"minecraft:any_of","predicates":[air(),
                    {"type":"minecraft:all_of","predicates":[
                        {"type":"minecraft:matching_blocks","blocks":"minecraft:lava"},
                        {"type":"minecraft:height_range","min_inclusive":{"above_bottom":0},
                            "max_inclusive":{"relative_to_sea_level":0}}]}]},
                "cannot_place_on":"#minecraft:cannot_place_basalt_pillar_on",
                "cluster_reach":radius,"column_count":columns,"column_reach":reach,"height":height
            }}})
        };
        if *def
            != json!({"type":"minecraft:weighted_random_selector",
            "features":[cluster(9,50,5),cluster(1,15,8)]})
        {
            return Err(invalid("invalid basalt column cluster"));
        }
        Ok(Self {
            large,
            forbidden: blocks(
                registry,
                &root["tags"]["minecraft:cannot_place_basalt_pillar_on"],
            )?,
            lava: block_id(registry, "minecraft:lava")?,
            basalt: state(registry, "minecraft:basalt")?,
            basalt_block: block_id(registry, "minecraft:basalt")?,
        })
    }

    fn replace(&self, grid: &Grid, p: Pos) -> bool {
        let s = grid.state(p);
        s.plant.air_tag || (s.block == self.lava && (0..=32).contains(&p[1]))
    }

    fn supported(&self, grid: &Grid, [x, y, z]: Pos) -> bool {
        let below = grid.state([x, y - 1, z]);
        self.replace(grid, [x, y, z]) && !below.air && !self.forbidden.contains(&below.block)
    }

    fn base(&self, grid: &Grid, [x, y, z]: Pos, limit: i32) -> Option<i32> {
        if self.replace(grid, [x, y, z]) {
            return (0..limit)
                .map(|d| y - d)
                .take_while(|&h| h > 1)
                .find(|&h| self.supported(grid, [x, h, z]));
        }
        for h in y..(y + limit).min(grid.decorator.height as i32) {
            let s = grid.state([x, h, z]);
            if self.forbidden.contains(&s.block) {
                break;
            }
            if s.air {
                return Some(h);
            }
        }
        None
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos) -> bool {
        // The selector chooses the cluster before its support predicate runs.
        let (reach, count) = if random.next_bounded(10) < 9 {
            (5, 50)
        } else {
            (8, 15)
        };
        if !self.supported(grid, [x, y, z]) {
            return false;
        }
        let height = if self.large {
            5 + random.next_bounded(6)
        } else {
            1 + random.next_bounded(4)
        };
        let radius = height.min(reach);
        let mut placed = false;
        for _ in 0..count {
            let dx = random.next_bounded(2 * radius + 1) - radius;
            random.next_bounded(1); // randomBetweenClosed still samples the fixed Y.
            let dz = random.next_bounded(2 * radius + 1) - radius;
            let remaining = height - dx.abs() - dz.abs();
            if remaining < 0 {
                continue;
            }
            let extent = if self.large {
                2 + random.next_bounded(2)
            } else {
                1
            };
            for oz in -extent..=extent {
                for ox in -extent..=extent {
                    let limit = ox.abs() + oz.abs();
                    let x = x + dx + ox;
                    let z = z + dz + oz;
                    let Some(bottom) = self.base(grid, [x, y, z], limit) else {
                        continue;
                    };
                    for h in bottom..=bottom + remaining - limit / 2 {
                        let p = [x, h, z];
                        if self.replace(grid, p) {
                            grid.set(p, self.basalt);
                            placed = true;
                        } else if grid.state(p).block != self.basalt_block {
                            break;
                        }
                    }
                }
            }
        }
        placed
    }
}

fn non_air(dy: i32) -> Value {
    json!({"type":"minecraft:not","predicate":{
        "type":"minecraft:matching_block_tag","tag":"minecraft:air","offset":[0,dy,0]}})
}

pub(super) fn read_pillar(
    registry: &RegistrySnapshot,
    def: &Value,
    predicate: &Value,
) -> io::Result<u32> {
    let mut caps = vec![json!({"placement":[shift(0,-1,0)],"feature":{
        "type":"minecraft:projected_random_patchy_square","size":3,"max_projection_height":3,
        "project_through":air(),"block":{"type":"minecraft:rule_based",
            "rules":[{"if_true":non_air(-1),"then":provider()}]}}})];
    let pillar = json!({"type":"minecraft:single_block_pillar","direction":"down",
        "block":provider(),"can_replace":air()});
    let mut pillars = vec![json!({"placement":[],"feature":pillar})];
    for [dx, dz] in SIDES {
        let offset = shift(dx, 0, dz);
        caps.push(
            json!({"placement":[{"type":"minecraft:rarity_filter","chance":2},offset],
            "feature":{"type":"minecraft:simple_block","to_place":provider()}}),
        );
        let mut side = pillar.clone();
        side["chance_to_continue"] = json!(0.9);
        pillars.push(json!({"feature":side,"placement":[offset]}));
    }
    pillars[0]["feature"]["cap_feature"] =
        json!({"placement":[],"feature":{"type":"minecraft:overlay","features":caps}});
    if *predicate != filter(non_air(1))
        || *def != json!({"type":"minecraft:overlay","features":pillars})
    {
        return Err(invalid("invalid basalt pillar"));
    }
    state(registry, "minecraft:basalt")
}

fn descend(
    grid: &mut Grid,
    random: &mut Random,
    [x, mut y, z]: Pos,
    basalt: u32,
    chance: f32,
) -> i32 {
    while grid.state([x, y, z]).plant.air_tag
        && random.next_float() < chance
        && (0..grid.decorator.height as i32).contains(&y)
    {
        grid.set([x, y, z], basalt);
        y -= 1;
    }
    y + 1
}

pub(super) fn pillar(grid: &mut Grid, random: &mut Random, [x, y, z]: Pos, basalt: u32) -> bool {
    if !grid.state([x, y, z]).plant.air_tag || grid.state([x, y + 1, z]).plant.air_tag {
        return false;
    }
    let end = descend(grid, random, [x, y, z], basalt, 1.0);
    for dx in -3i32..=3 {
        for dz in -3i32..=3 {
            if random.next_bounded(10) >= 10 - dx.abs() * dz.abs() {
                continue;
            }
            for h in (end - 4..end).rev() {
                if !grid.state([x + dx, h - 1, z + dz]).plant.air_tag {
                    grid.set([x + dx, h, z + dz], basalt);
                    break;
                }
            }
        }
    }
    for [dx, dz] in SIDES {
        if random.next_float() < 0.5 {
            grid.set([x + dx, end, z + dz], basalt);
        }
    }
    for [dx, dz] in SIDES {
        descend(grid, random, [x + dx, y, z + dz], basalt, 0.9);
    }
    true
}
