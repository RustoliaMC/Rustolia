//! Validate the exact modifier pipeline and rule vocabulary used by the
//! pinned vanilla placements. Resolve names once against the runtime registry.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::TerrainSettings;
use crate::terrain::read::{anchor, decode_snapshot, float, int, list, read_snapshot, text};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

impl OreDecorator {
    pub fn load(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot(bytes, b"RORE")?;
        Self::compile(&root, registry, preset, seed, Profile::Ores)
    }

    pub(super) fn compile(
        root: &Value,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
        profile: Profile,
    ) -> io::Result<Self> {
        if registry.default_block_state("minecraft:air") != Some(0) {
            return Err(invalid("invalid air state"));
        }
        let (name, min_y, height, sea_level) = match preset {
            BiomePreset::End => ("minecraft:end", 0, 128, 0),
            BiomePreset::Nether => ("minecraft:nether", 0, 128, 32),
            _ => ("minecraft:overworld", -64, 384, 63),
        };
        let settings = TerrainSettings {
            min_y,
            height,
            sea_level,
        };
        let biome_count = registry
            .entries(BIOMES)
            .ok_or_else(|| invalid("missing biome registry"))?
            .len();
        let mut features = vec![];
        let mut names = HashSet::new();
        let mut previous = None;
        // The cumulative Overworld profile has more than the general
        // codec's 128 children. Keep the higher bound local to this table.
        let rows = if profile >= Profile::MonsterRooms && name == "minecraft:overworld" {
            root[name]
                .as_array()
                .filter(|rows| {
                    if root.get("feature_templates").is_some() {
                        (132..=256).contains(&rows.len())
                    } else {
                        rows.len() == 130
                    }
                })
                .ok_or_else(|| invalid("invalid Overworld placement count"))?
                .as_slice()
        } else {
            list(&root[name])?
        };
        let tree = if profile >= Profile::Vegetation && name == "minecraft:overworld" {
            let swamp = rows
                .iter()
                .find(|r| r["name"] == "minecraft:trees_swamp")
                .ok_or_else(|| invalid("missing swamp tree"))?;
            Some(vegetation::Tree::read(
                swamp,
                root,
                registry,
                profile >= Profile::Woodlands,
            )?)
        } else {
            None
        };
        for row in rows {
            let feature = Placed::read(
                row,
                root,
                registry,
                settings,
                biome_count,
                profile,
                tree.as_ref(),
            )?;
            let key = (feature.step, feature.index);
            if !names.insert(text(&row["name"])?)
                || previous.is_some_and(|p| p >= key)
                || !(0..=32).contains(&feature.step)
                || !(0..10000).contains(&feature.index)
            {
                return Err(invalid("invalid order of placed ore features"));
            }
            previous = Some(key);
            features.push(feature);
        }
        if profile >= Profile::MonsterRooms && name == "minecraft:overworld" {
            caverns::MonsterRoom::validate(rows, &features)?;
            if profile == Profile::Superflat {
                flat::resolve_heights(rows, &mut features)?;
            }
            if root.get("feature_templates").is_some()
                && ![
                    "minecraft:forest_rock",
                    "minecraft:desert_well",
                    "minecraft:rooted_sulfur_spring",
                ]
                .iter()
                .all(|name| names.contains(*name))
            {
                return Err(invalid("missing surface feature"));
            }
        }
        if profile >= Profile::Aquatic
            && name == "minecraft:overworld"
            && !aquatic::NAMES.iter().all(|id| names.contains(*id))
        {
            return Err(invalid("missing aquatic feature"));
        }
        if profile >= Profile::Stalks
            && name == "minecraft:overworld"
            && !vegetation::stalks::NAMES
                .iter()
                .all(|id| names.contains(*id))
        {
            return Err(invalid("missing stalk feature"));
        }
        if profile >= Profile::NetherPatches
            && name == "minecraft:nether"
            && !nether::NAMES.iter().all(|id| names.contains(*id))
        {
            return Err(invalid("missing Nether feature"));
        }
        if profile >= Profile::NetherFeatures
            && name == "minecraft:nether"
            && !nether::features::NAMES.iter().all(|id| names.contains(*id))
        {
            return Err(invalid("missing Nether formation"));
        }
        if preset == BiomePreset::End && profile >= Profile::EndFeatures {
            if rows.len() != end::NAMES.len()
                || rows.iter().zip(end::NAMES).any(|(r, id)| r["name"] != id)
                || features.iter().map(|f| (f.step, f.index)).ne([
                    (0, 0),
                    (4, 0),
                    (4, 1),
                    (9, 0),
                    (10, 0),
                ])
            {
                return Err(invalid("invalid End feature ordering"));
            }
        } else if features.is_empty() != (preset == BiomePreset::End) {
            return Err(invalid("invalid ore feature set for dimension"));
        }
        let mut states = Vec::with_capacity(registry.block_states().len());
        for (i, state) in registry.block_states().iter().enumerate() {
            let meta = registry
                .block_metadata(i as u32)
                .ok_or_else(|| invalid("missing ore state metadata"))?;
            states.push(State {
                block: block_id(registry, &state.name)?,
                air: meta.is_air,
                motion: meta.blocks_motion,
                motion_blocking: meta.motion_blocking,
                water: profile != Profile::Ores
                    && registry
                        .fluid_state(meta.fluid_state)
                        .is_some_and(|s| s.name == "minecraft:water"),
                solid_render: meta.solid_render,
                legacy_solid: false,
                plant: Default::default(),
            });
        }
        Ok(Self {
            seed,
            zoom: BiomeZoom::new(seed),
            crabgen_zoom: crabgen_engine::BiomeZoom::java_26_3(seed),
            min_y,
            noise_height: height,
            height: if (profile >= Profile::NetherPatches && preset == BiomePreset::Nether)
                || (profile >= Profile::EndFeatures && preset == BiomePreset::End)
            {
                256
            } else {
                height
            },
            biome_count,
            states,
            features,
        })
    }
}

