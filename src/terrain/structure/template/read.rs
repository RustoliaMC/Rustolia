use super::*;
use crate::nbt::{Limits, read_network};
use crate::terrain::read::{read_snapshot, snapshot_payload};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub(super) fn field<'a>(t: &'a Compound, k: &str) -> io::Result<&'a Tag> {
    t.get(k)
        .ok_or_else(|| invalid(format!("missing template field {k}")))
}
pub(super) fn compound(t: &Tag) -> io::Result<&Compound> {
    if let Tag::Compound(t) = t {
        Ok(t)
    } else {
        Err(invalid("invalid template compound"))
    }
}
pub(super) fn list(t: &Tag) -> io::Result<&[Tag]> {
    if let Tag::List(a) = t {
        Ok(a)
    } else {
        Err(invalid("invalid template list"))
    }
}
pub(super) fn int(t: &Tag) -> io::Result<i32> {
    if let Tag::Int(i) = t {
        Ok(*i)
    } else {
        Err(invalid("invalid template integer"))
    }
}
pub(super) fn string(t: &Tag) -> io::Result<String> {
    if let Tag::String(s) = t
        && s.as_utf16().len() <= 128
    {
        Ok(s.to_string_lossy())
    } else {
        Err(invalid("invalid template string"))
    }
}
fn pos(t: &Tag) -> io::Result<Pos> {
    let [x, y, z] = list(t)? else {
        return Err(invalid("invalid template coordinates"));
    };
    Ok([int(x)?, int(y)?, int(z)?])
}
fn local(t: &Tag, size: Pos) -> io::Result<Pos> {
    let p = pos(t)?;
    if p.iter().zip(size).any(|(&x, n)| x < 0 || x >= n) {
        return Err(invalid("out of bounds template position"));
    }
    Ok(p)
}

type Rotations = HashMap<u32, [u32; 8]>;

impl TemplateCatalog {
    const LIMIT: usize = 8 * 1024 * 1024;

    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(
            &crate::terrain::read::read_bounded(path, Self::LIMIT)?,
            registry,
        )
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let data = crate::terrain::read::bounded_payload(bytes, b"RTPL", 2, Self::LIMIT)?;
        let (root, templates) = decode_templates(data, registry, 2_000_000)?;
        if templates.len() != 36
            || (1..=10)
                .any(|n| !templates.contains_key(&format!("minecraft:ruined_portal/portal_{n}")))
            || (1..=3).any(|n| {
                !templates.contains_key(&format!("minecraft:ruined_portal/giant_portal_{n}"))
            })
            || ![TOP, MIDDLE, BOTTOM]
                .iter()
                .all(|k| templates.contains_key(*k))
        {
            return Err(invalid("incomplete template catalog"));
        }
        let ids = |key, count| {
            let mut names = Vec::new();
            for t in list(field(&root, key)?)? {
                let name = string(t)?;
                if !name.starts_with("minecraft:shipwreck/")
                    || !templates.contains_key(&name)
                    || names.contains(&name)
                {
                    return Err(invalid("invalid shipwreck template reference"));
                }
                names.push(name);
            }
            if names.len() != count {
                return Err(invalid("unexpected shipwreck selection length"));
            }
            Ok(names)
        };
        let mut portal_states = BTreeMap::new();
        for (key, tag) in compound(field(&root, "portal_states")?)?.iter() {
            let id = key
                .to_string_lossy()
                .parse::<u32>()
                .map_err(|_| invalid("invalid portal state"))?;
            let Tag::IntArray(values) = tag else {
                return Err(invalid("invalid portal transforms"));
            };
            let values: &[i32; 32] = values
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid portal transform width"))?;
            let variants = values.map(|v| v as u32);
            if variants[0] != id
                || variants.iter().any(|&v| registry.block_state(v).is_none())
                || portal_states.insert(id, variants).is_some()
            {
                return Err(invalid("inconsistent portal transforms"));
            }
        }
        let states = |key| {
            let Tag::IntArray(values) = field(&root, key)? else {
                return Err(invalid("missing portal block set"));
            };
            let ids = values.iter().map(|&v| v as u32).collect::<HashSet<_>>();
            if ids.is_empty() || ids.iter().any(|&v| registry.block_state(v).is_none()) {
                return Err(invalid("invalid portal blocks"));
            }
            Ok(ids)
        };
        let climate = compound(field(&root, "portal_climate")?)?;
        let mut temperatures = Vec::new();
        for biome in registry
            .entries("minecraft:worldgen/biome")
            .ok_or_else(|| invalid("missing biomes"))?
        {
            let Tag::IntArray(values) = field(climate, biome)? else {
                return Err(invalid("invalid portal climate"));
            };
            let [bits, frozen @ (0 | 1)] = values.as_slice() else {
                return Err(invalid("invalid portal climate"));
            };
            let temperature = f32::from_bits(*bits as u32);
            if !temperature.is_finite() {
                return Err(invalid("invalid portal temperature"));
            }
            temperatures.push((temperature, *frozen == 1));
        }
        Ok(Self {
            portal_states,
            temperatures,
            full_shapes: states("full_shapes")?,
            protected: states("protected")?,
            shore: ids("BEACHED", 11)?,
            ocean: ids("OCEAN", 20)?,
            templates,
        })
    }
}

