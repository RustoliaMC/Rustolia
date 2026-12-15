//! Resolve the pinned aquatic pipelines once per generator, preserving
//! selector and tag iteration order in the compiled state tables.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{int, list, text};
use serde_json::{Value, json};

pub(in crate::terrain::ore) const NAMES: [&str; 12] = [
    "minecraft:seagrass_warm",
    "minecraft:seagrass_normal",
    "minecraft:seagrass_cold",
    "minecraft:seagrass_river",
    "minecraft:seagrass_swamp",
    "minecraft:seagrass_deep_warm",
    "minecraft:seagrass_deep",
    "minecraft:seagrass_deep_cold",
    "minecraft:sea_pickle",
    "minecraft:kelp_warm",
    "minecraft:kelp_cold",
    "minecraft:warm_ocean_vegetation",
];

fn tags(root: &Value, key: &str, registry: &RegistrySnapshot) -> io::Result<Vec<u32>> {
    list(&root["tags"][key])?
        .iter()
        .map(|v| block_id(registry, text(v)?))
        .collect()
}

fn state(registry: &RegistrySnapshot, name: &str, props: &[(&str, &str)]) -> io::Result<u32> {
    registry
        .block_state_id(name, props)
        .ok_or_else(|| invalid(format!("unknown aquatic state {name}")))
}

fn pickles(registry: &RegistrySnapshot) -> io::Result<[u32; 4]> {
    let mut result = [0; 4];
    for (i, id) in result.iter_mut().enumerate() {
        *id = state(
            registry,
            "minecraft:sea_pickle",
            &[("pickles", &(i + 1).to_string()), ("waterlogged", "true")],
        )?;
    }
    Ok(result)
}

fn noise(v: &Value) -> io::Result<Count> {
    let ratio = int(&v["noise_to_count_ratio"])?;
    let factor = v["noise_factor"]
        .as_f64()
        .ok_or_else(|| invalid("missing aquatic noise factor"))?;
    if v["type"] != "minecraft:noise_based_count"
        || v.get("noise_offset").is_some()
        || !(1..=256).contains(&ratio)
        || !(1.0..=1024.0).contains(&factor)
    {
        return Err(invalid("unsupported aquatic count"));
    }
    Ok(Count::NoiseBased {
        ratio,
        factor,
        offset: 0.,
    })
}

