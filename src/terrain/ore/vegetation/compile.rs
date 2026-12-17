use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{
    decode_snapshot, decode_snapshot_version, int, list, read_snapshot, text,
};
use serde_json::Value;
use std::path::Path;

// The full biome export embeds the resolved children of every tree selector
// in addition to the dimension-specific feature tables.
const BIOME_FEATURE_LIMIT: usize = 8 * 1024 * 1024;

impl TerrainDecorator {
    pub fn load_vegetation(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_vegetation_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_vegetation_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot(bytes, b"RVEG")?;
        Self::compile_plants(&root, registry, preset, seed, Profile::Vegetation)
    }

    pub fn load_woodlands(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_woodland_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_woodland_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 2)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::Woodlands)
    }

    pub fn load_frost(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_frost_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_frost_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 3)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::Frost)
    }

    pub fn load_caverns(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_cavern_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_cavern_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 4)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::Caverns)
    }

    pub fn load_aquatic(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_aquatic_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_aquatic_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 5)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::Aquatic)
    }

    pub fn load_stalks(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_stalk_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_stalk_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 6)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::Stalks)
    }

    pub fn load_nether_patches(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_nether_patch_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_nether_patch_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 7)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::NetherPatches)
    }

    pub fn load_nether_features(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_nether_feature_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_nether_feature_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 8)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::NetherFeatures)
    }

    pub fn load_end_features(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_end_feature_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_end_feature_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RVEG", 9)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::EndFeatures)
    }

    pub fn load_monster_rooms(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let bytes = crate::terrain::read::read_bounded(path, BIOME_FEATURE_LIMIT)?;
        Self::from_monster_room_bytes(&bytes, registry, preset, seed)
    }

    pub fn from_monster_room_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = Self::room_snapshot(bytes)?;
        Self::compile_plants(&root, registry, preset, seed, Profile::MonsterRooms)
    }

    pub(crate) fn load_superflat(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        seed: i64,
    ) -> io::Result<Self> {
        let bytes = crate::terrain::read::read_bounded(path, BIOME_FEATURE_LIMIT)?;
        let root = Self::room_snapshot(&bytes)?;
        Self::compile_plants(
            &root,
            registry,
            BiomePreset::Overworld,
            seed,
            Profile::Superflat,
        )
    }

    fn room_snapshot(bytes: &[u8]) -> io::Result<Value> {
        // The first full decorator export omitted several biome tree selectors.
        // Preserve that subset when opening worlds built against the old export.
        let root = if bytes.get(4..8) == Some(&10u32.to_be_bytes()[..]) {
            decode_snapshot_version(bytes, b"RVEG", 10)?
        } else {
            let version = if bytes.get(4..8) == Some(&11u32.to_be_bytes()[..]) {
                11
            } else {
                12
            };
            let payload = crate::terrain::read::bounded_payload(
                bytes,
                b"RVEG",
                version,
                BIOME_FEATURE_LIMIT,
            )?;
            let root: Value =
                serde_json::from_slice(payload).map_err(|e| invalid(e.to_string()))?;
            if !root["feature_templates"].is_object() {
                return Err(invalid("missing feature templates"));
            }
            if version == 12 {
                let rows = root["minecraft:overworld"]
                    .as_array()
                    .ok_or_else(|| invalid("missing overworld placements"))?;
                for key in ["minecraft:fossil_upper", "minecraft:fossil_lower"] {
                    if !rows.iter().any(|row| row["name"] == key) {
                        return Err(invalid("missing overworld fossil placement"));
                    }
                }
            }
            root
        };
        Ok(root)
    }

    fn compile_plants(
        root: &Value,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
        profile: Profile,
    ) -> io::Result<Self> {
        let mut mixed = Self::compile(root, registry, preset, seed, profile)?;
        let tag = |name: &str| {
            list(&root["tags"][format!("minecraft:{name}")])?
                .iter()
                .map(|v| block_id(registry, text(v)?))
                .collect::<io::Result<Vec<_>>>()
        };
        let vegetation = tag("supports_vegetation")?;
        let dry = tag("supports_dry_vegetation")?;
        let mushrooms = tag("overrides_mushroom_light_requirement")?;
        let lily = tag("supports_lily_pad")?;
        let air = tag("air")?;
        let supports = if profile >= Profile::NetherPatches && preset == BiomePreset::Nether {
            provider::NETHER_PLANTS
                .iter()
                .map(|id| tag(&format!("supports_{id}")))
                .collect::<io::Result<Vec<_>>>()?
        } else {
            vec![]
        };
        for (id, state) in mixed.0.states.iter_mut().enumerate() {
            let meta = registry
                .block_metadata(id as u32)
                .ok_or_else(|| invalid("missing vegetation metadata"))?;
            state.plant = PlantState {
                vegetation: vegetation.contains(&state.block),
                nether_support: supports.iter().enumerate().fold(0, |mask, (i, tag)| {
                    mask | (u8::from(tag.contains(&state.block)) << i)
                }),
                dry: dry.contains(&state.block),
                // A published but unlit neighbor halo can give zero here.
                // Fresh patches enqueue a survival check against final light.
                mushrooms: mushrooms.contains(&state.block) || meta.solid_render,
                lily: state.water || lily.contains(&state.block),
                sturdy: meta.sturdy_faces & 2 != 0,
                faces: meta.sturdy_faces,
                center_down: meta.center_support_faces & 1 != 0,
                air_tag: air.contains(&state.block),
                replaceable: meta.replaceable,
                fluid: meta.has_fluid,
                source: crate::terrain::ore::liquids::Source::at(registry, id as u32),
                water: state.water
                    || registry
                        .fluid_state(meta.fluid_state)
                        .is_some_and(|f| f.name == "minecraft:flowing_water"),
                no_leaves: meta.motion_blocking_no_leaves,
            };
        }
        Ok(mixed)
    }
}

