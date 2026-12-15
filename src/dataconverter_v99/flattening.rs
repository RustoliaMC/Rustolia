//! The Flattening and the remaining 1.13 migrations.
use super::{
    DataTypeId::*,
    MapTag, NbtValue as Tag, VersionRegistration, chunk,
    legacy::{self, block_id, block_name_for_id, block_state_for_id, table},
    names::lookup,
    namespaced,
    registry::Context,
    stats, text,
    village::display,
};

pub(super) fn convert(rule: VersionRegistration, value: &mut Tag, context: Context) {
    let version = rule.version.data_version;
    if rule.data_type == BlockName && version == 1451 {
        if let Some(id) = value.java_int() {
            *value = block_name_for_id(id).into();
        } else if let Some(old) = value.as_str() {
            *value = legacy::flatten_block_name(old).into();
        }
        return;
    }
    let Some(data) = value.as_map_mut() else {
        return;
    };
    match (version, rule.version.step, rule.data_type) {
        (1450, _, _) => *data = legacy::flatten_block_state(data),
        (1451, 1, Chunk) => chunk::flatten_chunk(data),
        (1451, 2, TileEntity) => {
            let block = (data.int("blockId") << 4) | (data.int("blockData") & 15);
            data.remove("blockId");
            data.remove("blockData");
            data.set("blockState", block_state_for_id(block));
        }
        (1451, 3, ItemStack) => {
            let damage = data.int("Damage");
            let tag = data.map_or_create("tag");
            if tag.number("map").is_none() {
                tag.set("map", damage);
            }
        }
        (1451, 3, Entity) => flatten_entity(data),
        (1451, 4, ItemStack) => legacy::flatten_item_stack(data),
        (1451, 5, ItemStack) => legacy::flatten_spawn_egg(data),
        (1451, 5, TileEntity) => flip_banner(data),
        (1451, 5, Level) => {
            if data.str("generatorName").eq_ignore_ascii_case("flat")
                && let Some(options) = data.string("generatorOptions")
            {
                data.set("generatorOptions", flatten_generator(&options));
            }
        }
        (1451, 6, Stats) => stats::flatten_stats(data),
        (1451, 6, Objective) => stats::flatten_objective(data),
        (1451, 6, TileEntity) => {
            let old = data.int("Record");
            if old > 0 {
                data.remove("Record");
                if let Some(new) =
                    legacy::item_name(old).and_then(|id| legacy::flatten_item_name(id, 0))
                {
                    data.set(
                        "RecordItem",
                        [("id", new.into()), ("Count", Tag::Byte(1))]
                            .into_iter()
                            .collect::<MapTag>(),
                    );
                }
            }
        }
        (1451, 7, StructureFeature) => {
            for child in data.maps_mut("Children") {
                let keys: &[_] = match child.str("id") {
                    "ViF" => &["CA", "CB"],
                    "ViDF" => &["CA", "CB", "CC", "CD"],
                    _ => &[],
                };
                for &key in keys {
                    if let Some(id) = child.integer(key) {
                        child.set(key, block_state_for_id(id << 4));
                    }
                }
            }
        }
        (1451, 7, Entity) => {
            if let Some(offers) = data.map_mut("Offers") {
                for recipe in offers.maps_mut("Recipes") {
                    for key in ["buy", "buyB", "sell"] {
                        if let Some(item) = recipe.map_mut(key)
                            && item.str("id") == "minecraft:carved_pumpkin"
                        {
                            item.set("id", "minecraft:pumpkin");
                        }
                    }
                }
            }
        }
        (1456, _, _) => data.set(
            "Facing",
            match data.int("Facing") as i8 {
                0 => 3i8,
                1 => 4,
                3 => 5,
                _ => 2,
            },
        ),
        (1458, _, ItemStack) => {
            if let Some(display) = display(data) {
                text::rewrite(display, "Name", text::plain);
            }
        }
        (1458, _, _) => {
            let excluded = matches!(
                (rule.data_type, data.str("id")),
                (Entity, "minecraft:commandblock_minecart")
                    | (TileEntity, "minecraft:command_block")
            );
            if !excluded {
                custom_name(data);
            }
        }
        (1460, _, _) => {
            if let Some(motive) = data.string("Motive") {
                let motive = motive.to_lowercase();
                let name = match motive.as_str() {
                    "donkeykong" => "donkey_kong",
                    "burningskull" => "burning_skull",
                    "skullandroses" => "skull_and_roses",
                    _ => &motive,
                };
                data.set("Motive", namespaced(name));
            }
        }
        (1466, _, _) => protochunk(data),
        (1474, _, _) => {
            if data.int("Color") == 10 {
                data.set("Color", 16i8);
            }
        }
        (1484, _, _) => heightmaps(data),
        (1488, _, StructureFeature) => igloo(data),
        (1488, _, _) => custom_name(data),
        (1492, _, _) => structure_templates(data),
        (1494, _, _) => enchantments(data),
        (1496, _, _) => chunk::leaf_distances(data),
        (1500, _, _) => data.set("keepPacked", true),
        (1506, _, _) => generator(data, context.json),
        (1514, _, _) => text::rewrite(data, "DisplayName", text::plain),
        (1624, _, _) => chunk::trapped_chests(data),
        _ => {}
    }
}