impl Aquatic {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let water = block_id(registry, "minecraft:water")?;
        let name = text(&row["name"])?;
        let config = &row["definition"];
        let [rest @ .., biome] = list(&row["placement"])? else {
            return Err(invalid("empty aquatic placement"));
        };
        if biome["type"] != "minecraft:biome" || row["step"] != 9 {
            return Err(invalid("invalid aquatic biome filter"));
        }
        let (count, scatter, plant) = if name == "minecraft:warm_ocean_vegetation" {
            let [freq, square, height] = rest else {
                return Err(invalid("invalid coral modifiers"));
            };
            if square["type"] != "minecraft:in_square" || height["heightmap"] != "OCEAN_FLOOR_WG" {
                return Err(invalid("unsupported coral height"));
            }
            (
                noise(freq)?,
                None,
                Plant::Coral(coral::Reef::read(config, root, registry, water)?),
            )
        } else if name.starts_with("minecraft:kelp_") {
            let [freq, square, height, filter] = rest else {
                return Err(invalid("invalid kelp modifiers"));
            };
            let [body, tip] = list(&config["layers"])? else {
                return Err(invalid("invalid kelp layers"));
            };
            let allowed = &config["allowed_placement"]["predicates"];
            let predicates = &filter["predicate"]["predicates"];
            if square["type"] != "minecraft:in_square"
                || height["heightmap"] != "OCEAN_FLOOR"
                || config["type"] != "minecraft:block_column"
                || config["direction"] != "up"
                || config["prioritize_tip"] != true
                || body["height"]["min_inclusive"] != 0
                || body["height"]["max_inclusive"] != 9
                || body["provider"]["id"] != "minecraft:kelp_plant"
                || tip["height"] != 1
                || tip["provider"]["source"]["id"] != "minecraft:kelp"
                || tip["provider"]["property"] != "age"
                || tip["provider"]["values"]["min_inclusive"] != 20
                || tip["provider"]["values"]["max_inclusive"] != 23
                || allowed[0]["blocks"] != "minecraft:water"
                || allowed[1]["blocks"] != "minecraft:water"
                || allowed[1]["offset"] != json!([0, 1, 0])
                || predicates[0] != allowed[0]
                || predicates[1] != allowed[1]
                || predicates[2]["direction"] != "up"
                || predicates[3]["predicate"]["tag"] != "minecraft:cannot_support_kelp"
            {
                return Err(invalid("unsupported kelp placement"));
            }
            let mut tips = [0; 4];
            for (i, id) in tips.iter_mut().enumerate() {
                *id = state(
                    registry,
                    "minecraft:kelp",
                    &[("age", &(i + 20).to_string())],
                )?;
            }
            (
                noise(freq)?,
                None,
                Plant::Kelp {
                    body: state(registry, "minecraft:kelp_plant", &[])?,
                    tips,
                    excludes: tags(root, "minecraft:cannot_support_kelp", registry)?,
                },
            )
        } else {
            let [prefix @ .., square, repeat, offset, height, water_filter] = rest else {
                return Err(invalid("invalid underwater patch modifiers"));
            };
            if square["type"] != "minecraft:in_square"
                || repeat["type"] != "minecraft:count"
                || offset["type"] != "minecraft:offset"
                || height["heightmap"] != "OCEAN_FLOOR"
                || water_filter["predicate"]["blocks"] != "minecraft:water"
            {
                return Err(invalid("unsupported underwater placement"));
            }
            for (axis, n) in [("x", 7), ("y", 0), ("z", 7)] {
                if offset[axis]
                    != json!({"type":"minecraft:trapezoid","min":-n,"max":n,"plateau":0})
                {
                    return Err(invalid("unsupported underwater offset"));
                }
            }
            let scatter = int(&repeat["count"])?;
            if !(1..=128).contains(&scatter) {
                return Err(invalid("invalid aquatic patch size"));
            }
            let (count, plant) = if name == "minecraft:sea_pickle" {
                let [rare] = prefix else {
                    return Err(invalid("missing sea pickle rarity"));
                };
                let provider = &config["to_place"];
                if rare["type"] != "minecraft:rarity_filter"
                    || config["type"] != "minecraft:simple_block"
                    || provider["source"]["id"] != "minecraft:sea_pickle"
                    || provider["property"] != "pickles"
                    || provider["values"]["min_inclusive"] != 1
                    || provider["values"]["max_inclusive"] != 4
                {
                    return Err(invalid("unsupported sea pickle placement"));
                }
                let mut support = vec![false; registry.block_states().len()];
                let states = root["pickle_support"]
                    .as_array()
                    .filter(|a| a.len() <= support.len())
                    .ok_or_else(|| invalid("invalid pickle support table"))?;
                for v in states {
                    let value = support
                        .get_mut(int(v)? as usize)
                        .ok_or_else(|| invalid("invalid sea pickle support"))?;
                    if std::mem::replace(value, true) {
                        return Err(invalid("duplicate sea pickle support state"));
                    }
                }
                (
                    Count::read(rare)?,
                    Plant::Pickles {
                        states: pickles(registry)?,
                        support,
                    },
                )
            } else {
                let [a, b] = list(&config["features"])? else {
                    return Err(invalid("missing seagrass entries"));
                };
                let tall_weight = int(&a["weight"])?;
                if !prefix.is_empty()
                    || config["type"] != "minecraft:weighted_random_selector"
                    || !(0..=100).contains(&tall_weight)
                    || int(&b["weight"])? != 100 - tall_weight
                    || a["data"]["feature"]["to_place"]["id"] != "minecraft:tall_seagrass"
                    || a["data"]["placement"][0]["predicate"]["offset"] != json!([0, 1, 0])
                    || a["data"]["placement"][0]["predicate"]["blocks"] != "minecraft:water"
                    || b["data"]["feature"]["to_place"]["id"] != "minecraft:seagrass"
                {
                    return Err(invalid("unsupported seagrass selector"));
                }
                (
                    Count::Fixed(1),
                    Plant::Seagrass {
                        tall_weight,
                        // LiquidBlock's fluid state is a source at zero
                        // and clamps levels 8..15 to full falling water.
                        full_water: std::iter::once(0)
                            .chain(8..=15)
                            .map(|level| {
                                state(
                                    registry,
                                    "minecraft:water",
                                    &[("level", &level.to_string())],
                                )
                            })
                            .collect::<io::Result<_>>()?,
                        short: state(registry, "minecraft:seagrass", &[])?,
                        lower: state(registry, "minecraft:tall_seagrass", &[("half", "lower")])?,
                        upper: state(registry, "minecraft:tall_seagrass", &[("half", "upper")])?,
                        excludes: tags(root, "minecraft:cannot_support_seagrass", registry)?,
                    },
                )
            };
            (count, Some(scatter), plant)
        };
        Ok((
            count,
            Placement::InSquare,
            Feature::Aquatic(Box::new(Self {
                water,
                scatter,
                plant,
            })),
        ))
    }
}