fn spread(v: &Value) -> io::Result<i32> {
    let max = int(&v["max"])?;
    if v["type"] != "minecraft:trapezoid"
        || v["plateau"] != 0
        || !(1..=7).contains(&max)
        || int(&v["min"])? != -max
    {
        return Err(invalid("unsupported vegetation spread"));
    }
    Ok(max)
}

pub(super) fn is_air(v: &Value) -> bool {
    v["type"] == "minecraft:matching_block_tag"
        && v["tag"] == "minecraft:air"
        && v.get("offset").is_none()
}

impl Filter {
    fn read(v: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        if is_air(v) {
            return Ok(Self::Air);
        }
        if v["type"] != "minecraft:all_of" {
            return Err(invalid("unknown plant predicate"));
        }
        let below = |v: &Value| {
            if v["type"] != "minecraft:matching_blocks"
                || v["offset"] != serde_json::json!([0, -1, 0])
            {
                return Err(invalid("unsupported plant substrate"));
            }
            block_id(registry, text(&v["blocks"])?)
        };
        match list(&v["predicates"])? {
            [a, b] if is_air(a) && b["type"] == "minecraft:not" => {
                Ok(Self::Except(below(&b["predicate"])?))
            }
            [a, b] if is_air(a) => Ok(Self::Above(below(b)?)),
            [a, b, c]
                if a["type"] == "minecraft:replaceable"
                    && b["type"] == "minecraft:matching_fluids"
                    && b["fluids"] == "minecraft:empty" =>
            {
                Ok(Self::Melon(below(c)?))
            }
            _ => Err(invalid("unsupported plant filter")),
        }
    }
}

pub(super) fn water_filter(v: &Value, block: &str) -> io::Result<()> {
    let filter = &v["predicate"];
    if v["type"] == "minecraft:block_predicate_filter"
        && filter["type"] == "minecraft:all_of"
        && let [air, survive, neighbors] = list(&filter["predicates"])?
        && is_air(air)
        && survive["type"] == "minecraft:would_survive"
        && survive["state"] == block
        && neighbors["type"] == "minecraft:any_of"
    {
        let rules = list(&neighbors["predicates"])?;
        let offsets = [[1, -1, 0], [-1, -1, 0], [0, -1, 1], [0, -1, -1]];
        if rules.len() == 4
            && offsets.iter().zip(rules).all(|(offset, rule)| {
                rule["type"] == "minecraft:matching_fluids"
                    && rule["offset"] == serde_json::json!(offset)
                    && rule["fluids"]
                        == serde_json::json!(["minecraft:water", "minecraft:flowing_water"])
            })
        {
            return Ok(());
        }
    }
    Err(invalid("unsupported waterside vegetation filter"))
}