impl Placed {
    fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        settings: TerrainSettings,
        biome_count: usize,
        profile: Profile,
        tree: Option<&Arc<vegetation::Tree>>,
    ) -> io::Result<Self> {
        let mut biomes = vec![false; biome_count];
        for entry in list(&row["biomes"])? {
            let id = registry
                .id(BIOMES, text(entry)?)
                .ok_or_else(|| invalid("unknown ore biome"))?;
            if std::mem::replace(&mut biomes[id as usize], true) {
                return Err(invalid("duplicate ore biome"));
            }
        }
        if !biomes.contains(&true) {
            return Err(invalid("empty feature biome set"));
        }
        let def = &row["definition"];
        let plants = profile >= Profile::Vegetation;
        let tree = || {
            tree.cloned()
                .ok_or_else(|| invalid("missing tree metadata"))
        };
        let (count, placement, kind) = if profile >= Profile::EndFeatures
            && end::NAMES.contains(&text(&row["name"])?)
        {
            end::End::read(row, root, registry)?
        } else if profile >= Profile::MonsterRooms
            && matches!(
                text(&row["name"])?,
                "minecraft:forest_rock" | "minecraft:desert_well"
            )
        {
            surface::Surface::read(row, root, registry)?
        } else if profile >= Profile::Caverns
            && matches!(
                text(&row["name"])?,
                "minecraft:underwater_magma" | "minecraft:glow_lichen"
            )
        {
            caverns::Threshold::read(row, root, registry, tree()?)?
        } else if profile >= Profile::Caverns
            && caverns::Speleothem::NAMES.contains(&text(&row["name"])?)
        {
            caverns::Speleothem::read(row, root, registry)?
        } else if profile >= Profile::Caverns && row["name"] == "minecraft:sulfur_pool" {
            caverns::sulfur::Pool::read(row, root, registry)?
        } else if profile >= Profile::Aquatic && aquatic::NAMES.contains(&text(&row["name"])?) {
            aquatic::Aquatic::read(row, root, registry)?
        } else if profile >= Profile::Stalks
            && vegetation::stalks::NAMES.contains(&text(&row["name"])?)
        {
            vegetation::stalks::Stalk::read(row, root, registry)?
        } else if profile >= Profile::NetherFeatures
            && nether::features::NAMES.contains(&text(&row["name"])?)
        {
            nether::features::Nether::read(row, root, registry)?
        } else if profile >= Profile::NetherPatches && nether::NAMES.contains(&text(&row["name"])?)
        {
            if def["type"] == "minecraft:simple_block" {
                Patch::read_nether(row, root, registry)?
            } else {
                nether::Deposit::read(row, registry)?
            }
        } else if plants && vegetation::lush::NAMES.contains(&text(&row["name"])?) {
            vegetation::lush::Planting::read(row, root, registry, tree()?)?
        } else if plants && def["type"] == "minecraft:simple_random_selector" {
            vegetation::ForestFlowers::read(row, &root["providers"], registry)?
        } else if plants && def["type"] == "minecraft:simple_block" {
            Patch::read(row, &root["providers"], registry)?
        } else if plants
            && def["type"] == "minecraft:tree"
            && row["name"] == "minecraft:trees_swamp"
        {
            (
                Count::Extra(2, 10),
                Placement::Tree(2),
                Feature::Tree(tree()?),
            )
        } else if profile >= Profile::Woodlands
            && (def["type"] == "minecraft:random_selector"
                || (def["type"] == "minecraft:vegetation_patch"
                    && row["name"] == "minecraft:pale_moss_patch")
                || (def["type"] == "minecraft:weighted_random_selector"
                    && row["name"] == "minecraft:trees_dappled_forest")
                || (def["type"] == "minecraft:random_boolean_selector"
                    && row["name"] == "minecraft:mushroom_island_vegetation")
                || (def["type"] == "minecraft:tree" && row["name"] == "minecraft:trees_cherry"))
        {
            vegetation::Woodland::read(row, root, registry, tree()?)?
        } else if profile >= Profile::Caverns && def["type"] == "minecraft:lake" {
            caverns::Lake::read(row, root, registry)?
        } else if profile >= Profile::Caverns && def["type"] == "minecraft:geode" {
            caverns::Geode::read(row, root, registry)?
        } else if profile >= Profile::Frost
            && matches!(
                def["type"].as_str(),
                Some(
                    "minecraft:iceberg"
                        | "minecraft:spike"
                        | "minecraft:blue_ice"
                        | "minecraft:freeze_top_layer"
                )
            )
        {
            frost::Frost::read(row, root, registry)?
        } else {
            let common = profile != Profile::Ores;
            let kind = match text(&def["type"])? {
                "minecraft:vines"
                    if plants
                        && matches!(
                            row["name"].as_str(),
                            Some("minecraft:vines" | "minecraft:classic_vines_cave_feature")
                        ) =>
                {
                    let properties = ["up", "east", "west", "south", "north"]
                        .map(|key| (key, if key == "up" { "true" } else { "false" }));
                    let up = registry
                        .block_state_id("minecraft:vine", &properties)
                        .ok_or_else(|| invalid("missing upward vine state"))?;
                    Feature::Vines(tree()?, up)
                }
                "minecraft:monster_room"
                    if profile >= Profile::MonsterRooms && settings.min_y == -64 =>
                {
                    Feature::MonsterRoom(caverns::MonsterRoom::read(root, registry)?)
                }
                "minecraft:fossil" if profile >= Profile::MonsterRooms && settings.min_y == -64 => {
                    Feature::Fossil(Box::new(template_feature::Fossil::read(
                        text(&row["name"])?,
                        def,
                        root,
                        registry,
                    )?))
                }
                "minecraft:spring_feature" if common => {
                    Feature::Spring(Spring::read(def, registry)?)
                }
                "minecraft:disk" if common => Feature::Disk(Disk::read(def, registry)?),
                _ => Feature::Ore(Ore::read(def, &root["tags"], registry)?),
            };
            let (count, placement) = modifiers(&row["placement"], settings, registry, &kind)?;
            (count, placement, kind)
        };
        Ok(Self {
            index: int(&row["index"])?,
            step: int(&row["step"])?,
            biomes,
            count,
            placement,
            kind,
        })
    }
}