impl coral::Reef {
    fn read(
        config: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        water: u32,
    ) -> io::Result<Self> {
        let options = list(&config["features"])?;
        if config["type"] != "minecraft:simple_random_selector" || options.len() != 15 {
            return Err(invalid("invalid coral options"));
        }
        let mut blocks = [0; 5];
        for (i, set) in options.as_chunks::<3>().0.iter().enumerate() {
            let [tree, claw, box_feature] = set;
            let name = text(&box_feature["feature"])?;
            let modifiers = &box_feature["placement"];
            let config = &root["coral"][name];
            if tree["feature"]["type"] != "minecraft:coral_tree"
                || claw["feature"]["type"] != "minecraft:coral_claw"
                || tree["feature"]["feature"]["feature"] != name
                || claw["feature"]["feature"]["feature"] != name
                || modifiers[0]["y"]["min_inclusive"] != -3
                || modifiers[0]["y"]["max_inclusive"] != -1
                || modifiers[1]["type"] != "minecraft:cuboid"
                || modifiers[1]["include_edges"] != false
                || modifiers[1]["include_interior"] != false
                || modifiers[1]["xz_size"] != modifiers[1]["y_size"]
                || modifiers[1]["xz_size"]["min_inclusive"] != 3
                || modifiers[1]["xz_size"]["max_inclusive"] != 5
                || modifiers[2]["chance"] != 0.9
                || config["type"] != "minecraft:overlay"
                || config["features"][1]["feature"] != "minecraft:coral/block_decoration"
            {
                return Err(invalid("unsupported coral shape"));
            }
            blocks[i] = state(
                registry,
                text(&config["features"][0]["feature"]["to_place"]["id"])?,
                &[],
            )?;
        }
        let overlay = &root["coral"]["minecraft:coral/block_decoration"]["features"];
        let choice = &overlay[0]["feature"]["features"];
        if choice[0]["weight"] != 20 || choice[1]["weight"] != 3 || choice[2]["weight"] != 57 {
            return Err(invalid("invalid coral decoration weights"));
        }
        let coral_blocks = tags(root, "minecraft:corals", registry)?;
        let plants = list(&root["tags"]["minecraft:corals"])?
            .iter()
            .map(|v| {
                registry
                    .default_block_state(text(v)?)
                    .ok_or_else(|| invalid("unknown coral plant"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut walls = Vec::new();
        for name in list(&root["tags"]["minecraft:wall_corals"])? {
            let mut row = [0; 4];
            for (i, facing) in ["north", "east", "south", "west"].into_iter().enumerate() {
                let wall = &overlay[i + 1];
                if wall["feature"]["to_place"]["direction"] != facing
                    || wall["placement"][0]["chance"] != 0.2
                {
                    return Err(invalid("invalid wall coral orientation"));
                }
                row[i] = state(
                    registry,
                    text(name)?,
                    &[("facing", facing), ("waterlogged", "true")],
                )?;
            }
            walls.push(row);
        }
        if walls.len() != 5 || plants.len() != 10 {
            return Err(invalid("incomplete coral tags"));
        }
        Ok(Self {
            water,
            blocks,
            coral_blocks,
            plants,
            walls,
            pickles: pickles(registry)?,
        })
    }
}