impl ForestFlowers {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        providers: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [rarity, square, height, repeats, biome] = list(&row["placement"])? else {
            return Err(invalid("missing forest flower modifiers"));
        };
        let minimum = match text(&row["name"])? {
            "minecraft:forest_flowers" => -3,
            "minecraft:flower_forest_flowers" => -1,
            _ => return Err(invalid("unknown forest flower selector")),
        };
        let count = &repeats["count"];
        if rarity["type"] != "minecraft:rarity_filter"
            || rarity["chance"] != 7
            || square["type"] != "minecraft:in_square"
            || height["type"] != "minecraft:heightmap"
            || height["heightmap"] != "MOTION_BLOCKING"
            || repeats["type"] != "minecraft:count"
            || count["type"] != "minecraft:clamped"
            || count["source"]["type"] != "minecraft:uniform"
            || count["source"]["min_inclusive"] != minimum
            || count["source"]["max_inclusive"] != minimum + 4
            || count["min_inclusive"] != 0
            || count["max_inclusive"] != minimum + 4
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unsupported forest flower placement"));
        }
        let options = list(&row["options"])?;
        if options.len() != 4 {
            return Err(invalid("wrong forest flower choices"));
        }
        let mut choices = Vec::with_capacity(options.len());
        for option in options {
            if option["definition"]["type"] != "minecraft:simple_block"
                || list(&option["placement"])?.len() != 3
            {
                return Err(invalid("unsupported forest flower child"));
            }
            let Feature::Patch(patch) = Patch::body(option, providers, registry, false)? else {
                return Err(invalid("missing forest flower patch"));
            };
            choices.push(*patch);
        }
        Ok((
            Count::Rare(7),
            Placement::Patch {
                map: PlantMap::Motion,
                rare: None,
            },
            Feature::Flowers(Self { minimum, choices }),
        ))
    }
}

impl Patch {
    pub(in crate::terrain::ore) fn read_nether(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [prefix @ .., _, _, _] = list(&row["placement"])? else {
            return Err(invalid("missing Nether patch modifiers"));
        };
        let (count, placement) = match prefix {
            [height, biome]
                if biome["type"] == "minecraft:biome"
                    && row["name"] == "minecraft:patch_crimson_roots" =>
            {
                (
                    Count::Fixed(1),
                    Placement::OriginRange(nether::height(height)?),
                )
            }
            [count, square, height, biome]
                if square["type"] == "minecraft:in_square"
                    && biome["type"] == "minecraft:biome" =>
            {
                (
                    Count::read(count)?,
                    Placement::Range(nether::height(height)?),
                )
            }
            [layers, biome, filter] if biome["type"] == "minecraft:biome" => (
                Count::Fixed(1),
                Placement::EveryLayer(nether::Layers::read(layers, filter, root, registry)?),
            ),
            _ => return Err(invalid("unsupported Nether patch placement")),
        };
        Ok((
            count,
            placement,
            Self::body(row, &root["providers"], registry, false)?,
        ))
    }