impl Ore {
    fn read(def: &Value, tags: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let scattered = match text(&def["type"])? {
            "minecraft:ore" => false,
            "minecraft:scattered_ore" => true,
            _ => return Err(invalid("unsupported ore feature")),
        };
        let size = int(&def["size"])?;
        let discard = float(&def["discard_chance_on_air_exposure"])?;
        let mut targets = vec![];
        for target in list(&def["targets"])? {
            let rule = Rule::read(&target["target"], tags, registry, 0)?;
            let state = registry
                .default_block_state(text(&target["state"])?)
                .ok_or_else(|| invalid("unknown ore state"))?;
            targets.push((rule, state));
        }
        if !(1..=64).contains(&size) || !(0.0..=1.0).contains(&discard) || targets.is_empty() {
            return Err(invalid("invalid ore parameters"));
        }
        Ok(Self {
            size,
            scattered,
            discard,
            targets,
        })
    }
}

fn modifiers(
    value: &Value,
    settings: TerrainSettings,
    registry: &RegistrySnapshot,
    kind: &Feature,
) -> io::Result<(Count, Placement)> {
    let mut pipeline = list(value)?;
    let count = if let [first, rest @ ..] = pipeline
        && first["type"] != "minecraft:in_square"
    {
        pipeline = rest;
        Count::read(first)?
    } else {
        Count::Fixed(1)
    };
    let [square, range, extra @ .., biome] = pipeline else {
        return Err(invalid("invalid feature placement length"));
    };
    if square["type"] != "minecraft:in_square" || biome["type"] != "minecraft:biome" {
        return Err(invalid("unsupported placement sequence"));
    }
    if matches!(kind, Feature::Disk(_)) {
        let motion = match range["heightmap"].as_str() {
            Some("MOTION_BLOCKING") => true,
            Some("OCEAN_FLOOR_WG") => false,
            _ => return Err(invalid("unsupported disk height map")),
        };
        let (dy, filter) = match extra {
            [filter] => (0, filter),
            [offset, filter]
                if offset["type"] == "minecraft:offset"
                    && offset["x"] == 0
                    && offset["z"] == 0
                    && offset["y"] == -1 =>
            {
                (-1, filter)
            }
            _ => return Err(invalid("unsupported disk offset")),
        };
        if range["type"] != "minecraft:heightmap"
            || filter["type"] != "minecraft:block_predicate_filter"
        {
            return Err(invalid("unsupported disk placement"));
        }
        let filter = Predicate::read(&filter["predicate"], registry, 0)?;
        return Ok((count, Placement::Heightmap { motion, dy, filter }));
    }
    if range["type"] != "minecraft:height_range" || !extra.is_empty() {
        return Err(invalid("unsupported height placement"));
    }
    let height = &range["height"];
    let low = anchor(&height["min_inclusive"], settings)?;
    let high = anchor(&height["max_inclusive"], settings)?;
    let plateau = match text(&height["type"])? {
        "minecraft:very_biased_to_bottom" if matches!(kind, Feature::Spring(_)) => {
            let inner = height.get("inner").map(int).transpose()?.unwrap_or(1);
            if !(1..=high - low).contains(&inner) {
                return Err(invalid("invalid biased height range"));
            }
            return Ok((count, Placement::VeryBiased { low, high, inner }));
        }
        "minecraft:uniform" => None,
        "minecraft:trapezoid" => Some(height.get("plateau").map(int).transpose()?.unwrap_or(0)),
        _ => return Err(invalid("unsupported ore height provider")),
    };
    if high < low || plateau.is_some_and(|p| p < 0) {
        return Err(invalid("invalid ore height range"));
    }
    Ok((count, Placement::Range(Height { low, high, plateau })))
}