fn decode(
    data: &[u8],
    registry: &RegistrySnapshot,
) -> io::Result<(Compound, BTreeMap<String, Template>)> {
    decode_templates(data, registry, 600_000)
}

fn decode_templates(
    data: &[u8],
    registry: &RegistrySnapshot,
    max_tags: usize,
) -> io::Result<(Compound, BTreeMap<String, Template>)> {
    let root = read_network(
        data,
        Limits {
            max_bytes: 48 * 1024 * 1024,
            max_depth: 64,
            max_tags,
        },
    )
    .map_err(|e| invalid(e.to_string()))?;
    let Tag::Compound(root) = root else {
        return Err(invalid("invalid template root"));
    };
    let mut states = Rotations::new();
    for (name, tag) in compound(field(&root, "rotations")?)?.iter() {
        let id = name
            .to_string_lossy()
            .parse::<u32>()
            .map_err(|_| invalid("invalid template state id"))?;
        let state = registry
            .block_state(id)
            .ok_or_else(|| invalid("missing template state"))?;
        let Tag::IntArray(ids) = tag else {
            return Err(invalid("invalid rotation table"));
        };
        let ids: &[i32; 8] = ids
            .as_slice()
            .try_into()
            .map_err(|_| invalid("invalid rotation table width"))?;
        let ids = ids.map(|i| i as u32);
        if id != ids[0]
            || ids
                .iter()
                .any(|&i| registry.block_state(i).is_none_or(|s| s.name != state.name))
            || states.insert(id, ids).is_some()
        {
            return Err(invalid("inconsistent template rotation"));
        }
    }
    let mut templates = BTreeMap::new();
    for (name, tag) in compound(field(&root, "templates")?)?.iter() {
        let name = name.to_string_lossy();
        let template = Template::read(&name, compound(tag)?, registry, &states)?;
        templates.insert(name, template);
    }
    Ok((root, templates))
}

impl MansionCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        use crate::terrain::read::{bounded_payload, read_bounded};
        const LIMIT: usize = 8 * 1024 * 1024;
        let bytes = read_bounded(path, LIMIT)?;
        let (root, templates) = decode_templates(
            bounded_payload(&bytes, b"RMAN", 1, LIMIT)?,
            registry,
            2_000_000,
        )?;
        let mut variants = HashMap::new();
        for (key, value) in compound(field(&root, "mirrors")?)?.iter() {
            let id = key
                .to_string_lossy()
                .parse::<u32>()
                .map_err(|_| invalid("invalid mirrored state"))?;
            let block = registry
                .block_state(id)
                .ok_or_else(|| invalid("unknown mirrored state"))?;
            let Tag::IntArray(ids) = value else {
                return Err(invalid("invalid mirror table"));
            };
            let table: &[i32; 16] = ids
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid mansion mirror width"))?;
            let table = table.map(|v| v as u32);
            if table
                .iter()
                .any(|&v| registry.block_state(v).is_none_or(|s| s.name != block.name))
                || variants.insert(id, table).is_some()
            {
                return Err(invalid("inconsistent mansion mirror transform"));
            }
        }
        let mut parts = BTreeMap::new();
        for (name, mut part) in templates {
            let short = name
                .strip_prefix(mansion::PREFIX)
                .ok_or_else(|| invalid("invalid mansion part"))?;
            part.name = short.into();
            // Vanilla mansion pieces have one palette. Store the complete
            // mirror-before-rotate tables alongside it to keep cells shared.
            for index in [0, 8] {
                let mut mirror = Vec::new();
                for states in &part.palettes[0] {
                    let t = variants
                        .get(&states[0])
                        .ok_or_else(|| invalid("missing mansion mirror transform"))?;
                    mirror.push(std::array::from_fn(|i| t[index + i]));
                }
                part.palettes.push(mirror);
            }
            parts.insert(short.to_owned(), part);
        }
        MansionCatalog::validated(parts)
    }
}