    pub(in crate::terrain::ore) fn read(
        row: &Value,
        providers: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let pipeline = list(&row["placement"])?;
        let direct = row["name"] == "minecraft:flower_pale_garden";
        let prefix = if direct {
            pipeline
        } else if let [prefix @ .., _, _, _] = pipeline {
            prefix
        } else {
            return Err(invalid("missing patch modifiers"));
        };
        let near_water = prefix
            .last()
            .is_some_and(|m| m["type"] == "minecraft:block_predicate_filter");
        let prefix = if near_water {
            water_filter(prefix.last().unwrap(), "minecraft:firefly_bush")?;
            &prefix[..prefix.len() - 1]
        } else {
            prefix
        };
        let [start @ .., square, height, biome] = prefix else {
            return Err(invalid("missing vegetation placement"));
        };
        if square["type"] != "minecraft:in_square"
            || height["type"] != "minecraft:heightmap"
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unsupported patch placement"));
        }
        let map = match height["heightmap"].as_str() {
            Some("WORLD_SURFACE_WG") => PlantMap::WorldWg,
            Some("MOTION_BLOCKING") => PlantMap::Motion,
            Some("MOTION_BLOCKING_NO_LEAVES") => PlantMap::WithoutLeaves,
            _ => return Err(invalid("unsupported vegetation heightmap")),
        };
        let (counts, rare) = if let [rest @ .., last] = start
            && last["type"] == "minecraft:rarity_filter"
        {
            let chance = int(&last["chance"])?;
            if chance <= 0 {
                return Err(invalid("invalid vegetation rarity"));
            }
            (rest, Some(chance))
        } else {
            (start, None)
        };
        let count = match counts {
            [] => Count::Fixed(1),
            [v] if v["type"] == "minecraft:count" => Count::Fixed(int(&v["count"])?),
            [v] if v["type"] == "minecraft:noise_threshold_count"
                && v["noise_level"].as_f64() == Some(-0.8) =>
            {
                Count::Noise(int(&v["below_noise"])?, int(&v["above_noise"])?)
            }
            _ => return Err(invalid("unsupported vegetation count")),
        };
        if !match count {
            Count::Fixed(n) => (1..=64).contains(&n),
            Count::Noise(a, b) => (0..=64).contains(&a) && (0..=64).contains(&b),
            _ => false,
        } {
            return Err(invalid("invalid vegetation count"));
        }
        Ok((
            count,
            Placement::Patch { map, rare },
            Self::body(row, providers, registry, near_water)?,
        ))
    }

    pub(super) fn body(
        row: &Value,
        providers: &Value,
        registry: &RegistrySnapshot,
        near_water: bool,
    ) -> io::Result<Feature> {
        let eyeblossom = matches!(
            row["name"].as_str(),
            Some("minecraft:pale_garden_flowers" | "minecraft:flower_pale_garden")
        );
        if row["definition"]
            .get("schedule_tick")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            != eyeblossom
        {
            return Err(invalid("unsupported plant block tick"));
        }
        let provider = Provider::read(&row["definition"]["to_place"], providers, registry)?;
        if eyeblossom
            && !matches!(&provider, Provider::Fixed(plant) if Some(plant.state) == registry.default_block_state("minecraft:closed_eyeblossom"))
        {
            return Err(invalid("unexpected eyeblossom state"));
        }
        if row["name"] == "minecraft:flower_pale_garden" {
            return Ok(Feature::Patch(Box::new(Self {
                village: None,
                near_water,
                eyeblossom,
                tries: 1,
                spread: [0; 3],
                filter: Filter::Origin,
                provider,
            })));
        }
        let [.., tries, offset, filter] = list(&row["placement"])? else {
            return Err(invalid("missing patch modifiers"));
        };
        if tries["type"] != "minecraft:count"
            || offset["type"] != "minecraft:offset"
            || filter["type"] != "minecraft:block_predicate_filter"
        {
            return Err(invalid("unsupported patch modifiers"));
        }
        let tries = int(&tries["count"])?;
        if !(1..=128).contains(&tries) {
            return Err(invalid("invalid vegetation count"));
        }
        // VillagePlacements uses the same inner modifiers and providers
        // as these biome patches, without the outer distribution.
        let village = match row["name"].as_str() {
            Some("minecraft:flower_plains") => Some("minecraft:flower_plain"),
            Some("minecraft:patch_grass_taiga" | "minecraft:patch_grass_taiga_2") => {
                Some("minecraft:patch_taiga_grass")
            }
            Some("minecraft:patch_berry_common" | "minecraft:patch_berry_rare") => {
                Some("minecraft:patch_berry_bush")
            }
            _ => None,
        };
        let patch = Self {
            village,
            near_water,
            tries,
            spread: [
                spread(&offset["x"])?,
                spread(&offset["y"])?,
                spread(&offset["z"])?,
            ],
            filter: Filter::read(&filter["predicate"], registry)?,
            provider,
            eyeblossom,
        };
        Ok(Feature::Patch(Box::new(patch)))
    }
}
