//! Village & Pillage migrations.
use super::{
    DataTypeId::*, MapTag, NbtValue as Tag, VersionRegistration, namespaced, registry::Context,
    text,
};

pub(super) fn convert(rule: VersionRegistration, value: &mut Tag, _: Context) {
    let Some(data) = value.as_map_mut() else {
        return;
    };
    match (rule.version.data_version, rule.data_type) {
        (1803, _) => {
            if let Some(display) = display(data) {
                text::rewrite_list(display, "Lore", text::plain);
            }
        }
        (1904, _) => match data.int("CatType") {
            0 if !data.str("Owner").is_empty() || !data.str("OwnerUUID").is_empty() => {
                data.set("Trusting", true);
            }
            1..=3 => {
                let owner = data.str("OwnerUUID").to_owned();
                data.set("id", "minecraft:cat");
                data.set("OwnerUUID", owner);
            }
            _ => {}
        },
        (1905, _) => {
            if let Some(level) = data.map_mut("Level")
                && level.str("Status") == "postprocessed"
            {
                level.set("Status", "fullchunk");
            }
        }
        (1911, _) => {
            if let Some(level) = data.map_mut("Level") {
                let status = match level.str("Status") {
                    "base" => "surface",
                    "carved" => "carvers",
                    "liquid_carved" => "liquid_carvers",
                    "decorated" => "features",
                    "lighted" => "light",
                    "mobs_spawned" => "spawn",
                    "finalized" => "heightmaps",
                    "fullchunk" => "full",
                    _ => "empty",
                };
                level.set("Status", status);
            }
        }
        (1914, _) => {
            if data.str("LootTable") == "minecraft:chests/village_blacksmith" {
                data.set("LootTable", "minecraft:chests/village/village_weaponsmith");
            }
        }
        (1917, _) => {
            if data.int("CatType") == 9 {
                data.set("CatType", 10);
            }
        }
        (1918, _) => profession(data),
        (1920, Chunk) => {
            if let Some(structures) = data
                .map_mut("Level")
                .and_then(|level| level.map_mut("Structures"))
            {
                for key in ["Starts", "References"] {
                    if let Some(map) = structures.map_mut(key) {
                        if map.map("New_Village").is_some() {
                            map.rename("New_Village", "Village");
                        } else {
                            map.remove("Village");
                        }
                    }
                }
            }
        }
        (1920, StructureFeature) => {
            if namespaced(data.str("id")) == "minecraft:new_village" {
                data.set("id", "minecraft:village");
            }
        }
        (1925, _) => {
            if data.map("data").is_none() {
                let payload = std::mem::take(data);
                data.set("data", payload);
            }
        }
        (1936, _) => {
            if let Some(opacity) = data.string("chatOpacity") {
                let background =
                    parse_java_double(&opacity).map_or(0.5, |opacity| (0.9 * opacity + 0.1) / 2.0);
                data.set("textBackgroundOpacity", java_double(background));
            }
        }
        (1946, _) => {
            let sections = (0..16)
                .filter_map(|y| {
                    let key = y.to_string();
                    let records = data.remove(&key)?;
                    Some((
                        key,
                        Tag::Compound([("Records", records)].into_iter().collect()),
                    ))
                })
                .collect::<MapTag>();
            data.set("Sections", sections);
        }
        (1948, _) => {
            if let Some(display) = display(data) {
                text::rewrite(display, "Name", banner_name);
            }
        }
        (1953, _) => text::rewrite(data, "CustomName", banner_name),
        (1955, _) => experience(data),
        (1961, _) => {
            if let Some(level) = data.map_mut("Level") {
                level.remove("isLightOn");
            }
        }
        (1963, _) => {
            if let Some(gossips) = data.list_mut("Gossips")
                && gossips.iter().all(|tag| tag.as_map().is_some())
            {
                gossips.retain(|tag| {
                    tag.as_map()
                        .is_none_or(|gossip| gossip.str("Type") != "golem")
                });
            }
        }
        _ => {}
    }
}

