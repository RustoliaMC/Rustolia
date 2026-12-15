use super::*;
use serde_json::json;

fn sapling(filter: &Value) -> bool {
    let predicate = &filter["predicate"];
    filter["type"] == "minecraft:block_predicate_filter"
        && predicate["type"] == "minecraft:would_survive"
        && predicate.get("offset").is_none()
        && matches!(
            predicate["state"].as_str(),
            Some(
                "minecraft:oak_sapling"
                    | "minecraft:birch_sapling"
                    | "minecraft:spruce_sapling"
                    | "minecraft:cherry_sapling"
                    | "minecraft:acacia_sapling"
                    | "minecraft:jungle_sapling"
                    | "minecraft:dark_oak_sapling"
                    | "minecraft:pale_oak_sapling"
                    | "minecraft:poplar_sapling"
            )
        )
}

fn probability(value: &Value) -> io::Result<f32> {
    let probability = float(value)?;
    if !(0.0..=1.0).contains(&probability) {
        return Err(invalid("invalid tree probability"));
    }
    Ok(probability)
}

impl Woodland {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        tree: Arc<Tree>,
    ) -> io::Result<(Count, Placement, Feature)> {
        if row["name"] == "minecraft:pale_moss_patch" {
            let [count, square, map, biome] = list(&row["placement"])? else {
                return Err(invalid("invalid pale moss placement"));
            };
            if count["type"] != "minecraft:count"
                || count["count"] != 1
                || square["type"] != "minecraft:in_square"
                || map["type"] != "minecraft:heightmap"
                || map["heightmap"] != "MOTION_BLOCKING_NO_LEAVES"
                || biome["type"] != "minecraft:biome"
            {
                return Err(invalid("unsupported pale moss placement"));
            }
            let options = Selection::PalePatch(Box::new(moss::PatchStates::read(root, registry)?));
            return Ok((
                Count::Fixed(1),
                Placement::Patch {
                    map: PlantMap::WithoutLeaves,
                    rare: None,
                },
                Feature::Woodland(Box::new(Self {
                    tree,
                    sapling: false,
                    options,
                })),
            ));
        }
        if row["name"] == "minecraft:mushroom_island_vegetation" {
            let [square, map, biome] = list(&row["placement"])? else {
                return Err(invalid("invalid mushroom island placement"));
            };
            let [red, brown] = list(&row["options"])? else {
                return Err(invalid("missing mushroom island alternatives"));
            };
            if square["type"] != "minecraft:in_square"
                || map["type"] != "minecraft:heightmap"
                || map["heightmap"] != "MOTION_BLOCKING"
                || biome["type"] != "minecraft:biome"
            {
                return Err(invalid("unsupported mushroom island placement"));
            }
            let options = Selection::Island([
                Mushroom::read(red, root, registry)?,
                Mushroom::read(brown, root, registry)?,
            ]);
            return Ok((
                Count::Fixed(1),
                Placement::Patch {
                    map: PlantMap::Motion,
                    rare: None,
                },
                Feature::Woodland(Box::new(Self {
                    tree,
                    sapling: false,
                    options,
                })),
            ));
        }
        let [count, square, water, map, tail @ ..] = list(&row["placement"])? else {
            return Err(invalid("invalid woodland placement"));
        };
        let depth = if row["name"] == "minecraft:trees_mangrove" {
            5
        } else {
            0
        };
        if square["type"] != "minecraft:in_square"
            || water["type"] != "minecraft:surface_water_depth_filter"
            || water["max_water_depth"] != depth
            || map["type"] != "minecraft:heightmap"
            || map["heightmap"] != "OCEAN_FLOOR"
        {
            return Err(invalid("unsupported woodland placement"));
        }
        let check_sapling = match tail {
            [a] if a["type"] == "minecraft:biome" => false,
            [a, b]
                if (a["type"] == "minecraft:biome" && sapling(b))
                    || (b["type"] == "minecraft:biome" && sapling(a)) =>
            {
                true
            }
            _ => return Err(invalid("unsupported woodland filter")),
        };
        let count = if count["type"] == "minecraft:rarity_filter" && count["chance"] == 100 {
            Count::Rare(100)
        } else if depth == 5 && count["type"] == "minecraft:count" && count["count"] == 25 {
            Count::Fixed(25)
        } else if matches!(
            row["name"].as_str(),
            Some("minecraft:dark_forest_vegetation" | "minecraft:pale_garden_vegetation")
        ) && count["type"] == "minecraft:count"
            && count["count"] == 16
        {
            Count::Fixed(16)
        } else if row["name"] == "minecraft:trees_dappled_forest"
            && count["type"] == "minecraft:count"
            && count["count"] == 6
        {
            Count::Fixed(6)
        } else {
            let [first, last] = list(&count["count"]["distribution"])? else {
                return Err(invalid("missing woodland frequency"));
            };
            let base = int(&first["data"])?;
            let weight = int(&first["weight"])?;
            if count["type"] != "minecraft:count"
                || count["count"]["type"] != "minecraft:weighted_list"
                || !matches!(base, 0..=10 | 30 | 50)
                || !matches!(weight, 9 | 19)
                || last["data"] != base + 1
                || last["weight"] != 1
            {
                return Err(invalid("invalid woodland frequency"));
            }
            Count::Extra(base, weight + 1)
        };
        let selector = &row["definition"];
        // TREES_CHERRY places CHERRY_BEES_005 directly. Its sapling predicate
        // belongs to the outer placement and it makes no selector roll.
        let direct = selector["type"] == "minecraft:tree" && check_sapling;
        let weighted = selector["type"] == "minecraft:weighted_random_selector";
        let (branches, choices): (&[Value], &[Value]) = if direct {
            (&[], std::slice::from_ref(row))
        } else {
            let branches = list(&selector["features"])?;
            let choices = list(&row["options"])?;
            if weighted {
                if branches.is_empty() || branches.len() != choices.len() {
                    return Err(invalid("invalid weighted woodland alternatives"));
                }
            } else if branches.len() + 1 != choices.len() || selector.get("default").is_none() {
                return Err(invalid("invalid woodland alternatives"));
            }
            (branches, choices)
        };
        let mut options = Vec::with_capacity(choices.len());
        for (i, option) in choices.iter().enumerate() {
            let chance = branches
                .get(i)
                .filter(|_| !weighted)
                .map(|b| probability(&b["chance"]))
                .transpose()?;
            if matches!(
                option["definition"]["type"].as_str(),
                Some("minecraft:huge_red_mushroom" | "minecraft:huge_brown_mushroom")
            ) {
                options.push(Choice {
                    chance,
                    substrate: Substrate::Any,
                    kind: Kind::Mushroom(Mushroom::read(option, root, registry)?),
                });
                continue;
            }
            if row["name"] == "minecraft:bamboo_vegetation" && chance.is_none() {
                // The default child is an inline GRASS_JUNGLE patch, with
                // its own offsets and an exclusion for existing podzol.
                if option["definition"]["type"] != "minecraft:simple_block"
                    || list(&option["placement"])?.len() != 3
                {
                    return Err(invalid("invalid bamboo understory"));
                }
                let Feature::Patch(patch) =
                    Patch::body(option, &root["providers"], registry, false)?
                else {
                    return Err(invalid("missing jungle grass"));
                };
                options.push(Choice {
                    chance,
                    substrate: Substrate::Any,
                    kind: Kind::Patch(patch),
                });
                continue;
            }
            let placement: &[Value] = if direct {
                &[]
            } else {
                list(&option["placement"])?
            };
            options.push(Choice::tree(
                option,
                root,
                registry,
                placement,
                check_sapling,
                chance,
            )?);
        }
        let options = if weighted {
            let mut total = 0i32;
            let mut results = Vec::with_capacity(options.len());
            for (branch, choice) in branches.iter().zip(options) {
                let weight = int(&branch["weight"])?;
                if weight <= 0 {
                    return Err(invalid("nonpositive woodland weight"));
                }
                total = total
                    .checked_add(weight)
                    .ok_or_else(|| invalid("woodland weight overflow"))?;
                results.push((total, choice));
            }
            Selection::Weighted(results, total)
        } else {
            Selection::Ordered(options)
        };
        let group = Self {
            tree,
            sapling: check_sapling,
            options,
        };
        Ok((
            count,
            Placement::Tree(depth),
            Feature::Woodland(Box::new(group)),
        ))
    }
}