impl CityCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let (root, mut data) = decode(snapshot_payload(bytes, b"RCIT", 1)?, registry)?;
        let Tag::IntArray(ids) = field(&root, "solid")? else {
            return Err(invalid("missing End city supports"));
        };
        let mut solid = vec![false; registry.block_states().len()];
        if ids.is_empty() || ids.len() > solid.len() {
            return Err(invalid("invalid End city support count"));
        }
        for &id in ids {
            let bit = solid
                .get_mut(id as usize)
                .ok_or_else(|| invalid("unknown End city support"))?;
            if std::mem::replace(bit, true) {
                return Err(invalid("duplicate End city support"));
            }
        }
        let mut templates = BTreeMap::new();
        for (name, size) in [
            ("base_floor", [10, 4, 10]),
            ("base_roof", [12, 2, 12]),
            ("bridge_end", [5, 6, 2]),
            ("bridge_gentle_stairs", [5, 7, 8]),
            ("bridge_piece", [5, 6, 4]),
            ("bridge_steep_stairs", [5, 7, 4]),
            ("fat_tower_base", [13, 4, 13]),
            ("fat_tower_middle", [13, 8, 13]),
            ("fat_tower_top", [17, 6, 17]),
            ("second_floor_1", [12, 8, 12]),
            ("second_floor_2", [12, 8, 12]),
            ("second_roof", [14, 2, 14]),
            ("ship", [13, 24, 29]),
            ("third_floor_1", [14, 8, 14]),
            ("third_floor_2", [14, 8, 14]),
            ("third_roof", [16, 2, 16]),
            ("tower_base", [7, 7, 7]),
            ("tower_piece", [7, 4, 7]),
            ("tower_top", [9, 5, 9]),
        ] {
            let mut template = data
                .remove(&format!("minecraft:end_city/{name}"))
                .filter(|t| t.size == size)
                .ok_or_else(|| invalid("missing or malformed End city template"))?;
            template.name = name.into();
            templates.insert(name.to_owned(), template);
        }
        if !data.is_empty() {
            return Err(invalid("unexpected End city template"));
        }
        Ok(Self { templates, solid })
    }
}

const MAX_RUINS: usize = 4 * 1024 * 1024;

impl RuinCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(
            &crate::terrain::read::read_bounded(path, MAX_RUINS)?,
            registry,
        )
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let data = crate::terrain::read::bounded_payload(bytes, b"RRUI", 1, MAX_RUINS)?;
        let (root, templates) = decode(data, registry)?;
        if templates.len() != 48 {
            return Err(invalid("incomplete ocean ruin catalog"));
        }
        let mut seen = HashSet::new();
        let mut group = |temp: &str, keys: &[&str]| {
            let mut layers = |prefix: &str, n| {
                let mut choices = vec![vec![]; n];
                for key in keys {
                    let entries = list(field(&root, &format!("{prefix}{key}"))?)?;
                    if entries.len() != n {
                        return Err(invalid("invalid ruin layer length"));
                    }
                    for (t, choice) in entries.iter().zip(&mut choices) {
                        let id = string(t)?;
                        if !id.starts_with("minecraft:underwater_ruin/")
                            || !seen.insert(id.clone())
                            || templates
                                .get(&id)
                                .is_none_or(|v| v.size != if n == 4 { [16; 3] } else { [6, 7, 7] })
                        {
                            return Err(invalid("invalid ruin layer reference"));
                        }
                        choice.push(id);
                    }
                }
                Ok(choices)
            };
            let probability = |key: &str| {
                let Tag::Float(bits) = field(&root, &format!("{temp}_{key}"))? else {
                    return Err(invalid("missing ruin probability"));
                };
                let p = f32::from_bits(*bits);
                if !(0.0..=1.0).contains(&p) {
                    return Err(invalid("invalid ruin probability"));
                }
                Ok(p)
            };
            Ok::<_, io::Error>(ruin::Group {
                large_probability: probability("large")?,
                cluster_probability: probability("cluster")?,
                small: layers("", 8)?,
                big: layers("BIG_", 4)?,
            })
        };
        Ok(Self {
            cold: group("COLD", &["RUINS_BRICK", "RUINS_CRACKED", "RUINS_MOSSY"])?,
            warm: group("WARM", &["WARM_RUINS"])?,
            templates,
        })
    }
}