pub(super) fn display(data: &mut MapTag) -> Option<&mut MapTag> {
    data.map_mut("tag")?.map_mut("display")
}

fn banner_name(name: &str) -> String {
    name.replace(
        "\"translate\":\"block.minecraft.illager_banner\"",
        "\"translate\":\"block.minecraft.ominous_banner\"",
    )
}

fn profession(data: &mut MapTag) {
    let profession = match (data.int("Profession"), data.int("Career")) {
        (0, 2) => "fisherman",
        (0, 3) => "shepherd",
        (0, 4) => "fletcher",
        (0, _) => "farmer",
        (1, 2) => "cartographer",
        (1, _) => "librarian",
        (2, _) => "cleric",
        (3, 2) => "weaponsmith",
        (3, 3) => "toolsmith",
        (3, _) => "armorer",
        (4, 2) => "leatherworker",
        (4, _) => "butcher",
        (5, _) => "nitwit",
        _ => "none",
    };
    let level = data.integer("CareerLevel").unwrap_or(1);
    for key in ["Profession", "Career", "CareerLevel"] {
        data.remove(key);
    }
    data.set(
        "VillagerData",
        [
            ("type", "minecraft:plains".into()),
            ("profession", format!("minecraft:{profession}").into()),
            ("level", level.into()),
        ]
        .into_iter()
        .collect::<MapTag>(),
    );
}

fn experience(data: &mut MapTag) {
    let villager = data.str("id") == "minecraft:villager";
    let mut level = data
        .map("VillagerData")
        .and_then(|map| map.integer("level"))
        .unwrap_or(i32::from(!villager));
    if villager && matches!(level, 0 | 1) {
        let count = data
            .map("Offers")
            .and_then(|map| map.list("Recipes"))
            .filter(|list| list.iter().all(|item| item.as_map().is_some()))
            .map_or(0, <[_]>::len);
        level = (count / 2).clamp(1, 5) as i32;
        if level > 1 {
            data.map_or_create("VillagerData").set("level", level);
        }
    }
    if data.number("Xp").is_none() {
        data.set(
            "Xp",
            [0, 10, 50, 100, 150][level.wrapping_sub(1).clamp(0, 4) as usize],
        );
    }
}

fn parse_java_double(input: &str) -> Option<f64> {
    let input = input.trim_matches(|c| c <= ' ');
    let input = input.strip_suffix(['d', 'D', 'f', 'F']).unwrap_or(input);
    match input {
        "NaN" | "+NaN" | "-NaN" => return Some(f64::NAN),
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let sign = if input.starts_with('-') { -1.0 } else { 1.0 };
    let unsigned = input.strip_prefix(['+', '-']).unwrap_or(input);
    if let Some(hex) = unsigned
        .strip_prefix("0x")
        .or_else(|| unsigned.strip_prefix("0X"))
    {
        let (mantissa, exponent) = hex.split_once(['p', 'P'])?;
        let exponent = exponent.parse::<i32>().ok()?;
        let mut value = 0.0;
        let mut fraction = None;
        for c in mantissa.chars() {
            if c == '.' && fraction.is_none() {
                fraction = Some(1.0);
                continue;
            }
            let digit = f64::from(c.to_digit(16)?);
            if let Some(divisor) = &mut fraction {
                *divisor *= 16.0;
                value += digit / *divisor;
            } else {
                value = 16.0 * value + digit;
            }
        }
        return Some(sign * value * 2.0f64.powi(exponent));
    }
    input.parse().ok()
}

fn java_double(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    let magnitude = value.abs();
    if magnitude != 0.0 && !(0.001..10_000_000.0).contains(&magnitude) {
        let scientific = format!("{value:e}");
        if let Some((mantissa, exponent)) = scientific.split_once('e') {
            return format!(
                "{mantissa}{}E{exponent}",
                if mantissa.contains('.') { "" } else { ".0" }
            );
        }
    }
    let value = value.to_string();
    if value.contains('.') {
        value
    } else {
        format!("{value}.0")
    }
}
