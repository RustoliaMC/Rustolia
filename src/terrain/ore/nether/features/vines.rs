use super::*;

pub(super) struct Stems {
    plant: u32,
    // State IDs for ages 17 through 25, in age order.
    tips: [u32; 9],
}

impl Stems {
    pub(super) fn read(registry: &RegistrySnapshot, id: &str) -> io::Result<Self> {
        let mut tips = [0; 9];
        for (index, tip) in tips.iter_mut().enumerate() {
            *tip = registry
                .block_state_id(id, &[("age", &(17 + index).to_string())])
                .ok_or_else(|| invalid("missing Nether vine age"))?;
        }
        Ok(Self {
            plant: state(registry, &format!("{id}_plant"))?,
            tips,
        })
    }

    pub(super) fn hanging_state(&self, age: Option<u8>) -> u32 {
        age.map_or(self.plant, |a| self.tips[usize::from(a - 17)])
    }

    // BlockColumnFeature probes one position ahead before placing. It
    // consumes the age draw only if the prioritized tip survived truncation.
    fn column(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos, up: bool) {
        let dir = if up { 1 } else { -1 };
        let height = match random.next_bounded(15) {
            0..=9 => random.next_bounded(8) + i32::from(!up),
            10..=11 => {
                if up {
                    1 + random.next_bounded(15)
                } else {
                    2 + random.next_bounded(16)
                }
            }
            _ => i32::from(!up),
        } + 1;
        let available = (0..height)
            .find(|i| !grid.state([x, y + dir * (i + 1), z]).plant.air_tag)
            .unwrap_or(height);
        for i in 0..available {
            let id = if i == available - 1 {
                self.tips[random.next_bounded(9) as usize]
            } else {
                self.plant
            };
            grid.set([x, y + dir * i, z], id);
        }
    }
}

pub(super) struct Vines {
    support: Vec<u32>,
    stems: Stems,
    wart: Option<u32>,
}

fn column_config(name: &str, up: bool) -> Value {
    let base = i32::from(!up);
    let direction = if up { "up" } else { "down" };
    let long = if up { uniform(1, 15) } else { uniform(2, 17) };
    json!({"type":"minecraft:block_column","prioritize_tip":true,"direction":direction,
        "allowed_placement":air(),"layers":[
            {"provider":{"id":format!("{name}_plant")},"height":{"type":"minecraft:weighted_list",
              "distribution":[{"weight":10,"data":uniform(base,7+base)},{"weight":2,"data":long},{"weight":3,"data":base}]}},
            {"height":1,"provider":{"type":"minecraft:randomized_int","source":{"id":name,"properties":{"age":"0"}},
             "property":"age","values":uniform(17,25)}}]})
}

impl Vines {
    pub(super) fn read(
        registry: &RegistrySnapshot,
        def: &Value,
        modifiers: &[Value],
        up: bool,
    ) -> io::Result<Self> {
        let (name, support, dy) = if up {
            (
                "minecraft:twisting_vines",
                json!([
                    "minecraft:netherrack",
                    "minecraft:warped_nylium",
                    "minecraft:warped_wart_block"
                ]),
                -1,
            )
        } else {
            (
                "minecraft:weeping_vines",
                json!(["minecraft:netherrack", "minecraft:nether_wart_block"]),
                1,
            )
        };
        let base =
            filter(json!({"type":"minecraft:matching_blocks","offset":[0,dy,0],"blocks":support}));
        let column = column_config(name, up);
        let wart = if up {
            let offsets = json!({"type":"minecraft:offset","x":uniform(-8,8),"y":uniform(-4,4),"z":uniform(-8,8)});
            let scan = json!({"type":"minecraft:environment_scan","direction_of_search":"down","max_steps":32,
                "target_condition":{"type":"minecraft:not","predicate":air()}});
            if *def != column
                || modifiers
                    != [
                        base.clone(),
                        json!({"type":"minecraft:count","count":64}),
                        offsets,
                        shift(0, -1, 0),
                        scan,
                        shift(0, 1, 0),
                        base,
                    ]
            {
                return Err(invalid("invalid twisting vine chain"));
            }
            None
        } else {
            let trapezoid = |min: i32, max: i32, plateau: i32| json!({"type":"minecraft:trapezoid","min":min,"max":max,"plateau":plateau});
            let y = trapezoid(-4, 1, 3);
            let neighbors = json!({"type":"minecraft:random_neighbor_spread","attempts":200,
                "block":{"id":"minecraft:nether_wart_block"},"accepted_neighbors":support,
                "can_replace":air(),"xz_offset":trapezoid(-5,5,0),"y_offset":y});
            let offsets = json!({"type":"minecraft:offset","x":trapezoid(-7,7,0),"y":y,"z":trapezoid(-7,7,0)});
            let overlay = json!({"type":"minecraft:overlay","features":[{"feature":neighbors,"placement":[]},
                 {"feature":column,"placement":[{"type":"minecraft:count","count":100},offsets,base]}]});
            if *def != overlay || modifiers != [base] {
                return Err(invalid("invalid weeping vine overlay"));
            }
            Some(state(registry, "minecraft:nether_wart_block")?)
        };
        Ok(Self {
            support: blocks(registry, &support)?,
            stems: Stems::read(registry, name)?,
            wart,
        })
    }

    fn valid(&self, grid: &Grid, [x, y, z]: Pos) -> bool {
        let dy = if self.wart.is_some() { 1 } else { -1 };
        grid.state([x, y, z]).plant.air_tag
            && self.support.contains(&grid.state([x, y + dy, z]).block)
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, origin: Pos) -> bool {
        if !self.valid(grid, origin) {
            return false;
        }
        let [x, y, z] = origin;
        if let Some(wart) = self.wart {
            grid.set(origin, wart);
            for _ in 0..200 {
                let [x, y, z] = spread(random, origin, 6);
                if grid.state([x, y, z]).plant.air_tag
                    && [
                        [x, y - 1, z],
                        [x, y + 1, z],
                        [x - 1, y, z],
                        [x + 1, y, z],
                        [x, y, z - 1],
                        [x, y, z + 1],
                    ]
                    .into_iter()
                    .filter(|&p| self.support.contains(&grid.state(p).block))
                    .take(2)
                    .count()
                        == 1
                {
                    grid.set([x, y, z], wart);
                }
            }
            for _ in 0..100 {
                let p = spread(random, origin, 8);
                if self.valid(grid, p) {
                    self.stems.column(grid, random, p, false);
                }
            }
            return true;
        }
        let mut placed = false;
        for _ in 0..64 {
            let x = x + random.next_bounded(17) - 8;
            let mut y = y + random.next_bounded(9) - 5;
            let z = z + random.next_bounded(17) - 8;
            for _ in 0..=32 {
                if !grid.state([x, y, z]).plant.air_tag {
                    let p = [x, y + 1, z];
                    if self.valid(grid, p) {
                        self.stems.column(grid, random, p, true);
                        placed = true;
                    }
                    break;
                }
                y -= 1;
                if y < 0 {
                    break;
                }
            }
        }
        placed
    }
}

fn spread(random: &mut Random, [x, y, z]: Pos, bound: i32) -> Pos {
    [
        x + random.next_bounded(bound) - random.next_bounded(bound),
        y - 4 + random.next_bounded(5) + random.next_bounded(2),
        z + random.next_bounded(bound) - random.next_bounded(bound),
    ]
}