impl Count {
    pub(super) fn read(v: &Value) -> io::Result<Self> {
        let count = &v["count"];
        match text(&v["type"])? {
            "minecraft:count" if count.is_number() => {
                let n = int(count)?;
                if (0..=256).contains(&n) {
                    return Ok(Self::Fixed(n));
                }
            }
            "minecraft:count" if count["type"] == "minecraft:uniform" => {
                let low = int(&count["min_inclusive"])?;
                let high = int(&count["max_inclusive"])?;
                if (0..=256).contains(&low) && (low..=256).contains(&high) {
                    return Ok(Self::Uniform(low, high));
                }
            }
            "minecraft:rarity_filter" => {
                let n = int(&v["chance"])?;
                if n > 0 {
                    return Ok(Self::Rare(n));
                }
            }
            _ => {}
        }
        Err(invalid("invalid ore count or rarity"))
    }
}

pub(super) fn block_id(registry: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    registry
        .id("minecraft:block", name)
        .ok_or_else(|| invalid(format!("unknown ore block {name}")))
}

impl Rule {
    fn read(v: &Value, tags: &Value, registry: &RegistrySnapshot, depth: u8) -> io::Result<Self> {
        if depth >= 16 {
            return Err(invalid("too many nested ore rules"));
        }
        let nested = |child| Self::read(child, tags, registry, depth + 1);
        Ok(match text(&v["predicate_type"])? {
            "minecraft:tag_match" => {
                let blocks = list(&tags[text(&v["tag"])?])?;
                Self::Blocks(
                    blocks
                        .iter()
                        .map(|b| block_id(registry, text(b)?))
                        .collect::<io::Result<_>>()?,
                )
            }
            "minecraft:block_match" => Self::Blocks(vec![block_id(registry, text(&v["block"])?)?]),
            "minecraft:height_match" => {
                Self::Height(int(&v["min_inclusive"])?, int(&v["max_inclusive"])?)
            }
            "minecraft:not" => Self::Not(Box::new(nested(&v["rule"])?)),
            "minecraft:all_of" => Self::All(
                list(&v["rules"])?
                    .iter()
                    .map(nested)
                    .collect::<io::Result<_>>()?,
            ),
            "minecraft:any_of" => Self::Any(
                list(&v["rules"])?
                    .iter()
                    .map(nested)
                    .collect::<io::Result<_>>()?,
            ),
            _ => return Err(invalid("unsupported ore target predicate")),
        })
    }
}