fn palette(
    tag: &Tag,
    registry: &RegistrySnapshot,
    states: &Rotations,
) -> io::Result<Vec<[u32; 8]>> {
    let entries = list(tag)?;
    if !(1..=256).contains(&entries.len()) {
        return Err(invalid("invalid template palette"));
    }
    entries
        .iter()
        .map(|entry| {
            let t = compound(entry)?;
            let name = string(field(t, "id")?)?;
            let mut properties = Vec::new();
            if let Some(tag) = t.get("properties") {
                for (key, val) in compound(tag)?.iter() {
                    properties.push((key.to_string_lossy(), string(val)?));
                }
            }
            let pairs: Vec<_> = properties
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let id = registry
                .block_state_id(&name, &pairs)
                .ok_or_else(|| invalid(format!("unknown template block {name} {pairs:?}")))?;
            states
                .get(&id)
                .copied()
                .ok_or_else(|| invalid(format!("missing rotations for {name}")))
        })
        .collect()
}

impl Template {
    fn read(
        name: &str,
        t: &Compound,
        registry: &RegistrySnapshot,
        states: &Rotations,
    ) -> io::Result<Self> {
        let size = pos(field(t, "size")?)?;
        let (pivot, offset, ship) = match name {
            TOP if size == [7, 5, 8] => ([3, 5, 5], [0, 0, 0], false),
            MIDDLE if size == [3, 3, 3] => ([1, 3, 1], [2, -3, 4], false),
            BOTTOM if size == [7, 6, 9] => ([3, 6, 7], [0, -3, -2], false),
            n if n.starts_with("minecraft:ruined_portal/")
                && size.into_iter().all(|d| (1..=28).contains(&d)) =>
            {
                ([size[0] / 2, 0, size[2] / 2], [0; 3], false)
            }
            n if n.starts_with("minecraft:shipwreck/")
                && size[0] == 9
                && (1..=32).contains(&size[1])
                && (16..=31).contains(&size[2]) =>
            {
                ([4, 0, 15], [0; 3], true)
            }
            n if n.starts_with("minecraft:underwater_ruin/")
                && (size == [16; 3] || size == [6, 7, 7]) =>
            {
                ([0; 3], [0; 3], false)
            }
            n if n.starts_with("minecraft:end_city/")
                && size.into_iter().all(|d| (1..=29).contains(&d)) =>
            {
                ([0; 3], [0; 3], false)
            }
            n if n.starts_with(mansion::PREFIX)
                && size.into_iter().all(|v| (1..=48).contains(&v)) =>
            {
                ([0; 3], [0; 3], false)
            }
            n if n.starts_with("minecraft:nether_fossils/")
                && size.into_iter().all(|v| (1..=7).contains(&v)) =>
            {
                ([0; 3], [0; 3], false)
            }
            _ => return Err(invalid(format!("unsupported template {name} {size:?}"))),
        };
        let palettes = if ship {
            let tags = list(field(t, "palettes")?)?;
            if tags.len() != 8 {
                return Err(invalid("unexpected shipwreck palette count"));
            }
            tags.iter()
                .map(|t| palette(t, registry, states))
                .collect::<io::Result<_>>()?
        } else {
            vec![palette(field(t, "palette")?, registry, states)?]
        };
        let mut blocks = Vec::new();
        let mut seen = HashSet::new();
        for tag in list(field(t, "blocks")?)? {
            let data = compound(tag)?;
            let pos = local(field(data, "pos")?, size)?;
            if !seen.insert(pos) {
                return Err(invalid("duplicate template block"));
            }
            let state = int(field(data, "state")?)? as usize;
            if palettes.iter().any(|p| state >= p.len()) {
                return Err(invalid("template palette index out of range"));
            }
            let id = palettes[0][state][0];
            let block = &registry.block_state(id).unwrap().name;
            if name.starts_with("minecraft:ruined_portal/") && block == "minecraft:structure_block"
            {
                // The ruined portal ignores all structure markers.
                continue;
            }
            let marker = if block == "minecraft:structure_block" {
                let nbt = compound(field(data, "nbt")?)?;
                if string(field(nbt, "mode")?)? != "DATA" {
                    return Err(invalid("unsupported structure marker"));
                }
                Some(match string(field(nbt, "metadata")?)?.as_str() {
                    "map_chest" if ship => Marker::LootBelow("minecraft:chests/shipwreck_map"),
                    "supply_chest" if ship => {
                        Marker::LootBelow("minecraft:chests/shipwreck_supply")
                    }
                    "treasure_chest" if ship => {
                        Marker::LootBelow("minecraft:chests/shipwreck_treasure")
                    }
                    "chest" if name == BOTTOM => Marker::LootBelow("minecraft:chests/igloo_chest"),
                    "chest" if name.starts_with("minecraft:underwater_ruin/") => Marker::RuinChest,
                    "drowned" if name.starts_with("minecraft:underwater_ruin/") => Marker::Drowned,
                    "Chest" if name.starts_with("minecraft:end_city/") => {
                        Marker::LootBelow("minecraft:chests/end_city_treasure")
                    }
                    "Sentry" if name.starts_with("minecraft:end_city/") => Marker::Sentry,
                    "Elytra" if name.starts_with("minecraft:end_city/") => Marker::Elytra,
                    marker if name.starts_with(mansion::PREFIX) => match marker {
                        "ChestNorth" => Marker::MansionChest(0),
                        "ChestEast" => Marker::MansionChest(1),
                        "ChestSouth" => Marker::MansionChest(2),
                        "ChestWest" => Marker::MansionChest(3),
                        "Mage" => Marker::Resident("minecraft:evoker"),
                        "Warrior" => Marker::Resident("minecraft:vindicator"),
                        "Group of Allays" => Marker::Resident("minecraft:allay"),
                        _ => return Err(invalid("unknown mansion marker")),
                    },
                    _ => return Err(invalid("unknown template marker")),
                })
            } else {
                None
            };
            let normalized = data.get("normalized").map(compound).transpose()?.cloned();
            let entity = registry.block_metadata(id).unwrap().has_block_entity;
            if entity != (normalized.is_some() || marker.is_some())
                || palettes.iter().any(|p| {
                    let other = p[state][0];
                    registry.block_metadata(other).unwrap().has_block_entity != entity
                        || (entity && other != id)
                })
            {
                return Err(invalid("inconsistent template block entity"));
            }
            if let Some(data) = &normalized {
                let expected = match block.as_str() {
                    "minecraft:jigsaw" if name.starts_with("minecraft:ruined_portal/") => block,
                    "minecraft:ender_chest" if name.starts_with("minecraft:end_city/") => block,
                    "minecraft:dragon_wall_head" if name.starts_with("minecraft:end_city/") => {
                        "minecraft:skull"
                    }
                    "minecraft:magenta_wall_banner" if name.starts_with("minecraft:end_city/") => {
                        "minecraft:banner"
                    }
                    name_of_block
                        if name.starts_with(mansion::PREFIX)
                            && name_of_block.ends_with("_wall_banner") =>
                    {
                        "minecraft:banner"
                    }
                    "minecraft:spawner" if name.starts_with(mansion::PREFIX) => {
                        "minecraft:mob_spawner"
                    }
                    "minecraft:trapped_chest" if name.starts_with(mansion::PREFIX) => block,
                    "minecraft:red_bed" => "minecraft:bed",
                    "minecraft:oak_wall_sign" => "minecraft:sign",
                    "minecraft:chest" | "minecraft:furnace" | "minecraft:brewing_stand" => block,
                    _ => {
                        return Err(invalid(format!(
                            "unsupported template block entity {block} in {name}"
                        )));
                    }
                };
                if string(field(data, "id")?)? != expected {
                    return Err(invalid("mismatched template block entity"));
                }
            }
            let randomizable = matches!(
                block.as_str(),
                "minecraft:chest" | "minecraft:trapped_chest"
            ) && data.get("nbt").is_some();
            blocks.push(Cell {
                pos,
                state,
                normalized,
                marker,
                randomizable,
            });
        }
        if blocks.is_empty() {
            return Err(invalid("empty structure template"));
        }
        let mut entities = Vec::new();
        for tag in list(field(t, "entities")?)? {
            if name.starts_with(mansion::PREFIX) {
                continue;
            } // setIgnoreEntities(true)
            let entity = Entity::read(tag, size)?;
            if name != BOTTOM
                || !matches!(
                    string(field(&entity.tag, "id")?)?.as_str(),
                    "minecraft:villager" | "minecraft:zombie_villager"
                )
            {
                return Err(invalid("unsupported template entity"));
            }
            entities.push(entity);
        }
        if entities.len() != if name == BOTTOM { 2 } else { 0 } {
            return Err(invalid("unexpected template entities"));
        }
        Ok(Self {
            name: name.into(),
            size,
            pivot,
            offset,
            palettes,
            blocks,
            entities,
            ghasts: None,
        })
    }
}

