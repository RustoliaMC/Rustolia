use super::*;

pub(in crate::terrain::ore) struct Lake {
    fluid: u32,
    barrier: u32,
    excluded: Option<u32>,
    cave_air: u32,
    liquid: [u32; 3],
    protected: Vec<u32>,
    barrier_protected: Vec<u32>,
}

impl Lake {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let def = &row["definition"];
        let excluded = |key: &str| json!({"type":"minecraft:not","predicate":{"type":"minecraft:matching_block_tag","tag":key}});
        if def["fluid"] != json!({"id":"minecraft:lava","properties":{"level":"0"}})
            || def["barrier"] != json!({"id":"minecraft:stone"})
            || def["can_place_feature"]["type"] != "minecraft:true"
            || def["can_replace_with_air_or_fluid"] != excluded("minecraft:features_cannot_replace")
            || def["can_replace_with_barrier"]
                != excluded("minecraft:lava_pool_stone_cannot_replace")
        {
            return Err(invalid("unsupported lava lake definition"));
        }
        let (chance, placement) = match text(&row["name"])? {
            "minecraft:lake_lava_surface" => {
                let [map] = pipeline(row, 200)? else {
                    return Err(invalid("invalid surface lake placement"));
                };
                if map["type"] != "minecraft:heightmap" || map["heightmap"] != "WORLD_SURFACE_WG" {
                    return Err(invalid("unsupported surface lake heightmap"));
                }
                (
                    200,
                    Placement::Patch {
                        map: PlantMap::World,
                        rare: None,
                    },
                )
            }
            "minecraft:lake_lava_underground" => {
                let [height, scan, filter] = pipeline(row, 9)? else {
                    return Err(invalid("invalid underground lake placement"));
                };
                if height["type"] != "minecraft:height_range"
                    || height["height"]
                        != json!({"type":"minecraft:uniform","min_inclusive":{"absolute":0},"max_inclusive":{"below_top":0}})
                    || scan
                        != &json!({"type":"minecraft:environment_scan","direction_of_search":"down","max_steps":32,
                        "target_condition":{"type":"minecraft:all_of","predicates":[excluded("minecraft:air"),{"type":"minecraft:inside_world_bounds","offset":[0,-5,0]}]}})
                    || filter
                        != &json!({"type":"minecraft:surface_relative_threshold_filter","heightmap":"OCEAN_FLOOR_WG","max_inclusive":-5})
                {
                    return Err(invalid("unsupported underground lake placement"));
                }
                (9, Placement::UndergroundLake)
            }
            _ => return Err(invalid("unknown lava lake")),
        };
        let lake = Self::materials(root, registry, "minecraft:lava", "minecraft:stone", None)?;
        Ok((Count::Rare(chance), placement, Feature::Lake(lake)))
    }

    pub(super) fn materials(
        root: &Value,
        registry: &RegistrySnapshot,
        fluid: &str,
        barrier: &str,
        excluded: Option<u32>,
    ) -> io::Result<Self> {
        Ok(Self {
            fluid: state(registry, fluid)?,
            barrier: state(registry, barrier)?,
            excluded,
            cave_air: state(registry, "minecraft:cave_air")?,
            liquid: [
                block_id(registry, "minecraft:water")?,
                block_id(registry, "minecraft:lava")?,
                block_id(registry, "minecraft:bubble_column")?,
            ],
            protected: tag(root, registry, "minecraft:features_cannot_replace")?,
            barrier_protected: tag(root, registry, "minecraft:lava_pool_stone_cannot_replace")?,
        })
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> bool {
        if y <= grid.decorator.min_y + 4 {
            return false;
        }
        let interior = mask(random);
        let mut shell = Vec::new();
        // Java iterates X, Z, then Y for each of validation, fill and barrier.
        let pos = |i: usize| {
            [
                x - 8 + (i >> 7) as i32,
                y - 4 + (i & 7) as i32,
                z - 8 + ((i >> 3) & 15) as i32,
            ]
        };
        for (i, &inside) in interior.iter().enumerate() {
            if inside || !on_shell(&interior, i) {
                continue;
            }
            let point = pos(i);
            let block = grid.state(point);
            if (i & 7 >= 4 && self.liquid.contains(&block.block))
                || (i & 7 < 4 && !block.legacy_solid && grid.state_id(point) != self.fluid)
                || self.excluded.is_some_and(|id| block.block == id)
            {
                return false;
            }
            shell.push(i);
        }
        for (i, &inside) in interior.iter().enumerate() {
            if !inside {
                continue;
            }
            let point = pos(i);
            if self.protected.contains(&grid.state(point).block) {
                continue;
            }
            if i & 7 >= 4 {
                grid.set(point, self.cave_air);
                grid.block_ticks.push(GeneratedBlockTick {
                    pos: point,
                    id: "minecraft:cave_air".into(),
                    delay: 0,
                    priority: 0,
                });
                mark_above(grid, point);
            } else {
                grid.set(point, self.fluid);
            }
        }
        for i in shell {
            if i & 7 >= 4 && random.next_bounded(2) == 0 {
                continue;
            }
            let point = pos(i);
            let block = grid.state(point);
            if block.legacy_solid && !self.barrier_protected.contains(&block.block) {
                grid.set(point, self.barrier);
                mark_above(grid, point);
            }
        }
        true
    }
}

fn mask(random: &mut Random) -> [bool; 2048] {
    let mut cells = [false; 2048];
    for _ in 0..4 + random.next_bounded(4) {
        let xr = random.next_double() * 6. + 3.;
        let yr = random.next_double() * 4. + 2.;
        let zr = random.next_double() * 6. + 3.;
        let xp = random.next_double() * (16. - xr - 2.) + 1. + xr / 2.;
        let yp = random.next_double() * (8. - yr - 4.) + 2. + yr / 2.;
        let zp = random.next_double() * (16. - zr - 2.) + 1. + zr / 2.;
        for x in 1..15 {
            let dx = (x as f64 - xp) / (xr / 2.);
            for z in 1..15 {
                let dz = (z as f64 - zp) / (zr / 2.);
                for y in 1..7 {
                    let dy = (y as f64 - yp) / (yr / 2.);
                    if dx * dx + dy * dy + dz * dz < 1. {
                        cells[(x * 16 + z) * 8 + y] = true;
                    }
                }
            }
        }
    }
    cells
}

fn on_shell(cells: &[bool; 2048], i: usize) -> bool {
    (i >> 7 < 15 && cells[i + 128])
        || (i >> 7 > 0 && cells[i - 128])
        || (i >> 3 & 15 < 15 && cells[i + 8])
        || (i >> 3 & 15 > 0 && cells[i - 8])
        || (i & 7 < 7 && cells[i + 1])
        || (i & 7 > 0 && cells[i - 1])
}

fn mark_above(grid: &mut Grid, [x, y, z]: Pos) {
    for dy in 1..=2 {
        let p = [x, y + dy, z];
        if grid.air(p) {
            break;
        }
        grid.post_processing.push(p);
    }
}