impl Fallen {
    fn read(def: &Value, root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let provider = &def["log_length"];
        let min = int(&provider["min_inclusive"])?;
        let max = int(&provider["max_inclusive"])?;
        let vines = match list(&def["stump_decorators"])? {
            [] => false,
            [v] if v["type"] == "minecraft:trunk_vine" => true,
            _ => return Err(invalid("invalid fallen stump")),
        };
        let (attachment, shelf) = match list(&def["log_decorators"])? {
            [attachment] => (attachment, None),
            [attachment, shelf] => (attachment, Some(Shelf::read(shelf, registry)?)),
            _ => return Err(invalid("invalid fallen log attachments")),
        };
        // The longest vanilla log reaches at most fifteen blocks from its stump.
        if provider["type"] != "minecraft:uniform"
            || !(4..=15).contains(&min)
            || !(min..=15).contains(&max)
            || attachment["type"] != "minecraft:attached_to_logs"
            || attachment["directions"] != json!(["up"])
        {
            return Err(invalid("unsupported fallen log"));
        }
        Ok(Self {
            length: [min, max],
            vines,
            probability: probability(&attachment["probability"])?,
            mushrooms: Provider::read(&attachment["block_provider"], &root["providers"], registry)?,
            shelf,
        })
    }
}

impl Standing {
    fn read(def: &Value, root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let trunk = &def["trunk_placer"];
        let height = [
            int(&trunk["base_height"])?,
            int(&trunk["height_rand_a"])?,
            int(&trunk["height_rand_b"])?,
        ];
        let f = &def["foliage_placer"];
        let size = &def["minimum_size"];
        let straight = trunk["type"] == "minecraft:straight_trunk_placer";
        let uniform = |min: i32, max: i32| json!({"type":"minecraft:uniform","min_inclusive":min,"max_inclusive":max});
        let conifer_size =
            json!({"type":"minecraft:two_layers_feature_size","limit":2,"upper_size":2});
        let spreading = json!({"type":"minecraft:two_layers_feature_size","upper_size":2});
        let mangrove = trunk["type"] == "minecraft:upwards_branching_trunk_placer";
        if def.get("root_placer").is_some() != mangrove
            || def["below_trunk_provider"] != "minecraft:soil_beneath_tree"
        {
            return Err(invalid("unsupported standing woodland tree"));
        }
        let shape = match text(&f["type"])? {
            "minecraft:random_spread_foliage_placer" if mangrove => Shape::Mangrove(Box::new(
                mangrove::Mangrove::read(def, root, registry, height)?,
            )),
            "minecraft:poplar_foliage_placer"
                if trunk["type"] == "minecraft:poplar_trunk_placer"
                    && height == [7, 4, 0]
                    && trunk["trunk_height_above_branches"] == 4
                    && trunk["branch_amount"] == uniform(1, 4)
                    && f["height"] == uniform(5, 6)
                    && f["offset"] == 0
                    && f["radius"]["type"] == "minecraft:weighted_list"
                    && f["radius"]["distribution"]
                        == json!([
                            {"data":5,"weight":5}, {"data":6,"weight":5},
                            {"data":7,"weight":1}, {"data":8,"weight":1}
                        ])
                    && size == &spreading =>
            {
                Shape::Poplar
            }
            "minecraft:dark_oak_foliage_placer"
                if trunk["type"] == "minecraft:dark_oak_trunk_placer"
                    && height == [6, 2, 1]
                    && f["radius"] == 0
                    && f["offset"] == 0
                    && size
                        == &json!({"type":"minecraft:three_layers_feature_size","upper_size":2}) =>
            {
                Shape::DarkOak
            }
            "minecraft:bush_foliage_placer"
                if straight
                    && height == [1, 0, 0]
                    && f["height"] == 2
                    && f["radius"] == 2
                    && f["offset"] == 1
                    && size
                        == &json!({"type":"minecraft:two_layers_feature_size","limit":0,"upper_size":0}) =>
            {
                Shape::Bush
            }
            "minecraft:jungle_foliage_placer"
                if trunk["type"] == "minecraft:mega_jungle_trunk_placer"
                    && height == [10, 2, 19]
                    && f["height"] == 2
                    && f["radius"] == 2
                    && f["offset"] == 0
                    && size
                        == &json!({"type":"minecraft:two_layers_feature_size","lower_size":1,"upper_size":2}) =>
            {
                Shape::MegaJungle
            }
            "minecraft:acacia_foliage_placer"
                if trunk["type"] == "minecraft:forking_trunk_placer"
                    && height == [5, 2, 2]
                    && f["radius"] == 2
                    && f["offset"] == 0
                    && size == &spreading =>
            {
                Shape::Single(Foliage::Acacia)
            }
            "minecraft:cherry_foliage_placer"
                if trunk["type"] == "minecraft:cherry_trunk_placer"
                    && height == [7, 1, 0]
                    && f["radius"] == 4
                    && f["offset"] == 0
                    && f["height"] == 5
                    && size == &spreading
                    && trunk["branch_horizontal_length"] == uniform(2, 4)
                    && trunk["branch_end_offset_from_top"] == uniform(-1, 0) =>
            {
                Shape::Single(Foliage::Cherry)
            }
            "minecraft:mega_pine_foliage_placer"
                if trunk["type"] == "minecraft:giant_trunk_placer"
                    && height == [13, 2, 14]
                    && f["radius"] == 0
                    && f["offset"] == 0
                    && size
                        == &json!({"type":"minecraft:two_layers_feature_size","lower_size":1,"upper_size":2}) =>
            {
                let pine = f["crown_height"] == uniform(3, 7);
                if !pine && f["crown_height"] != uniform(13, 17) {
                    return Err(invalid("unsupported giant spruce crown"));
                }
                Shape::Giant { pine }
            }
            "minecraft:blob_foliage_placer"
                if straight
                    && matches!(height, [4, 2, 0] | [5, 2, 0] | [5, 2, 6] | [4, 8, 0])
                    && f["radius"] == 2
                    && f["height"] == 3
                    && f["offset"] == 0
                    && size == &json!({"type":"minecraft:two_layers_feature_size"}) =>
            {
                Shape::Single(Foliage::Blob)
            }
            "minecraft:fancy_foliage_placer"
                if trunk["type"] == "minecraft:fancy_trunk_placer"
                    && height == [3, 11, 0]
                    && f["radius"] == 2
                    && f["height"] == 4
                    && f["offset"] == 4
                    && size
                        == &json!({"type":"minecraft:two_layers_feature_size","limit":0,"upper_size":0,"min_clipped_height":4}) =>
            {
                Shape::Single(Foliage::Fancy)
            }
            "minecraft:pine_foliage_placer"
                if straight
                    && height == [6, 4, 0]
                    && f["radius"] == 1
                    && f["height"] == uniform(3, 4)
                    && f["offset"] == 1
                    && size == &conifer_size =>
            {
                Shape::Single(Foliage::Pine)
            }
            "minecraft:spruce_foliage_placer"
                if straight
                    && height == [5, 2, 1]
                    && f["radius"] == uniform(2, 3)
                    && f["trunk_height"] == uniform(1, 2)
                    && f["offset"] == uniform(0, 2)
                    && size == &conifer_size =>
            {
                Shape::Single(Foliage::Spruce)
            }
            _ => return Err(invalid("unsupported woodland canopy")),
        };
        if def["ignore_vines"] != shape.ignore_vines() {
            return Err(invalid("unsupported woodland vine rule"));
        }
        let leaf = &def["foliage_provider"];
        let name = text(&leaf["id"])?;
        if !matches!(
            name,
            "minecraft:oak_leaves"
                | "minecraft:birch_leaves"
                | "minecraft:spruce_leaves"
                | "minecraft:jungle_leaves"
                | "minecraft:dark_oak_leaves"
                | "minecraft:mangrove_leaves"
                | "minecraft:pale_oak_leaves"
                | "minecraft:red_poplar_leaves"
                | "minecraft:orange_poplar_leaves"
                | "minecraft:yellow_poplar_leaves"
                | "minecraft:acacia_leaves"
                | "minecraft:cherry_leaves"
        ) || leaf["properties"]
            != json!({"distance":"7","persistent":"false","waterlogged":"false"})
        {
            return Err(invalid("unsupported woodland leaves"));
        }
        let wet = registry
            .block_state_id(
                name,
                &[
                    ("distance", "7"),
                    ("persistent", "false"),
                    ("waterlogged", "true"),
                ],
            )
            .ok_or_else(|| invalid("missing waterlogged foliage"))?;
        let mut decorators = vec![];
        for d in list(&def["decorators"])? {
            decorators.push(match text(&d["type"])? {
                "minecraft:attached_to_leaves"
                    if d["exclusion_radius_xz"] == 1
                        && d["exclusion_radius_y"] == 0
                        && d["required_empty_blocks"] == 2
                        && d["directions"] == json!(["down"])
                        && d["block_provider"] == "minecraft:mangrove_propagule" =>
                {
                    let mut states = [0; 5];
                    for (age, state) in states.iter_mut().enumerate() {
                        *state = registry
                            .block_state_id(
                                "minecraft:mangrove_propagule",
                                &[
                                    ("age", age.to_string().as_str()),
                                    ("hanging", "true"),
                                    ("stage", "0"),
                                    ("waterlogged", "false"),
                                ],
                            )
                            .ok_or_else(|| invalid("missing hanging mangrove propagule"))?;
                    }
                    Decorator::Propagule {
                        probability: probability(&d["probability"])?,
                        states,
                    }
                }
                "minecraft:creaking_heart" => Decorator::Heart {
                    probability: probability(&d["probability"])?,
                    state: registry
                        .block_state_id(
                            "minecraft:creaking_heart",
                            &[
                                ("axis", "y"),
                                ("creaking_heart_state", "dormant"),
                                ("natural", "true"),
                            ],
                        )
                        .ok_or_else(|| invalid("missing natural creaking heart"))?,
                },
                "minecraft:pale_moss" => {
                    Decorator::PaleMoss(Box::new(moss::Moss::read(d, root, registry)?))
                }
                "minecraft:shelf_mushroom" => Decorator::Shelf(Shelf::read(d, registry)?),
                "minecraft:trunk_vine" => Decorator::TrunkVine,
                "minecraft:leave_vine" => Decorator::LeafVine(probability(&d["probability"])?),
                "minecraft:cocoa" => {
                    let mut states = [[0; 3]; 4];
                    for (row, facing) in states.iter_mut().zip(["north", "east", "south", "west"]) {
                        for (id, age) in row.iter_mut().zip(["0", "1", "2"]) {
                            *id = registry
                                .block_state_id(
                                    "minecraft:cocoa",
                                    &[("age", age), ("facing", facing)],
                                )
                                .ok_or_else(|| invalid("missing jungle cocoa"))?;
                        }
                    }
                    Decorator::Cocoa {
                        probability: probability(&d["probability"])?,
                        states,
                    }
                }
                "minecraft:alter_ground" if d["provider"] == "minecraft:podzol_beneath_tree" => {
                    let podzol = |snowy| {
                        registry
                            .block_state_id("minecraft:podzol", &[("snowy", snowy)])
                            .ok_or_else(|| invalid("missing podzol"))
                    };
                    Decorator::Podzol {
                        replaceable: list(
                            &root["tags"]["minecraft:beneath_tree_podzol_replaceable"],
                        )?
                        .iter()
                        .map(|name| block_id(registry, text(name)?))
                        .collect::<io::Result<_>>()?,
                        snow: [
                            block_id(registry, "minecraft:snow")?,
                            block_id(registry, "minecraft:snow_block")?,
                            block_id(registry, "minecraft:powder_snow")?,
                        ],
                        states: [podzol("false")?, podzol("true")?],
                    }
                }
                "minecraft:beehive" => Decorator::Bees {
                    probability: probability(&d["probability"])?,
                    state: registry
                        .block_state_id(
                            "minecraft:bee_nest",
                            &[("facing", "south"), ("honey_level", "0")],
                        )
                        .ok_or_else(|| invalid("missing generated bee nest"))?,
                },
                "minecraft:place_on_ground" => {
                    let tries = int(&d["tries"])?;
                    let r = d.get("radius").map(int).transpose()?.unwrap_or(2);
                    let h = int(&d["height"])?;
                    if !(1..=150).contains(&tries) || !(1..=4).contains(&r) || !(1..=2).contains(&h)
                    {
                        return Err(invalid("unsupported woodland decorator bounds"));
                    }
                    Decorator::Ground {
                        tries,
                        radius: [r, h, r],
                        provider: Provider::read(
                            &d["block_state_provider"],
                            &root["providers"],
                            registry,
                        )?,
                    }
                }
                _ => return Err(invalid("unknown woodland decorator")),
            });
        }
        Ok(Self {
            height,
            shape,
            leaves: [common::state(leaf, registry)?, wet],
            decorators,
        })
    }
}