impl FossilCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let (root, mut templates) = decode(snapshot_payload(bytes, b"RFOS", 1)?, registry)?;
        let Tag::IntArray(rotations) = field(&root, "ghasts")? else {
            return Err(invalid("invalid dried ghast rotations"));
        };
        let ids: &[i32; 4] = rotations
            .as_slice()
            .try_into()
            .map_err(|_| invalid("invalid dried ghast state count"))?;
        let ghasts = ids.map(|id| id as u32);
        if ghasts.iter().any(|&id| {
            registry
                .block_state(id)
                .is_none_or(|s| s.name != "minecraft:dried_ghast")
        }) {
            return Err(invalid("missing dried ghast state"));
        }
        let mut fossils = Vec::new();
        for tag in list(field(&root, "fossils")?)? {
            let name = string(tag)?;
            let mut fossil = templates
                .remove(&name)
                .ok_or_else(|| invalid("invalid fossil reference"))?;
            if !name.starts_with("minecraft:nether_fossils/")
                || fossil.palettes[0].iter().any(|states| {
                    !matches!(
                        registry.block_state(states[0]).unwrap().name.as_str(),
                        "minecraft:air" | "minecraft:bone_block"
                    )
                })
            {
                return Err(invalid("unsupported fossil template"));
            }
            fossil.ghasts = Some(ghasts);
            fossils.push(fossil);
        }
        if !templates.is_empty() || fossils.len() != 14 {
            return Err(invalid("incomplete fossil catalog"));
        }
        Ok(Self { fossils })
    }
}

impl Entity {
    pub(super) fn read(tag: &Tag, size: Pos) -> io::Result<Self> {
        Self::read_with_margin(tag, size, 0)
    }

    pub(super) fn read_with_margin(tag: &Tag, size: Pos, margin: i32) -> io::Result<Self> {
        let t = compound(tag)?;
        let block = pos(field(t, "blockPos")?)?;
        if block
            .into_iter()
            .zip(size)
            .any(|(v, n)| !(-margin..n + margin).contains(&v))
        {
            return Err(invalid("out of bounds template marker"));
        }
        let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = list(field(t, "pos")?)? else {
            return Err(invalid("invalid entity position"));
        };
        let local = [*x, *y, *z].map(f64::from_bits);
        if local
            .iter()
            .zip(size)
            .any(|(&x, n)| !(-f64::from(margin)..f64::from(n + margin)).contains(&x))
        {
            return Err(invalid("out of bounds template entity"));
        }
        let tag = compound(field(t, "nbt")?)?.clone();
        Ok(Self { block, local, tag })
    }
}