fn flatten_entity(data: &mut MapTag) {
    let (id, metadata, state) = match data.str("id") {
        "minecraft:falling_block" => {
            legacy::flatten_falling_block(data);
            return;
        }
        "minecraft:enderman" => ("carried", "carriedData", "carriedBlockState"),
        "minecraft:arrow" | "minecraft:spectral_arrow" => ("inTile", "inData", "inBlockState"),
        id if id.ends_with("minecart") => ("DisplayTile", "DisplayData", "DisplayState"),
        _ => {
            data.remove("inTile");
            return;
        }
    };
    legacy::flatten_entity_fields(data, id, metadata, state);
}

fn flip_banner(data: &mut MapTag) {
    let invert = |map: &mut MapTag, key: &str| {
        if let Some(color) = map.integer(key) {
            map.set(key, 15i32.wrapping_sub(color));
        }
    };
    invert(data, "Base");
    for pattern in data.maps_mut("Patterns") {
        invert(pattern, "Color");
    }
}

fn custom_name(data: &mut MapTag) {
    if data.str("CustomName").is_empty() {
        data.remove("CustomName");
    } else {
        text::rewrite(data, "CustomName", text::plain);
    }
}

fn flatten_generator(options: &str) -> String {
    const DEFAULT: &str = "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;1;village";
    if options.is_empty() {
        return DEFAULT.into();
    }
    let mut parts = options.splitn(5, ';');
    let first = parts.next().unwrap_or_default();
    let (version, layers) = parts
        .next()
        .map_or((0, first), |layers| (first.parse().unwrap_or(0), layers));
    if !(0..=3).contains(&version) {
        return DEFAULT.into();
    }
    let layers = layers
        .split(',')
        .map(|layer| {
            let (count, block) = layer
                .split_once(if version < 3 { 'x' } else { '*' })
                .map_or((1, layer), |(count, block)| {
                    (count.parse::<i32>().unwrap_or(0), block)
                });
            let mut pieces = block.splitn(3, ':');
            let first = pieces.next().unwrap_or_default();
            let block = if first == "minecraft" {
                pieces.next().unwrap_or_default()
            } else {
                first
            };
            let id = if version == 3 {
                block_id(&format!("minecraft:{block}"))
            } else {
                block.parse().unwrap_or(0)
            };
            let meta = pieces
                .next()
                .and_then(|part| part.parse::<i32>().ok())
                .unwrap_or(0);
            let packed = (id << 4) | meta;
            // The superflat converter calls Mojang's BlockStateData, whose
            // flower-pot defaults differ from Canvas's chunk flattening table.
            let name = if packed >> 4 == 140 {
                "minecraft:potted_cactus".into()
            } else {
                block_name_for_id(packed)
            };
            if count == 1 {
                name
            } else {
                format!("{count}*{name}")
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    std::iter::once(layers.as_str())
        .chain(parts)
        .collect::<Vec<_>>()
        .join(";")
}

fn protochunk(data: &mut MapTag) {
    let Some(level) = data.map_mut("Level") else {
        return;
    };
    let status = if !level.boolean("TerrainPopulated") {
        "carved"
    } else if level.boolean("LightPopulated") || level.number("LightPopulated").is_none() {
        "mobs_spawned"
    } else {
        "decorated"
    };
    level.set("Status", status);
    level.set("hasLegacyStructureData", true);
    if let Some(Tag::ByteArray(biomes)) = level.get("Biomes") {
        let mut new = vec![0; 256];
        for (out, &old) in new.iter_mut().zip(biomes) {
            *out = i32::from(old);
        }
        level.set("Biomes", new);
    }
    if let Some(ticks) = level.list("TileTicks")
        && ticks.iter().all(|tag| tag.as_map().is_some())
    {
        let mut sections: [Vec<Tag>; 16] = std::array::from_fn(|_| Vec::new());
        for tick in ticks.iter().filter_map(Tag::as_map) {
            let y = tick.int("y");
            if let Some(section) = sections.get_mut((y >> 4) as usize) {
                section.push(Tag::Short(
                    ((tick.int("x") & 15) | ((y & 15) << 4) | ((tick.int("z") & 15) << 8)) as i16,
                ));
            }
        }
        level.set(
            "ToBeTicked",
            sections.into_iter().map(Tag::List).collect::<Vec<_>>(),
        );
    }
}

fn heightmaps(data: &mut MapTag) {
    if let Some(maps) = data
        .map_mut("Level")
        .and_then(|level| level.map_mut("Heightmaps"))
    {
        maps.rename("LIQUID", "WORLD_SURFACE_WG");
        maps.rename("LIGHT", "LIGHT_BLOCKING");
        for (old, first, second) in [
            ("SOLID", "OCEAN_FLOOR_WG", "OCEAN_FLOOR"),
            ("RAIN", "MOTION_BLOCKING", "MOTION_BLOCKING_NO_LEAVES"),
        ] {
            if let Some(value) = maps.remove(old) {
                maps.insert(first, value.clone());
                maps.insert(second, value);
            }
        }
    }
}

fn igloo(data: &mut MapTag) {
    if let Some(children) = data.list_mut("Children")
        && children.iter().all(|tag| tag.as_map().is_some())
    {
        let piece = |tag: &Tag| tag.as_map().is_some_and(|child| child.str("id") == "Iglu");
        if children.iter().all(piece) {
            data.remove("Children");
            data.set("id", "Igloo");
        } else {
            children.retain(|tag| !piece(tag));
        }
    }
}

fn structure_templates(data: &mut MapTag) {
    let id = data.str("id").to_owned();
    let child_id = match id.as_str() {
        "EndCity" => "ECP",
        "Mansion" => "WMP",
        "Igloo" => "Iglu",
        "Ocean_Ruin" => "ORP",
        _ => return,
    };
    for child in data
        .maps_mut("Children")
        .filter(|child| child.str("id") == child_id)
    {
        let template = child.str("Template");
        let new = table!("templates_1492")
            .lines()
            .find_map(|row| {
                let mut fields = row.split('\t');
                (fields.next()? == id && fields.next()? == child_id && fields.next()? == template)
                    .then(|| fields.next())
                    .flatten()
            })
            .unwrap_or(template)
            .to_owned();
        child.set("Template", new);
    }
}

fn enchantments(data: &mut MapTag) {
    let Some(tag) = data.map_mut("tag") else {
        return;
    };
    if tag
        .list("ench")
        .is_some_and(|list| list.iter().all(|tag| tag.as_map().is_some()))
    {
        tag.rename("ench", "Enchantments");
        rewrite_enchantments(tag, "Enchantments");
    }
    rewrite_enchantments(tag, "StoredEnchantments");
}

fn rewrite_enchantments(tag: &mut MapTag, key: &str) {
    for enchantment in tag.maps_mut(key) {
        let id = enchantment.int("id").to_string();
        enchantment.set("id", lookup(table!("enchants_1494"), &id).unwrap_or("null"));
    }
}

fn generator(data: &mut MapTag, json: bool) {
    let options = data.string("generatorOptions");
    if data.str("generatorName").eq_ignore_ascii_case("flat") {
        data.set(
            "generatorOptions",
            flat_generator(options.as_deref().unwrap_or("")),
        );
    } else if data.str("generatorName").eq_ignore_ascii_case("buffet")
        && let Some(options) = options
        && let Some(converted) = text::json_tag(&options, json)
    {
        data.insert("generatorOptions", converted);
    }
}

fn flat_generator(options: &str) -> MapTag {
    let mut parts = options.split(';');
    let mut layers = Vec::new();
    let mut biome = "minecraft:plains";
    let mut structures = MapTag::new();
    let layer = |height: i32, block: &str| {
        Tag::Compound(
            [("height", height.into()), ("block", block.into())]
                .into_iter()
                .collect(),
        )
    };
    if options.is_empty() {
        layers = vec![
            layer(1, "minecraft:bedrock"),
            layer(2, "minecraft:dirt"),
            layer(1, "minecraft:grass_block"),
        ];
        structures.set("village", MapTag::new());
    } else {
        for entry in parts.next().unwrap_or_default().split(',') {
            if let Some((count, block)) = entry.split_once('*') {
                let Ok(count) = count.parse() else {
                    layers.clear();
                    break;
                };
                layers.push(layer(count, block));
            } else {
                layers.push(layer(1, entry));
            }
        }
        if !layers.is_empty() {
            biome = parts
                .next()
                .and_then(|id| lookup(table!("biomes_1506"), id))
                .unwrap_or(biome);
            if let Some(config) = parts.next() {
                for setting in config.to_lowercase().split(',') {
                    let (name, parameters) = setting.split_once('(').unwrap_or((setting, ""));
                    if !name.is_empty() {
                        let parameters = parameters
                            .strip_suffix(')')
                            .unwrap_or("")
                            .split(' ')
                            .filter_map(|pair| pair.split_once('='))
                            .map(|(k, v)| (k, Tag::from(v)))
                            .collect::<MapTag>();
                        structures.set(name, parameters);
                    }
                }
            } else {
                structures.set("village", MapTag::new());
            }
        }
    }
    [
        ("layers", layers.into()),
        ("biome", biome.into()),
        ("structures", structures.into()),
    ]
    .into_iter()
    .collect()
}