impl Choice {
    fn tree(
        option: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        placement: &[Value],
        check_sapling: bool,
        chance: Option<f32>,
    ) -> io::Result<Self> {
        let substrate = match placement {
            [] if check_sapling => Substrate::Any,
            [v] if sapling(v) => Substrate::Vegetation,
            [v] if v["type"] == "minecraft:block_predicate_filter"
                && v["predicate"]["type"] == "minecraft:would_survive"
                && v["predicate"]["state"] == "minecraft:mangrove_propagule" =>
            {
                Substrate::Mangrove(
                    list(&root["tags"]["minecraft:supports_mangrove_propagule"])?
                        .iter()
                        .map(|name| block_id(registry, text(name)?))
                        .collect::<io::Result<_>>()?,
                )
            }
            [scan, below]
                if scan
                    == &json!({
                        "type":"minecraft:environment_scan", "direction_of_search":"up","max_steps":8,
                        "target_condition":{"type":"minecraft:not","predicate":{"type":"minecraft:matching_blocks","blocks":"minecraft:powder_snow"}}
                    })
                    && below
                        == &json!({
                            "type":"minecraft:block_predicate_filter",
                            "predicate":{"type":"minecraft:matching_blocks","offset":[0,-1,0],"blocks":["minecraft:snow_block","minecraft:powder_snow"]}
                        }) =>
            {
                Substrate::Grove {
                    snow: block_id(registry, "minecraft:snow_block")?,
                    powder: block_id(registry, "minecraft:powder_snow")?,
                }
            }
            _ => return Err(invalid("unsupported woodland substrate")),
        };
        let def = &option["definition"];
        let trunk = &def["trunk_provider"];
        let name = text(&trunk["id"])?;
        if !matches!(
            name,
            "minecraft:oak_log"
                | "minecraft:birch_log"
                | "minecraft:spruce_log"
                | "minecraft:jungle_log"
                | "minecraft:dark_oak_log"
                | "minecraft:mangrove_log"
                | "minecraft:pale_oak_log"
                | "minecraft:poplar_log"
                | "minecraft:acacia_log"
                | "minecraft:cherry_log"
        ) || trunk["properties"]["axis"] != "y"
        {
            return Err(invalid("unsupported woodland trunk"));
        }
        let log = |axis| {
            registry
                .block_state_id(name, &[("axis", axis)])
                .ok_or_else(|| invalid("missing oriented trunk"))
        };
        let logs = [log("x")?, log("y")?, log("z")?];
        let kind = match text(&def["type"])? {
            "minecraft:tree" => Kind::Standing(Standing::read(def, root, registry)?, logs),
            "minecraft:fallen_tree" => Kind::Fallen(Fallen::read(def, root, registry)?, logs),
            _ => return Err(invalid("unknown woodland feature")),
        };
        Ok(Choice {
            chance,
            substrate,
            kind,
        })
    }
}

impl CampFeature {
    pub(in crate::terrain) fn read(
        id: &str,
        option: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let placement = list(&option["placement"])?;
        if id == "minecraft:bamboo_in_structure"
            && option["definition"]["type"] == "minecraft:bamboo"
        {
            return Ok(Self(None));
        }
        if option["definition"]["type"] != "minecraft:tree" {
            return Err(invalid("invalid camp vegetation"));
        }
        Ok(Self(Some(Choice::tree(
            option, root, registry, placement, false, None,
        )?)))
    }
}
